// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

fn main() {
    println!("cargo:rerun-if-changed=../assets/brand/mark.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        windows_resource();
    }
}

fn windows_resource() {
    use std::{env, fs, path::PathBuf, process::Command};

    println!("cargo:rerun-if-changed=admin.rc");
    let sdk = PathBuf::from(env::var_os("ProgramFiles(x86)").expect("Windows SDK"))
        .join("Windows Kits/10/bin");
    let compiler = fs::read_dir(sdk)
        .into_iter()
        .flatten()
        .flatten()
        .map(|dir| dir.path().join("x64/rc.exe"))
        .filter(|file| file.is_file())
        .max()
        .unwrap_or_else(|| PathBuf::from("rc.exe"));
    let res = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("admin.res");
    let status = Command::new(compiler)
        .arg("/nologo")
        .arg("/fo")
        .arg(&res)
        .arg("admin.rc")
        .status()
        .expect("Install the Windows SDK resource compiler");
    assert!(status.success(), "Cannot compile Administration resources");
    println!("cargo:rustc-link-arg={}", res.display());
}
