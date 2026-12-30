// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{fs, io, path::Path};

/// Keep room for witness replacement and catalogue recovery. The host benchmark
/// reserve is enforced independently by the workload driver.
pub(crate) const RECOVERY_RESERVE: u64 = 256 << 20;

pub(crate) fn require_space(path: &Path, additional: u64) -> Result<(), crate::Error> {
    let available = fs4::available_space(path)?;
    check_space(available, additional)
}

fn check_space(available: u64, additional: u64) -> Result<(), crate::Error> {
    if available
        .checked_sub(additional)
        .is_some_and(|left| left >= RECOVERY_RESERVE)
    {
        Ok(())
    } else {
        Err(crate::Error::DiskFull)
    }
}

#[test]
fn disk_reserve_is_checked_before_admission_without_overflow() {
    assert!(check_space(RECOVERY_RESERVE + 101, 101).is_ok());
    assert!(matches!(
        check_space(RECOVERY_RESERVE + 100, 101),
        Err(crate::Error::DiskFull)
    ));
    assert!(check_space(u64::MAX, u64::MAX).is_err());
}

pub(crate) fn sync_directory(path: &Path) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    fs::File::open(path)?.sync_all()?;
    #[cfg(not(target_os = "linux"))]
    let _ = path;
    Ok(())
}

pub(crate) fn create_private_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)
    }
    #[cfg(not(unix))]
    fs::create_dir(path)
}
