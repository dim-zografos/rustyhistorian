// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use super::{ArchivedFile, DAY_NS, DIR_NAME};
use crate::{Error, TagId, TimeRange, ValueKind, journal};
use rusqlite::{Connection, OpenFlags};
use std::path::{Path, PathBuf};

// Limit the number of paths registered with DataFusion simultaneously.
// Keep one lookahead key for safe early termination across equal timestamps.
pub(super) const WINDOW: usize = 64;

pub(crate) fn read_cut(root: &Path, writer: &Connection) -> Result<Connection, Error> {
    let reader = Connection::open_with_flags(
        root.join(journal::FILE_NAME),
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW,
    )?;
    reader.pragma_update(None, "trusted_schema", false)?;
    reader.pragma_update(None, "cache_size", -512)?;
    reader.execute_batch("BEGIN DEFERRED")?;
    // Force SQLite to acquire its read mark while still under the engine owner.
    // The ReadPin separately keeps retired Parquet paths alive.
    if super::frontier(&reader)? != super::frontier(writer)? {
        return Err(Error::Integrity("archive snapshot differs from writer"));
    }
    Ok(reader)
}

struct Search {
    directory: PathBuf,
    kind: i64,
    tag: i64,
    start: i64,
    end: i64,
    visible: i64,
    ascending: bool,
}

type Key = (i64, i64, String);
type Window = (Vec<ArchivedFile>, Option<Key>);

impl Search {
    fn window(&self, db: &Connection, start: &Key) -> Result<Window, Error> {
        // segments_range is ordered by kind, min_ns, max_ns and the WITHOUT
        // ROWID primary key. Include all three tie breakers when resuming.
        let order = if self.ascending { "ASC" } else { "DESC" };
        let op = if self.ascending { ">=" } else { "<=" };
        let sql = format!(
            "SELECT name, file_bytes, digest, min_ns, max_ns, row_count FROM segments
            WHERE kind=?1 AND min_tag<=?2 AND max_tag>=?2 AND max_ns>=?3 AND min_ns<=?4
            AND min_sequence<=?5 AND (min_ns,max_ns,name) {op} (?6,?7,?8)
            ORDER BY min_ns {order},max_ns {order},name {order} LIMIT ?9"
        );
        let mut stmt = db.prepare(&sql)?;
        let mut rows = stmt.query((
            self.kind,
            self.tag,
            self.start,
            self.end,
            self.visible,
            start.0,
            start.1,
            &start.2,
            WINDOW as i64 + 1,
        ))?;
        let mut files = Vec::new();
        while let Some(row) = rows.next()? {
            if files.len() == WINDOW {
                return Ok((files, Some((row.get(3)?, row.get(4)?, row.get(0)?))));
            }
            files.push(ArchivedFile {
                directory: self.directory.clone(),
                name: row.get(0)?,
                bytes: row.get(1)?,
                digest: row.get(2)?,
                rows: row.get(5)?,
                proof: None,
            });
        }
        // Capture at most one range index while this catalogue cut is pinned.
        // Retirement can remove it from the writer before execution starts.
        if let [file] = files.as_mut_slice()
            && file.rows > crate::MAX_BATCH_ROWS as i64
        {
            file.proof = Some(super::proof::load(db, &file.name, &file.digest)?);
        }
        Ok((files, None))
    }
}

pub(crate) struct FileSelection {
    pub(crate) window: Vec<ArchivedFile>,
    more: Option<Box<(Connection, Search, Key)>>,
}

impl FileSelection {
    pub(crate) fn advance(&mut self, boundary: Option<i64>) -> Result<bool, Error> {
        let Some(more) = self.more.as_mut() else {
            return Ok(false);
        };
        let (reader, search, key) = more.as_mut();
        if let Some(time) = boundary {
            // A file never crosses a UTC day. In reverse order min_ns alone
            // cannot rule out a later sample on the same day.
            let done = if search.ascending {
                key.0 > time
            } else {
                key.0.div_euclid(DAY_NS) < time.div_euclid(DAY_NS)
            };
            if done {
                return Ok(false);
            }
        }
        let (files, next) = search.window(reader, key)?;
        if files.is_empty() {
            return Err(Error::Integrity("archive scan lost its continuation"));
        }
        self.window = files;
        if let Some(next) = next {
            *key = next;
        } else {
            self.more = None;
        }
        Ok(true)
    }
}

pub(crate) fn select_files(
    root: &Path,
    writer: &Connection,
    tag: TagId,
    kind: ValueKind,
    range: TimeRange,
    visible: i64,
    ascending: bool,
) -> Result<FileSelection, Error> {
    let search = Search {
        directory: root.join(DIR_NAME),
        kind: journal::kind_code(kind),
        tag: tag.0,
        start: range.start_ns,
        end: range.end_ns.map_or(i64::MAX, |end| end - 1),
        visible,
        ascending,
    };
    let start = if ascending {
        (i64::MIN, i64::MIN, String::new())
    } else {
        (i64::MAX, i64::MAX, String::from("\u{10ffff}"))
    };
    let (window, next) = search.window(writer, &start)?;
    let more = match next {
        None => None,
        Some(key) => Some(Box::new((read_cut(root, writer)?, search, key))),
    };
    Ok(FileSelection { window, more })
}
