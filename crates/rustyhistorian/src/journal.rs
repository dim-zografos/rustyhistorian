// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{
    fs::{self, File, OpenOptions, TryLockError},
    io::ErrorKind,
    path::Path,
    time::Duration,
};

use rusqlite::{Connection, OpenFlags, TransactionBehavior};

use crate::{Error, Limits, QualityClass, ValueKind};

pub(crate) const APPLICATION_ID: i64 = 0x4648_4a31; // FHJ1
pub(crate) const FORMAT_VERSION: i64 = 7;
pub(crate) const FILE_NAME: &str = "forgehistorian.sqlite3";
const WAL_NAME: &str = "forgehistorian.sqlite3-wal";
const SHM_NAME: &str = "forgehistorian.sqlite3-shm";
const SCHEMA: &str = include_str!("journal.sql");
const CATALOGUE_SCHEMA: &str = include_str!("catalogue.sql");
const TAG_REGISTRY_SCHEMA: &str = include_str!("tag_registry.sql");
const RETENTION_SCHEMA: &str = include_str!("retention.sql");

pub(crate) fn open(
    root: &Path,
    limits: Limits,
    initialize: bool,
    restoring: bool,
) -> Result<(Connection, File), Error> {
    if limits.max_journal_events == 0 || limits.max_database_pages < 32 {
        return Err(Error::Invalid(
            "journal limits require events and at least 32 pages",
        ));
    }
    if initialize {
        fs::create_dir_all(root)?;
    }
    if !fs::symlink_metadata(root)?.is_dir() {
        return Err(Error::Invalid("the state root must be a directory"));
    }
    let path = root.join(FILE_NAME);
    check_state_file(&path, initialize)?;
    let lock_path = root.join("writer.lock");
    check_state_file(&lock_path, true)?;
    let lock_file = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(lock_path)?;
    lock_file.try_lock().map_err(|error| match error {
        TryLockError::WouldBlock => Error::Locked,
        TryLockError::Error(error) => Error::Io(error),
    })?;
    match fs::symlink_metadata(root.join(crate::backup::RESTORING)) {
        Ok(_) if !restoring => return Err(Error::Integrity("state restore is incomplete")),
        Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
        _ => {}
    }
    check_state_file(&root.join(WAL_NAME), true)?;
    check_state_file(&root.join(SHM_NAME), true)?;

    let mut flags = OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    if initialize {
        flags |= OpenFlags::SQLITE_OPEN_CREATE;
    }
    let mut connection = Connection::open_with_flags(path, flags)?;
    connection.busy_timeout(Duration::from_secs(2))?;
    let application_id: i64 =
        connection.pragma_query_value(None, "application_id", |r| r.get(0))?;
    let version: i64 = connection.pragma_query_value(None, "user_version", |r| r.get(0))?;
    let create = initialize
        && application_id == 0
        && version == 0
        && connection.query_row("SELECT COUNT(*) FROM sqlite_schema", [], |row| {
            row.get::<_, i64>(0)
        })? == 0;
    if !create && application_id != APPLICATION_ID {
        return Err(Error::UnrecognizedStore);
    }
    if !create && version != FORMAT_VERSION {
        return Err(Error::UnsupportedStore(version));
    }

    connection.pragma_update(None, "trusted_schema", false)?;
    connection.pragma_update(None, "foreign_keys", true)?;
    let pages: u32 = connection.pragma_update_and_check(
        None,
        "max_page_count",
        limits.max_database_pages,
        |r| r.get(0),
    )?;
    if pages != limits.max_database_pages {
        return Err(Error::Capacity(
            "database page limit is below the current file size",
        ));
    }
    let journal_mode: String =
        connection.pragma_update_and_check(None, "journal_mode", "WAL", |r| r.get(0))?;
    connection.pragma_update(None, "synchronous", "FULL")?;
    let synchronous: i64 = connection.pragma_query_value(None, "synchronous", |r| r.get(0))?;
    if !journal_mode.eq_ignore_ascii_case("wal") || synchronous != 2 {
        return Err(Error::Integrity(
            "required WAL and FULL synchronization are unavailable",
        ));
    }
    connection.pragma_update(None, "wal_autocheckpoint", 512)?;
    connection.pragma_update(None, "cache_size", -16_384)?;
    if create {
        let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        transaction.execute_batch(SCHEMA)?;
        transaction.execute_batch(CATALOGUE_SCHEMA)?;
        transaction.execute_batch(TAG_REGISTRY_SCHEMA)?;
        transaction.execute_batch(RETENTION_SCHEMA)?;
        transaction.pragma_update(None, "application_id", APPLICATION_ID)?;
        transaction.pragma_update(None, "user_version", FORMAT_VERSION)?;
        transaction.commit()?;
    }

    #[cfg(test)]
    crate::recovery_tests::checkpoint("during_open");
    let quick_check: String = connection.pragma_query_value(None, "quick_check", |r| r.get(0))?;
    if quick_check != "ok" {
        return Err(Error::Integrity("SQLite quick check did not pass"));
    }
    crate::native_wal::checkpoint::verify_masks(&connection)?;
    Ok((connection, lock_file))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct JournalUsage {
    pub database_bytes: u64,
    pub wal_bytes: u64,
    pub shared_memory_bytes: u64,
}

pub(crate) fn usage(root: &Path) -> Result<JournalUsage, Error> {
    let optional_size = |name| match fs::metadata(root.join(name)) {
        Ok(metadata) => Ok(metadata.len()),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(0),
        Err(error) => Err(error),
    };
    Ok(JournalUsage {
        database_bytes: fs::metadata(root.join(FILE_NAME))?.len(),
        wal_bytes: optional_size(WAL_NAME)?,
        shared_memory_bytes: optional_size(SHM_NAME)?,
    })
}

fn check_state_file(path: &Path, allow_missing: bool) -> Result<(), Error> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => Ok(()),
        Ok(_) => Err(Error::Invalid("state files must be regular files")),
        Err(error) if allow_missing && error.kind() == ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error.into()),
    }
}

pub(crate) fn state(connection: &Connection) -> Result<(i64, i64), Error> {
    Ok(connection.query_one(
        "SELECT last_sequence, events FROM journal_state WHERE singleton = 1",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

pub(crate) fn kind_code(kind: ValueKind) -> i64 {
    match kind {
        ValueKind::Float => 1,
        ValueKind::Signed => 2,
        ValueKind::Unsigned => 3,
        ValueKind::Boolean => 4,
        ValueKind::Text => 5,
    }
}

pub(crate) fn decode_kind(code: i64) -> Result<ValueKind, Error> {
    match code {
        1 => Ok(ValueKind::Float),
        2 => Ok(ValueKind::Signed),
        3 => Ok(ValueKind::Unsigned),
        4 => Ok(ValueKind::Boolean),
        5 => Ok(ValueKind::Text),
        _ => Err(Error::Integrity("invalid value kind")),
    }
}

pub(crate) fn quality_code(class: QualityClass) -> i64 {
    match class {
        QualityClass::Good => 0,
        QualityClass::Uncertain => 1,
        QualityClass::Bad => 2,
        QualityClass::Unknown => 3,
    }
}

pub(crate) fn decode_quality(code: i64) -> Result<QualityClass, Error> {
    match code {
        0 => Ok(QualityClass::Good),
        1 => Ok(QualityClass::Uncertain),
        2 => Ok(QualityClass::Bad),
        3 => Ok(QualityClass::Unknown),
        _ => Err(Error::Integrity("invalid quality class")),
    }
}
