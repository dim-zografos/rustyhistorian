// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

#![forbid(unsafe_code)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod client;
mod settings;
mod tags;
mod views;

#[cfg(test)]
use crate::{client::Profile, settings::period};
use client::Client;
use std::path::Path;

fn main() -> std::process::ExitCode {
    if let Err(message) = run() {
        eprintln!("{message}");
        std::process::ExitCode::FAILURE
    } else {
        std::process::ExitCode::SUCCESS
    }
}

fn run() -> client::Result<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let console = match args.as_slice() {
        [] => app::Console::new(None),
        [flag, file] if flag == "--profile" => app::Console::new(Some(file.clone())),
        [flag, file] if flag == "--probe" => {
            let client = Client::open(Path::new(file))?;
            let result = client.probe()?;
            if client.role == client::Role::Operator {
                settings::Draft::from_status(&result["configuration"])?;
            }
            println!("Local certificate and service verified.");
            return Ok(());
        }
        #[cfg(feature = "screenshots")]
        [flag, file] if flag == "--capture-operator" => app::Console::capture(file)?,
        _ => return Err("Usage: rustyhistorian-admin [--profile FILE | --probe FILE]".into()),
    };
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([1136., 780.])
            .with_min_inner_size([810., 540.])
            .with_icon(eframe::egui::IconData::default()),
        ..Default::default()
    };
    eframe::run_native(
        "RustyHistorian Administration",
        options,
        Box::new(move |cc| {
            views::theme(&cc.egui_ctx);
            Ok(Box::new(console))
        }),
    )
    .map_err(|e| format!("Cannot start the native console. {e}"))
}

#[test]
fn rejects_remote_profiles() {
    assert!(Profile::parse(br#"{"port":8086,"host":"example.org","ca":"a","certificate":"b","key":"c","role":"operator"}"#).is_err());
}

#[test]
fn global_period_has_one_active_unit() {
    assert_eq!(
        period("months", "1").unwrap(),
        serde_json::json!({"retention_months":1,"retention_years":null,"retention_seconds":null})
    );
    assert!(period("years", "0").is_err());
    assert!(period("months", "3601").is_err());
    assert!(period("months", "").is_err());
    assert!(period("years", "10").is_ok());
}
