// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

//! Reference Store & Forward for a collector. The historian never opens this directory.
//! Use one owner per dedicated local directory, with a pre-provisioned parent.
use crate::{
    Batch, Error, Receipt,
    filesystem::{create_private_directory, sync_directory},
};
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    fs::{self, File, TryLockError},
    io::{Read, Write},
    path::{Path, PathBuf, absolute},
};

const MARKER: &str = "sender-v1.lock";
const MAGIC: &[u8] = b"RH-SENDER-01";
const MAX_FILES: usize = 4096;
const MAX_FILE: u64 = 8 * 1024 * 1024 + 32;

pub struct Outbox {
    root: PathBuf,
    ready: VecDeque<(u64, u64)>,
    interrupted: usize,
    last: u64,
    used: u64,
    limit: u64,
    owner: File,
}

impl Drop for Outbox {
    fn drop(&mut self) {
        // Closing one descriptor may leave the lock held by a forked child until exec.
        // No caller can enqueue or forward through this owner once Drop starts.
        let _ = self.owner.unlock();
    }
}

impl Outbox {
    pub fn create(directory: &Path, limit: u64) -> Result<Self, Error> {
        let root = absolute(directory)?;
        create_private_directory(&root)?;
        let mut marker = File::create_new(root.join(MARKER))?;
        marker.write_all(MAGIC)?;
        marker.sync_all()?;
        sync_directory(&root)?;
        sync_directory(
            root.parent()
                .ok_or(Error::Invalid("outbox needs a parent"))?,
        )?;
        Self::open(&root, limit)
    }

    pub fn open(directory: &Path, limit: u64) -> Result<Self, Error> {
        let root = absolute(directory)?;
        if !fs::symlink_metadata(&root)?.is_dir()
            || !fs::symlink_metadata(root.join(MARKER))?.is_file()
        {
            return Err(Error::Integrity("invalid outbox root"));
        }
        let mut owner = File::options()
            .read(true)
            .write(true)
            .open(root.join(MARKER))?;
        owner.try_lock().map_err(|e| match e {
            TryLockError::WouldBlock => Error::Locked,
            TryLockError::Error(e) => e.into(),
        })?;
        let mut header = [0; 12];
        owner.read_exact(&mut header)?;
        if header != MAGIC || owner.metadata()?.len() != MAGIC.len() as u64 {
            return Err(Error::Integrity("unknown outbox version"));
        }
        let mut queue = Self {
            root,
            ready: VecDeque::new(),
            interrupted: 0,
            last: 0,
            used: 0,
            limit,
            owner,
        };
        for entry in fs::read_dir(&queue.root)? {
            let entry = entry?;
            let name = entry.file_name();
            if name == MARKER {
                continue;
            }
            let name = name
                .to_str()
                .ok_or(Error::Integrity("invalid outbox name"))?;
            let (id, kind) = name
                .split_once('.')
                .ok_or(Error::Integrity("invalid outbox entry"))?;
            let n = id
                .parse::<u64>()
                .map_err(|_| Error::Integrity("invalid outbox sequence"))?;
            if !entry.file_type()?.is_file() || n == 0 || id != format!("{n:020}") {
                return Err(Error::Integrity("invalid outbox file"));
            }
            let size = entry.metadata()?.len();
            queue.reserve(size)?;
            queue.last = queue.last.max(n);
            queue.used += size;
            match kind {
                "pending" => {
                    queue.load(n, size)?;
                    queue.ready.push_back((n, size));
                }
                // Never promote unconfirmed partial writes or delete unknown bytes.
                "partial" => queue.interrupted += 1,
                _ => return Err(Error::Integrity("unexpected outbox file")),
            }
        }
        queue.ready.make_contiguous().sort_unstable();
        Ok(queue)
    }

    pub fn pending(&self) -> usize {
        self.ready.len()
    }
    pub fn interrupted(&self) -> usize {
        self.interrupted
    }
    pub fn occupied_bytes(&self) -> u64 {
        self.used
    }

    fn reserve(&self, size: u64) -> Result<(), Error> {
        if self.ready.len() + self.interrupted >= MAX_FILES
            || size > MAX_FILE
            || size > self.limit - self.used
        {
            return Err(Error::Capacity("collector queue full"));
        }
        Ok(())
    }

    fn load(&self, id: u64, size: u64) -> Result<Batch, Error> {
        let path = self.root.join(format!("{id:020}.pending"));
        if !fs::symlink_metadata(&path)?.is_file() || !(33..=MAX_FILE).contains(&size) {
            return Err(Error::Integrity("invalid pending file"));
        }
        let mut bytes = Vec::new();
        File::open(path)?.take(size + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 != size || Sha256::digest(&bytes[32..])[..] != bytes[..32] {
            return Err(Error::Integrity(
                "pending payload length or checksum changed",
            ));
        }
        let batch: Batch = serde_json::from_slice(&bytes[32..])
            .map_err(|_| Error::Integrity("invalid pending batch"))?;
        batch.validate()?;
        Ok(batch)
    }

    /// Call before first transmission. The client owns a sample until this succeeds.
    pub fn enqueue(&mut self, batch: &Batch) -> Result<(), Error> {
        batch.validate()?;
        let data =
            serde_json::to_vec(batch).map_err(|_| Error::Invalid("unencodable pending batch"))?;
        let size = data.len() as u64 + 32;
        self.reserve(size)?;
        let id = self
            .last
            .checked_add(1)
            .ok_or(Error::Capacity("outbox sequence exhausted"))?;
        let partial = self.root.join(format!("{id:020}.partial"));
        let dest = self.root.join(format!("{id:020}.pending"));
        if dest.try_exists()? {
            return Err(Error::Integrity("outbox sequence collision"));
        }
        let mut file = File::create_new(&partial)?;
        self.last = id;
        self.used += size;
        self.interrupted += 1;
        file.write_all(&Sha256::digest(&data))?;
        file.write_all(&data)?;
        file.sync_all()?;
        drop(file);
        #[cfg(test)]
        crate::recovery_tests::checkpoint("outbox_staged");
        fs::rename(partial, dest)?;
        self.ready.push_back((id, size));
        self.interrupted -= 1;
        sync_directory(&self.root)?;
        #[cfg(test)]
        crate::recovery_tests::checkpoint("outbox_published");
        Ok(())
    }

    /// Send the oldest ORIGINAL using a trusted POST /v2/ingest adapter.
    /// Require mTLS, a bounded response, no redirects and a deadline. An
    /// HTTP error, partial body or unconfirmed receipt keeps the head queued.
    pub fn forward_v2(
        &mut self,
        post: impl FnOnce(&[u8]) -> Result<(u16, Vec<u8>), Error>,
    ) -> Result<bool, Error> {
        use crate::ingest_v2::{MAX_JSON_BYTES, WriteRequest, WriteResponse};
        self.forward_one(|batch| {
            let payload = serde_json::to_vec(&WriteRequest::from(batch))
                .map_err(|_| Error::Invalid("unencodable collector payload"))?;
            if payload.len() > MAX_JSON_BYTES {
                return Err(Error::Capacity("collector request exceeds HTTPS limit"));
            }
            let (status, body) = post(&payload)?;
            if status != 200 {
                return Err(Error::DeliveryStatus(status));
            }
            if body.len() > MAX_JSON_BYTES {
                return Err(Error::Capacity("collector response exceeds HTTPS limit"));
            }
            let reply: WriteResponse = serde_json::from_slice(&body)
                .map_err(|_| Error::Invalid("invalid v2 collector response"))?;
            Ok(reply.receipts.into_iter().map(Into::into).collect())
        })
    }

    /// Adapter must authenticate the endpoint and bind the reply to this exact request.
    /// On any uncertain delivery or expiry, leave the head queued for explicit handling.
    pub fn forward_one(
        &mut self,
        send: impl FnOnce(Batch) -> Result<Vec<Receipt>, Error>,
    ) -> Result<bool, Error> {
        let Some(&(id, size)) = self.ready.front() else {
            return Ok(false);
        };
        let batch = self.load(id, size)?;
        let labels: Vec<_> = batch
            .events
            .iter()
            .map(|event| event.event_id.clone())
            .collect();
        let reply = send(batch)?;
        if reply.len() != labels.len()
            || reply.iter().zip(labels).any(|(r, label)| {
                !crate::domain::identifier(&r.event_id, 128)
                    || r.position.sequence <= 0
                    || r.position.row >= crate::MAX_BATCH_ROWS as u32
                    || (!r.replayed && r.event_id != label)
            })
        {
            return Err(Error::Invalid(
                "missing or inconsistent delivery confirmation",
            ));
        }
        fs::remove_file(self.root.join(format!("{id:020}.pending")))?;
        self.ready.pop_front();
        self.used -= size;
        sync_directory(&self.root)?;
        Ok(true)
    }
}

#[cfg(all(test, target_os = "linux"))]
#[test]
fn sender_releases_ownership_even_with_a_duplicate_descriptor() {
    let lab = tempfile::tempdir().unwrap();
    let root = lab.path().join("collector");
    let sender = Outbox::create(&root, 8192).unwrap();
    // Model a descriptor inherited between fork and exec by an unrelated child.
    let inherited = sender.owner.try_clone().unwrap();
    assert!(matches!(Outbox::open(&root, 8192), Err(Error::Locked)));
    drop(sender);
    let next = Outbox::open(&root, 8192).unwrap();
    drop(inherited);
    assert!(matches!(Outbox::open(&root, 8192), Err(Error::Locked)));
    drop(next);
    Outbox::open(&root, 8192).unwrap();
}
