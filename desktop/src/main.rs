// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

#![forbid(unsafe_code)]
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
#[cfg(feature = "screenshots")]
mod capture;
mod client;
mod recording;
mod settings;
mod style;
mod tags;
mod views;

#[cfg(test)]
use crate::{client::Profile, settings::period};
use client::Client;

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
        [flag] if flag == "--version" => {
            println!("rustyhistorian-admin {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        [] => app::Console::new(
            client::default_profile()
                .filter(|p| !matches!(p.try_exists(), Ok(false)))
                .and_then(|p| p.into_os_string().into_string().ok()),
        ),
        [flag, file] if flag == "--profile" => app::Console::new(Some(file.clone())),
        [flag, ..] if flag == "--probe" && args.len() <= 2 => {
            let path = args
                .get(1)
                .map(std::path::PathBuf::from)
                .or_else(client::default_profile)
                .ok_or("Missing user configuration directory.")?;
            let clients = Client::open(&path)?;
            let client = &clients[0];
            let result = client.probe()?;
            if client.role == client::Role::Operator {
                settings::Draft::from_status(&result["configuration"])?;
                let storage = &result["storage"];
                if storage["backend"] != "native"
                    || storage["native_wal"]["requires_recovery"] != false
                    || storage["low_space"] != false
                {
                    return Err("Native writer unavailable. Check recovery and free space.".into());
                }
            }
            println!("Local certificate and service verified.");
            return Ok(());
        }
        #[cfg(feature = "screenshots")]
        [flag, file] if flag == "--capture-operator" => app::Console::capture(file, "overview")?,
        #[cfg(feature = "screenshots")]
        [flag, file, view] if flag == "--capture" => app::Console::capture(file, view)?,
        _ => return Err("Usage: rustyhistorian-admin [--profile FILE | --probe [FILE]]".into()),
    };
    let options = eframe::NativeOptions {
        #[cfg(windows)]
        wgpu_options: windows_graphics(),
        viewport: eframe::egui::ViewportBuilder::default()
            .with_transparent(true)
            .with_decorations(false)
            .with_inner_size([1180., 730.])
            .with_min_inner_size([934., 530.])
            .with_icon(application_icon()),
        ..Default::default()
    };
    eframe::run_native(
        "RustyHistorian Administration",
        options,
        Box::new(move |cc| {
            style::theme(&cc.egui_ctx);
            Ok(Box::new(console))
        }),
    )
    .map_err(|e| format!("Cannot start the native console. {e}"))
}

#[cfg(windows)]
fn windows_graphics() -> eframe::WgpuConfiguration {
    // Let DX12 select a compatible adapter, including the system software renderer.
    // Avoid a dependency on an SDK compiler or a DLL discovered on the user's PATH.
    let mut setup = eframe::egui_wgpu::WgpuSetupCreateNew::without_display_handle();
    setup.instance_descriptor.backends = wgpu::Backends::DX12;
    let dx12 = &mut setup.instance_descriptor.backend_options.dx12;
    dx12.shader_compiler = wgpu::Dx12Compiler::Fxc;
    // An HWND swap chain ignores the existing window's per-pixel alpha.
    dx12.presentation_system = wgpu::Dx12SwapchainKind::DxgiFromVisual;
    eframe::WgpuConfiguration {
        wgpu_setup: setup.into(),
        ..Default::default()
    }
}

fn application_icon() -> eframe::egui::IconData {
    // The single 64x64 BGRA bitmap in mark.ico is stored bottom up.
    let ico = include_bytes!("../../assets/brand/mark.ico");
    let rgba = ico[62..62 + 64 * 64 * 4]
        .rchunks_exact(64 * 4)
        .flat_map(|row| {
            row.as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| [p[2], p[1], p[0], p[3]])
        })
        .collect();
    eframe::egui::IconData {
        rgba,
        width: 64,
        height: 64,
    }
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
