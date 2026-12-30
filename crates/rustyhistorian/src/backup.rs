// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf, absolute},
};

use rusqlite::{
    Connection, OpenFlags,
    backup::{Backup, StepResult},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    Error, Limits, StorageStatus,
    filesystem::{create_private_directory, sync_directory},
    journal,
    lifetime::ReadPin,
    native_wal, profile, segments,
};

const FORMAT: u32 = 3;
const MANIFEST: &str = "manifest.json";
const PENDING: &str = "manifest.pending";
const MAX_MANIFEST_BYTES: u64 = 16 * 1024;
pub(crate) const RESTORING: &str = "restore.incomplete";

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(deny_unknown_fields)]
pub struct BackupReport {
    pub storage: StorageStatus,
    pub copied_bytes: u64,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    version: u32,
    journal: FileDigest,
    native: WalDigest,
    report: BackupReport,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct FileDigest {
    bytes: u64,
    sha256: [u8; 32],
}

#[derive(Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct WalDigest {
    first: u64,
    last: u64,
    bytes: u64,
    sha256: [u8; 32],
}

fn copy_wal(
    source: &Path,
    target: &Path,
    (first, last, bytes): (u64, u64, u64),
) -> Result<WalDigest, Error> {
    if first == 0 || last < first || last - first >= 4096 || last > i64::MAX as u64 {
        return Err(Error::Integrity("invalid native backup file range"));
    }
    let source = source.join(native_wal::WAL);
    let target = target.join(native_wal::WAL);
    segments::check_directory(&source)?;
    create_private_directory(&target)?;
    let mut hash = Sha256::new();
    let mut remaining = bytes;
    for name in std::iter::once("commits.rhi".to_owned())
        .chain((first..=last).map(|id| format!("{id:020}.rhw")))
    {
        let input = regular_file(&source.join(&name))?;
        let size = input.metadata()?.len();
        remaining = remaining
            .checked_sub(size)
            .ok_or(Error::Integrity("native backup exceeds captured length"))?;
        let mut output = fresh_file(&target.join(&name))?;
        hash.update(name);
        hash.update(size.to_le_bytes());
        if transfer(&mut input.take(size + 1), &mut output, &mut hash)? != size {
            return Err(Error::Integrity("native backup file changed"));
        }
        output.sync_all()?;
    }
    if remaining != 0 {
        return Err(Error::Integrity("native backup file missing"));
    }
    sync_directory(&target)?;
    Ok(WalDigest {
        first,
        last,
        bytes,
        sha256: hash.finalize().into(),
    })
}

// The store owner excludes mutations across the size check, page copy and WAL cut.
// Above the logical page budget keep the original synchronous VACUUM INTO path.
const MAX_IMAGE_BYTES: u64 = 128 * 1024 * 1024;

fn catalogue_snapshot(source: &Connection, budget: u64) -> Result<Option<Connection>, Error> {
    let size: u32 = source.query_one("PRAGMA page_size", [], |row| row.get(0))?;
    let pages: u32 = source.query_one("PRAGMA page_count", [], |row| row.get(0))?;
    if u64::from(pages) * u64::from(size) > budget {
        return Ok(None);
    }
    let _capture = profile::span("backup_catalogue_pages");
    let mut image = Connection::open_in_memory()?;
    image.pragma_update(None, "trusted_schema", false)?;
    image.pragma_update(None, "page_size", size)?;
    {
        let job = Backup::new(source, &mut image)?;
        match job.step(-1)? {
            StepResult::Done => (),
            StepResult::Busy | StepResult::Locked => return Err(Error::Busy),
            _ => return Err(Error::Integrity("incomplete catalogue capture")),
        }
    }
    Ok(Some(image))
}

/// A point-in-time journal copy with pinned immutable historical files.
pub struct BackupPlan {
    source: PathBuf,
    target: PathBuf,
    storage: StorageStatus,
    native: WalDigest,
    image: Option<Connection>,
    _pin: ReadPin,
}

impl BackupPlan {
    pub(crate) fn capture(
        source: &Path,
        target: &Path,
        connection: &Connection,
        pin: ReadPin,
        storage: StorageStatus,
        tail: &native_wal::Tail,
    ) -> Result<Self, Error> {
        let _capture = profile::span("backup_capture");
        let target = absolute(target)?;
        let database = target.join(journal::FILE_NAME);
        let file_name = database
            .to_str()
            .ok_or(Error::Invalid("backup directory path must be Unicode"))?;
        let wal = tail.backup_range()?;
        let catalogue_bytes: i64 = connection.query_one(
            "SELECT page_count * page_size FROM pragma_page_count, pragma_page_size",
            [],
            |r| r.get(0),
        )?;
        let required = u64::try_from(storage.active_archive_bytes)
            .map_err(|_| Error::Integrity("invalid archive length"))?
            .saturating_add(wal.2)
            .saturating_add(catalogue_bytes.unsigned_abs().saturating_mul(2))
            .saturating_add(MAX_MANIFEST_BYTES);
        crate::filesystem::require_space(
            target
                .parent()
                .ok_or(Error::Invalid("backup target needs a parent"))?,
            required,
        )?;
        create_private_directory(&target)?;
        let image = catalogue_snapshot(connection, MAX_IMAGE_BYTES)?;
        if image.is_none() {
            connection.execute("VACUUM INTO ?1", [file_name])?;
        }
        let native = copy_wal(
            source
                .parent()
                .ok_or(Error::Invalid("native catalogue root"))?,
            &target,
            wal,
        )?;
        Ok(Self {
            native,
            source: source.into(),
            target,
            storage,
            image,
            _pin: pin,
        })
    }

    /// Copy and verify the captured files before publishing the backup manifest.
    pub fn complete(self) -> Result<BackupReport, Error> {
        let _copy = profile::span("backup_copy");
        let database = self.target.join(journal::FILE_NAME);
        if let Some(image) = self.image {
            let _compact = profile::span("backup_catalogue_compaction");
            drop(fresh_file(&database)?);
            let name = database
                .to_str()
                .ok_or(Error::Invalid("backup directory path must be Unicode"))?;
            image.execute("VACUUM INTO ?1", [name])?;
        }
        let file = OpenOptions::new().read(true).write(true).open(&database)?;
        file.sync_all()?;
        let journal = inspect(file)?;
        let inventory = open_inventory(&database)?;
        {
            let wal = &self.native;
            native_wal::verify_backup(
                &self.target,
                &inventory,
                self.storage,
                (wal.first, wal.last, wal.bytes),
            )?;
        }
        let segment_bytes = copy_segments(&inventory, &self.source, &self.target, self.storage)?;
        let report = BackupReport {
            storage: self.storage,
            copied_bytes: journal.bytes + segment_bytes + self.native.bytes,
        };
        let manifest = Manifest {
            version: FORMAT,
            native: self.native,
            journal,
            report,
        };
        let pending = self.target.join(PENDING);
        let mut file = fresh_file(&pending)?;
        serde_json::to_writer(&mut file, &manifest)
            .map_err(|error| Error::from(std::io::Error::from(error)))?;
        file.write_all(b"\n")?;
        file.sync_all()?;
        drop(file);
        sync_directory(&self.target)?;
        #[cfg(test)]
        crate::recovery_tests::checkpoint("before_backup_manifest");
        fs::rename(pending, self.target.join(MANIFEST))?;
        sync_parent(&self.target)?;
        Ok(report)
    }
}

pub(crate) struct Restoring {
    pub(crate) target: PathBuf,
    pub(crate) report: BackupReport,
    catalogue: PathBuf,
}

impl Restoring {
    pub(crate) fn stage(source: &Path, target: &Path, limits: Limits) -> Result<Self, Error> {
        let _restore = profile::span("restore_copy");
        segments::check_directory(source)?;
        let file = regular_file(&source.join(MANIFEST))?;
        let mut json = Vec::new();
        file.take(MAX_MANIFEST_BYTES + 1).read_to_end(&mut json)?;
        if json.len() as u64 > MAX_MANIFEST_BYTES {
            return Err(Error::Capacity("backup manifest size"));
        }
        let manifest: Manifest = serde_json::from_slice(&json)
            .map_err(|_| Error::Integrity("invalid backup manifest"))?;
        if manifest.version != FORMAT {
            return Err(Error::Invalid("unsupported backup format"));
        }
        let target = absolute(target)?;
        crate::filesystem::require_space(
            target
                .parent()
                .ok_or(Error::Invalid("restore target needs a parent"))?,
            manifest.report.copied_bytes,
        )?;
        create_private_directory(&target)?;
        fresh_file(&target.join(RESTORING))?.sync_all()?;
        sync_parent(&target)?;

        let (catalogue, wal_bytes) = {
            let native = manifest.native;
            if native.bytes > u64::from(limits.max_database_pages) * 4096 {
                return Err(Error::Capacity("backup native WAL size"));
            }
            if copy_wal(source, &target, (native.first, native.last, native.bytes))? != native {
                return Err(Error::Integrity("native WAL backup checksum differs"));
            }
            let directory = target.join(native_wal::CATALOGUE);
            create_private_directory(&directory)?;
            (directory, native.bytes)
        };
        let database = catalogue.join(journal::FILE_NAME);
        copy_verified(
            &source.join(journal::FILE_NAME),
            &database,
            manifest.journal.bytes,
            &manifest.journal.sha256,
        )?;
        let inventory = open_inventory(&database)?;
        let report = manifest.report;
        let segment_bytes = copy_segments(&inventory, source, &catalogue, report.storage)?;
        sync_directory(&catalogue)?;
        if report.copied_bytes != manifest.journal.bytes + segment_bytes + wal_bytes {
            return Err(Error::Integrity("backup length differs from its manifest"));
        }
        Ok(Self {
            target,
            report,
            catalogue,
        })
    }

    pub(crate) fn publish(self) -> Result<BackupReport, Error> {
        OpenOptions::new()
            .write(true)
            .open(self.catalogue.join(journal::FILE_NAME))?
            .sync_all()?;
        sync_parent(&self.target)?;
        #[cfg(test)]
        crate::recovery_tests::checkpoint("before_restore_publication");
        fs::remove_file(self.target.join(RESTORING))?;
        sync_parent(&self.target)?;
        Ok(self.report)
    }
}

fn open_inventory(database: &Path) -> Result<Connection, Error> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let connection = Connection::open_with_flags(database, flags)?;
    connection.pragma_update(None, "trusted_schema", false)?;
    let application_id: i64 =
        connection.pragma_query_value(None, "application_id", |r| r.get(0))?;
    let version = connection.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))?;
    if application_id != journal::APPLICATION_ID {
        return Err(Error::UnrecognizedStore);
    }
    if version != journal::FORMAT_VERSION {
        return Err(Error::UnsupportedStore(version));
    }
    crate::native_wal::checkpoint::verify_masks(&connection)?;
    Ok(connection)
}

fn copy_segments(
    inventory: &Connection,
    source: &Path,
    target: &Path,
    storage: StorageStatus,
) -> Result<u64, Error> {
    let mut expected = storage;
    expected.committed_sequence = storage.archived_sequence;
    expected.journal_events = storage.archived_rows;
    if segments::status(inventory)? != expected {
        return Err(Error::Integrity(
            "backup inventory differs from its captured cut",
        ));
    }
    if storage.active_segments == 0 {
        return Ok(0);
    }
    let source = source.join(segments::DIR_NAME);
    let target = target.join(segments::DIR_NAME);
    segments::check_directory(&source)?;
    create_private_directory(&target)?;
    let mut statement = inventory.prepare("SELECT name, file_bytes, digest FROM segments")?;
    let mut rows = statement.query([])?;
    let mut total = 0;
    while let Some(row) = rows.next()? {
        let name: String = row.get(0)?;
        let bytes = u64::try_from(row.get::<_, i64>(1)?)
            .map_err(|_| Error::Integrity("invalid backup segment length"))?;
        let digest: [u8; 32] = row.get(2)?;
        if !segments::valid_filename(&name) {
            return Err(Error::Integrity("invalid backup segment name"));
        }
        crate::filesystem::require_space(&target, bytes)?;
        copy_verified(&source.join(&name), &target.join(&name), bytes, &digest)?;
        total += bytes;
    }
    sync_directory(&target)?;
    Ok(total)
}

fn regular_file(path: &Path) -> Result<File, Error> {
    if !fs::symlink_metadata(path)?.is_file() {
        return Err(Error::Integrity("backup component must be a regular file"));
    }
    Ok(File::open(path)?)
}

fn fresh_file(path: &Path) -> Result<File, Error> {
    Ok(OpenOptions::new().write(true).create_new(true).open(path)?)
}

fn sync_parent(path: &Path) -> Result<(), Error> {
    sync_directory(path)?;
    if let Some(parent) = path.parent() {
        sync_directory(parent)?;
    }
    Ok(())
}

fn inspect(mut source: File) -> Result<FileDigest, Error> {
    let mut hash = Sha256::new();
    let mut output = std::io::sink();
    let bytes = transfer(&mut source, &mut output, &mut hash)?;
    Ok(FileDigest {
        bytes,
        sha256: hash.finalize().into(),
    })
}

fn copy_verified(source: &Path, target: &Path, bytes: u64, digest: &[u8; 32]) -> Result<(), Error> {
    let source = regular_file(source)?;
    if source.metadata()?.len() != bytes {
        return Err(Error::Integrity("backup component length differs"));
    }
    let mut output = fresh_file(target)?;
    let mut hash = Sha256::new();
    let copied = transfer(
        &mut source.take(bytes.saturating_add(1)),
        &mut output,
        &mut hash,
    )?;
    if copied != bytes || *digest != <[u8; 32]>::from(hash.finalize()) {
        return Err(Error::Integrity("backup component digest differs"));
    }
    output.sync_all()?;
    Ok(())
}

fn transfer(
    input: &mut impl Read,
    output: &mut impl Write,
    hash: &mut Sha256,
) -> Result<u64, Error> {
    let mut bytes = 0;
    let mut buffer = [0; 64 * 1024];
    loop {
        let length = input.read(&mut buffer)?;
        if length == 0 {
            return Ok(bytes);
        }
        let chunk = &buffer[..length];
        output.write_all(chunk)?;
        hash.update(chunk);
        bytes += length as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_budget_includes_every_source_page() {
        let source = Connection::open_in_memory().unwrap();
        source
            .execute_batch(
                "PRAGMA page_size = 8192;
            CREATE TABLE example (id INTEGER PRIMARY KEY);
            INSERT INTO example VALUES (7);",
            )
            .unwrap();
        let pages: u32 = source
            .query_one("PRAGMA page_count", [], |row| row.get(0))
            .unwrap();
        let budget = u64::from(pages) * 8192;
        assert!(catalogue_snapshot(&source, budget - 1).unwrap().is_none());
        let image = catalogue_snapshot(&source, budget).unwrap().unwrap();
        source.execute("DELETE FROM example", []).unwrap();
        assert_eq!(
            image
                .query_one("SELECT id FROM example", [], |row| row.get::<_, i64>(0))
                .unwrap(),
            7
        );
    }
}
