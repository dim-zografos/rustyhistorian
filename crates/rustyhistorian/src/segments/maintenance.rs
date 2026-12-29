// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{fs, io::ErrorKind, path::Path};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

use super::{
    DIR_NAME, File, MAX_ACTIVE_ARCHIVE_BYTES, ParquetRecordBatchReaderBuilder, Segment,
    archive_bytes, check_directory, check_file, prepare_segment, sync_directory, valid_filename,
};
use crate::{Error, MAX_BATCH_ROWS, Measurement, ValueKind, columnar, journal, profile, retention};

const COMPACTION_SCAN: usize = 32;
const MAX_COMPACTED_TEXT_ROWS: i64 = 512;
const RETIRE_BATCH: usize = 32;
const REPLACEMENT_HEADROOM: i64 = 128 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize)]
pub struct CompactionReport {
    pub rows: usize,
    pub retired_segments: usize,
}

struct Input {
    name: String,
    bytes: i64,
    digest: Vec<u8>,
    kind: i64,
    day: i64,
    first: i64,
    last: i64,
    rows: i64,
}

impl Input {
    fn get(connection: &Connection, name: String) -> Result<Self, Error> {
        Ok(connection.query_one(
            "SELECT file_bytes, digest, kind, day, min_sequence, max_sequence, row_count
             FROM segments WHERE name = ?1",
            [&name],
            |row| {
                Ok(Self {
                    name: name.clone(),
                    bytes: row.get(0)?,
                    digest: row.get(1)?,
                    kind: row.get(2)?,
                    day: row.get(3)?,
                    first: row.get(4)?,
                    last: row.get(5)?,
                    rows: row.get(6)?,
                })
            },
        )?)
    }

    fn read(&self, directory: &Path) -> Result<Vec<Measurement>, Error> {
        if !(1..=MAX_BATCH_ROWS as i64).contains(&self.rows) {
            return Err(Error::Integrity(
                "segment row count exceeds the storage format bound",
            ));
        }
        let path = check_file(directory, &self.name, self.bytes, &self.digest)?;
        let kind = journal::decode_kind(self.kind)?;
        let reader = ParquetRecordBatchReaderBuilder::try_new(File::open(path)?)?;
        if reader.metadata().file_metadata().num_rows() != self.rows
            || (reader.schema() != &columnar::archive_batch(kind, &[])?.schema()
                && reader.schema() != &columnar::batch(kind, &[])?.schema())
        {
            return Err(Error::Integrity(
                "segment metadata differs from the catalogue",
            ));
        }
        let mut rows = Vec::with_capacity(self.rows as usize);
        for batch in reader.with_batch_size(1024).build()? {
            rows.extend(columnar::measurements(kind, &batch?)?);
        }
        if rows.len() != self.rows as usize
            || rows.iter().any(|row| {
                row.event.event_time.unix_nanos.div_euclid(super::DAY_NS) != self.day
                    || !(self.first..=self.last).contains(&row.position.sequence)
            })
        {
            return Err(Error::Integrity(
                "segment rows differ from their catalogue bounds",
            ));
        }
        Ok(rows)
    }

    fn retire(&self, connection: &Connection) -> Result<(), Error> {
        connection.execute(
            "INSERT INTO retired_segments VALUES (?1, ?2)",
            (&self.name, self.bytes),
        )?;
        if connection.execute("DELETE FROM segments WHERE name = ?1", [&self.name])? != 1 {
            return Err(Error::Integrity(
                "replacement input is absent from the catalogue",
            ));
        }
        Ok(())
    }
}

/// Amortize a FULL commit only across complete files. Decode one input at a
/// time and retain the same per-row checks as a single-file expiry.
pub(crate) fn expire_complete(
    root: &Path,
    connection: &mut Connection,
    cutoff: i64,
) -> Result<Option<crate::RetentionReport>, Error> {
    const FILE_LIMIT: usize = 12;
    const ROW_LIMIT: usize = 8192;
    let _time = profile::span("native_expire_complete");
    let names = {
        let mut statement = connection
            .prepare("SELECT name FROM segments WHERE max_ns < ?1 ORDER BY min_ns,name LIMIT ?2")?;
        statement
            .query_map((cutoff, FILE_LIMIT as i64), |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?
    };
    if names.is_empty() {
        return Ok(None);
    }
    let directory = root.join(DIR_NAME);
    let mut report = crate::RetentionReport {
        retained_from_ns: cutoff,
        expired_rows: 0,
        retired_segments: 0,
    };
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    for name in names {
        let input = Input::get(&tx, name)?;
        if report.expired_rows + input.rows as usize > ROW_LIMIT && report.retired_segments > 0 {
            break;
        }
        let rows = {
            let _read = profile::span("native_expire_verify_decode");
            input.read(&directory)?
        };
        {
            let _update = profile::span("native_expire_receipts");
            retention::expire_native(&tx, &rows, cutoff)?;
            input.retire(&tx)?;
        }
        report.expired_rows += rows.len();
        report.retired_segments += 1;
        #[cfg(test)]
        crate::recovery_tests::checkpoint("inside_native_expiry");
    }
    {
        let _commit = profile::span("native_expire_commit");
        tx.commit()?;
    }
    #[cfg(test)]
    crate::recovery_tests::checkpoint("after_native_expiry");
    Ok(Some(report))
}

pub(crate) fn prune_archived(
    root: &Path,
    connection: &mut Connection,
    retained_from_ns: i64,
) -> Result<Option<usize>, Error> {
    let _prune = profile::span("retention_archive");
    let next = connection
        .query_row(
            "SELECT name FROM segments WHERE min_ns < ?1
             ORDER BY (max_ns < ?1) DESC, min_ns, name LIMIT 1",
            [retained_from_ns],
            |row| row.get::<_, String>(0),
        )
        .optional()?;
    let Some(name) = next else {
        return Ok(None);
    };
    let input = Input::get(connection, name)?;
    let directory = root.join(DIR_NAME);
    let (expired, keep): (Vec<_>, Vec<_>) = input
        .read(&directory)?
        .into_iter()
        .partition(|row| row.event.event_time.unix_nanos < retained_from_ns);
    if expired.is_empty() {
        return Err(Error::Integrity(
            "segment has no rows below its reported cutoff",
        ));
    }
    let replacement = if keep.is_empty() {
        None
    } else {
        Some(replacement(root, &directory, &input, input.last, keep)?)
    };

    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    retention::expire_native(&tx, &expired, retained_from_ns)?;
    input.retire(&tx)?;
    let candidate = replacement
        .map(|candidate| candidate.publish_replacement(&tx))
        .transpose()?;
    #[cfg(test)]
    crate::recovery_tests::checkpoint("before_retention_commit");
    commit_replacement(tx, candidate)?;
    #[cfg(test)]
    crate::recovery_tests::checkpoint("after_retention_commit");
    Ok(Some(expired.len()))
}

pub(crate) fn compact(
    root: &Path,
    connection: &mut Connection,
    after: &mut String,
) -> Result<Option<CompactionReport>, Error> {
    let _compact = profile::span("archive_compaction");
    let inputs = {
        let mut query = connection
            .prepare("SELECT name FROM segments WHERE name > ?1 ORDER BY name LIMIT ?2")?;
        query
            .query_map((after.as_str(), COMPACTION_SCAN as i64), |row| {
                row.get::<_, String>(0)
            })?
            .collect::<Result<Vec<_>, _>>()?
    };
    *after = if inputs.len() == COMPACTION_SCAN {
        inputs.last().cloned().unwrap_or_default()
    } else {
        String::new()
    };
    for name in inputs {
        let first = Input::get(connection, name)?;
        let maximum = if journal::decode_kind(first.kind)? == ValueKind::Text {
            MAX_COMPACTED_TEXT_ROWS
        } else {
            MAX_BATCH_ROWS as i64
        };
        if first.rows >= maximum {
            continue;
        }
        let neighbour = connection
            .query_row(
                "SELECT name FROM segments WHERE kind = ?1 AND day = ?2 AND min_sequence > ?3
                 ORDER BY min_sequence LIMIT 1",
                (first.kind, first.day, first.first),
                |row| row.get::<_, String>(0),
            )
            .optional()?;
        let Some(neighbour) = neighbour else {
            continue;
        };
        let second = Input::get(connection, neighbour)?;
        if first.rows + second.rows > maximum {
            continue;
        }
        if second.first <= first.last {
            return Err(Error::Integrity(
                "adjacent segments have overlapping commit ranges",
            ));
        }
        let directory = root.join(DIR_NAME);
        let mut rows = first.read(&directory)?;
        rows.extend(second.read(&directory)?);
        let count = rows.len();
        let candidate = replacement(root, &directory, &first, second.last, rows)?;
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        first.retire(&tx)?;
        second.retire(&tx)?;
        let candidate = candidate.publish_replacement(&tx)?;
        #[cfg(test)]
        crate::recovery_tests::checkpoint("before_compact_commit");
        commit_replacement(tx, Some(candidate))?;
        #[cfg(test)]
        crate::recovery_tests::checkpoint("after_compact_commit");
        after.clear();
        return Ok(Some(CompactionReport {
            rows: count,
            retired_segments: 2,
        }));
    }
    Ok(None)
}

fn replacement(
    root: &Path,
    directory: &Path,
    first: &Input,
    last: i64,
    rows: Vec<Measurement>,
) -> Result<Segment, Error> {
    let prefix = format!(
        "segment-{}-{last}-{}-{}",
        first.first, first.day, first.kind
    );
    let candidate = prepare_segment(directory, &prefix, first.kind, first.day, rows)?;
    sync_directory(root, directory)?;
    Ok(candidate)
}

impl Segment {
    fn publish_replacement(self, connection: &Connection) -> Result<Self, Error> {
        self.file.verify()?;
        self.publish(connection)?;
        Ok(self)
    }
}

fn commit_replacement(
    tx: rusqlite::Transaction<'_>,
    mut candidate: Option<Segment>,
) -> Result<(), Error> {
    // Keep a candidate if COMMIT itself returns an ambiguous outcome.
    if let Some(segment) = candidate.as_mut() {
        if archive_bytes(&tx)? > MAX_ACTIVE_ARCHIVE_BYTES + REPLACEMENT_HEADROOM {
            return Err(Error::Capacity("historical replacement file byte limit"));
        }
        segment.file.keep = true;
    }
    tx.commit()?;
    Ok(())
}

pub(crate) fn collect_retired(root: &Path, connection: &mut Connection) -> Result<usize, Error> {
    let names = {
        let mut query =
            connection.prepare("SELECT name FROM retired_segments ORDER BY name LIMIT ?1")?;
        query
            .query_map([RETIRE_BATCH as i64], |row| row.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?
    };
    if names.is_empty() {
        return Ok(0);
    }
    let directory = root.join(DIR_NAME);
    match fs::symlink_metadata(&directory) {
        Ok(metadata) if metadata.is_dir() => {}
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        _ => return Err(Error::Integrity("invalid retired segment directory")),
    }
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    let mut unlinked = false;
    for name in &names {
        let active = tx.query_one(
            "SELECT EXISTS(SELECT 1 FROM segments WHERE name = ?1)",
            [name],
            |row| row.get::<_, bool>(0),
        )?;
        if active || !valid_filename(name) {
            return Err(Error::Integrity(
                "invalid retired segment name or active reference",
            ));
        }
        let path = directory.join(name);
        match fs::symlink_metadata(&path) {
            Ok(metadata) if metadata.is_file() => {
                fs::remove_file(path)?;
                unlinked = true;
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Ok(_) => return Err(Error::Integrity("retired segment is not a regular file")),
            Err(error) => return Err(error.into()),
        }
        tx.execute("DELETE FROM retired_segments WHERE name = ?1", [name])?;
    }
    if unlinked {
        sync_directory(root, &directory)?;
    }
    #[cfg(test)]
    crate::recovery_tests::checkpoint("retired_unlinked");
    tx.commit()?;
    Ok(names.len())
}

pub(crate) fn scan_directory(root: &Path) -> Result<Option<fs::ReadDir>, Error> {
    let directory = root.join(DIR_NAME);
    match fs::symlink_metadata(&directory) {
        Ok(_) => {
            check_directory(&directory)?;
            Ok(Some(fs::read_dir(&directory)?))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn collect_unreferenced(
    root: &Path,
    connection: &Connection,
    pending: &mut Option<fs::ReadDir>,
) -> Result<usize, Error> {
    let Some(entries) = pending else {
        return Ok(0);
    };
    let directory = root.join(DIR_NAME);
    check_directory(&directory)?;
    let mut referenced = connection.prepare(
        "SELECT EXISTS(SELECT 1 FROM segments WHERE name = ?1)
              OR EXISTS(SELECT 1 FROM retired_segments WHERE name = ?1)",
    )?;
    let mut removed = 0;
    for _ in 0..RETIRE_BATCH {
        let Some(entry) = entries.next() else {
            *pending = None;
            break;
        };
        let entry = entry?;
        let name = entry.file_name();
        if let Some(name) = name.to_str()
            && valid_filename(name)
            && !referenced.query_one([name], |row| row.get::<_, bool>(0))?
        {
            // ReadDir can cache names and types across maintenance passes.
            // Retention may already have unlinked this unreferenced file.
            let path = entry.path();
            match fs::symlink_metadata(&path) {
                Ok(metadata) if metadata.is_file() => {
                    fs::remove_file(path)?;
                    removed += 1;
                }
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::NotFound => check_directory(&directory)?,
                Err(error) => return Err(error.into()),
            }
        }
    }
    if removed > 0 {
        sync_directory(root, &directory)?;
    }
    Ok(removed)
}

#[test]
fn identity_window_keeps_exact_bounds_and_all_occurrences() {
    use crate::TagId;
    let keys: LookupKeys = [
        (TagId(2), i64::MAX, None),
        (TagId(1), 0, Some("second".into())),
        (TagId(3), i64::MIN, None),
        (TagId(2), 0, None),
        (TagId(1), 0, Some("first".into())),
        (TagId(1), -5, None),
    ]
    .into();
    let candidates = Probes::new(&keys);
    let cells = [
        (i64::MIN, TagId(3)),
        (-6, TagId(1)),
        (-5, TagId(1)),
        (0, TagId(1)),
        (0, TagId(2)),
        (0, TagId(3)),
        (i64::MAX, TagId(2)),
    ];
    for mask in 1..1 << cells.len() {
        let positions: Positions = cells
            .iter()
            .enumerate()
            .filter_map(|(i, &cell)| (mask & (1 << i) != 0).then_some(cell))
            .collect();
        let expected = !keys
            .iter()
            .any(|&(tag, time, _)| positions.contains(&(time, tag)));
        assert_eq!(candidates.excludes(&positions), expected);
    }
}

type Positions = Box<[(i64, crate::TagId)]>;
type LookupKeys = std::collections::HashSet<crate::process::Key>;

// Project away the occurrence only for rejection. If any coordinate matches,
// the normal authenticated read and exact operation comparison still run.
struct Probes(Vec<(i64, crate::TagId)>);

impl Probes {
    fn new(keys: &LookupKeys) -> Self {
        let mut points: Vec<_> = keys.iter().map(|&(tag, ns, _)| (ns, tag)).collect();
        points.sort_unstable();
        points.dedup();
        Self(points)
    }

    fn excludes(&self, positions: &[(i64, crate::TagId)]) -> bool {
        let (Some(first), Some(last)) = (positions.first(), positions.last()) else {
            return false;
        };
        // Both lists are ordered by exact (nanoseconds, tag). A single late
        // sample need not force every new sample through every older file.
        let start = self.0.partition_point(|p| p < first);
        self.0[start..]
            .iter()
            .take_while(|&p| p <= last)
            .all(|p| positions.binary_search(p).is_err())
    }
}

/// Negative results only. The live catalogue selects immutable digests on each
/// request. No payload, source, lane or revision match is inferred from this.
#[derive(Default)]
pub(crate) struct IdentityIndex {
    entries: std::collections::HashMap<Vec<u8>, Positions>,
    order: std::collections::VecDeque<Vec<u8>>,
    count: usize,
}

impl IdentityIndex {
    fn excludes(&self, digest: &[u8], probes: &Probes) -> bool {
        self.entries
            .get(digest)
            .is_some_and(|positions| probes.excludes(positions))
    }

    fn remember(&mut self, digest: &[u8], rows: &[Measurement]) {
        const LIMIT: usize = 1 << 20;
        if rows.len() > LIMIT || self.entries.contains_key(digest) {
            return;
        }
        while self.count + rows.len() > LIMIT || self.entries.len() >= super::MAX_SELECTED_FILES {
            let oldest = self.order.pop_front().expect("non-empty index");
            self.count -= self.entries.remove(&oldest).expect("tracked digest").len();
        }
        let mut positions: Vec<_> = rows
            .iter()
            .map(|r| (r.event.event_time.unix_nanos, r.event.tag))
            .collect();
        positions.sort_unstable();
        self.count += positions.len();
        self.entries
            .insert(digest.to_vec(), positions.into_boxed_slice());
        self.order.push_back(digest.to_vec());
    }
}

/// Decode each pruned, authenticated segment once for a bounded input batch.
pub(crate) fn visit_candidates(
    root: &Path,
    db: &Connection,
    bounds: (i64, i64, i64, i64),
    filter: Option<(&mut IdentityIndex, &LookupKeys)>,
    mut visit: impl FnMut(Measurement) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut filter = filter.map(|(index, keys)| (index, Probes::new(keys)));
    let mut q=db.prepare("SELECT name FROM segments WHERE max_ns>=?1 AND min_ns<=?2 AND max_tag>=?3 AND min_tag<=?4 LIMIT 513")?;
    let mut bytes = 0i64;
    let directory = root.join(DIR_NAME);
    for (index, name) in q.query_map(bounds, |r| r.get::<_, String>(0))?.enumerate() {
        let segment = Input::get(db, name?)?;
        bytes = bytes.saturating_add(segment.bytes);
        if index >= super::MAX_SELECTED_FILES || bytes > super::MAX_SELECTED_FILE_BYTES {
            return Err(Error::Capacity(
                "historical identity lookup exceeds file budget",
            ));
        }
        if let Some((index, keys)) = &filter
            && index.excludes(&segment.digest, keys)
        {
            let _skip = profile::span("identity_segment_skipped");
            continue;
        }
        let rows = {
            let _read = profile::span("identity_segment_read");
            segment.read(&directory)?
        };
        if let Some((index, _)) = &mut filter {
            index.remember(&segment.digest, &rows);
        }
        for row in rows {
            visit(row)?;
        }
    }
    Ok(())
}

/// A read-only count at a single retention cut. The read pin protects
/// immutable files through replacement, collection and writer shutdown.
pub struct ExpirationSnapshot {
    directory: std::path::PathBuf,
    cutoff: i64,
    expired: i64,
    partial: Vec<Input>,
    _pin: crate::lifetime::ReadPin,
}

impl ExpirationSnapshot {
    pub fn count(self) -> Result<i64, Error> {
        let _scan = profile::span("expiry_status_scan");
        let mut total = self.expired;
        for input in self.partial {
            total += input
                .read(&self.directory)?
                .iter()
                .filter(|r| r.event.event_time.unix_nanos < self.cutoff)
                .count() as i64;
        }
        Ok(total)
    }
}

pub(crate) fn expiration_snapshot(
    root: &Path,
    db: &Connection,
    cutoff: i64,
    recent: i64,
    pin: crate::lifetime::ReadPin,
) -> Result<ExpirationSnapshot, Error> {
    let expired: i64 = db.query_one(
        "SELECT coalesce(sum(row_count),0) FROM segments WHERE max_ns<?1",
        [cutoff],
        |r| r.get(0),
    )?;
    let mut q = db.prepare("SELECT name FROM segments WHERE min_ns<?1 AND max_ns>=?1 LIMIT ?2")?;
    let mut partial = Vec::new();
    let mut bytes = 0i64;
    for name in q.query_map((cutoff, super::MAX_SELECTED_FILES as i64 + 1), |r| {
        r.get::<_, String>(0)
    })? {
        let input = Input::get(db, name?)?;
        if input.bytes <= 0 {
            return Err(Error::Integrity("invalid segment byte count"));
        }
        bytes = bytes.saturating_add(input.bytes);
        if partial.len() >= super::MAX_SELECTED_FILES || bytes > super::MAX_SELECTED_FILE_BYTES {
            return Err(Error::Capacity("expiry count exceeds file budget"));
        }
        partial.push(input);
    }
    Ok(ExpirationSnapshot {
        directory: root.join(DIR_NAME),
        cutoff,
        expired: recent + expired,
        partial,
        _pin: pin,
    })
}

#[test]
fn damaged_replacement_cannot_enter_the_catalogue() {
    use crate::{Engine, Limits, recovery_tests};
    let lab = tempfile::tempdir().unwrap();
    let state = lab.path().join("live");
    recovery_tests::seed_native(&state);
    let mut store = Engine::open(&state, Limits::default()).unwrap();
    store.flush().unwrap();
    let root = state.join(crate::native_wal::CATALOGUE);
    let directory = root.join(DIR_NAME);
    let name = store
        .connection
        .query_one("SELECT name FROM segments", [], |row| row.get(0))
        .unwrap();
    let first = Input::get(&store.connection, name).unwrap();
    let rows = first.read(&directory).unwrap();
    let candidate = replacement(&root, &directory, &first, first.last, rows.clone()).unwrap();
    let mut bytes = fs::read(&candidate.file.path).unwrap();
    bytes[0] ^= 1;
    fs::write(&candidate.file.path, bytes).unwrap();

    let tx = store.connection.transaction().unwrap();
    first.retire(&tx).unwrap();
    assert!(matches!(
        candidate.publish_replacement(&tx),
        Err(Error::Integrity("catalogued segment checksum differs"))
    ));
    tx.rollback().unwrap();
    drop(store);
    let store = Engine::open(&state, Limits::default()).unwrap();
    assert_eq!(store.storage_status().unwrap().active_segments, 1);
    assert_eq!(first.read(&directory).unwrap(), rows);
}

#[test]
fn negative_index_is_bounded_and_cannot_exclude_a_retained_coordinate() {
    use crate::{Engine, Limits, recovery_tests};
    let lab = tempfile::tempdir().unwrap();
    let state = lab.path().join("live");
    recovery_tests::seed_native(&state);
    let mut store = Engine::open(&state, Limits::default()).unwrap();
    store.flush().unwrap();
    let root = state.join(crate::native_wal::CATALOGUE);
    let name = store
        .connection
        .query_one("SELECT name FROM segments", [], |row| row.get(0))
        .unwrap();
    let input = Input::get(&store.connection, name).unwrap();
    let path = root.join(DIR_NAME).join(&input.name);
    let reader = ParquetRecordBatchReaderBuilder::try_new(File::open(path).unwrap()).unwrap();
    assert!(reader.schema().index_of("operation").is_err());
    let rows = input.read(&root.join(DIR_NAME)).unwrap();
    let first = &rows[0].event;
    let hit = [(
        first.tag,
        first.event_time.unix_nanos,
        Some("another".to_string()),
    )]
    .into();
    let miss = [(first.tag, i64::MAX, None)].into();
    let (hit, miss) = (Probes::new(&hit), Probes::new(&miss));
    let mut index = IdentityIndex::default();
    assert!(!index.excludes(&input.digest, &miss));
    index.remember(&input.digest, &rows);
    assert!(!index.excludes(&input.digest, &hit));
    assert!(index.excludes(&input.digest, &miss));
    for n in 0..super::MAX_SELECTED_FILES {
        index.remember(&n.to_le_bytes(), &rows);
    }
    assert!(!index.excludes(&input.digest, &miss));
    assert_eq!(index.entries.len(), super::MAX_SELECTED_FILES);
}
