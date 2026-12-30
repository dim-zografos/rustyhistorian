// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

//! Daily consolidation in bounded Arrow batches. The input generation stays
//! authoritative until readback verification and a single FULL catalogue commit.
use super::super::{
    DIR_NAME, Segment, WrittenFile, checksum, encoding, reserve_file, sync_directory,
};
use super::{CompactionReport, Input, calendar, commit_replacement};
use crate::{Error, Measurement, columnar, filesystem::require_space, journal, profile};
use parquet::{
    arrow::ArrowWriter,
    file::{metadata::RowGroupMetaData, statistics::Statistics},
};
use rusqlite::{Connection, OptionalExtension, TransactionBehavior};
use sha2::{Digest, Sha256};
use std::{fs::File, path::Path};

pub(crate) const GROUP_ROWS: usize = 8192;
const GROUP_BYTES: usize = 8 << 20;
const MAX_INPUTS: i64 = 256;

pub(crate) fn intersects(
    g: &RowGroupMetaData,
    (start, end, low, high): (i64, i64, i64, i64),
) -> bool {
    for col in g.columns() {
        let (min, max) = match col.column_descr().name() {
            "tag_id" => (low, high),
            "event_ns" => (start, end),
            _ => continue,
        };
        if let Some(Statistics::Int64(stats)) = col.statistics()
            && (stats.max_opt().is_some_and(|v| *v < min)
                || stats.min_opt().is_some_and(|v| *v > max))
        {
            return false;
        }
    }
    true
}

struct Output {
    writer: ArrowWriter<File>,
    segment: Segment,
    rows: Vec<Measurement>,
    bytes: usize,
    hash: Sha256,
}

fn fingerprint(hash: &mut Sha256, row: &Measurement) -> Result<(), Error> {
    // Canonical serialization of the complete typed measurement, including
    // attribution, status, precision and the original commit position.
    let bytes =
        serde_json::to_vec(row).map_err(|_| Error::Integrity("invalid archive measurement"))?;
    hash.update((bytes.len() as u64).to_le_bytes());
    hash.update(bytes);
    Ok(())
}

impl Output {
    fn push(&mut self, row: Measurement) -> Result<(), Error> {
        let bytes = row.event.payload_bytes();
        if self.rows.len() >= GROUP_ROWS || self.bytes + bytes > GROUP_BYTES {
            self.flush()?;
        }
        self.bytes += bytes;
        self.rows.push(row);
        Ok(())
    }
    fn flush(&mut self) -> Result<(), Error> {
        if self.rows.is_empty() {
            return Ok(());
        }
        self.rows
            .sort_unstable_by_key(|r| (r.event.tag, r.event.event_time.unix_nanos, r.position));
        let s = &mut self.segment;
        let batch = columnar::batch(journal::decode_kind(s.kind)?, &self.rows)?;
        let margin = (batch.get_array_memory_size() as u64)
            .saturating_mul(2)
            .saturating_add((self.writer.flushed_row_groups().len() as u64 + 1) * 32768)
            .saturating_add(1 << 20);
        require_space(
            s.file
                .path
                .parent()
                .ok_or(Error::Integrity("missing replacement directory"))?,
            margin,
        )?;
        self.writer.write(&batch)?;
        self.writer.flush()?;
        for row in self.rows.drain(..) {
            fingerprint(&mut self.hash, &row)?;
            s.rows += 1;
            s.min_ns = s.min_ns.min(row.event.event_time.unix_nanos);
            s.max_ns = s.max_ns.max(row.event.event_time.unix_nanos);
            s.min_tag = s.min_tag.min(row.event.tag.0);
            s.max_tag = s.max_tag.max(row.event.tag.0);
            s.min_sequence = s.min_sequence.min(row.position.sequence);
            s.max_sequence = s.max_sequence.max(row.position.sequence);
        }
        self.bytes = 0;
        Ok(())
    }
}

pub(super) fn rewrite(
    root: &Path,
    inputs: &[Input],
    cutoff: Option<i64>,
) -> Result<(Option<Segment>, i64), Error> {
    let first = &inputs[0];
    let last = inputs.last().ok_or(Error::Integrity("empty replacement"))?;
    let directory = root.join(DIR_NAME);
    let bytes = inputs
        .iter()
        .fold(0u64, |sum, i| sum.saturating_add(i.bytes.unsigned_abs()));
    require_space(&directory, bytes.saturating_add(1 << 20))?;
    let prefix = format!(
        "segment-{}-{}-{}-{}",
        first.first, last.last, first.day, first.kind
    );
    let (name, path, file) = reserve_file(&directory, &prefix)?;
    let segment = Segment {
        file: WrittenFile {
            name,
            path,
            bytes: 0,
            digest: [0; 32],
            keep: false,
            proof: None,
        },
        kind: first.kind,
        day: first.day,
        min_ns: i64::MAX,
        max_ns: i64::MIN,
        min_tag: i64::MAX,
        max_tag: 0,
        min_sequence: i64::MAX,
        max_sequence: 0,
        rows: 0,
    };
    // A later group can contain imports or corrections even after a process-only prefix.
    let empty = columnar::batch(journal::decode_kind(first.kind)?, &[])?;
    let writer = ArrowWriter::try_new(file, empty.schema(), Some(encoding(&empty)?))?;
    let mut output = Output {
        writer,
        segment,
        rows: Vec::new(),
        bytes: 0,
        hash: Sha256::new(),
    };
    let mut expired = 0i64;
    let mut prior = 0;
    for input in inputs {
        if input.day != first.day || input.kind != first.kind || input.first <= prior {
            return Err(Error::Integrity(
                "overlapping or mismatched consolidation inputs",
            ));
        }
        prior = input.last;
        input.visit(&directory, None, |chunk| {
            for row in chunk {
                if cutoff.is_some_and(|f| row.event.event_time.unix_nanos < f) {
                    expired += 1;
                } else {
                    output.push(row)?;
                }
            }
            Ok(())
        })?;
    }
    if output.segment.rows == 0 && output.rows.is_empty() {
        return Ok((None, expired));
    }
    output.flush()?;
    let file = output.writer.into_inner()?;
    file.sync_all()?;
    drop(file);
    sync_directory(root, &directory)?;
    let mut s = output.segment;
    (s.file.bytes, s.file.digest) = checksum(&s.file.path)?;
    let check = Input {
        name: s.file.name.clone(),
        bytes: s.file.bytes,
        digest: s.file.digest.to_vec(),
        kind: s.kind,
        day: s.day,
        first: s.min_sequence,
        last: s.max_sequence,
        rows: s.rows,
    };
    let mut decoded = Sha256::new();
    check.visit(&directory, None, |rows| {
        for row in rows {
            fingerprint(&mut decoded, &row)?;
        }
        Ok(())
    })?;
    if decoded.finalize() != output.hash.finalize() {
        return Err(Error::Integrity("daily readback mismatch"));
    }
    if s.rows > crate::MAX_BATCH_ROWS as i64 {
        s.file.proof = Some(super::super::proof::build(&s.file.path)?);
    }
    Ok((Some(s), expired))
}

use crate::lifetime::Maintenance;
use std::path::PathBuf;

pub struct ConsolidationPlan {
    root: PathBuf,
    lease: Maintenance,
    inputs: Vec<Input>,
    active: bool,
}
pub struct PreparedConsolidation {
    plan: ConsolidationPlan,
    candidate: Option<Segment>,
}

pub(crate) fn plan_consolidation(
    root: &Path,
    db: &Connection,
    lease: Maintenance,
    previous: i64,
) -> Result<Option<ConsolidationPlan>, Error> {
    let _compact = profile::span("archive_compaction");
    calendar::repair(root, db)?;
    let pending = if calendar::exists(db)? {
        "LEFT JOIN calendar_v1 c ON s.day=c.day AND s.kind=c.kind
         WHERE c.name IS NULL OR c.name<>s.name"
    } else {
        ""
    };
    // Finish quiet partitions first, including days that receive late data.
    // The generation linked in the calendar is always the oldest prefix.
    let sql = format!(
        "SELECT s.day,s.kind,max(s.max_sequence)>?1 AS active
        FROM segments s {pending} GROUP BY s.day,s.kind
        HAVING NOT active OR count(*)>=2
        ORDER BY active,count(*) DESC,s.day,s.kind LIMIT 1"
    );
    let Some((day, kind, active)) = db
        .query_row(&sql, [previous], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, bool>(2)?,
            ))
        })
        .optional()?
    else {
        return Ok(None);
    };
    let (order, limit) = if active {
        ("DESC", 2)
    } else {
        ("ASC", MAX_INPUTS)
    };
    let mut q = db.prepare(&format!(
        "SELECT name FROM segments WHERE day=?1 AND kind=?2
        ORDER BY min_sequence {order} LIMIT ?3"
    ))?;
    let mut rows = q.query((day, kind, limit))?;
    let mut inputs = Vec::new();
    while let Some(row) = rows.next()? {
        let input = Input::get(db, row.get(0)?)?;
        if active && input.rows > crate::MAX_BATCH_ROWS as i64 {
            return Ok(None);
        }
        inputs.push(input);
    }
    if active {
        inputs.reverse();
    }
    Ok(Some(ConsolidationPlan {
        active,
        root: root.into(),
        lease,
        inputs,
    }))
}
impl ConsolidationPlan {
    pub fn prepare(self) -> Result<PreparedConsolidation, Error> {
        let candidate = if self.inputs.len() == 1 {
            let i = &self.inputs[0];
            super::check_file(&self.root.join(DIR_NAME), &i.name, i.bytes, &i.digest)?;
            None
        } else {
            Some(
                rewrite(&self.root, &self.inputs, None)?
                    .0
                    .ok_or(Error::Integrity("empty consolidation"))?,
            )
        };
        Ok(PreparedConsolidation {
            plan: self,
            candidate,
        })
    }
}
impl PreparedConsolidation {
    pub(crate) fn publish(
        self,
        db: &mut Connection,
        owner: &std::sync::Arc<crate::lifetime::StoreLifetime>,
    ) -> Result<CompactionReport, Error> {
        let ConsolidationPlan {
            root,
            lease,
            inputs,
            active,
        } = self.plan;
        if !lease.belongs_to(owner) {
            return Err(Error::Invalid("daily replacement belongs to another store"));
        }
        let first = &inputs[0];
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let Some(candidate) = self.candidate else {
            calendar::register(&tx, first.day, first.kind, &first.name, &first.digest)?;
            tx.commit()?;
            calendar::repair(&root, db)?;
            return Ok(CompactionReport {
                rows: first.rows as usize,
                retired_segments: 0,
            });
        };
        let report = CompactionReport {
            rows: candidate.rows as usize,
            retired_segments: inputs.len(),
        };
        for input in inputs {
            if input.retire(&tx)? && active {
                return Err(Error::Integrity("active merge covered the calendar prefix"));
            }
        }
        let candidate = candidate.publish_replacement(&tx)?;
        if !active {
            calendar::register(
                &tx,
                candidate.day,
                candidate.kind,
                &candidate.file.name,
                &candidate.file.digest,
            )?;
        }
        #[cfg(test)]
        crate::recovery_tests::checkpoint("before_compact_commit");
        commit_replacement(tx, Some(candidate))?;
        #[cfg(test)]
        crate::recovery_tests::checkpoint("after_compact_commit");
        calendar::repair(&root, db)?;
        Ok(report)
    }
}
