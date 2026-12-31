// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use crate::{app::Page, client::Result};
use eframe::egui;
use std::path::PathBuf;

pub struct Capture {
    pub target: Page,
    pub edit: bool,
    destination: Option<PathBuf>,
    frames: u8,
}

impl Capture {
    pub fn new(target: Page) -> Result<Self> {
        Ok(Self {
            target,
            edit: false,
            frames: 0,
            destination: Some(
                std::env::var_os("RUSTYHISTORIAN_TEST_CAPTURE")
                    .ok_or("Missing destination")?
                    .into(),
            ),
        })
    }
    pub fn frame(&mut self, ctx: &egui::Context) {
        self.frames = self.frames.saturating_add(1);
        if self.frames < 6 {
            return;
        }
        if let Some(path) = self.destination.take() {
            let window = ctx.clone();
            ctx.request_screenshot(move |pixels| {
                use image::ImageEncoder;
                let data: Vec<_> = pixels
                    .pixels()
                    .iter()
                    .flat_map(|p| p.to_srgba_unmultiplied())
                    .collect();
                assert!(
                    data.as_chunks::<4>()
                        .0
                        .iter()
                        .any(|p| p[0] > 130 && p[1] > 130 && p[2] > 130)
                );
                #[cfg(windows)]
                {
                    let translucent = data
                        .as_chunks::<4>()
                        .0
                        .iter()
                        .filter(|p| (210..=245).contains(&p[3]))
                        .count();
                    assert!(
                        translucent > pixels.width() * pixels.height() / 2,
                        "Missing glass surface"
                    );
                }
                let output = std::fs::File::create_new(path).expect("fresh synthetic capture");
                image::codecs::png::PngEncoder::new(output)
                    .write_image(
                        &data,
                        pixels.width() as u32,
                        pixels.height() as u32,
                        image::ExtendedColorType::Rgba8,
                    )
                    .expect("native screenshot");
                window.send_viewport_cmd(egui::ViewportCommand::Close);
            });
        }
    }
}
