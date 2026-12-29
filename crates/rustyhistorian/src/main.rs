// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

#![forbid(unsafe_code)]

mod control;
mod https;
mod service;
mod simulator;

use std::{env, ffi::OsStr, io, path::Path, process::ExitCode};

use rustyhistorian::{Engine, Limits};

const USAGE: &str = "Usage: rustyhistorian init <new-state-directory>  (native WAL)\n\
                     \x20      rustyhistorian run <state-directory>\n\
                     \x20      rustyhistorian serve <state-directory> <config.json>\n\
                     \x20      rustyhistorian check-config <config.json>\n\
                     \x20      rustyhistorian backup <state-directory> <new-backup-directory>\n\
                     \x20      rustyhistorian restore <backup-directory> <new-state-directory>\n\
                     \x20      rustyhistorian simulate <seed> <rows>";

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let operation = args.first().and_then(|arg| arg.to_str());
    match (operation, args.get(1..).unwrap_or_default()) {
        (Some("init"), [path]) => {
            Engine::initialize(Path::new(path), Limits::default())?;
        }
        (Some("run"), [path]) => {
            let mut engine = Engine::open(Path::new(path), Limits::default())?;
            control::serve(&mut engine, io::stdin().lock(), io::stdout().lock())?;
        }
        (Some("serve"), [state, config]) => {
            service::foreground(Path::new(state), Path::new(config))?
        }
        (Some("check-config"), [config]) => {
            let summary = https::check_config(Path::new(config))?;
            control::write_line(&mut io::stdout().lock(), &summary)?;
        }
        (Some("backup"), [state, target]) => {
            let engine = Engine::open(Path::new(state), Limits::default())?;
            let report = engine.capture_backup(Path::new(target))?.complete()?;
            control::write_line(&mut io::stdout().lock(), &report)?;
        }
        (Some("restore"), [backup, target]) => {
            let report = Engine::restore(Path::new(backup), Path::new(target), Limits::default())?;
            control::write_line(&mut io::stdout().lock(), &report)?;
        }
        #[cfg(windows)]
        (Some("windows-service"), [_, _]) => service::dispatch()?,
        (Some("simulate"), [seed, rows]) => {
            let seed = decimal(seed)?;
            let rows = decimal(rows)?;
            simulator::generate(seed, rows, io::stdout().lock())?;
        }
        (Some("--help" | "-h"), []) => {
            println!("{USAGE}");
            #[cfg(windows)]
            println!("       rustyhistorian windows-service <state-directory> <config.json>");
        }
        (Some("--version" | "-V"), []) => println!("rustyhistorian {}", env!("CARGO_PKG_VERSION")),
        _ => return Err(USAGE.into()),
    }
    Ok(())
}

fn decimal<T: std::str::FromStr>(input: &OsStr) -> Result<T, io::Error> {
    input
        .to_str()
        .and_then(|input| input.parse().ok())
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "expected a decimal integer"))
}
