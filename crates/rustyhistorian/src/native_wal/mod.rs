// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

pub(crate) mod checkpoint;
mod codec;
mod live;
use crate::process::{self, Key, Mask, Write};
use crate::{RawCursor, journal, retention, tags};
use rusqlite::Connection;
mod log;

#[cfg(test)]
mod tests;

use std::{
    collections::{BTreeMap, HashMap, VecDeque, hash_map::Entry},
    ops::Bound::{Excluded, Included},
    path::Path,
};

use crate::{
    Batch, CommitPosition, Engine, Error, Limits, MAX_INGEST_GROUP_BATCHES,
    MAX_QUERY_PAYLOAD_BYTES, Measurement, Receipt, SourceId, TagDefinition, TagId, TimeRange,
    engine::reception_time, profile, query::ReadMode,
};

pub(crate) const CATALOGUE: &str = "catalogue";
pub(crate) const WAL: &str = "wal";
pub(crate) const SEGMENT_TARGET: u64 = 8 * 1024 * 1024;
const MAX_INDEX_BYTES: usize = 128 * 1024 * 1024;
const MAX_METADATA_CACHE: usize = 4096;

pub(crate) struct Tail {
    log: log::Log,
    live_pending: bool,
    history: History,
    limits: Limits,
    epochs: HashMap<SourceId, i64>,
    tags: HashMap<TagId, TagAdmission>,
    archive_index: crate::segments::IdentityIndex,
}

#[derive(Clone, Copy)]
struct TagAdmission {
    definition: TagDefinition,
    revision: i64,
    retired: bool,
}

#[derive(Default)]
struct Pending {
    rows: Vec<Measurement>,
    identities: HashMap<Key, usize>,
    bytes: usize,
    sequence: i64,
}

#[derive(Default)]
struct History {
    rows: VecDeque<Measurement>,
    masks: BTreeMap<CommitPosition, Mask>,
    base: usize,
    bytes: usize,
    sequence: i64,
    times: BTreeMap<(TagId, i64, CommitPosition), usize>,
}

impl Pending {
    fn add(&mut self, row: Measurement, bytes: usize) {
        self.identities
            .insert(process::key(&row.event, &row.operation), self.rows.len());
        self.bytes += bytes;
        self.rows.push(row);
    }
    fn rollback(&mut self, first: usize, bytes: usize) {
        self.rows.truncate(first);
        self.identities.retain(|_, slot| *slot < first);
        self.bytes = bytes;
    }
}

impl History {
    fn lookup(&self, k: &Key, revision: Option<i64>) -> Option<&Measurement> {
        let start = (
            k.0,
            k.1,
            CommitPosition {
                sequence: 0,
                row: 0,
            },
        );
        let end = (
            k.0,
            k.1,
            CommitPosition {
                sequence: i64::MAX,
                row: u32::MAX,
            },
        );
        self.times
            .range(start..=end)
            .map(|(_, slot)| &self.rows[*slot - self.base])
            .find(|m| process::eligible(m, revision) && process::key(&m.event, &m.operation) == *k)
    }
    fn add(&mut self, row: Measurement) {
        let slot = self.base + self.rows.len();
        self.times.insert(
            (row.event.tag, row.event.event_time.unix_nanos, row.position),
            slot,
        );
        if let Some(mask) = Mask::from_row(&row) {
            self.masks.insert(row.position, mask);
        }
        self.bytes += accounted_bytes(&row.event, &row.operation);
        self.sequence = row.position.sequence;
        self.rows.push_back(row);
    }
    fn discard(&mut self, end: i64) {
        while self
            .rows
            .front()
            .is_some_and(|r| r.position.sequence <= end)
        {
            let row = self.rows.pop_front().expect("checked head");
            self.base += 1;
            self.bytes -= accounted_bytes(&row.event, &row.operation);
            self.times
                .remove(&(row.event.tag, row.event.event_time.unix_nanos, row.position));
            self.masks.remove(&row.position);
        }
    }

    fn recover(&mut self, rows: Vec<Measurement>, limit: u32) -> Result<(), Error> {
        for row in rows {
            if !matches!(row.operation, crate::Operation::Revision { .. })
                && self
                    .lookup(&process::key(&row.event, &row.operation), None)
                    .is_some()
            {
                return Err(Error::Integrity("repeated original identity in WAL"));
            }
            if self.rows.len() >= limit as usize
                || self.bytes + accounted_bytes(&row.event, &row.operation) > MAX_INDEX_BYTES
            {
                return Err(Error::Capacity(
                    "native WAL history exceeds the configured recovery budget",
                ));
            }
            self.add(row);
        }
        Ok(())
    }
}

fn accounted_bytes(event: &crate::NewEvent, op: &crate::Operation) -> usize {
    384 + 2 * event.payload_bytes() + op.encode().len()
}

pub(crate) fn wal_limit(limits: Limits) -> u64 {
    u64::from(limits.max_database_pages) * 4096
}

impl Tail {
    pub(crate) fn create(root: &Path, limits: Limits, target: u64) -> Result<Self, Error> {
        Ok(Self {
            log: log::Log::create(&root.join(WAL), wal_limit(limits), target)?,
            history: History::default(),
            limits,
            epochs: HashMap::new(),
            tags: HashMap::new(),
            archive_index: Default::default(),
            live_pending: false,
        })
    }

    pub(crate) fn recover(
        root: &Path,
        catalogue: &Connection,
        limits: Limits,
        segment_target: u64,
    ) -> Result<Self, Error> {
        let persisted = crate::segments::frontier(catalogue)?;
        let mut history = History {
            sequence: persisted,
            ..History::default()
        };
        let mut revisions: HashMap<(TagId, i64), TagDefinition> = HashMap::new();
        let mut epochs: HashMap<SourceId, i64> = HashMap::new();
        let log = log::Log::open(
            &root.join(WAL),
            wal_limit(limits),
            segment_target,
            0,
            persisted,
            |rows| {
                let metadata_time = profile::span("native_recovery_metadata");
                for row in &rows {
                    let revision_key = (row.event.tag, row.metadata_revision);
                    if revisions.len() >= MAX_METADATA_CACHE
                        && !revisions.contains_key(&revision_key)
                    {
                        revisions.clear();
                    }
                    let revision = match revisions.entry(revision_key) {
                        Entry::Occupied(entry) => *entry.get(),
                        Entry::Vacant(entry) => {
                            let revision =
                                tags::get(catalogue, row.event.tag, Some(row.metadata_revision))
                                    .map_err(|error| match error {
                                        Error::UnknownTag(_) | Error::UnknownTagRevision { .. } => {
                                            Error::Integrity(
                                                "native WAL references missing tag metadata",
                                            )
                                        }
                                        other => other,
                                    })?;
                            *entry.insert(revision.definition)
                        }
                    };
                    if epochs.len() >= MAX_METADATA_CACHE && !epochs.contains_key(&row.source) {
                        epochs.clear();
                    }
                    let epoch = match epochs.entry(row.source) {
                        Entry::Occupied(entry) => *entry.get(),
                        Entry::Vacant(entry) => {
                            let current = Engine::active_epoch(catalogue, row.source)?.ok_or(
                                Error::Integrity("native WAL references a missing source"),
                            )?;
                            *entry.insert(current)
                        }
                    };
                    if row.epoch > epoch
                        || row.source != revision.source
                        || row
                            .event
                            .value
                            .as_ref()
                            .is_some_and(|value| value.kind() != revision.kind)
                    {
                        return Err(Error::Integrity(
                            "native WAL metadata differs from the catalogue",
                        ));
                    }
                }
                drop(metadata_time);
                let _index = profile::span("native_recovery_index");
                history.recover(rows, limits.max_journal_events)
            },
        )?;
        if history.sequence != log.stats().0 {
            return Err(Error::Integrity(
                "native WAL checkpoint has no matching witness",
            ));
        }
        live::settle(catalogue, history.sequence)?;
        Ok(Self {
            log,
            history,
            limits,
            epochs,
            tags: HashMap::new(),
            archive_index: Default::default(),
            live_pending: false,
        })
    }

    fn active_epoch(&mut self, db: &Connection, source: SourceId) -> Result<i64, Error> {
        if let Some(epoch) = self.epochs.get(&source) {
            return Ok(*epoch);
        }
        let epoch = Engine::active_epoch(db, source)?.ok_or(Error::UnknownSource(source))?;
        self.cache_epoch(source, epoch);
        Ok(epoch)
    }

    fn cache_epoch(&mut self, source: SourceId, epoch: i64) {
        if self.epochs.len() >= MAX_METADATA_CACHE {
            self.epochs.clear();
        }
        self.epochs.insert(source, epoch);
    }

    fn resolve_tag(&mut self, db: &Connection, id: TagId) -> Result<TagAdmission, Error> {
        if let Some(tag) = self.tags.get(&id) {
            return Ok(*tag);
        }
        let row = tags::get(db, id, None)?;
        let tag = TagAdmission {
            definition: row.definition,
            revision: row.revision,
            retired: row.retired,
        };
        if self.tags.len() >= MAX_METADATA_CACHE {
            self.tags.clear();
        }
        self.tags.insert(id, tag);
        Ok(tag)
    }

    fn stage_batch(
        &mut self,
        db: &Connection,
        pending: &mut Pending,
        batch: Batch,
        root: &Path,
        mode: Write<'_>,
    ) -> Result<Vec<Receipt>, Error> {
        let received_ns = reception_time()?;
        {
            let _validation = profile::span("native_batch_validation");
            batch.validate()?;
        }
        if self.active_epoch(db, batch.source)? != batch.epoch {
            return Err(Error::InactiveEpoch);
        }
        let cutoff = retention::cutoff(db)?;
        if batch
            .events
            .iter()
            .any(|e| e.event_time.unix_nanos < cutoff)
        {
            return Err(Error::OutsideRetention(cutoff));
        }
        let operations = mode.operations(&batch)?;
        let revision = match mode {
            Write::Correction(c) => Some(
                c.expected_sequence
                    .checked_add(1)
                    .ok_or(Error::Capacity("revision sequence exhausted"))?,
            ),
            _ => None,
        };
        let fresh = revision == pending.sequence.checked_add(1) && revision.is_some();
        let archive = if !fresh && journal::state(db)?.1 > 0 {
            process::archived(
                root,
                db,
                &batch,
                &operations,
                revision,
                &mut self.archive_index,
            )?
        } else {
            HashMap::new()
        };
        let mut tag_time = profile::Total::new("native_tag_lookup");
        let first = pending.rows.len();
        let sequence = pending.sequence.saturating_add(1);
        let mut receipts = Vec::with_capacity(batch.events.len());
        for (index, (event, operation)) in batch.events.into_iter().zip(operations).enumerate() {
            if !fresh {
                let key = process::key(&event, &operation);
                let existing = pending
                    .identities
                    .get(&key)
                    .map(|&i| &pending.rows[i])
                    .or_else(|| self.history.lookup(&key, revision))
                    .or_else(|| archive.get(&key));
                if let Some(r) = existing {
                    if r.source != batch.source {
                        return Err(Error::SourceScope(event.tag));
                    }
                    if !process::equivalent(r, &event, &operation)
                        || (revision.is_some()
                            && (r.position.row != index as u32 || r.epoch != batch.epoch))
                    {
                        return Err(Error::Conflict {
                            event_id: event.event_id,
                        });
                    }
                    receipts.push(r.receipt(true));
                    continue;
                }
                if revision.is_some() {
                    return Err(Error::Conflict {
                        event_id: event.event_id,
                    });
                }
            }
            let tag = {
                let _lookup = tag_time.sample();
                self.resolve_tag(db, event.tag)?
            };
            if tag.definition.source != batch.source {
                return Err(Error::SourceScope(event.tag));
            }
            if tag.retired {
                return Err(Error::TagRetired(event.tag));
            }
            if event
                .value
                .as_ref()
                .is_some_and(|value| value.kind() != tag.definition.kind)
            {
                return Err(Error::Invalid(
                    "value type differs from the tag's declared type",
                ));
            }
            let bytes = accounted_bytes(&event, &operation);
            if self.history.rows.len() + pending.rows.len()
                >= self.limits.max_journal_events as usize
                || self.history.bytes + pending.bytes + bytes > MAX_INDEX_BYTES
            {
                return Err(Error::Capacity("native WAL event or memory limit"));
            }
            if sequence == pending.sequence {
                return Err(Error::Capacity("commit sequence exhausted"));
            }
            let row = Measurement {
                operation,
                source: batch.source,
                epoch: batch.epoch,
                event,
                received_ns,
                metadata_revision: tag.revision,
                position: CommitPosition {
                    sequence,
                    row: index as u32,
                },
            };
            receipts.push(row.receipt(false));
            pending.add(row, bytes);
        }
        if pending.rows.len() > first {
            pending.sequence = sequence;
        }
        Ok(receipts)
    }
    pub(crate) fn ingest_group(
        &mut self,
        root: &Path,
        db: &Connection,
        batches: Vec<Batch>,
        mode: Write<'_>,
    ) -> Result<Vec<Result<Vec<Receipt>, Error>>, Error> {
        let _ingest = profile::span("native_ingest");
        self.check_writer()?;
        if !(1..=MAX_INGEST_GROUP_BATCHES).contains(&batches.len()) {
            return Err(Error::Invalid(
                "ingest group must contain 1 through 4 batches",
            ));
        }
        let mut pending = Pending {
            sequence: self.history.sequence,
            ..Pending::default()
        };
        let mut results = Vec::with_capacity(batches.len());
        {
            let _admit = profile::span("native_wal_admission");
            // Keep receipt probes in one read snapshot. Without an explicit read
            // transaction SQLite reacquires the WAL read lock on each statement.
            let snapshot = db.unchecked_transaction()?;
            for batch in batches {
                let first = pending.rows.len();
                let bytes = pending.bytes;
                let result = self.stage_batch(&snapshot, &mut pending, batch, root, mode);
                if let Err(error) = &result {
                    if !Engine::is_batch_rejection(error) {
                        return Err(result.expect_err("an admission error"));
                    }
                    pending.rollback(first, bytes);
                }
                results.push(result);
            }
            snapshot.rollback()?;
        }
        self.commit_pending(root, pending)?;
        Ok(results)
    }

    fn commit_pending(&mut self, root: &Path, pending: Pending) -> Result<(), Error> {
        #[cfg(test)]
        {
            crate::recovery_tests::checkpoint("before_commit");
            crate::recovery_tests::checkpoint("before_group_commit");
        }
        if !pending.rows.is_empty() {
            // The catalogue can be on a different volume from the WAL.
            crate::filesystem::require_space(root, 1)?;
        }
        self.log.append(&pending.rows)?;
        #[cfg(test)]
        {
            crate::recovery_tests::checkpoint("after_commit");
            crate::recovery_tests::checkpoint("after_group_commit");
        }
        {
            let _publish = profile::span("native_wal_publish");
            for row in pending.rows {
                self.history.add(row);
            }
        }
        Ok(())
    }

    pub(crate) fn sequence(&self) -> i64 {
        self.history.sequence
    }
    pub(crate) fn rows(&self) -> &VecDeque<Measurement> {
        &self.history.rows
    }
    pub(crate) fn backup_range(&self) -> Result<(u64, u64, u64), Error> {
        self.check_writer()?;
        Ok(self.log.range())
    }
    pub(crate) fn writable(&self) -> bool {
        self.check_writer().is_ok()
    }
    pub(crate) fn stats(&self) -> (i64, u64, u64) {
        self.log.stats()
    }
    pub(crate) fn invalidate(&mut self, tag: TagId) {
        self.tags.remove(&tag);
    }
    pub(crate) fn masks(&self) -> impl Iterator<Item = &Mask> {
        self.history.masks.values()
    }
    pub(crate) fn has_anchor(&self, cursor: RawCursor) -> bool {
        self.history
            .times
            .get(&(cursor.tag, cursor.event_ns, cursor.position))
            .is_some_and(|slot| {
                self.history.rows[*slot - self.history.base].received_ns == cursor.received_ns
            })
    }
    pub(crate) fn retire(&mut self, end: i64) -> Result<(), Error> {
        self.history.discard(end);
        self.log.reclaim(end)
    }
    pub(crate) fn visit_interval(
        &self,
        tag: TagId,
        start: i64,
        end: i64,
        mut visit: impl FnMut(&Measurement) -> Result<(), Error>,
    ) -> Result<(), Error> {
        let first = CommitPosition {
            sequence: i64::MIN,
            row: 0,
        };
        for slot in self
            .history
            .times
            .range((tag, start, first)..(tag, end, first))
            .map(|(_, i)| *i)
        {
            visit(&self.history.rows[slot - self.history.base])?;
        }
        Ok(())
    }
    pub(crate) fn recent(
        &self,
        tag: TagId,
        range: TimeRange,
        mode: ReadMode,
        visible: i64,
        after: Option<RawCursor>,
        visibility: &crate::process::Visibility,
    ) -> Result<Vec<Measurement>, Error> {
        let first_position = CommitPosition {
            sequence: i64::MIN,
            row: 0,
        };
        let start = Included((tag, range.start_ns, first_position));
        let end = range.end_ns.map_or(
            Included((
                tag,
                i64::MAX,
                CommitPosition {
                    sequence: i64::MAX,
                    row: u32::MAX,
                },
            )),
            |end| Excluded((tag, end, first_position)),
        );
        let mut bytes = 0;
        let mut measurements = Vec::new();

        let range = self.history.times.range((start, end));
        let ordered: Box<dyn Iterator<Item = _> + '_> = if mode.ascending() {
            Box::new(range)
        } else {
            Box::new(range.rev())
        };
        for ((_, ns, pos), slot) in ordered {
            if pos.sequence > visible
                || after.is_some_and(|a| (*ns, *pos) <= (a.event_ns, a.position))
            {
                continue;
            }
            let row = &self.history.rows[*slot - self.history.base];
            if !visibility.keep(row) {
                continue;
            }
            if measurements.len() == mode.buffered_rows() as usize {
                return Err(Error::Capacity("query results exceed the row limit"));
            }
            bytes += row.event.payload_bytes();
            if bytes > MAX_QUERY_PAYLOAD_BYTES {
                return Err(Error::Capacity("query results exceed the payload limit"));
            }
            measurements.push(row.clone());
            if measurements.len() == mode.fetch_rows() as usize {
                break;
            }
        }
        Ok(measurements)
    }
}

// Validate the captured bytes independently of the live writer before publishing
// the manifest. Copying a corrupt source and hashing it is insufficient.
pub(crate) fn verify_backup(
    root: &Path,
    db: &Connection,
    status: crate::StorageStatus,
    range: (u64, u64, u64),
) -> Result<(), Error> {
    if crate::segments::frontier(db)? != status.archived_sequence {
        return Err(Error::Integrity("backup checkpoint differs"));
    }
    let mut count = status.archived_rows;
    let log = log::Log::open(
        &root.join(WAL),
        range.2,
        SEGMENT_TARGET,
        0,
        status.archived_sequence,
        |rows| {
            count += rows.len() as i64;
            Ok(())
        },
    )?;
    if log.range() != range
        || log.stats().0 != status.committed_sequence
        || count != status.journal_events
    {
        return Err(Error::Integrity("native backup differs from captured cut"));
    }
    Ok(())
}
