// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use std::{fs, io, path::Path};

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
