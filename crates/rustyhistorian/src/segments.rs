// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

mod calendar;
#[cfg(test)]
mod daily_tests;
mod maintenance;
mod proof;
pub(crate) use calendar::recover_calendar;
mod scan;
pub(crate) use maintenance::visit_interval;
pub(crate) use scan::{FileSelection, read_cut, select_files};

pub use maintenance::{
    CompactionReport, ConsolidationPlan, ExpirationSnapshot, PreparedConsolidation,
    PreparedReclamation, ReclamationPlan,
};
pub(crate) use maintenance::{
    IdentityIndex, collect_retired, collect_unreferenced, expiration_snapshot, plan_consolidation,
    plan_reclamation, scan_directory, visit_candidates,
};

use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
    sync::Arc,
};

use arrow_array::RecordBatch;
use parquet::{
    arrow::{ArrowWriter, arrow_reader::ParquetRecordBatchReaderBuilder},
    basic::{Compression, Encoding},
    file::properties::WriterProperties,
    schema::types::ColumnPath,
};
use rusqlite::{Connection, TransactionBehavior, params};
use serde::Serialize;
use sha2::{Digest, Sha256};

use crate::{
    Error, MAX_BATCH_PAYLOAD_BYTES, MAX_BATCH_ROWS, Measurement, columnar, journal,
    lifetime::{Maintenance, StoreLifetime},
    native_wal::{Tail, checkpoint},
    process::Mask,
    profile,
};

pub(crate) const DAY_NS: i64 = 86_400_000_000_000;
pub(crate) const DIR_NAME: &str = "segments";
const MAX_ARCHIVE_PAYLOAD_BYTES: usize = 8 * 1024 * 1024;
const MAX_BACKGROUND_ROWS: usize = 16_384;
const MIN_BACKLOG_ROWS: usize = 1024;

pub(crate) enum ArchiveDemand {
    Manual,
    Scheduled,
    Backlog,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct FlushReport {
    pub persisted_sequence: i64,
    pub rows: usize,
    pub segments: usize,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StorageStatus {
    pub committed_sequence: i64,
    pub archived_sequence: i64,
    pub journal_events: i64,
    pub expired_identities: i64,
    pub retained_from_ns: i64,
    pub active_segments: i64,
    pub archived_rows: i64,
    pub retired_segments: i64,
    pub active_archive_bytes: i64,
}

pub(crate) fn status(connection: &Connection) -> Result<StorageStatus, Error> {
    let (committed_sequence, journal_events) = journal::state(connection)?;
    let (retained_from_ns, expired_identities) = crate::retention::state(connection)?;
    let (active_segments, archived_rows, retired_segments, active_archive_bytes) = connection
        .query_one(
            "SELECT count(*), coalesce(sum(row_count), 0),
                (SELECT count(*) FROM retired_segments), coalesce(sum(file_bytes), 0)
         FROM segments",
            [],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
        )?;
    Ok(StorageStatus {
        committed_sequence,
        archived_sequence: frontier(connection)?,
        journal_events,
        expired_identities,
        retained_from_ns,
        active_segments,
        archived_rows,
        retired_segments,
        active_archive_bytes,
    })
}

pub(crate) fn frontier(connection: &Connection) -> Result<i64, Error> {
    Ok(connection.query_one(
        "SELECT persisted_sequence FROM catalogue_state WHERE singleton = 1",
        [],
        |r| r.get(0),
    )?)
}

pub(crate) struct ArchivedFile {
    directory: PathBuf,
    name: String,
    pub(crate) bytes: i64,
    digest: Vec<u8>,
    rows: i64,
    proof: Option<Vec<u8>>,
}

impl ArchivedFile {
    /// A single verified group can feed the same DataFusion visibility and
    /// ordering plan as the WAL. Never materialize a whole day in memory.
    pub(crate) fn single_group(
        &self,
        kind: crate::ValueKind,
        tag: crate::TagId,
        range: crate::TimeRange,
    ) -> Result<Option<RecordBatch>, Error> {
        let Some(proof) = &self.proof else {
            return Ok(None);
        };
        let path = self.directory.join(&self.name);
        if !valid_filename(&self.name) || !fs::symlink_metadata(&path)?.is_file() {
            return Err(Error::Integrity("invalid daily path"));
        }
        let end = range.end_ns.map_or(i64::MAX, |v| v - 1);
        let Some((reader, expected)) = proof::reader(
            &path,
            self.bytes,
            proof,
            (range.start_ns, end, tag.0, tag.0),
            true,
        )?
        else {
            return Ok(None);
        };
        if reader.metadata().file_metadata().num_rows() != self.rows
            || reader.schema() != &columnar::batch(kind, &[])?.schema()
            || !(0..=maintenance::GROUP_ROWS as i64).contains(&expected)
        {
            return Err(Error::Integrity("invalid indexed daily metadata"));
        }
        let mut count = 0;
        let mut bytes = 0;
        let mut selected = Vec::new();
        for batch in reader.with_batch_size(1024).build()? {
            for row in columnar::measurements(kind, &batch?)? {
                count += 1;
                if row.event.tag == tag
                    && (range.start_ns..=end).contains(&row.event.event_time.unix_nanos)
                {
                    bytes += row.event.payload_bytes();
                    if bytes > crate::MAX_QUERY_PAYLOAD_BYTES {
                        return Ok(None);
                    }
                    selected.push(row);
                }
            }
        }
        if count != expected {
            return Err(Error::Integrity("daily group count differs"));
        }
        Ok(Some(columnar::batch(kind, &selected)?))
    }

    pub(crate) fn checked_path(&self) -> Result<String, Error> {
        check_file(&self.directory, &self.name, self.bytes, &self.digest)?
            .into_os_string()
            .into_string()
            .map_err(|_| Error::Invalid("query state directory path must be Unicode"))
    }
}

/// A bounded whole-commit prefix selected for independent file preparation.
pub struct ArchivePlan {
    lease: Maintenance,
    root: PathBuf,
    previous: i64,
    end: i64,
    prefix: Vec<(i64, Measurement)>,
}

/// Synchronized files awaiting one atomic catalogue update.
pub struct PreparedArchive {
    files: Vec<Segment>,
    masks: Vec<Mask>,
    previous: i64,
    report: FlushReport,
    lease: Maintenance,
}

pub(crate) fn plan(
    root: &Path,
    connection: &Connection,
    owner: &Arc<StoreLifetime>,
    native: &Tail,
    demand: ArchiveDemand,
) -> Result<Option<ArchivePlan>, Error> {
    let lease = StoreLifetime::begin_maintenance(owner)?;
    let _read = profile::span("archive_journal_read");
    let previous = frontier(connection)?;
    let bound = match demand {
        ArchiveDemand::Manual => MAX_BATCH_ROWS,
        ArchiveDemand::Scheduled | ArchiveDemand::Backlog => MAX_BACKGROUND_ROWS,
    };
    let prefix = native_prefix(connection, native, previous, bound)?;
    // A catch-up pass can turn a few batches into a file per type.
    // Wait for a fuller cut only when the entire native tail fits. A scheduled
    // tick still publishes sparse data and a full payload never waits.
    if matches!(demand, ArchiveDemand::Backlog)
        && (prefix.len() < MIN_BACKLOG_ROWS
            || (prefix.len() < MAX_BATCH_ROWS
                && native.rows().len() == prefix.len()
                && prefix.iter().any(|(kind, _)| *kind != prefix[0].0)))
        && prefix
            .iter()
            .map(|(_, row)| row.event.payload_bytes())
            .sum::<usize>()
            < MAX_BATCH_PAYLOAD_BYTES
    {
        return Ok(None);
    }
    let Some((_, last)) = prefix.last() else {
        return Ok(None);
    };
    Ok(Some(ArchivePlan {
        lease,
        root: root.to_owned(),
        previous,
        end: last.position.sequence,
        prefix,
    }))
}

impl ArchivePlan {
    /// Encode, synchronize and check each immutable candidate outside the journal owner.
    pub fn prepare(self) -> Result<PreparedArchive, Error> {
        let _prepare = profile::span("archive_prepare");
        let count = self.prefix.len();
        let masks = self
            .prefix
            .iter()
            .filter_map(|(_, m)| Mask::from_row(m))
            .collect();
        let mut groups = BTreeMap::<(i64, i64), Vec<Measurement>>::new();
        for (kind, row) in self.prefix {
            let day = row.event.event_time.unix_nanos.div_euclid(DAY_NS);
            groups.entry((day, kind)).or_default().push(row);
        }

        let directory = self.root.join(DIR_NAME);
        fs::create_dir_all(&directory)?;
        check_directory(&directory)?;
        let mut files = Vec::with_capacity(groups.len());
        for ((day, kind), rows) in groups {
            let prefix = format!("segment-{}-{}-{day}-{kind}", self.previous + 1, self.end);
            let candidate = prepare_segment(&directory, &prefix, kind, day, rows)?;
            files.push(candidate);
        }
        sync_directory(&self.root, &directory)?;
        let report = FlushReport {
            persisted_sequence: self.end,
            rows: count,
            segments: files.len(),
        };
        Ok(PreparedArchive {
            files,
            masks,
            previous: self.previous,
            report,
            lease: self.lease,
        })
    }
}

impl PreparedArchive {
    pub(crate) fn publish(
        mut self,
        connection: &mut Connection,
        owner: &Arc<StoreLifetime>,
    ) -> Result<FlushReport, Error> {
        if !self.lease.belongs_to(owner) {
            return Err(Error::Invalid(
                "prepared segments belong to a different store",
            ));
        }
        for candidate in &self.files {
            candidate.file.verify()?;
        }
        #[cfg(test)]
        crate::recovery_tests::checkpoint("before_catalogue");
        let catalogue = profile::span("archive_catalogue_commit");
        let tx = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if frontier(&tx)? != self.previous {
            return Err(Error::Integrity(
                "catalogue frontier changed during publication",
            ));
        }
        checkpoint::publish(
            &tx,
            &self.masks,
            self.report.rows,
            self.previous,
            self.report.persisted_sequence,
        )?;
        {
            let _registry = profile::span("archive_register_segments");
            for segment in &self.files {
                segment.publish(&tx)?;
            }
            tx.execute(
                "UPDATE catalogue_state SET persisted_sequence = ?1 WHERE singleton = 1",
                [self.report.persisted_sequence],
            )?;
        }
        // A commit error may conceal publication. Keep the candidate until recovery can classify it.
        for segment in &mut self.files {
            segment.file.keep = true;
        }
        {
            let _commit = profile::span("archive_sqlite_commit");
            tx.commit()?;
        }
        drop(catalogue);
        #[cfg(test)]
        crate::recovery_tests::checkpoint("after_catalogue");
        Ok(self.report)
    }
}

fn prepare_segment(
    directory: &Path,
    prefix: &str,
    kind: i64,
    day: i64,
    mut rows: Vec<Measurement>,
) -> Result<Segment, Error> {
    rows.sort_unstable_by_key(|row| (row.event.tag, row.event.event_time.unix_nanos, row.position));
    let batch = {
        let _arrow = profile::span("archive_arrow_build");
        columnar::archive_batch(journal::decode_kind(kind)?, &rows)?
    };
    profile::size("archive_arrow", || batch.get_array_memory_size());
    let file = write_segment(directory, prefix, &batch)?;
    // A native checkpoint can make this file the sole surviving payload.
    // Compare the decoded values, including float bits and original status, before publication.
    let _readback = profile::span("archive_readback");
    let mut offset = 0;
    let decoded = journal::decode_kind(kind)?;
    for batch in ParquetRecordBatchReaderBuilder::try_new(File::open(&file.path)?)?
        .with_batch_size(1024)
        .build()?
    {
        let actual = columnar::measurements(decoded, &batch?)?;
        if rows.get(offset..offset + actual.len()) != Some(actual.as_slice()) {
            return Err(Error::Integrity("Parquet observations differ from input"));
        }
        offset += actual.len();
    }
    if offset != rows.len() {
        return Err(Error::Integrity("incomplete Parquet observations"));
    }
    Ok(Segment::new(file, kind, day, &rows))
}

fn sync_directory(root: &Path, directory: &Path) -> Result<(), Error> {
    let _sync = profile::span("archive_directory_sync");
    crate::filesystem::sync_directory(directory)?;
    crate::filesystem::sync_directory(root)?;
    Ok(())
}

fn native_prefix(
    db: &Connection,
    tail: &Tail,
    persisted: i64,
    bound: usize,
) -> Result<Vec<(i64, Measurement)>, Error> {
    let mut tag_kind = db.prepare("SELECT kind FROM tags WHERE id=?1")?;
    let mut rows = tail.rows().iter();
    select_prefix(persisted, bound, || {
        let Some(row) = rows.next() else {
            return Ok(None);
        };
        let kind = match &row.event.value {
            Some(value) => journal::kind_code(value.kind()),
            None => tag_kind.query_one([row.event.tag.0], |r| r.get(0))?,
        };
        Ok(Some((kind, row.clone())))
    })
}

fn select_prefix(
    persisted: i64,
    row_limit: usize,
    mut next: impl FnMut() -> Result<Option<(i64, Measurement)>, Error>,
) -> Result<Vec<(i64, Measurement)>, Error> {
    let mut selected = Vec::new();
    let mut partition_counts = BTreeMap::new();
    let mut payload_bytes = 0;
    let mut current_sequence = persisted;
    let mut previous_end = 0;
    while let Some((kind, measurement)) = next()? {
        let sequence = measurement.position.sequence;
        if sequence != current_sequence {
            previous_end = selected.len();
            current_sequence = sequence;
        }
        payload_bytes += measurement.event.payload_bytes();
        let partition_full = if row_limit > MAX_BATCH_ROWS {
            let day = measurement.event.event_time.unix_nanos.div_euclid(DAY_NS);
            let count = partition_counts.entry((day, kind)).or_insert(0);
            *count += 1;
            *count > MAX_BATCH_ROWS
        } else {
            false
        };
        if selected.len() == row_limit
            || payload_bytes > MAX_ARCHIVE_PAYLOAD_BYTES
            || partition_full
        {
            selected.truncate(previous_end);
            if selected.is_empty() {
                return Err(Error::Integrity(
                    "a journal commit exceeds the segment prefix bound",
                ));
            }
            break;
        }
        selected.push((kind, measurement));
    }
    Ok(selected)
}

struct WrittenFile {
    name: String,
    path: PathBuf,
    bytes: i64,
    digest: [u8; 32],
    keep: bool,
    proof: Option<Vec<u8>>,
}

impl WrittenFile {
    fn verify(&self) -> Result<(), Error> {
        let _check = profile::span("archive_prepublication_check");
        let directory = self
            .path
            .parent()
            .ok_or(Error::Integrity("missing segment directory"))?;
        check_file(directory, &self.name, self.bytes, &self.digest)?;
        Ok(())
    }
}

impl Drop for WrittenFile {
    fn drop(&mut self) {
        if !self.keep {
            let _ = fs::remove_file(&self.path);
        }
    }
}

fn encoding(batch: &RecordBatch) -> Result<WriterProperties, Error> {
    // Use standard lossless encodings. Preserve the existing schema, ordering,
    // timestamp precision and exact binary64 bit patterns, including signed zero.
    let mut options =
        WriterProperties::builder().set_compression(Compression::ZSTD(Default::default()));
    for (name, encoding) in [
        ("event_ns", Encoding::DELTA_BINARY_PACKED),
        ("sequence", Encoding::DELTA_BINARY_PACKED),
        ("row_index", Encoding::DELTA_BINARY_PACKED),
        ("event_id", Encoding::DELTA_BYTE_ARRAY),
    ] {
        let path = ColumnPath::from(name);
        options = options
            .set_column_dictionary_enabled(path.clone(), false)
            .set_column_encoding(path, encoding);
    }
    if batch.schema().field_with_name("value")?.data_type() == &arrow_schema::DataType::Float64 {
        options = options
            .set_column_dictionary_enabled("value".into(), false)
            .set_column_encoding("value".into(), Encoding::BYTE_STREAM_SPLIT);
    }
    Ok(options.build())
}

fn write_segment(
    directory: &Path,
    prefix_name: &str,
    batch: &RecordBatch,
) -> Result<WrittenFile, Error> {
    crate::filesystem::require_space(
        directory,
        (batch.get_array_memory_size() as u64)
            .saturating_mul(2)
            .saturating_add(1 << 20),
    )?;
    let (name, path, file) = reserve_file(directory, prefix_name)?;
    let mut candidate = WrittenFile {
        name,
        path,
        bytes: 0,
        digest: [0; 32],
        keep: false,
        proof: None,
    };
    let mut file = file;
    #[cfg(test)]
    crate::recovery_tests::checkpoint("unpublished_segment");
    let properties = encoding(batch)?;
    {
        #[cfg(test)]
        crate::recovery_tests::io_fault("archive_disk_full", ErrorKind::StorageFull)?;
        let _encoding = profile::span("parquet_encode");
        let mut writer = ArrowWriter::try_new(&mut file, batch.schema(), Some(properties))?;
        writer.write(batch)?;
        writer.close()?;
    }
    {
        let _sync = profile::span("archive_file_sync");
        #[cfg(test)]
        crate::recovery_tests::io_fault("archive_sync_error", ErrorKind::Other)?;
        file.sync_all()?;
    }
    drop(file);

    let _verification = profile::span("archive_verify_written");
    let reopened = {
        let _open = profile::span("archive_first_reopen");
        File::open(&candidate.path)?
    };
    let metadata = profile::span("archive_written_metadata");
    let reader = ParquetRecordBatchReaderBuilder::try_new(reopened)?;
    if reader.schema().as_ref() != batch.schema().as_ref()
        || reader.metadata().file_metadata().num_rows() != batch.num_rows() as i64
    {
        return Err(Error::Integrity(
            "written segment differs from its Arrow schema or row count",
        ));
    }
    drop(metadata);
    let _checksum = profile::span("archive_written_checksum");
    (candidate.bytes, candidate.digest) = checksum(&candidate.path)?;
    Ok(candidate)
}

fn reserve_file(directory: &Path, prefix: &str) -> Result<(String, PathBuf, File), Error> {
    for attempt in 0..1024 {
        let name = format!("{prefix}-{attempt}.parquet");
        let path = directory.join(&name);
        match OpenOptions::new().create_new(true).write(true).open(&path) {
            Ok(file) => return Ok((name, path, file)),
            Err(error) if error.kind() == ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
    }
    Err(Error::Capacity(
        "too many unused segment filenames for this commit prefix",
    ))
}

struct Segment {
    file: WrittenFile,
    kind: i64,
    day: i64,
    min_ns: i64,
    max_ns: i64,
    min_tag: i64,
    max_tag: i64,
    min_sequence: i64,
    max_sequence: i64,
    rows: i64,
}

impl Segment {
    fn new(file: WrittenFile, kind: i64, day: i64, rows: &[Measurement]) -> Self {
        let first = &rows[0];
        let mut segment = Self {
            file,
            kind,
            day,
            min_ns: first.event.event_time.unix_nanos,
            max_ns: first.event.event_time.unix_nanos,
            min_tag: first.event.tag.0,
            max_tag: first.event.tag.0,
            min_sequence: first.position.sequence,
            max_sequence: first.position.sequence,
            rows: rows.len() as i64,
        };
        for row in &rows[1..] {
            segment.min_ns = segment.min_ns.min(row.event.event_time.unix_nanos);
            segment.max_ns = segment.max_ns.max(row.event.event_time.unix_nanos);
            segment.min_tag = segment.min_tag.min(row.event.tag.0);
            segment.max_tag = segment.max_tag.max(row.event.tag.0);
            segment.min_sequence = segment.min_sequence.min(row.position.sequence);
            segment.max_sequence = segment.max_sequence.max(row.position.sequence);
        }
        segment
    }

    fn publish(&self, tx: &Connection) -> Result<(), Error> {
        if tx.query_one(
            "SELECT EXISTS(SELECT 1 FROM retired_segments WHERE name = ?1)",
            [&self.file.name],
            |row| row.get::<_, bool>(0),
        )? {
            return Err(Error::Integrity(
                "candidate filename is awaiting reclamation",
            ));
        }
        tx.execute(
            "INSERT INTO segments (name, kind, day, min_ns, max_ns, min_tag, max_tag, min_sequence, \
             max_sequence, row_count, file_bytes, digest) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12)",
            params![
                self.file.name, self.kind, self.day, self.min_ns, self.max_ns, self.min_tag, self.max_tag,
                self.min_sequence, self.max_sequence, self.rows, self.file.bytes, self.file.digest.as_slice(),
            ],
        )?;
        if let Some(proof) = &self.file.proof {
            proof::save(tx, &self.file.name, &self.file.digest, proof)?;
        }
        Ok(())
    }
}

pub(crate) fn verify_catalogue(root: &Path, connection: &Connection) -> Result<(), Error> {
    let persisted = frontier(connection)?;
    let (committed, covered) = journal::state(connection)?;
    let catalogue: (i64, i64) = connection.query_one(
        "SELECT coalesce(sum(row_count), 0), coalesce(max(max_sequence), 0) FROM segments",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    if covered != catalogue.0 || persisted != committed || catalogue.1 > persisted {
        return Err(Error::Integrity(
            "segment catalogue does not cover its persisted frontier",
        ));
    }
    if catalogue.0 == 0 {
        return Ok(());
    }
    let directory = root.join(DIR_NAME);
    check_directory(&directory)?;
    let mut statement = connection.prepare("SELECT name, file_bytes, digest FROM segments")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let name: String = row.get(0)?;
        let bytes: i64 = row.get(1)?;
        let digest: Vec<u8> = row.get(2)?;
        check_file(&directory, &name, bytes, &digest)?;
    }
    Ok(())
}

pub(crate) fn check_directory(directory: &Path) -> Result<(), Error> {
    if !fs::symlink_metadata(directory).is_ok_and(|metadata| metadata.is_dir()) {
        return Err(Error::Integrity(
            "segment directory is missing or is not a regular directory",
        ));
    }
    Ok(())
}

pub(crate) fn valid_filename(name: &str) -> bool {
    let Some(parts) = name
        .strip_prefix("segment-")
        .and_then(|name| name.strip_suffix(".parquet"))
    else {
        return false;
    };
    let Some((first, rest)) = parts.split_once('-') else {
        return false;
    };
    let Some((last, rest)) = rest.split_once('-') else {
        return false;
    };
    let Some((day_kind, suffix)) = rest.rsplit_once('-') else {
        return false;
    };
    let Some((day, kind)) = day_kind.rsplit_once('-') else {
        return false;
    };
    let (Ok(first), Ok(last), Ok(day), Ok(kind), Ok(suffix)) = (
        first.parse::<i64>(),
        last.parse::<i64>(),
        day.parse::<i64>(),
        kind.parse::<i64>(),
        suffix.parse::<u16>(),
    ) else {
        return false;
    };
    first > 0
        && last >= first
        && (1..=5).contains(&kind)
        && suffix < 1024
        && format!("segment-{first}-{last}-{day}-{kind}-{suffix}.parquet") == name
}

pub(crate) fn check_file(
    directory: &Path,
    name: &str,
    bytes: i64,
    digest: &[u8],
) -> Result<PathBuf, Error> {
    if !valid_filename(name) {
        return Err(Error::Integrity("invalid segment filename"));
    }
    let path = directory.join(name);
    if !fs::symlink_metadata(&path).is_ok_and(|metadata| {
        metadata.is_file() && Some(metadata.len()) == u64::try_from(bytes).ok()
    }) {
        return Err(Error::Integrity(
            "catalogued segment is missing or has an unexpected length",
        ));
    }
    let (_, actual) = checksum(&path)?;
    if actual != digest {
        return Err(Error::Integrity("catalogued segment checksum differs"));
    }
    Ok(path)
}

fn checksum(path: &Path) -> Result<(i64, [u8; 32]), Error> {
    let mut file = File::open(path)?;
    let bytes = i64::try_from(file.metadata()?.len())
        .map_err(|_| Error::Capacity("segment file length"))?;
    let mut hash = Sha256::new();
    let mut buffer = [0; 64 * 1024];
    loop {
        let length = file.read(&mut buffer)?;
        if length == 0 {
            break;
        }
        hash.update(&buffer[..length]);
    }
    Ok((bytes, hash.finalize().into()))
}
