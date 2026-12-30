// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use crate::{Error, Measurement};
use rusqlite::Connection;
use serde::Serialize;
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
pub struct RetentionReport {
    pub retained_from_ns: i64,
    pub expired_rows: usize,
    pub retired_segments: usize,
}

pub(crate) fn cutoff(connection: &Connection) -> Result<i64, Error> {
    Ok(state(connection)?.0)
}

pub(crate) fn state(connection: &Connection) -> Result<(i64, i64), Error> {
    Ok(connection.query_one(
        "SELECT retained_from_ns, expired_rows FROM retention_state WHERE singleton = 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

pub(crate) fn advance(connection: &Connection, proposed: i64) -> Result<i64, Error> {
    let active = cutoff(connection)?;
    if proposed > active {
        let tx = connection.unchecked_transaction()?;
        crate::native_wal::checkpoint::expire_masks(&tx, proposed)?;
        tx.execute(
            "UPDATE retention_state SET retained_from_ns = ?1 WHERE singleton = 1",
            [proposed],
        )?;
        tx.commit()?;
        Ok(proposed)
    } else {
        Ok(active)
    }
}

pub(crate) fn expire_native(
    tx: &rusqlite::Transaction<'_>,
    rows: &[Measurement],
    cutoff: i64,
) -> Result<(), Error> {
    if rows.iter().any(|r| r.event.event_time.unix_nanos >= cutoff) || state(tx)?.0 != cutoff {
        return Err(Error::Integrity("expiry crosses retention cutoff"));
    }
    expire_count(tx, rows.len() as i64, cutoff)
}

/// Call only after every removed row was verified against this cutoff.
pub(crate) fn expire_count(
    tx: &rusqlite::Transaction<'_>,
    n: i64,
    cutoff: i64,
) -> Result<(), Error> {
    if n <= 0 || state(tx)?.0 != cutoff {
        return Err(Error::Integrity("invalid expiry count or cut"));
    }
    if tx.execute(
        "UPDATE journal_state SET events=events-?1 WHERE singleton=1 AND events>=?1",
        [n],
    )? != 1
        || tx.execute(
            "UPDATE retention_state SET expired_rows=expired_rows+?1 WHERE singleton=1",
            [n],
        )? != 1
    {
        return Err(Error::Integrity("missing retention counters"));
    }
    Ok(())
}
