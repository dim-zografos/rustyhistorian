// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

//! Fixed calendar names refer to the same physical files as immutable generations.
//! Readers and backups always pin the generation, never a replaceable calendar path.
use super::{DIR_NAME, check_directory, checksum, valid_filename};
use crate::{
    Error,
    filesystem::{create_private_directory, sync_directory},
    journal,
};
use rusqlite::{Connection, OptionalExtension};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
};

pub(super) fn exists(db: &Connection) -> Result<bool, Error> {
    Ok(db.query_one(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='calendar_v1' AND type='table')",
        [],
        |r| r.get(0),
    )?)
}

pub(super) fn register(
    db: &Connection,
    day: i64,
    kind: i64,
    name: &str,
    digest: &[u8],
) -> Result<(), Error> {
    if !exists(db)? {
        db.execute_batch(
            "CREATE TABLE calendar_v1 (
            day INTEGER NOT NULL,kind INTEGER NOT NULL,name TEXT,digest BLOB,previous BLOB,
            dirty INTEGER NOT NULL CHECK(dirty IN(0,1)), PRIMARY KEY(day,kind)
        ) STRICT, WITHOUT ROWID;
        CREATE INDEX calendar_pending ON calendar_v1(dirty) WHERE dirty=1;
        CREATE INDEX daily_partitions ON segments(day,kind,min_sequence);",
        )?;
    }
    db.execute("INSERT INTO calendar_v1 VALUES (?1,?2,?3,?4,NULL,1)
        ON CONFLICT(day,kind) DO UPDATE SET previous=coalesce(digest,previous),name=excluded.name,digest=excluded.digest,dirty=1",
        (day,kind,name,digest))?;
    Ok(())
}

pub(super) fn retiring(db: &Connection, day: i64, kind: i64, name: &str) -> Result<bool, Error> {
    Ok(exists(db)? && db.execute("UPDATE calendar_v1 SET previous=digest,name=NULL,digest=NULL,dirty=1 WHERE day=?1 AND kind=?2 AND name=?3",(day,kind,name))?==1)
}

fn path(root: &Path, day: i64, kind: i64) -> Result<PathBuf, Error> {
    let stamp = i128::from(day) * i128::from(super::DAY_NS);
    let date = time::OffsetDateTime::from_unix_timestamp_nanos(stamp)
        .map_err(|_| Error::Integrity("invalid archive day"))?
        .date();
    let mut parent = root
        .parent()
        .ok_or(Error::Integrity("missing state root"))?
        .to_path_buf();
    let year = date.year();
    let month = u8::from(date.month());
    for part in [
        "archive".to_owned(),
        format!("{year:04}"),
        format!("{month:02}"),
    ] {
        let directory = parent.join(part);
        match create_private_directory(&directory) {
            Ok(()) => sync_directory(&parent)?,
            Err(e) if e.kind() == ErrorKind::AlreadyExists => check_directory(&directory)?,
            Err(e) => return Err(e.into()),
        }
        parent = directory;
    }
    let label = format!("{:?}", journal::decode_kind(kind)?).to_ascii_lowercase();
    Ok(parent.join(format!(
        "{year:04}-{month:02}-{:02}-{label}.parquet",
        date.day()
    )))
}

fn present(path: &Path) -> Result<Option<[u8; 32]>, Error> {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_file() => Ok(Some(checksum(path)?.1)),
        Ok(_) => Err(Error::Integrity("unexpected calendar directory entry")),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn apply(root: &Path, db: &Connection, day: i64, kind: i64) -> Result<(), Error> {
    let (name, digest, previous) = db.query_one(
        "SELECT name,digest,previous FROM calendar_v1 WHERE day=?1 AND kind=?2",
        (day, kind),
        |r| {
            Ok((
                r.get::<_, Option<String>>(0)?,
                r.get::<_, Option<[u8; 32]>>(1)?,
                r.get::<_, Option<[u8; 32]>>(2)?,
            ))
        },
    )?;
    let out = path(root, day, kind)?;
    let dir = out
        .parent()
        .ok_or(Error::Integrity("invalid calendar path"))?;
    let found = present(&out)?;
    if found.is_some() && found != previous && found != digest {
        return Err(Error::Integrity("unexpected file at daily archive path"));
    }
    if let Some(name) = name {
        let expected = digest.ok_or(Error::Integrity("missing calendar digest"))?;
        if !valid_filename(&name)|| !db.query_one("SELECT EXISTS(SELECT 1 FROM segments WHERE name=?1 AND day=?2 AND kind=?3 AND digest=?4)",
            (&name,day,kind,&expected[..]),|r|r.get::<_,bool>(0))?{return Err(Error::Integrity("daily generation missing from catalogue"))}
        let source = root.join(DIR_NAME).join(name);
        if found.is_none() {
            fs::hard_link(source, &out)?;
        } else if found != digest {
            let next = out.with_extension("parquet.next");
            match present(&next)? {
                None => fs::hard_link(source, &next)?,
                Some(d) if d == expected => {}
                _ => return Err(Error::Integrity("unrecognized staged daily file")),
            }
            #[cfg(test)]
            crate::recovery_tests::checkpoint("daily_staged");
            fs::rename(&next, &out)?;
        }
        sync_directory(dir)?;
        db.execute(
            "UPDATE calendar_v1 SET previous=NULL,dirty=0 WHERE day=?1 AND kind=?2 AND dirty=1",
            (day, kind),
        )?;
    } else {
        if previous.is_none() || digest.is_some() {
            return Err(Error::Integrity("invalid retired daily link"));
        }
        if found.is_some() {
            fs::remove_file(out.as_path())?;
        }
        sync_directory(dir)?;
        db.execute(
            "DELETE FROM calendar_v1 WHERE day=?1 AND kind=?2",
            (day, kind),
        )?;
    }
    Ok(())
}

pub(super) fn repair(root: &Path, db: &Connection) -> Result<(), Error> {
    if exists(db)? {
        while let Some((day, kind)) = db
            .query_row(
                "SELECT day,kind FROM calendar_v1 WHERE dirty=1 LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?
        {
            apply(root, db, day, kind)?;
        }
    }
    Ok(())
}

pub(crate) fn recover_calendar(root: &Path, db: &Connection) -> Result<(), Error> {
    if !exists(db)? {
        return Ok(());
    }
    repair(root, db)?;
    // A restore copies each immutable generation once. Rebuild only missing names.
    let mut q = db.prepare("SELECT day,kind FROM calendar_v1")?;
    let mut rows = q.query([])?;
    while let Some(row) = rows.next()? {
        let (day, kind) = (row.get(0)?, row.get(1)?);
        apply(root, db, day, kind)?;
    }
    Ok(())
}
