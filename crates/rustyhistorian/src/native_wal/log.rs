// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::VecDeque,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

use sha2::{Digest, Sha256};

use crate::{Error, Measurement, filesystem, profile};

use super::codec;

const HEADER_BYTES: u64 = 48;
const WITNESS_BYTES: u64 = 56;
const FRAME_OVERHEAD: u64 = 40;
const SEGMENT_MAGIC: &[u8; 8] = b"RHWAL002";
const WITNESS_MAGIC: &[u8; 8] = b"RHIDX002";
const FRAME_MAGIC: &[u8; 4] = b"RHW2";
const WITNESS_FILE: &str = "commits.rhi";
const WITNESS_PENDING: &str = "commits.rhi.next";
const MAX_SEGMENTS: u64 = 4096;

#[derive(Clone, Copy, PartialEq, Eq)]
struct Frontier {
    segment: u64,
    end: u64,
    sequence: i64,
}

impl Frontier {
    fn new(segment: u64, sequence: i64) -> Self {
        Self {
            segment,
            end: HEADER_BYTES,
            sequence,
        }
    }

    fn record(self) -> [u8; WITNESS_BYTES as usize] {
        let mut bytes = [0; WITNESS_BYTES as usize];
        bytes[..8].copy_from_slice(&self.segment.to_le_bytes());
        bytes[8..16].copy_from_slice(&self.end.to_le_bytes());
        bytes[16..24].copy_from_slice(&self.sequence.to_le_bytes());
        let digest = Sha256::digest(&bytes[..24]);
        bytes[24..].copy_from_slice(&digest);
        bytes
    }

    fn decode(bytes: &[u8; WITNESS_BYTES as usize]) -> Result<Self, Error> {
        if Sha256::digest(&bytes[..24]).as_slice() != &bytes[24..] {
            return Err(Error::Integrity("invalid WAL commit witness checksum"));
        }
        Ok(Self {
            segment: u64::from_le_bytes(bytes[..8].try_into().expect("fixed witness layout")),
            end: u64::from_le_bytes(bytes[8..16].try_into().expect("fixed witness layout")),
            sequence: i64::from_le_bytes(bytes[16..24].try_into().expect("fixed witness layout")),
        })
    }
}

pub(super) struct Log {
    root: PathBuf,
    segment: File,
    witness: File,
    frontier: Frontier,
    // Frontier and byte offset immediately following its witness record.
    sealed: VecDeque<(Frontier, u64)>,
    detached: Option<(Frontier, u64)>,
    witness_len: u64,
    bytes: u64,
    byte_limit: u64,
    segment_target: u64,
    buffer: Vec<u8>,
    unavailable: bool,
}

impl Log {
    pub(super) fn create(root: &Path, byte_limit: u64, segment_target: u64) -> Result<Self, Error> {
        if byte_limit < 2 * HEADER_BYTES {
            return Err(Error::Capacity("native WAL byte limit"));
        }
        filesystem::create_private_directory(root)?;
        let witness = create_file(&root.join(WITNESS_FILE), WITNESS_MAGIC, 0)?;
        let segment = create_file(&root.join(segment_name(1)), SEGMENT_MAGIC, 1)?;
        filesystem::sync_directory(root)?;
        filesystem::sync_directory(
            root.parent()
                .ok_or(Error::Invalid("native WAL path has no parent"))?,
        )?;
        Ok(Self {
            root: root.into(),
            segment,
            witness,
            frontier: Frontier::new(1, 0),
            sealed: VecDeque::new(),
            detached: None,
            witness_len: HEADER_BYTES,
            bytes: 2 * HEADER_BYTES,
            byte_limit,
            segment_target,
            buffer: Vec::new(),
            unavailable: false,
        })
    }

    pub(super) fn open(
        root: &Path,
        byte_limit: u64,
        segment_target: u64,
        base: i64,
        persisted: i64,
        mut recover: impl FnMut(Vec<Measurement>) -> Result<(), Error>,
    ) -> Result<Self, Error> {
        let _replay = profile::span("native_wal_replay");
        let mut witness = open_regular(&root.join(WITNESS_FILE))?;
        let mut head = [0; HEADER_BYTES as usize];
        witness.read_exact(&mut head).map_err(|error| {
            if error.kind() == std::io::ErrorKind::UnexpectedEof {
                Error::Integrity("incomplete WAL witness header")
            } else {
                error.into()
            }
        })?;
        let anchor = u64::from_le_bytes(head[8..16].try_into().expect("header field"));
        if head != header(WITNESS_MAGIC, anchor) {
            return Err(Error::Integrity("invalid WAL witness header"));
        }
        let witness_len = witness.metadata()?.len();
        let (first, segments, bytes) = inventory(root, witness_len, byte_limit)?;
        let complete_records = (witness_len - HEADER_BYTES) / WITNESS_BYTES;
        let partial_bytes = (witness_len - HEADER_BYTES) % WITNESS_BYTES;
        if anchor >= first || (anchor != 0 && complete_records == 0) {
            return Err(Error::Integrity("invalid WAL witness anchor"));
        }
        let mut detached = None;
        let mut frontier = Frontier::new(anchor.max(1), base);
        let mut sealed = VecDeque::new();
        let mut segment = open_segment(root, first, complete_records == 0 || first > 1)?;
        for i in 0..complete_records {
            let offset = HEADER_BYTES + i * WITNESS_BYTES;
            let mut record = [0; WITNESS_BYTES as usize];
            witness.read_exact(&mut record)?;
            let mark = Frontier::decode(&record)?;
            if mark.segment == frontier.segment + 1 && mark.segment <= segments {
                if frontier.end == HEADER_BYTES {
                    return Err(Error::Integrity("empty sealed WAL segment"));
                }
                if frontier.segment >= first {
                    if segment.metadata()?.len() != frontier.end {
                        return Err(Error::Integrity("unexpected tail before WAL rotation"));
                    }
                    sealed.push_back((frontier, offset));
                    segment = open_segment(root, mark.segment, false)?;
                }
                frontier = Frontier::new(mark.segment, frontier.sequence);
            }
            if mark.segment < first {
                if mark.segment != frontier.segment
                    || mark.end <= frontier.end
                    || mark.sequence <= frontier.sequence
                    || mark.sequence > persisted
                {
                    return Err(Error::Integrity("missing unarchived native WAL segment"));
                }
                detached = Some((mark, offset + WITNESS_BYTES));
                frontier = mark;
                continue;
            }
            if mark.segment != frontier.segment
                || mark.end <= frontier.end
                || mark.end > segment.metadata()?.len()
                || mark.sequence <= frontier.sequence
            {
                return Err(Error::Integrity("invalid WAL commit witness frontier"));
            }
            if mark.sequence <= persisted {
                verify_frame(&mut segment, frontier, mark.end - frontier.end)?
                    .ok_or(Error::Integrity("covered WAL frame is incomplete"))?;
                frontier = mark;
                continue;
            }
            let mut rows = read_frame(&mut segment, frontier, mark.end - frontier.end)?
                .ok_or(Error::Integrity("committed WAL frame is incomplete"))?;
            if rows.last().map(|row| row.position.sequence) != Some(mark.sequence) {
                return Err(Error::Integrity(
                    "WAL frame differs from its commit witness",
                ));
            }
            rows.retain(|r| r.position.sequence > persisted);
            recover(rows)?;
            frontier = mark;
        }
        if frontier.sequence < persisted {
            return Err(Error::Integrity(
                "native checkpoint exceeds witnessed journal",
            ));
        }
        if segments > frontier.segment {
            if segments != frontier.segment + 1
                || (frontier.segment >= first && segment.metadata()?.len() != frontier.end)
                || frontier.end == HEADER_BYTES
            {
                return Err(Error::Integrity("unexpected uncommitted WAL segments"));
            }
            if frontier.segment >= first {
                sealed.push_back((frontier, HEADER_BYTES + complete_records * WITNESS_BYTES));
            }
            segment = open_segment(root, segments, true)?;
            frontier = Frontier::new(segments, frontier.sequence);
        }

        let tail = segment.metadata()?.len() - frontier.end;
        let mut added_witness = 0;
        if tail != 0 {
            if let Some(rows) = read_frame(&mut segment, frontier, tail)? {
                let sequence = rows
                    .last()
                    .expect("verified nonempty frame")
                    .position
                    .sequence;
                let mark = Frontier {
                    end: frontier.end + tail,
                    sequence,
                    ..frontier
                };
                let record = mark.record();
                let mut partial = vec![0; partial_bytes as usize];
                witness.read_exact(&mut partial)?;
                if !record.starts_with(&partial) {
                    return Err(Error::Integrity(
                        "partial WAL witness differs from complete frame",
                    ));
                }
                added_witness = WITNESS_BYTES - partial_bytes;
                if bytes + added_witness > byte_limit {
                    return Err(Error::Capacity("native WAL byte limit during recovery"));
                }
                recover(rows)?;
                segment.sync_all()?;
                witness.write_all(&record[partial.len()..])?;
                frontier = mark;
            } else if partial_bytes == 0 {
                segment.set_len(frontier.end)?;
                segment.sync_all()?;
            } else {
                return Err(Error::Integrity(
                    "incomplete WAL frame has a partial commit witness",
                ));
            }
        } else if partial_bytes != 0 {
            return Err(Error::Integrity("partial WAL commit witness has no frame"));
        }

        // A complete last record can be visible after a crash between write_all
        // and sync_all. Its segment was synchronized before the witness write.
        // Re-establish the witness boundary before exposing any recovered receipt.
        #[cfg(test)]
        crate::recovery_tests::io_fault(
            "native_recovery_witness_error",
            std::io::ErrorKind::Other,
        )?;
        witness.sync_all()?;
        let (_, segments, bytes) = inventory(root, witness_len + added_witness, byte_limit)?;
        debug_assert_eq!(segments, frontier.segment);
        segment.seek(SeekFrom::Start(frontier.end))?;
        witness.seek(SeekFrom::End(0))?;
        // Never consult staging bytes for recovery. Only remove the reserved
        // temporary file after validating the authoritative witness and data.
        let pending = root.join(WITNESS_PENDING);
        match fs::symlink_metadata(&pending) {
            Ok(meta) if meta.is_file() => {
                fs::remove_file(pending)?;
                filesystem::sync_directory(root)?;
            }
            Ok(_) => return Err(Error::Integrity("invalid WAL witness staging path")),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
        Ok(Self {
            root: root.into(),
            segment,
            witness,
            frontier,
            sealed,
            detached,
            witness_len: witness_len + added_witness,
            bytes,
            byte_limit,
            segment_target,
            buffer: Vec::new(),
            unavailable: false,
        })
    }

    pub(super) fn reclaim(&mut self, persisted: i64) -> Result<(), Error> {
        self.check_writer()?;
        // A quiet stream must also release fully checkpointed payloads. Publish the
        // empty successor before unlinking, including when no further write arrives.
        if self.bytes + HEADER_BYTES <= self.byte_limit
            && self.frontier.sequence == persisted
            && self.frontier.end > HEADER_BYTES
            && self.can_rotate()
        {
            self.unavailable = true;
            self.rotate()?;
            self.bytes += HEADER_BYTES;
            self.unavailable = false;
        }
        while let Some((mark, offset)) = self
            .sealed
            .front()
            .copied()
            .filter(|(f, _)| f.sequence <= persisted)
        {
            #[cfg(test)]
            crate::recovery_tests::checkpoint("before_wal_unlink");
            self.unavailable = true;
            fs::remove_file(self.root.join(segment_name(mark.segment)))?;
            self.detached = Some((mark, offset));
            self.sealed.pop_front();
            self.bytes -= mark.end;
            #[cfg(test)]
            crate::recovery_tests::checkpoint("after_wal_unlink");
            filesystem::sync_directory(&self.root)?;
            self.unavailable = false;
        }
        self.unavailable = true;
        self.trim_witness(persisted)?;
        self.unavailable = false;
        Ok(())
    }

    // Each removed segment has been covered by a FULL catalogue commit.
    // Keep its last frontier as a replay anchor and copy every later mark
    // byte-for-byte. Never rewrite a live witness in place.
    fn trim_witness(&mut self, persisted: i64) -> Result<(), Error> {
        let Some((anchor, offset)) = self.detached else {
            return Ok(());
        };
        let saved = offset - HEADER_BYTES - WITNESS_BYTES;
        let retained = self.witness_len - offset;
        // Bound copying while busy. A quiet fully archived stream always settles.
        if saved == 0 || saved < retained {
            return Ok(());
        }
        let first = self
            .sealed
            .front()
            .map_or(self.frontier.segment, |s| s.0.segment);
        if anchor.sequence > persisted
            || anchor.segment + 1 != first
            || self.witness.metadata()?.len() != self.witness_len
        {
            return Err(Error::Integrity("WAL reclamation frontier changed"));
        }
        let _timer = profile::span("native_witness_reclaim");
        let candidate = self.root.join(WITNESS_PENDING);
        let mut next = OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(&candidate)?;
        let head = header(WITNESS_MAGIC, anchor.segment);
        let mut expected = Sha256::new();
        expected.update(head);
        next.write_all(&head)?;
        #[cfg(test)]
        {
            crate::recovery_tests::checkpoint("witness_staged_header");
            crate::recovery_tests::io_fault("witness_stage_full", std::io::ErrorKind::StorageFull)?;
        }
        self.witness.seek(SeekFrom::Start(offset - WITNESS_BYTES))?;
        let mut remaining = retained + WITNESS_BYTES;
        let mut buffer = vec![0u8; 512 * WITNESS_BYTES as usize];
        let mut previous: Option<Frontier> = None;
        while remaining != 0 {
            let size = remaining.min(buffer.len() as u64) as usize;
            let block = &mut buffer[..size];
            self.witness.read_exact(block)?;
            for record in block.as_chunks::<{ WITNESS_BYTES as usize }>().0 {
                let mark = Frontier::decode(record)?;
                let valid = match previous {
                    None => mark == anchor,
                    Some(prev) => {
                        mark.sequence > prev.sequence
                            && (mark.segment == prev.segment && mark.end > prev.end
                                || mark.segment == prev.segment + 1 && mark.end > HEADER_BYTES)
                    }
                };
                if !valid {
                    return Err(Error::Integrity("inconsistent witness during reclamation"));
                }
                previous = Some(mark);
            }
            next.write_all(block)?;
            expected.update(block);
            remaining -= size as u64;
        }
        let last = self.sealed.back().map_or(anchor, |s| s.0);
        let last = if self.frontier.end == HEADER_BYTES {
            last
        } else {
            self.frontier
        };
        if previous != Some(last) {
            return Err(Error::Integrity(
                "witness suffix differs from writer frontier",
            ));
        }
        #[cfg(test)]
        crate::recovery_tests::io_fault("witness_stage_sync", std::io::ErrorKind::Other)?;
        next.sync_all()?;
        next.rewind()?;
        let mut actual = Sha256::new();
        loop {
            let n = next.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            actual.update(&buffer[..n]);
        }
        if next.metadata()?.len() != self.witness_len - saved
            || actual.finalize() != expected.finalize()
        {
            return Err(Error::Integrity("staged WAL witness verification failed"));
        }
        #[cfg(test)]
        crate::recovery_tests::checkpoint("witness_before_replace");
        // Close the destination handle before replacement on Windows. A
        // failure leaves the writer fenced until open resolves the pathname.
        self.witness = next;
        fs::rename(candidate, self.root.join(WITNESS_FILE))?;
        #[cfg(test)]
        {
            crate::recovery_tests::checkpoint("witness_after_replace");
            crate::recovery_tests::io_fault("witness_directory_sync", std::io::ErrorKind::Other)?;
        }
        filesystem::sync_directory(&self.root)?;
        self.witness_len -= saved;
        self.bytes -= saved;
        self.detached = None;
        for (_, end) in &mut self.sealed {
            *end -= saved;
        }
        Ok(())
    }

    pub(super) fn append(&mut self, rows: &[Measurement]) -> Result<(), Error> {
        self.check_writer()?;
        let Some(last) = rows.last() else {
            return Ok(());
        };
        let mut buffer = std::mem::take(&mut self.buffer);
        buffer.clear();
        {
            let _encode = profile::span("native_wal_encode");
            buffer.extend_from_slice(FRAME_MAGIC);
            buffer.extend_from_slice(&[0; 4]);
            codec::encode(rows, &mut buffer);
            let payload_bytes = buffer.len() - 8;
            if payload_bytes > codec::MAX_PAYLOAD {
                self.buffer = buffer;
                return Err(Error::Capacity("native WAL frame payload"));
            }
            buffer[4..8].copy_from_slice(&(payload_bytes as u32).to_le_bytes());
            let digest = Sha256::digest(&buffer);
            buffer.extend_from_slice(&digest);
        }
        let result = self.commit_frame(&buffer, last.position.sequence);
        self.buffer = buffer;
        result
    }

    pub(super) fn check_writer(&self) -> Result<(), Error> {
        if self.unavailable {
            return Err(Error::Integrity(
                "native WAL writer requires recovery after failed persistence",
            ));
        }
        Ok(())
    }

    pub(super) fn range(&self) -> (u64, u64, u64) {
        (
            self.sealed
                .front()
                .map_or(self.frontier.segment, |(f, _)| f.segment),
            self.frontier.segment,
            self.bytes,
        )
    }

    pub(super) fn stats(&self) -> (i64, u64, u64) {
        (
            self.frontier.sequence,
            self.bytes,
            self.sealed.len() as u64 + 1,
        )
    }

    fn can_rotate(&self) -> bool {
        self.sealed.len() as u64 + 1 < MAX_SEGMENTS && self.frontier.segment < i64::MAX as u64
    }

    fn rotate(&mut self) -> Result<(), Error> {
        let next = Frontier::new(self.frontier.segment + 1, self.frontier.sequence);
        let file = create_file(
            &self.root.join(segment_name(next.segment)),
            SEGMENT_MAGIC,
            next.segment,
        )?;
        filesystem::sync_directory(&self.root)?;
        self.sealed.push_back((self.frontier, self.witness_len));
        self.segment = file;
        self.frontier = next;
        #[cfg(test)]
        crate::recovery_tests::checkpoint("native_after_rotation");
        Ok(())
    }

    fn commit_frame(&mut self, frame: &[u8], sequence: i64) -> Result<(), Error> {
        let frame_bytes = frame.len() as u64;
        let rotate = self.frontier.end > HEADER_BYTES
            && self.frontier.end + frame_bytes > self.segment_target;
        let added = frame_bytes + WITNESS_BYTES + u64::from(rotate) * HEADER_BYTES;
        if self.bytes + added + HEADER_BYTES > self.byte_limit || (rotate && !self.can_rotate()) {
            return Err(Error::Capacity("native WAL storage limit"));
        }
        // A preflight refusal performs no mutation. Exact replays never append.
        #[cfg(test)]
        crate::recovery_tests::io_fault("native_space_reserve", std::io::ErrorKind::StorageFull)?;
        crate::filesystem::require_space(&self.root, added)?;
        // Any physical failure after this point can leave an ambiguous tail.
        // Reopening must resolve it before another write.
        self.unavailable = true;
        if rotate {
            self.rotate()?;
        }
        let mut frontier = self.frontier;
        {
            let _append = profile::span("native_wal_append");
            self.segment.write_all(frame)?;
        }
        {
            let _sync = profile::span("native_wal_data_sync");
            #[cfg(test)]
            crate::recovery_tests::io_fault("native_wal_error", std::io::ErrorKind::Other)?;
            #[cfg(test)]
            crate::recovery_tests::io_fault(
                "native_wal_disk_full",
                std::io::ErrorKind::StorageFull,
            )?;
            self.segment.sync_all()?;
        }
        #[cfg(test)]
        crate::recovery_tests::checkpoint("native_after_data_sync");
        frontier.end += frame_bytes;
        frontier.sequence = sequence;
        {
            let _sync = profile::span("native_wal_witness_sync");
            self.witness.write_all(&frontier.record())?;
            #[cfg(test)]
            {
                crate::recovery_tests::checkpoint("native_before_witness_sync");
                crate::recovery_tests::io_fault("native_witness_error", std::io::ErrorKind::Other)?;
            }
            self.witness.sync_all()?;
        }
        #[cfg(test)]
        crate::recovery_tests::checkpoint("native_after_witness_sync");
        self.frontier = frontier;
        self.bytes += added;
        self.witness_len += WITNESS_BYTES;
        self.unavailable = false;
        Ok(())
    }
}

fn header(magic: &[u8; 8], id: u64) -> [u8; HEADER_BYTES as usize] {
    let mut result = [0; HEADER_BYTES as usize];
    result[..8].copy_from_slice(magic);
    result[8..16].copy_from_slice(&id.to_le_bytes());
    let digest = Sha256::digest(&result[..16]);
    result[16..].copy_from_slice(&digest);
    result
}

fn create_file(path: &Path, magic: &[u8; 8], id: u64) -> Result<File, Error> {
    let mut file = OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(&header(magic, id))?;
    file.sync_all()?;
    Ok(file)
}

fn open_regular(path: &Path) -> Result<File, Error> {
    match fs::symlink_metadata(path) {
        Ok(kind) if kind.is_file() => Ok(OpenOptions::new().read(true).write(true).open(path)?),
        Ok(_) => Err(Error::Integrity("WAL file is not a regular file")),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            Err(Error::Integrity("a WAL file is missing"))
        }
        Err(error) => Err(error.into()),
    }
}

fn check_header(file: &mut File, magic: &[u8; 8], id: u64, repair_new: bool) -> Result<(), Error> {
    let expected = header(magic, id);
    let length = file.metadata()?.len().min(HEADER_BYTES) as usize;
    let mut actual = [0; HEADER_BYTES as usize];
    file.read_exact(&mut actual[..length])?;
    if expected[..length] != actual[..length] || (!repair_new && length < HEADER_BYTES as usize) {
        return Err(Error::Integrity("invalid or unsupported native WAL header"));
    }
    if length < HEADER_BYTES as usize {
        file.write_all(&expected[length..])?;
        file.sync_all()?;
    }
    Ok(())
}

fn open_segment(root: &Path, id: u64, repair_new: bool) -> Result<File, Error> {
    let mut file = open_regular(&root.join(segment_name(id)))?;
    check_header(&mut file, SEGMENT_MAGIC, id, repair_new)?;
    Ok(file)
}

fn segment_name(id: u64) -> String {
    format!("{id:020}.rhw")
}

fn inventory(root: &Path, witness_bytes: u64, limit: u64) -> Result<(u64, u64, u64), Error> {
    let mut ids = Vec::new();
    let mut bytes = witness_bytes;
    for entry in fs::read_dir(root)? {
        let entry = entry?;
        let path = entry.path();
        if path.extension().is_none_or(|extension| extension != "rhw") {
            continue;
        }
        let id = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .and_then(|stem| stem.parse::<u64>().ok())
            .filter(|&id| id > 0 && id <= i64::MAX as u64)
            .ok_or(Error::Integrity("invalid WAL segment name"))?;
        if entry.file_name() != segment_name(id).as_str() || !entry.file_type()?.is_file() {
            return Err(Error::Integrity("invalid WAL segment entry"));
        }
        ids.push(id);
        bytes = bytes
            .checked_add(entry.metadata()?.len())
            .ok_or(Error::Capacity("native WAL byte limit"))?;
        if bytes > limit || ids.len() as u64 > MAX_SEGMENTS {
            return Err(Error::Capacity("native WAL storage limit"));
        }
    }
    ids.sort_unstable();
    if ids.is_empty()
        || ids
            .iter()
            .enumerate()
            .any(|(index, id)| *id != index as u64 + ids[0])
    {
        return Err(Error::Integrity("WAL segment sequence is not contiguous"));
    }
    Ok((ids[0], *ids.last().expect("nonempty inventory"), bytes))
}

fn read_frame(
    file: &mut File,
    frontier: Frontier,
    available: u64,
) -> Result<Option<Vec<Measurement>>, Error> {
    let Some(payload) = verify_frame(file, frontier, available)? else {
        return Ok(None);
    };
    let _time = profile::span("native_recovery_decode");
    Ok(Some(codec::decode(&payload, frontier.sequence)?))
}

fn verify_frame(
    file: &mut File,
    frontier: Frontier,
    available: u64,
) -> Result<Option<Vec<u8>>, Error> {
    let _time = profile::span("native_recovery_frame_verify");
    file.seek(SeekFrom::Start(frontier.end))?;
    let mut prefix = [0; 8];
    let length = available.min(8) as usize;
    file.read_exact(&mut prefix[..length])?;
    let magic_bytes = length.min(4);
    if prefix[..magic_bytes] != FRAME_MAGIC[..magic_bytes] {
        return Err(Error::Integrity("invalid native WAL frame magic"));
    }
    if length < 8 {
        return Ok(None);
    }
    let payload_length =
        u32::from_le_bytes(prefix[4..].try_into().expect("four-byte payload length")) as usize;
    if !(4..=codec::MAX_PAYLOAD).contains(&payload_length) {
        return Err(Error::Integrity("invalid native WAL frame length"));
    }
    let size = payload_length as u64 + FRAME_OVERHEAD;
    if available < size {
        return Ok(None);
    }
    if available != size {
        return Err(Error::Integrity(
            "unexpected bytes outside the native WAL frame",
        ));
    }
    let mut payload = vec![0; payload_length];
    file.read_exact(&mut payload)?;
    let mut expected = [0; 32];
    file.read_exact(&mut expected)?;
    let mut digest = Sha256::new();
    digest.update(prefix);
    digest.update(&payload);
    if digest.finalize().as_slice() != expected {
        return Err(Error::Integrity("native WAL frame checksum differs"));
    }
    Ok(Some(payload))
}
