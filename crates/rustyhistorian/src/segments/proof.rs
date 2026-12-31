// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

//! SHA-256 range proofs for compacted Parquet generations. A proof belongs to
//! one immutable catalogue digest. Verify the footer before trusting statistics.
use super::{Error, File, ParquetRecordBatchReaderBuilder, Path};
use rusqlite::Connection;
use sha2::{Digest, Sha256};
use std::io::{Read, Seek, SeekFrom};

const ENTRY: usize = 40;
const MAX_GROUPS: usize = 65_536;
const INVALID: Error = Error::Integrity("invalid daily row group index");

fn hash(file: &mut File, start: u64, end: u64) -> Result<[u8; 32], Error> {
    if start >= end {
        return Err(INVALID);
    }
    file.seek(SeekFrom::Start(start))?;
    let mut digest = Sha256::new();
    if std::io::copy(&mut file.take(end - start), &mut digest)? != end - start {
        return Err(INVALID);
    }
    Ok(digest.finalize().into())
}

pub(super) fn build(path: &Path) -> Result<Vec<u8>, Error> {
    let mut f = File::open(path)?;
    let reader = ParquetRecordBatchReaderBuilder::try_new(f.try_clone()?)?;
    let groups = reader.metadata().row_groups();
    if groups.is_empty() || groups.len() > MAX_GROUPS {
        return Err(Error::Capacity("daily row group count"));
    }
    let mut data = Vec::with_capacity((groups.len() + 1) * ENTRY);
    let mut start = 4;
    for group in groups {
        let mut end = start;
        for column in group.columns() {
            let (at, len) = column.byte_range();
            if at < start {
                return Err(INVALID);
            }
            end = end.max(at.checked_add(len).ok_or(INVALID)?);
        }
        data.extend_from_slice(&end.to_le_bytes());
        data.extend_from_slice(&hash(&mut f, start, end)?);
        start = end;
    }
    let end = f.metadata()?.len();
    data.extend_from_slice(&end.to_le_bytes());
    data.extend_from_slice(&hash(&mut f, start, end)?);
    Ok(data)
}

pub(super) fn save(db: &Connection, name: &str, digest: &[u8], proof: &[u8]) -> Result<(), Error> {
    db.execute_batch(
        "CREATE TABLE IF NOT EXISTS archive_groups_v1(
        name TEXT PRIMARY KEY REFERENCES segments(name) ON DELETE CASCADE,
        digest BLOB NOT NULL CHECK(length(digest)=32), offsets BLOB NOT NULL
    ) STRICT, WITHOUT ROWID;",
    )?;
    db.execute(
        "INSERT INTO archive_groups_v1 VALUES (?1,?2,?3)",
        (name, digest, proof),
    )?;
    Ok(())
}

pub(super) fn load(db: &Connection, name: &str, digest: &[u8]) -> Result<Vec<u8>, Error> {
    let data=db.query_row("SELECT offsets FROM archive_groups_v1 WHERE name=?1 AND digest=?2 AND length(offsets)<=?3",
        (name,digest,((MAX_GROUPS+1)*ENTRY) as i64),|r|r.get::<_,Vec<u8>>(0))
        .map_err(|e|if matches!(e,rusqlite::Error::QueryReturnedNoRows){INVALID}else{e.into()})?;
    if data.len() < ENTRY * 2 || !data.len().is_multiple_of(ENTRY) {
        return Err(INVALID);
    }
    Ok(data)
}

fn end(data: &[u8], i: usize) -> Result<u64, Error> {
    Ok(u64::from_le_bytes(
        data.get(i * ENTRY..i * ENTRY + 8)
            .ok_or(INVALID)?
            .try_into()
            .map_err(|_| INVALID)?,
    ))
}
fn verify(file: &mut File, data: &[u8], i: usize) -> Result<(), Error> {
    let start = if i == 0 { 4 } else { end(data, i - 1)? };
    let actual = hash(file, start, end(data, i)?)?;
    if data.get(i * ENTRY + 8..(i + 1) * ENTRY) != Some(actual.as_slice()) {
        return Err(Error::Integrity("daily Parquet range checksum differs"));
    }
    Ok(())
}

type IndexedReader = (ParquetRecordBatchReaderBuilder<File>, i64);

pub(super) fn reader(
    path: &Path,
    bytes: i64,
    data: &[u8],
    bounds: (i64, i64, i64, i64),
    one_group: bool,
) -> Result<Option<IndexedReader>, Error> {
    let mut f = File::open(path)?;
    let footer = data.len() / ENTRY - 1;
    let size = f.metadata()?.len();
    let mut magic = [0; 4];
    f.read_exact(&mut magic)?;
    if &magic != b"PAR1" || Some(size) != u64::try_from(bytes).ok() || end(data, footer)? != size {
        return Err(INVALID);
    }
    verify(&mut f, data, footer)?;
    let reader = ParquetRecordBatchReaderBuilder::try_new(f.try_clone()?)?;
    if reader.metadata().num_row_groups() != footer {
        return Err(INVALID);
    }
    let mut indices = Vec::new();
    let mut rows = 0i64;
    for (i, g) in reader.metadata().row_groups().iter().enumerate() {
        let start = if i == 0 { 4 } else { end(data, i - 1)? };
        let stop = end(data, i)?;
        for column in g.columns() {
            let (at, len) = column.byte_range();
            if at < start || at.checked_add(len).is_none_or(|v| v > stop) {
                return Err(INVALID);
            }
        }
        if super::maintenance::intersects(g, bounds) {
            if one_group && !indices.is_empty() {
                return Ok(None);
            }
            verify(&mut f, data, i)?;
            rows = rows.checked_add(g.num_rows()).ok_or(INVALID)?;
            indices.push(i);
        }
    }
    Ok(Some((reader.with_row_groups(indices), rows)))
}
