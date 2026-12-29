// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{
    fs::File,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use crate::Error;

const MAX_SNAPSHOTS: usize = 4;

/// Keeps the store exclusively owned while a writer, reader or file worker can use it.
pub(crate) struct StoreLifetime {
    lock: File,
    readers: AtomicUsize,
    maintenance: AtomicBool,
}

impl StoreLifetime {
    pub(crate) fn new(lock: File) -> Self {
        Self {
            lock,
            readers: AtomicUsize::new(0),
            maintenance: AtomicBool::new(false),
        }
    }

    pub(crate) fn pin(owner: &Arc<Self>) -> Result<ReadPin, Error> {
        owner
            .readers
            .try_update(Ordering::AcqRel, Ordering::Acquire, |count| {
                (count < MAX_SNAPSHOTS).then_some(count + 1)
            })
            .map_err(|_| Error::Capacity("too many active query snapshots"))?;
        Ok(ReadPin(Arc::clone(owner)))
    }

    pub(crate) fn begin_maintenance(owner: &Arc<Self>) -> Result<Maintenance, Error> {
        owner
            .maintenance
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map_err(|_| Error::Busy)?;
        Ok(Maintenance(Arc::clone(owner)))
    }

    pub(crate) fn has_readers(&self) -> bool {
        self.readers.load(Ordering::Acquire) != 0
    }
}

impl Drop for StoreLifetime {
    fn drop(&mut self) {
        // A forked process can briefly hold a duplicate file description until exec.
        // Unlock only when the writer and every reader and maintenance pin have closed.
        let _ = self.lock.unlock();
    }
}

pub(crate) struct ReadPin(Arc<StoreLifetime>);

impl Drop for ReadPin {
    fn drop(&mut self) {
        self.0.readers.fetch_sub(1, Ordering::Release);
    }
}

pub(crate) struct Maintenance(Arc<StoreLifetime>);

impl Maintenance {
    pub(crate) fn belongs_to(&self, owner: &Arc<StoreLifetime>) -> bool {
        Arc::ptr_eq(&self.0, owner)
    }
}

impl Drop for Maintenance {
    fn drop(&mut self) {
        self.0.maintenance.store(false, Ordering::Release);
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::fs::{File, TryLockError};

    use super::{Arc, StoreLifetime};

    #[test]
    fn releases_ownership_when_the_last_store_pin_drops_with_a_duplicate_descriptor() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("writer.lock");
        let file = File::create_new(&path).unwrap();
        file.try_lock().unwrap();
        let duplicate = file.try_clone().unwrap();
        let owner = Arc::new(StoreLifetime::new(file));
        let reader = StoreLifetime::pin(&owner).unwrap();
        drop(owner);

        let contender = File::open(path).unwrap();
        assert!(matches!(
            contender.try_lock(),
            Err(TryLockError::WouldBlock)
        ));
        drop(reader);
        contender.try_lock().unwrap();
        drop(duplicate);
    }
}
