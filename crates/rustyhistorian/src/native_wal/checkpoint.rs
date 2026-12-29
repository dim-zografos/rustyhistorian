// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use crate::{Error, process::Mask, retention};
use rusqlite::Connection;

/// The same transaction registers verified, synced segments and advances coverage.
pub(crate) fn publish(
    tx: &Connection,
    masks: &[Mask],
    count: usize,
    previous: i64,
    end: i64,
) -> Result<(), Error> {
    if !masks.is_empty() {
        let cutoff = retention::cutoff(tx)?;
        let mut guard = Guard::read(tx)?;
        let mut insert = tx.prepare("INSERT INTO revision_masks VALUES(?1,?2,?3,?4,?5)")?;
        for m in masks.iter().filter(|m| m.last >= cutoff) {
            insert.execute((m.pos.sequence, m.pos.row, m.tag.0, m.start, m.last))?;
            guard.toggle(m);
            guard.count += 1;
        }
        guard.save(tx)?;
    }
    if tx.execute("UPDATE journal_state SET last_sequence=?1,events=events+?2 WHERE singleton=1 AND last_sequence=?3",(end,count as i64,previous))?!=1{
        return Err(Error::Integrity("native checkpoint frontier differs"));
    }
    #[cfg(test)]
    crate::recovery_tests::checkpoint("inside_native_checkpoint");
    Ok(())
}

// Detect accidental omissions, drift and extra intervals, including a mask
// that outlives its retired start point. This is not a tamper-proof signature.
// Reversible updates avoid rescanning retained revisions on every publication.
#[derive(Default, Eq, PartialEq)]
struct Guard {
    count: i64,
    checksum: [u8; 32],
}

impl Guard {
    fn read(db: &Connection) -> Result<Self, Error> {
        Ok(db.query_one(
            "SELECT mask_count,checksum FROM revision_guard WHERE singleton=1",
            [],
            |r| {
                Ok(Self {
                    count: r.get(0)?,
                    checksum: r.get(1)?,
                })
            },
        )?)
    }

    fn toggle(&mut self, m: &Mask) {
        use sha2::{Digest, Sha256};
        let hash = Sha256::new()
            .chain_update(b"RH-revision-mask-1")
            .chain_update(m.pos.sequence.to_le_bytes())
            .chain_update(m.pos.row.to_le_bytes())
            .chain_update(m.tag.0.to_le_bytes())
            .chain_update(m.start.to_le_bytes())
            .chain_update(m.last.to_le_bytes())
            .finalize();
        for (byte, h) in self.checksum.iter_mut().zip(hash) {
            *byte ^= h;
        }
    }

    fn save(self, tx: &Connection) -> Result<(), Error> {
        if tx.execute(
            "UPDATE revision_guard SET mask_count=?1,checksum=?2 WHERE singleton=1",
            (self.count, self.checksum),
        )? != 1
        {
            return Err(Error::Integrity("missing revision guard"));
        }
        Ok(())
    }

    fn scan(db: &Connection, expiry: Option<i64>) -> Result<Self, Error> {
        let sql = if expiry.is_some() {
            "SELECT sequence,row_index,tag_id,start_ns,last_ns FROM revision_masks WHERE last_ns<?1"
        } else {
            "SELECT sequence,row_index,tag_id,start_ns,last_ns FROM revision_masks"
        };
        let mut q = db.prepare(sql)?;
        let mut rows = q.query(rusqlite::params_from_iter(expiry))?;
        let mut state = Self::default();
        while let Some(row) = rows.next()? {
            state.toggle(&Mask {
                pos: crate::CommitPosition {
                    sequence: row.get(0)?,
                    row: row.get(1)?,
                },
                tag: crate::TagId(row.get(2)?),
                start: row.get(3)?,
                last: row.get(4)?,
            });
            state.count += 1;
        }
        Ok(state)
    }
}

pub(crate) fn verify_masks(db: &Connection) -> Result<(), Error> {
    if Guard::read(db)? != Guard::scan(db, None)? {
        return Err(Error::Integrity("revision mask checksum differs"));
    }
    Ok(())
}

pub(crate) fn expire_masks(tx: &Connection, cutoff: i64) -> Result<(), Error> {
    let removed = Guard::scan(tx, Some(cutoff))?;
    if removed.count > 0 {
        let mut guard = Guard::read(tx)?;
        if tx.execute("DELETE FROM revision_masks WHERE last_ns<?1", [cutoff])? as i64
            != removed.count
        {
            return Err(Error::Integrity("revision expiry count differs"));
        }
        guard.count -= removed.count;
        for (byte, h) in guard.checksum.iter_mut().zip(removed.checksum) {
            *byte ^= h;
        }
        guard.save(tx)?;
    }
    Ok(())
}
