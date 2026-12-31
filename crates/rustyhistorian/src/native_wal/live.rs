// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

//! A bounded delivery cursor coordinates a single native commit with catalogue state.
use super::{Pending, Tail, Write, process};
use crate::{Batch, Error, LiveSample, Measurement, Operation, Receipt, recording, retention};
use rusqlite::{Connection, OptionalExtension, params};
use sha2::{Digest, Sha256};
use std::path::Path;

struct Cursor {
    number: i64,
    fingerprint: Vec<u8>,
    high: i64,
    baseline: Option<i64>,
    filtered: bool,
}

fn cursor(db: &Connection, s: &LiveSample) -> Result<Option<Cursor>, Error> {
    if !recording::enabled(db)? {
        return Ok(None);
    }
    Ok(db
        .query_row(
            "SELECT number,fingerprint,high_ns,baseline_ns,filtered FROM recording_cursors_v1
        WHERE tag_id=?1 AND pending=0 AND epoch=?2",
            (s.event.tag.0, s.epoch),
            |r| {
                Ok(Cursor {
                    number: r.get(0)?,
                    fingerprint: r.get(1)?,
                    high: r.get(2)?,
                    baseline: r.get(3)?,
                    filtered: r.get(4)?,
                })
            },
        )
        .optional()?)
}

// Single writer. No other sequence may be assigned between intent and resolution.
// The authoritative sequence is recovered from the synchronized native witness.
pub(super) fn settle(db: &Connection, head: i64) -> Result<(), Error> {
    if !recording::enabled(db)? {
        return Ok(());
    }
    let Some((tag, expected)) = db
        .query_row(
            "SELECT tag_id,sequence FROM recording_cursors_v1 WHERE pending=1",
            [],
            |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)),
        )
        .optional()?
    else {
        return Ok(());
    };
    let tx = db.unchecked_transaction()?;
    if head == expected {
        tx.execute(
            "DELETE FROM recording_cursors_v1 WHERE tag_id=?1 AND pending=0",
            [tag],
        )?;
        tx.execute(
            "UPDATE recording_cursors_v1 SET pending=0 WHERE tag_id=?1 AND pending=1",
            [tag],
        )?;
    } else if head.checked_add(1) == Some(expected) {
        tx.execute("DELETE FROM recording_cursors_v1 WHERE pending=1", [])?;
    } else {
        return Err(Error::Integrity(
            "live intent disagrees with native witness",
        ));
    }
    tx.commit()?;
    Ok(())
}

impl Tail {
    pub(super) fn check_writer(&self) -> Result<(), Error> {
        if self.live_pending {
            return Err(Error::Integrity("uncertain live commit requires reopen"));
        }
        self.log.check_writer()
    }

    fn baseline(
        &mut self,
        root: &Path,
        db: &Connection,
        mut probe: Batch,
        ns: i64,
    ) -> Result<Measurement, Error> {
        let key = (probe.events[0].tag, ns, None);
        if let Some(row) = self.history.lookup(&key, None) {
            return Ok(row.clone());
        }
        // The archive original index takes a batch of point keys, only tag/time
        // and source participate in a Process lookup.
        probe.events[0].event_time.unix_nanos = ns;
        process::archived(
            root,
            db,
            &probe,
            &[Operation::Process],
            None,
            &mut self.archive_index,
        )?
        .remove(&key)
        .ok_or(Error::Integrity("missing live baseline"))
    }

    pub(crate) fn ingest_live(
        &mut self,
        root: &Path,
        db: &Connection,
        s: LiveSample,
    ) -> Result<Option<Receipt>, Error> {
        self.check_writer()?;
        let batch = Batch {
            source: s.source,
            epoch: s.epoch,
            events: vec![s.event.clone()],
        };
        batch.validate()?;
        let id = s.event.tag;
        let ns = s.event.event_time.unix_nanos;
        if self.active_epoch(db, s.source)? != s.epoch {
            return Err(Error::InactiveEpoch);
        }
        let tag = self.resolve_tag(db, id)?;
        if tag.definition.source != s.source {
            return Err(Error::SourceScope(id));
        }
        let cutoff = retention::cutoff(db)?;
        if ns < cutoff {
            return Err(Error::OutsideRetention(cutoff));
        }
        let fingerprint = Sha256::digest(
            serde_json::to_vec(&s).map_err(|_| Error::Invalid("invalid live delivery"))?,
        );
        let last = cursor(db, &s)?;
        let prior = last.as_ref().map_or(0, |l| l.number);
        let retry = s.number == prior && prior > 0;
        if retry {
            let previous = last
                .as_ref()
                .ok_or(Error::Integrity("missing live cursor"))?;
            if previous.fingerprint[..] != fingerprint[..] {
                return Err(Error::Conflict {
                    event_id: s.event.event_id,
                });
            }
            if previous.filtered {
                return Ok(None);
            }
        } else if prior.checked_add(1) != Some(s.number) {
            return Err(Error::Invalid(
                "live delivery numbers must start at one and be consecutive",
            ));
        }
        // Validate even samples that would be filtered. In particular a time
        // collision must still reject changed content, including cold originals.
        let mut pending = Pending {
            sequence: self.sequence(),
            ..Default::default()
        };
        let receipt = self
            .stage_batch(db, &mut pending, batch.clone(), root, Write::Process)?
            .remove(0);
        if retry {
            if !receipt.replayed {
                return Err(Error::Integrity("missing live original"));
            }
            return Ok(Some(receipt));
        }
        let (generation, policy) = recording::lookup(db, id, tag.revision, tag.definition.kind)?;
        let high = last.as_ref().map_or(ns, |l| l.high.max(ns));
        let baseline = last
            .as_ref()
            .and_then(|l| l.baseline)
            .filter(|time| *time >= cutoff);
        let selected = if receipt.replayed
            || s.force
            || s.reconnected
            || last.as_ref().is_some_and(|l| ns <= l.high)
        {
            true
        } else if let Some(time) = baseline {
            let row = self.baseline(root, db, batch, time)?;
            row.metadata_revision < generation || policy.select(&row.event, &s.event)
        } else {
            true
        };
        let append = selected && !receipt.replayed;
        // A late sample is never filtered. Re-anchor at the first new high
        // timestamp, so a late quality change cannot hide its transition back.
        let baseline = if append {
            (ns == high).then_some(ns)
        } else {
            baseline
        };
        let sequence = if append {
            pending.sequence
        } else {
            self.sequence()
        };
        crate::filesystem::require_space(root, 1)?;
        let tx = db.unchecked_transaction()?;
        recording::install(&tx)?;
        tx.execute(
            "INSERT OR REPLACE INTO recording_cursors_v1
            (tag_id,pending,epoch,number,fingerprint,high_ns,baseline_ns,filtered,sequence)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                id.0,
                append,
                s.epoch,
                s.number,
                &fingerprint[..],
                high,
                baseline,
                !selected,
                sequence
            ],
        )?;
        // After the intent commit might have taken effect, fail closed even
        // for an ambiguous SQLite failure. Recovery resolves it before admission.
        self.live_pending = append;
        tx.commit()?;
        if append {
            #[cfg(test)]
            crate::recovery_tests::checkpoint("live_intent");
            self.commit_pending(root, pending)?;
            #[cfg(test)]
            crate::recovery_tests::checkpoint("live_published");
            settle(db, self.sequence())?;
            self.live_pending = false;
        }
        Ok(selected.then_some(receipt))
    }
}
