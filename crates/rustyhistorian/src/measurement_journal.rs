// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use crate::{Engine, Error};
use serde::Serialize;

/// Comparable observations at the journal boundary. Byte counts are logical file lengths.
#[derive(Clone, Copy, Debug, Serialize)]
pub struct JournalStats {
    pub committed_sequence: i64,
    pub observations: usize,
    pub bytes: u64,
    pub segments: u64,
}

impl Engine {
    pub fn journal_stats(&self) -> Result<JournalStats, Error> {
        let storage = self.storage_status()?;
        let (committed_sequence, bytes, segments) = self.tail().stats();
        Ok(JournalStats {
            committed_sequence,
            observations: usize::try_from(storage.journal_events)
                .map_err(|_| Error::Integrity("invalid native observation count"))?,
            bytes,
            segments,
        })
    }
}
