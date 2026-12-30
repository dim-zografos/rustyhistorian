// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{
    fs::{self, ReadDir},
    path::{Path, PathBuf, absolute},
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, OptionalExtension};

use crate::{
    AggregateSnapshot, ArchivePlan, BackupPlan, BackupReport, Batch, CompactionReport, Error,
    FlushReport, HistoryVersion, Measurement, NumericAggregate, PreparedArchive, RawCursor,
    RawPage, RawPageSnapshot, RawSnapshot, Receipt, RetentionReport, SourceId, StorageStatus,
    TagDefinition, TagId, TagMetadata, TagRevision, TimeRange, ValueKind,
    backup::Restoring,
    columnar,
    domain::identifier,
    journal,
    lifetime::StoreLifetime,
    native_wal, profile,
    query::ReadMode,
    retention, segments,
    tags::{self, TagChange},
};

const INITIALIZING: &str = "init.incomplete";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MeasurementBackend {
    #[default]
    Native,
}

pub const MAX_INGEST_GROUP_BATCHES: usize = 4;

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_journal_events: u32,
    /// Native WAL budget in units of 4096 bytes, independent of SQLite metadata.
    pub max_database_pages: u32,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            max_journal_events: 1_000_000,
            max_database_pages: 131_072,
        }
    }
}

/// A local RustyHistorian state directory with one exclusive owner.
pub struct Engine {
    pub(crate) native: native_wal::Tail,
    pub(crate) connection: Connection,
    limits: Limits,
    pub(crate) root: PathBuf,
    startup_files: Option<ReadDir>,
    previous_consolidation_frontier: i64,
    // Drop the database connection before releasing ownership of its state directory.
    owner: Arc<StoreLifetime>,
}

impl Engine {
    /// Provision a fresh store. Opening existing installations is always explicit.
    pub fn initialize(root: &Path, limits: Limits) -> Result<Self, Error> {
        let root = absolute(root)?;
        let parent = root
            .parent()
            .ok_or(Error::Invalid("store must have a parent directory"))?;
        fs::create_dir_all(parent)?;
        match crate::filesystem::create_private_directory(&root) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                if !fs::symlink_metadata(&root)?.is_dir() || fs::read_dir(&root)?.next().is_some() {
                    return Err(Error::UnrecognizedStore);
                }
            }
            Err(e) => return Err(e.into()),
        }
        // Concurrent creators compete for a single claim, even with a pre-created
        // directory. Never leave a partial store eligible for service startup.
        let marker = root.join(INITIALIZING);
        fs::File::create_new(&marker)?.sync_all()?;
        for entry in fs::read_dir(&root)? {
            if entry?.file_name() != INITIALIZING {
                fs::remove_file(&marker)?;
                return Err(Error::UnrecognizedStore);
            }
        }
        crate::filesystem::sync_directory(&root)?;
        crate::filesystem::sync_directory(parent)?;
        let store = Self::open_catalogue(&root, limits, true, native_wal::SEGMENT_TARGET)?;
        fs::remove_file(marker)?;
        crate::filesystem::sync_directory(&root)?;
        Ok(store)
    }

    /// Recover only a complete native store in the current format.
    pub fn open(root: &Path, limits: Limits) -> Result<Self, Error> {
        Self::open_native(root, limits, native_wal::SEGMENT_TARGET, false)
    }
    pub fn committed_sequence(&self) -> i64 {
        self.native.sequence()
    }
    pub fn backend(&self) -> MeasurementBackend {
        MeasurementBackend::Native
    }
    pub(crate) fn tail(&self) -> &native_wal::Tail {
        &self.native
    }

    fn check_initialized(root: &Path) -> Result<(), Error> {
        match fs::symlink_metadata(root.join(INITIALIZING)) {
            Ok(_) => Err(Error::Integrity("store initialization incomplete")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.into()),
        }
    }

    pub(crate) fn open_native(
        root: &Path,
        limits: Limits,
        target: u64,
        restoring: bool,
    ) -> Result<Self, Error> {
        Self::check_initialized(root)?;
        if !restoring && root.join(crate::backup::RESTORING).try_exists()? {
            return Err(Error::Integrity("native restore incomplete"));
        }
        let root = absolute(root)?;
        if root.join(journal::FILE_NAME).try_exists()? {
            return Err(Error::Integrity(
                "unsupported legacy SQLite or ambiguous state root",
            ));
        }
        segments::check_directory(&root)?;
        segments::check_directory(&root.join(native_wal::WAL))?;
        Self::open_catalogue(&root, limits, false, target)
    }

    fn open_catalogue(
        state: &Path,
        limits: Limits,
        initialize: bool,
        target: u64,
    ) -> Result<Self, Error> {
        let root = state.join(native_wal::CATALOGUE);
        let (connection, lock) = journal::open(&root, limits, initialize, false)?;
        tags::verify(&connection)?;
        segments::verify_catalogue(&root, &connection)?;
        let startup_files = segments::scan_directory(&root)?;
        let native = if initialize {
            native_wal::Tail::create(state, limits, target)?
        } else {
            native_wal::Tail::recover(state, &connection, limits, target)?
        };
        segments::recover_calendar(&root, &connection)?;
        Ok(Self {
            native,
            connection,
            limits,
            root,
            startup_files,
            previous_consolidation_frontier: 0,
            owner: Arc::new(StoreLifetime::new(lock)),
        })
    }

    /// Capture the journal, catalogue and immutable file references at one commit cut.
    pub fn capture_backup(&self, destination: &Path) -> Result<BackupPlan, Error> {
        let pin = StoreLifetime::pin(&self.owner)?;
        BackupPlan::capture(
            &self.root,
            destination,
            &self.connection,
            pin,
            self.storage_status()?,
            self.tail(),
        )
    }

    /// Verify a completed backup and publish it as a new, empty state root.
    pub fn restore(
        backup: &Path,
        destination: &Path,
        limits: Limits,
    ) -> Result<BackupReport, Error> {
        let restoring = Restoring::stage(backup, destination, limits)?;
        let engine =
            Self::open_native(&restoring.target, limits, native_wal::SEGMENT_TARGET, true)?;
        if engine.storage_status()? != restoring.report.storage {
            return Err(Error::Integrity(
                "restored store differs from the backup cut",
            ));
        }
        drop(engine);
        restoring.publish()
    }

    /// Publish at most one bounded prefix of whole commits as compressed immutable segments.
    pub fn flush(&mut self) -> Result<FlushReport, Error> {
        let _archive = profile::span("archive");
        match self.plan_archive()? {
            Some(plan) => self.publish_archive(plan.prepare()?),
            None => Ok(FlushReport {
                persisted_sequence: segments::frontier(&self.connection)?,
                rows: 0,
                segments: 0,
            }),
        }
    }

    /// Capture one whole-commit prefix for an independent archive worker.
    pub fn plan_archive(&self) -> Result<Option<ArchivePlan>, Error> {
        segments::plan(
            &self.root,
            &self.connection,
            &self.owner,
            self.tail(),
            segments::ArchiveDemand::Manual,
        )
    }

    /// Capture one scheduled multi-partition prefix under the per-file storage bounds.
    pub fn plan_background_archive(&self) -> Result<Option<ArchivePlan>, Error> {
        segments::plan(
            &self.root,
            &self.connection,
            &self.owner,
            self.tail(),
            segments::ArchiveDemand::Scheduled,
        )
    }

    /// Capture substantial residual work without creating a small segment for every arrival.
    pub fn plan_archive_backlog(&self) -> Result<Option<ArchivePlan>, Error> {
        segments::plan(
            &self.root,
            &self.connection,
            &self.owner,
            self.tail(),
            segments::ArchiveDemand::Backlog,
        )
    }

    /// Atomically register every file of a prepared prefix with its original store.
    pub fn publish_archive(&mut self, prepared: PreparedArchive) -> Result<FlushReport, Error> {
        let published = prepared.publish(&mut self.connection, &self.owner);
        // Even a reported COMMIT error may have installed the new frontier.
        self.native.retire(segments::frontier(&self.connection)?)?;
        published
    }

    pub fn storage_status(&self) -> Result<StorageStatus, Error> {
        let mut status = segments::status(&self.connection)?;
        status.committed_sequence = self.native.sequence();
        status.journal_events += self.native.rows().len() as i64;
        Ok(status)
    }

    /// Active and sealed WAL files plus the witness, excluding the metadata catalogue.
    pub fn native_wal_usage(&self) -> (u64, u64, u64, bool) {
        let (_, bytes, segments) = self.native.stats();
        (
            bytes,
            native_wal::wal_limit(self.limits),
            segments,
            self.native.writable(),
        )
    }

    /// Sample logical lengths of the database and SQLite sidecars without checkpointing.
    pub fn journal_usage(&self) -> Result<journal::JournalUsage, Error> {
        let mut usage = journal::usage(&self.root)?;
        usage.wal_bytes += self.native.stats().1;
        Ok(usage)
    }

    pub fn disk_space(&self) -> Result<(u64, u64), Error> {
        let wal = self
            .root
            .parent()
            .ok_or(Error::Invalid("missing store root"))?
            .join(native_wal::WAL);
        Ok((
            fs4::available_space(wal)?.min(fs4::available_space(&self.root)?),
            crate::filesystem::RECOVERY_RESERVE,
        ))
    }

    /// Durably advance the earliest queryable event time without moving it backwards.
    pub fn advance_retention(&mut self, retained_from_ns: i64) -> Result<i64, Error> {
        retention::advance(&self.connection, retained_from_ns)
    }

    /// Pin the current maintenance inputs. Ingestion and queries remain available.
    pub fn plan_reclamation(&self) -> Result<crate::ReclamationPlan, Error> {
        self.reclamation(true)
    }
    fn reclamation(&self, background: bool) -> Result<crate::ReclamationPlan, Error> {
        let lease = StoreLifetime::begin_maintenance(&self.owner)?;
        segments::plan_reclamation(&self.root, &self.connection, lease, background)
    }
    pub fn publish_reclamation(
        &mut self,
        prepared: crate::PreparedReclamation,
    ) -> Result<RetentionReport, Error> {
        prepared.publish(&mut self.connection, &self.owner)
    }
    pub fn reclaim_background(&mut self) -> Result<RetentionReport, Error> {
        self.publish_reclamation(self.plan_reclamation()?.prepare()?)
    }

    /// Reclaim one archived generation below the durable cutoff.
    pub fn reclaim_expired(&mut self) -> Result<RetentionReport, Error> {
        self.publish_reclamation(self.reclamation(false)?.prepare()?)
    }

    /// Count observations below the cutoff that still occupy journal space.
    pub fn pending_expiration(&self) -> Result<i64, Error> {
        self.expiration_snapshot()?.count()
    }

    /// Pin only the inputs needed to finish the count outside the writer.
    pub fn expiration_snapshot(&self) -> Result<segments::ExpirationSnapshot, Error> {
        let _capture = profile::span("expiry_status_capture");
        let pin = StoreLifetime::pin(&self.owner)?;
        let cutoff = retention::cutoff(&self.connection)?;
        let recent = self
            .native
            .rows()
            .iter()
            .filter(|r| r.event.event_time.unix_nanos < cutoff)
            .count() as i64;
        segments::expiration_snapshot(&self.root, &self.connection, cutoff, recent, pin)
    }

    pub fn plan_consolidation(&self) -> Result<Option<crate::ConsolidationPlan>, Error> {
        let lease = StoreLifetime::begin_maintenance(&self.owner)?;
        segments::plan_consolidation(&self.root, &self.connection, lease, i64::MAX)
    }

    /// Avoid repeatedly rewriting a growing partition. A quiet cycle or an
    /// explicit consolidation still finishes the ordinary daily generation.
    pub fn plan_background_consolidation(
        &mut self,
    ) -> Result<Option<crate::ConsolidationPlan>, Error> {
        let lease = StoreLifetime::begin_maintenance(&self.owner)?;
        let frontier = segments::frontier(&self.connection)?;
        let previous = self.previous_consolidation_frontier;
        let plan = segments::plan_consolidation(&self.root, &self.connection, lease, previous)?;
        self.previous_consolidation_frontier = frontier;
        Ok(plan)
    }
    pub fn publish_consolidation(
        &mut self,
        prepared: crate::PreparedConsolidation,
    ) -> Result<CompactionReport, Error> {
        prepared.publish(&mut self.connection, &self.owner)
    }
    pub fn compact_segments(&mut self) -> Result<Option<CompactionReport>, Error> {
        let Some(plan) = self.plan_consolidation()? else {
            return Ok(None);
        };
        self.publish_consolidation(plan.prepare()?).map(Some)
    }

    /// Remove obsolete files only when no reader can reference an earlier catalogue cut.
    pub fn collect_retired(&mut self) -> Result<usize, Error> {
        let _lease = StoreLifetime::begin_maintenance(&self.owner)?;
        self.native.retire(segments::frontier(&self.connection)?)?;
        if self.owner.has_readers() {
            return Ok(0);
        }
        segments::collect_retired(&self.root, &mut self.connection)
    }

    /// Scan a bounded part of the startup directory for unreferenced archive candidates.
    pub fn collect_unreferenced(&mut self) -> Result<usize, Error> {
        let _lease = StoreLifetime::begin_maintenance(&self.owner)?;
        segments::collect_unreferenced(&self.root, &self.connection, &mut self.startup_files)
    }

    pub fn register_source(&mut self, source: SourceId, epoch: i64) -> Result<(), Error> {
        if source.0 <= 0 || epoch <= 0 {
            return Err(Error::Invalid("source ID and epoch must be positive"));
        }
        let existing = Self::active_epoch(&self.connection, source)?;
        if let Some(active) = existing {
            return if active == epoch {
                Ok(())
            } else {
                Err(Error::InactiveEpoch)
            };
        }
        self.connection
            .execute("INSERT INTO sources VALUES (?1, ?2)", (source.0, epoch))?;
        Ok(())
    }

    pub fn register_tag(&mut self, tag: TagDefinition) -> Result<(), Error> {
        if tag.id.0 <= 0 || tag.source.0 <= 0 {
            return Err(Error::Invalid("tag and source IDs must be positive"));
        }
        if Self::active_epoch(&self.connection, tag.source)?.is_none() {
            return Err(Error::UnknownSource(tag.source));
        }
        let kind = journal::kind_code(tag.kind);
        let existing: Option<(i64, i64)> = self
            .connection
            .query_row(
                "SELECT source_id, kind FROM tags WHERE id = ?1",
                [tag.id.0],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        if let Some(stored) = existing {
            return if stored == (tag.source.0, kind) {
                Ok(())
            } else {
                Err(Error::Invalid(
                    "registered tag source and type are immutable",
                ))
            };
        }
        self.create_tag(tag, TagMetadata::default_for(tag.id))
            .map(|_| ())
    }

    pub fn create_tag(
        &mut self,
        tag: TagDefinition,
        metadata: TagMetadata,
    ) -> Result<TagRevision, Error> {
        self.create_configured_tag(tag, metadata, Default::default())
    }

    pub fn update_tag(
        &mut self,
        tag: TagId,
        expected: i64,
        metadata: TagMetadata,
    ) -> Result<TagRevision, Error> {
        self.configure_tag(tag, expected, metadata, None)
    }

    pub fn retire_tag(&mut self, tag: TagId, expected: i64) -> Result<TagRevision, Error> {
        self.native.invalidate(tag);
        tags::change(
            &mut self.connection,
            tag,
            expected,
            TagChange::Retire,
            reception_time()?,
        )
    }

    pub fn tag(&self, tag: TagId, revision: Option<i64>) -> Result<TagRevision, Error> {
        tags::get(&self.connection, tag, revision)
    }

    pub fn find_tags(&self, contains: &str, max_rows: u32) -> Result<Vec<TagRevision>, Error> {
        tags::find(&self.connection, contains, max_rows)
    }

    pub(crate) fn active_epoch(
        connection: &Connection,
        source: SourceId,
    ) -> Result<Option<i64>, Error> {
        Ok(connection
            .query_row(
                "SELECT epoch FROM sources WHERE id = ?1",
                [source.0],
                |row| row.get(0),
            )
            .optional()?)
    }

    /// Atomically admit a batch and return durable, query-visible receipts in input order.
    /// An error while committing can leave the outcome unknown. Retry with original identities.
    pub fn ingest(&mut self, batch: Batch) -> Result<Vec<Receipt>, Error> {
        self.ingest_group(vec![batch])?.remove(0)
    }

    pub fn ingest_group(
        &mut self,
        batches: Vec<Batch>,
    ) -> Result<Vec<Result<Vec<Receipt>, Error>>, Error> {
        self.admit(batches, crate::process::Write::Process)
    }

    pub(crate) fn admit(
        &mut self,
        batches: Vec<Batch>,
        mode: crate::process::Write<'_>,
    ) -> Result<Vec<Result<Vec<Receipt>, Error>>, Error> {
        self.native
            .ingest_group(&self.root, &self.connection, batches, mode)
    }

    pub(crate) fn is_batch_rejection(error: &Error) -> bool {
        matches!(
            error,
            Error::Invalid(_)
                | Error::UnknownSource(_)
                | Error::InactiveEpoch
                | Error::UnknownTag(_)
                | Error::SourceScope(_)
                | Error::TagRetired(_)
                | Error::Conflict { .. }
                | Error::Capacity(_)
                | Error::OutsideRetention(_)
        )
    }

    pub(crate) fn pin_query(&self) -> Result<crate::lifetime::ReadPin, Error> {
        StoreLifetime::pin(&self.owner)
    }

    /// Read a bounded, event-time ordered tag history. For a finite end, the range is half-open.
    pub fn raw(
        &self,
        tag: TagId,
        range: TimeRange,
        max_rows: u32,
    ) -> Result<Vec<Measurement>, Error> {
        self.raw_snapshot(tag, range, max_rows)?.execute()
    }

    /// Return the earliest retained observation in the range, including its original quality.
    pub fn first(&self, tag: TagId, range: TimeRange) -> Result<Option<Measurement>, Error> {
        Ok(self.first_snapshot(tag, range)?.execute()?.pop())
    }

    /// Return the latest retained observation, resolving equal event times by commit position.
    pub fn latest(&self, tag: TagId, range: TimeRange) -> Result<Option<Measurement>, Error> {
        Ok(self.latest_snapshot(tag, range)?.execute()?.pop())
    }

    pub fn first_snapshot(&self, tag: TagId, range: TimeRange) -> Result<RawSnapshot, Error> {
        self.snapshot(tag, range, ReadMode::First, None, HistoryVersion::Latest)
    }

    pub fn latest_snapshot(&self, tag: TagId, range: TimeRange) -> Result<RawSnapshot, Error> {
        self.snapshot(tag, range, ReadMode::Latest, None, HistoryVersion::Latest)
    }

    /// Find a single retained observation by the source identity supplied during ingestion.
    pub fn event(
        &self,
        source: SourceId,
        epoch: i64,
        event_id: &str,
    ) -> Result<Option<Measurement>, Error> {
        if source.0 <= 0 || epoch <= 0 || !identifier(event_id, 128) {
            return Err(Error::Invalid("invalid source event identity"));
        }
        let cutoff = retention::cutoff(&self.connection)?;
        let mut found = None;
        let mut visit = |row: Measurement| {
            if row.event.event_time.unix_nanos >= cutoff
                && row.source == source
                && row.epoch == epoch
                && row.event.event_id == event_id
                && found.replace(row).is_some()
            {
                return Err(Error::Invalid("event label is ambiguous"));
            }
            Ok(())
        };
        for r in self
            .tail()
            .rows()
            .iter()
            .filter(|r| r.event.event_id == event_id)
        {
            visit(r.clone())?;
        }
        segments::visit_candidates(
            &self.root,
            &self.connection,
            (cutoff, i64::MAX, 1, i64::MAX),
            None,
            visit,
        )?;
        Ok(found)
    }

    /// Capture one catalogue frontier and its disjoint recent rows for independent execution.
    pub fn raw_snapshot(
        &self,
        tag: TagId,
        range: TimeRange,
        max_rows: u32,
    ) -> Result<RawSnapshot, Error> {
        self.snapshot(
            tag,
            range,
            ReadMode::Raw(max_rows),
            None,
            HistoryVersion::Latest,
        )
    }

    /// Return a bounded page in event-time order and a continuation when more rows exist.
    pub fn raw_page(
        &self,
        tag: TagId,
        range: TimeRange,
        max_rows: u32,
        after: Option<RawCursor>,
    ) -> Result<RawPage, Error> {
        self.raw_page_snapshot(tag, range, max_rows, after)?
            .execute()
    }

    pub fn raw_page_snapshot(
        &self,
        tag: TagId,
        range: TimeRange,
        max_rows: u32,
        after: Option<RawCursor>,
    ) -> Result<RawPageSnapshot, Error> {
        self.page_version_snapshot(tag, range, max_rows, after, HistoryVersion::Latest)
    }

    pub fn page_version_snapshot(
        &self,
        tag: TagId,
        range: TimeRange,
        max_rows: u32,
        after: Option<RawCursor>,
        version: HistoryVersion,
    ) -> Result<RawPageSnapshot, Error> {
        Ok(RawPageSnapshot(self.snapshot(
            tag,
            range,
            ReadMode::Page(max_rows),
            after,
            version,
        )?))
    }

    /// Return quality-aware numeric statistics for one complete, bounded time range.
    pub fn aggregate(
        &self,
        tag: TagId,
        range: TimeRange,
        max_samples: u32,
    ) -> Result<NumericAggregate, Error> {
        self.aggregate_snapshot(tag, range, max_samples)?.execute()
    }

    pub fn aggregate_snapshot(
        &self,
        tag: TagId,
        range: TimeRange,
        max_samples: u32,
    ) -> Result<AggregateSnapshot, Error> {
        self.aggregate_version_snapshot(tag, range, max_samples, HistoryVersion::Latest)
    }
    pub fn aggregate_version_snapshot(
        &self,
        tag: TagId,
        range: TimeRange,
        max_samples: u32,
        version: HistoryVersion,
    ) -> Result<AggregateSnapshot, Error> {
        let snapshot = self.raw_version_snapshot(tag, range, max_samples, version)?;
        if !matches!(
            snapshot.kind,
            ValueKind::Float | ValueKind::Signed | ValueKind::Unsigned
        ) {
            return Err(Error::Invalid("aggregate requires a numeric tag"));
        }
        Ok(AggregateSnapshot(snapshot))
    }

    pub(crate) fn snapshot(
        &self,
        tag: TagId,
        range: TimeRange,
        mode: ReadMode,
        after: Option<RawCursor>,
        version: HistoryVersion,
    ) -> Result<RawSnapshot, Error> {
        let _snapshot = profile::span("query_snapshot");
        let max_rows = mode.output_rows();
        range.validate(max_rows)?;
        let retained_from_ns = retention::cutoff(&self.connection)?;
        if range.start_ns < retained_from_ns {
            return Err(Error::OutsideRetention(retained_from_ns));
        }
        let permit = self.pin_query()?;
        let encoded_kind = self
            .connection
            .query_row("SELECT kind FROM tags WHERE id = ?1", [tag.0], |row| {
                row.get::<_, i64>(0)
            })
            .optional()?
            .ok_or(Error::UnknownTag(tag))?;
        let kind = journal::decode_kind(encoded_kind)?;
        let current = self.native.sequence();
        let visible = if let Some(cursor) = after {
            if cursor.version != version {
                return Err(Error::Invalid("history version changed during pagination"));
            }
            self.validate_cursor(tag, range, current, cursor)?;
            cursor.visible_sequence
        } else {
            current
        };
        let after_ns = after.map_or(range.start_ns, |cursor| cursor.event_ns);
        let file_range = TimeRange {
            start_ns: after_ns,
            end_ns: range.end_ns,
        };
        let files = segments::select_files(
            &self.root,
            &self.connection,
            tag,
            kind,
            file_range,
            visible,
            mode.ascending(),
        )?;
        let visibility = self.visibility(version, tag, file_range, visible)?;
        let result = self
            .tail()
            .recent(tag, file_range, mode, visible, after, &visibility)?;
        let recent = {
            let _arrow = profile::span("query_arrow_build");
            columnar::batch(kind, &result)?
        };
        profile::size("query_recent_arrow", || recent.get_array_memory_size());
        Ok(RawSnapshot {
            visibility,
            tag,
            kind,
            range,
            mode,
            visible_sequence: visible,
            after,
            files,
            recent,
            _permit: permit,
        })
    }

    fn validate_cursor(
        &self,
        tag: TagId,
        range: TimeRange,
        current: i64,
        cursor: RawCursor,
    ) -> Result<(), Error> {
        if cursor.tag != tag
            || cursor.range != range
            || cursor.position.sequence <= 0
            || cursor.position.sequence > cursor.visible_sequence
            || cursor.visible_sequence > current
            || cursor.event_ns < range.start_ns
            || range.end_ns.is_some_and(|end| cursor.event_ns >= end)
        {
            return Err(Error::Invalid(
                "raw cursor does not match the query or commit cutoff",
            ));
        }
        if self.native.has_anchor(cursor) {
            return Ok(());
        }
        let mut anchor_exists = false;
        segments::visit_candidates(
            &self.root,
            &self.connection,
            (cursor.event_ns, cursor.event_ns, tag.0, tag.0),
            None,
            |r| {
                anchor_exists |= r.position == cursor.position
                    && r.event.tag == tag
                    && r.event.event_time.unix_nanos == cursor.event_ns
                    && r.received_ns == cursor.received_ns;
                Ok(())
            },
        )?;
        if !anchor_exists {
            return Err(Error::Invalid(
                "raw cursor observation is absent from this state",
            ));
        }
        Ok(())
    }
}

pub(crate) fn reception_time() -> Result<i64, Error> {
    let nanos = match SystemTime::now().duration_since(UNIX_EPOCH) {
        Ok(elapsed) => elapsed.as_nanos() as i128,
        Err(before) => -(before.duration().as_nanos() as i128),
    };
    i64::try_from(nanos)
        .map_err(|_| Error::Invalid("reception clock is outside the supported range"))
}
