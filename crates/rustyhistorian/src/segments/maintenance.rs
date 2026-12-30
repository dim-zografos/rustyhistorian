// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{fs, io::ErrorKind, path::Path};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior};

use super::{
    DIR_NAME, File, ParquetRecordBatchReaderBuilder, Segment, calendar, check_directory,
    check_file, sync_directory, valid_filename,
};
use crate::{Error, MAX_BATCH_ROWS, Measurement, columnar, journal, profile, retention};

const IDENTITY_CACHE_FILES: usize = 512;
mod daily;
pub(crate) use daily::{GROUP_ROWS, intersects, plan_consolidation};
type Bounds = (i64, i64, i64, i64);
pub use daily::{ConsolidationPlan, PreparedConsolidation};
const RETIRE_BATCH: usize = 32;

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

    fn visit(
        &self,
        directory: &Path,
        selection: Option<(&Connection, Bounds)>,
        mut visit: impl FnMut(Vec<Measurement>) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let kind = journal::decode_kind(self.kind)?;
        let (reader, expected) = if let Some((db, bounds)) = selection
            && self.rows > MAX_BATCH_ROWS as i64
        {
            let proof = super::proof::load(db, &self.name, &self.digest)?;
            let path = directory.join(&self.name);
            if !valid_filename(&self.name) || !fs::symlink_metadata(&path)?.is_file() {
                return Err(Error::Integrity("invalid daily path"));
            }
            super::proof::reader(&path, self.bytes, &proof, bounds, false)?
                .ok_or(Error::Integrity("missing indexed reader"))?
        } else {
            let path = check_file(directory, &self.name, self.bytes, &self.digest)?;
            (
                ParquetRecordBatchReaderBuilder::try_new(File::open(path)?)?,
                self.rows,
            )
        };
        if reader.metadata().file_metadata().num_rows() != self.rows
            || (reader.schema() != &columnar::archive_batch(kind, &[])?.schema()
                && reader.schema() != &columnar::batch(kind, &[])?.schema())
        {
            return Err(Error::Integrity(
                "segment metadata differs from the catalogue",
            ));
        }
        let mut count = 0i64;
        for batch in reader.with_batch_size(1024).build()? {
            let rows = columnar::measurements(kind, &batch?)?;
            if rows.iter().any(|row| {
                row.event.event_time.unix_nanos.div_euclid(super::DAY_NS) != self.day
                    || !(self.first..=self.last).contains(&row.position.sequence)
            }) {
                return Err(Error::Integrity(
                    "segment rows differ from their catalogue bounds",
                ));
            }
            count += rows.len() as i64;
            visit(rows)?;
        }
        if count != expected {
            return Err(Error::Integrity("segment row count differs from catalogue"));
        }
        Ok(())
    }

    fn read(&self, directory: &Path) -> Result<Vec<Measurement>, Error> {
        if !(1..=MAX_BATCH_ROWS as i64).contains(&self.rows) {
            return Err(Error::Capacity("use streaming segment reader"));
        }
        let mut rows = Vec::with_capacity(self.rows as usize);
        self.visit(directory, None, |chunk| {
            rows.extend(chunk);
            Ok(())
        })?;
        Ok(rows)
    }

    fn retire(&self, connection: &Connection) -> Result<bool, Error> {
        let linked = calendar::retiring(connection, self.day, self.kind, &self.name)?;
        connection.execute(
            "INSERT INTO retired_segments VALUES (?1, ?2)",
            (&self.name, self.bytes),
        )?;
        if connection.execute("DELETE FROM segments WHERE name = ?1", [&self.name])? != 1 {
            return Err(Error::Integrity(
                "replacement input is absent from the catalogue",
            ));
        }
        Ok(linked)
    }
}

/// Amortize a FULL commit only across complete files. Decode one input at a
/// time and retain the same per-row checks as a single-file expiry.
pub(crate) fn expire_complete(
    root: &Path,
    connection: &mut Connection,
    cutoff: i64,
) -> Result<Option<crate::RetentionReport>, Error> {
    calendar::repair(root, connection)?;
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
        input.visit(&directory, None, |rows| {
            retention::expire_native(&tx, &rows, cutoff)
        })?;
        input.retire(&tx)?;
        report.expired_rows += input.rows as usize;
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
    calendar::repair(root, connection)?;
    Ok(Some(report))
}

pub(crate) fn prune_archived(
    root: &Path,
    connection: &mut Connection,
    retained_from_ns: i64,
) -> Result<Option<usize>, Error> {
    calendar::repair(root, connection)?;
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
    let (candidate, expired) =
        daily::rewrite(root, std::slice::from_ref(&input), Some(retained_from_ns))?;
    if expired == 0 {
        return Err(Error::Integrity("no rows below reported cutoff"));
    }
    let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
    retention::expire_count(&tx, expired, retained_from_ns)?;
    let linked = input.retire(&tx)?;
    let candidate = candidate.map(|c| c.publish_replacement(&tx)).transpose()?;
    if linked && let Some(s) = &candidate {
        calendar::register(&tx, s.day, s.kind, &s.file.name, &s.file.digest)?;
    }
    #[cfg(test)]
    crate::recovery_tests::checkpoint("before_retention_commit");
    commit_replacement(tx, candidate)?;
    #[cfg(test)]
    crate::recovery_tests::checkpoint("after_retention_commit");
    calendar::repair(root, connection)?;
    Ok(Some(expired as usize))
}

#[cfg(test)]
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
    let candidate = super::prepare_segment(directory, &prefix, first.kind, first.day, rows)?;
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
        while self.count + rows.len() > LIMIT || self.entries.len() >= IDENTITY_CACHE_FILES {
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
    let mut q = db.prepare(
        "SELECT name FROM segments WHERE max_ns>=?1 AND min_ns<=?2 AND max_tag>=?3 AND min_tag<=?4",
    )?;
    let directory = root.join(DIR_NAME);
    for name in q.query_map(bounds, |r| r.get::<_, String>(0))? {
        let segment = Input::get(db, name?)?;
        if let Some((index, keys)) = &filter
            && index.excludes(&segment.digest, keys)
        {
            let _skip = profile::span("identity_segment_skipped");
            continue;
        }
        if segment.rows > MAX_BATCH_ROWS as i64 {
            segment.visit(&directory, Some((db, bounds)), |rows| {
                for row in rows {
                    visit(row)?
                }
                Ok(())
            })?;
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
    partial: Option<Connection>,
    _pin: crate::lifetime::ReadPin,
}

impl ExpirationSnapshot {
    pub fn count(self) -> Result<i64, Error> {
        let _scan = profile::span("expiry_status_scan");
        let mut total = self.expired;
        let Some(db) = self.partial else {
            return Ok(total);
        };
        let mut q = db.prepare(PARTIAL)?;
        for name in q.query_map([self.cutoff], |r| r.get::<_, String>(0))? {
            let input = Input::get(&db, name?)?;
            input.visit(&self.directory, None, |rows| {
                total += rows
                    .iter()
                    .filter(|r| r.event.event_time.unix_nanos < self.cutoff)
                    .count() as i64;
                Ok(())
            })?;
        }
        Ok(total)
    }
}

const PARTIAL: &str = "SELECT name FROM segments WHERE min_ns<?1 AND max_ns>=?1";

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
    let partial = if db.prepare(PARTIAL)?.exists([cutoff])? {
        Some(super::scan::read_cut(root, db)?)
    } else {
        None
    };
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
    for n in 0..IDENTITY_CACHE_FILES {
        index.remember(&n.to_le_bytes(), &rows);
    }
    assert!(!index.excludes(&input.digest, &miss));
    assert_eq!(index.entries.len(), IDENTITY_CACHE_FILES);
}

pub(crate) fn visit_interval(
    root: &Path,
    db: &Connection,
    kind: crate::ValueKind,
    bounds: Bounds,
    control: &crate::QueryControl,
    mut visit: impl FnMut(&Measurement) -> Result<(), Error>,
) -> Result<(), Error> {
    let mut statement=db.prepare("SELECT name FROM segments WHERE kind=?1 AND max_ns>=?2 AND min_ns<=?3 AND min_tag<=?4 AND max_tag>=?4")?;
    let directory = root.join(DIR_NAME);
    let mut names = statement.query((journal::kind_code(kind), bounds.0, bounds.1, bounds.2))?;
    while let Some(row) = names.next()? {
        control.check()?;
        let input = Input::get(db, row.get(0)?)?;
        input.visit(&directory, Some((db, bounds)), |rows| {
            control.check()?;
            for row in rows {
                visit(&row)?;
            }
            Ok(())
        })?;
    }
    Ok(())
}
