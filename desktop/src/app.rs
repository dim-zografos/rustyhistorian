// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use crate::{
    client::{Client, Operation, Result, Role},
    settings::Draft,
    tags::Tags,
    views::{self, ERROR, GOOD, History, INK, MUTED, ORANGE},
};
use eframe::egui::{self, Color32, RichText, Ui};
use serde_json::Value;
use std::{
    path::Path,
    sync::{Arc, mpsc},
    time::Duration,
};

#[derive(Default, PartialEq, Eq, Clone, Copy)]
enum Page {
    #[default]
    Connect,
    Overview,
    Storage,
    Retention,
    Tags,
    History,
    Backup,
}

impl Page {
    fn title(self) -> &'static str {
        match self {
            Self::Connect => "Local connection",
            Self::Overview => "Overview",
            Self::Storage => "Storage",
            Self::Retention => "Retention",
            Self::Tags => "Tag catalogue",
            Self::History => "History",
            Self::Backup => "Online backup",
        }
    }

    fn pages(role: Role) -> &'static [Self] {
        match role {
            Role::Operator => &[Self::Overview, Self::Storage, Self::Retention],
            Role::TagAdmin => &[Self::Tags],
            Role::Reader => &[Self::History],
            Role::Backup => &[Self::Backup],
        }
    }
}

type Reply = Result<(Arc<Client>, Value)>;

#[derive(Default)]
pub struct Console {
    profile: String,
    client: Option<Arc<Client>>,
    pending: Option<mpsc::Receiver<Reply>>,
    page: Page,
    message: String,
    error: String,
    data: Value,
    draft: Option<Draft>,
    history: History,
    tags: Tags,
    backup: String,
    #[cfg(feature = "screenshots")]
    capture: Option<std::path::PathBuf>,
}

impl Console {
    pub fn new(profile: Option<String>) -> Self {
        let auto = profile.is_some();
        let mut app = Self {
            profile: profile.unwrap_or_else(|| "admin.json".into()),
            ..Self::default()
        };
        if auto {
            app.connect();
        }
        app
    }

    #[cfg(feature = "screenshots")]
    pub fn capture(profile: &str) -> Result<Self> {
        let client = Arc::new(Client::open(Path::new(profile))?);
        if client.role != Role::Operator {
            return Err("Use a synthetic operator profile.".into());
        }
        let data = client.probe()?;
        let draft = Some(Draft::from_status(&data["configuration"])?);
        Ok(Self {
            capture: Some(
                std::env::var_os("RUSTYHISTORIAN_TEST_CAPTURE")
                    .ok_or("Missing screenshot destination.")?
                    .into(),
            ),
            client: Some(client),
            data,
            profile: profile.into(),
            draft,
            page: Page::Overview,
            ..Self::default()
        })
    }

    fn work(&mut self, f: impl FnOnce() -> Reply + Send + 'static) {
        if self.pending.is_some() {
            return;
        }
        self.error.clear();
        self.message.clear();
        let (send, recv) = mpsc::sync_channel(1);
        match std::thread::Builder::new()
            .name("local-admin".into())
            .spawn(move || {
                let _ = send.send(f());
            }) {
            Ok(_) => self.pending = Some(recv),
            Err(_) => self.error = "Unable to start a request.".into(),
        }
    }

    fn connect(&mut self) {
        let profile = self.profile.clone();
        self.work(move || {
            let client = Arc::new(Client::open(Path::new(&profile))?);
            let data = client.probe()?;
            Ok((client, data))
        });
    }

    fn submit(&mut self, op: Operation) {
        if let Some(client) = self.client.clone() {
            self.data = Value::Null;
            self.work(move || {
                let data = client.request(op)?;
                Ok((client, data))
            });
        }
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.pending.as_ref() else {
            return;
        };
        let result = match pending.try_recv() {
            Err(mpsc::TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(80));
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => {
                Err("Request interrupted. Verify the outcome before retrying.".into())
            }
            Ok(result) => result,
        };
        self.pending = None;
        match result {
            Err(e) => {
                self.data = Value::Null;
                self.draft = None;
                self.error = e;
                if matches!(self.page, Page::Backup | Page::Tags) {
                    self.message =
                        "Verify the outcome on the service before repeating a change.".into();
                }
            }
            Ok((client, value)) => {
                if self.client.is_none() {
                    self.page = Page::pages(client.role)[0];
                }
                if client.role == Role::Operator {
                    match Draft::from_status(&value["configuration"]) {
                        Ok(d) => self.draft = Some(d),
                        Err(e) => {
                            self.error = e;
                            self.draft = None;
                        }
                    }
                }
                if value["revision"].is_string() {
                    self.tags.reset();
                    self.message = format!(
                        "Tag revision {} saved.",
                        value["revision"].as_str().unwrap_or_default()
                    );
                }
                self.client = Some(client);
                self.data = value;
            }
        }
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            views::mark(ui);
            ui.label(
                RichText::new("RustyHistorian")
                    .size(17.)
                    .strong()
                    .color(Color32::WHITE),
            );
        });
        let grey = Color32::from_rgb(164, 183, 199);
        ui.add_space(24.);
        ui.label(RichText::new("ADMINISTRATION").small().color(grey));
        ui.add_space(4.);
        let role = self.client.as_ref().map(|c| c.role);
        for &page in role.map(Page::pages).unwrap_or(&[Page::Connect]) {
            let active = self.page == page;
            let bg = if active {
                Color32::from_rgb(49, 62, 78)
            } else {
                INK
            };
            let text = RichText::new(page.title()).size(15.).color(if active {
                Color32::WHITE
            } else {
                grey
            });
            let b = egui::Button::new(text)
                .fill(bg)
                .stroke(egui::Stroke::NONE)
                .corner_radius(6);
            let r = ui.add_sized([ui.available_width(), 40.], b);
            if active {
                ui.painter().rect_filled(
                    egui::Rect::from_min_size(r.rect.min + egui::vec2(0., 8.), egui::vec2(3., 24.)),
                    2,
                    ORANGE,
                );
            }
            if r.clicked() {
                self.page = page;
                self.message.clear();
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::LEFT), |ui| {
            ui.label(
                RichText::new("Dimitrios Zografos  ·  Apache-2.0")
                    .small()
                    .color(grey),
            );
            ui.label(
                RichText::new(format!("v{}", env!("CARGO_PKG_VERSION")))
                    .small()
                    .color(grey),
            );
            if let Some(client) = &self.client {
                let label = format!("127.0.0.1:{}", client.port);
                if ui.button("Disconnect").clicked() {
                    *self = Self {
                        profile: std::mem::take(&mut self.profile),
                        ..Self::default()
                    };
                }
                ui.label(RichText::new(label).color(grey));
            }
        });
    }

    fn welcome(&mut self, ui: &mut Ui) {
        views::panel(ui, |ui| {
            ui.strong("Connect with a local client certificate");
            ui.label("Choose a trusted JSON profile for the service on this computer.");
            ui.add(
                egui::TextEdit::singleline(&mut self.profile)
                    .desired_width(520.)
                    .hint_text("Path to admin.json"),
            );
            if ui.button("Connect").clicked() {
                self.connect();
            }
        });
        views::panel(ui, |ui| {
            ui.strong("Profile example");
            ui.monospace(include_str!("../admin.example.json").trim());
            ui.label("Keep the three PEM files alongside the profile. Use a separate profile for each role.");
        });
    }

    fn content(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.label(RichText::new(self.page.title()).size(26.).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if let Some(c) = &self.client {
                    let role = match c.role {
                        Role::Operator => "Operator",
                        Role::Reader => "Reader",
                        Role::TagAdmin => "Tag administrator",
                        Role::Backup => "Backup",
                    };
                    ui.colored_label(GOOD, format!("Local HTTPS   /   {role}"));
                    if matches!(self.page, Page::Overview | Page::Storage)
                        && ui.button("Refresh").clicked()
                    {
                        self.submit(Operation::Status);
                    }
                } else {
                    ui.colored_label(MUTED, "Local only");
                }
            });
        });
        ui.separator();
        if self.pending.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Waiting for service…");
            });
        }
        if !self.error.is_empty() {
            ui.colored_label(ERROR, &self.error);
        }
        if !self.message.is_empty() {
            ui.label(&self.message);
        }
        ui.add_space(5.);
        egui::ScrollArea::both()
            .auto_shrink([false, false])
            .show(ui, |ui| match self.page {
                Page::Connect => self.welcome(ui),
                Page::Overview | Page::Storage => {
                    views::operations(ui, &self.data, self.page == Page::Storage)
                }
                Page::Retention => {
                    if let Some(d) = self.draft.as_mut() {
                        views::retention(ui, d, Path::new(&self.profile), &mut self.message);
                    } else {
                        ui.label("Refresh Overview to check calendar retention support.");
                    }
                }
                Page::Tags => {
                    if let Some(action) = self.tags.show(ui, &self.data) {
                        self.submit(action);
                    }
                }
                Page::History => {
                    if let Some(action) = self.history.show(ui, &self.data) {
                        self.submit(action);
                    }
                }
                Page::Backup => views::panel(ui, |ui| {
                    ui.strong("Capture the running historian");
                    ui.label("Use a unique name of 1–64 lowercase letters, digits or hyphens.");
                    ui.text_edit_singleline(&mut self.backup);
                    if ui.button("Create backup").clicked() {
                        self.submit(Operation::Backup(self.backup.clone()));
                    }
                    if let Some(name) = self.data["name"].as_str() {
                        ui.strong(format!("Backup {name} completed"));
                        ui.label(format!(
                            "{} bytes copied",
                            self.data["copied_bytes"].as_str().unwrap_or_default()
                        ));
                        ui.monospace(format!("rustyhistorian restore backup-{name} NEW_STATE"));
                    }
                }),
            });
    }
}

impl eframe::App for Console {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        #[cfg(feature = "screenshots")]
        if self.capture.is_some() {
            if ui.ctx().cumulative_pass_nr() < 6 {
                ui.ctx().request_repaint();
            } else if let Some(path) = self.capture.take() {
                let ctx = ui.ctx().clone();
                ui.ctx().request_screenshot(move |pixels| {
                    let data: Vec<_> = pixels.pixels().iter().flat_map(|p| p.to_array()).collect();
                    assert!(
                        data.as_chunks::<4>()
                            .0
                            .iter()
                            .any(|p| p[0] > 100 && p[1] > 100 && p[2] > 100)
                    );
                    let output =
                        std::fs::File::create_new(path).expect("fresh synthetic capture path");
                    use image::ImageEncoder;
                    image::codecs::png::PngEncoder::new(output)
                        .write_image(
                            &data,
                            pixels.width() as u32,
                            pixels.height() as u32,
                            image::ExtendedColorType::Rgba8,
                        )
                        .expect("PNG screenshot");
                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                });
                ui.ctx().request_repaint();
            }
        }
        self.poll(ui.ctx());
        let waiting = self.pending.is_some();
        egui::Panel::left("sections")
            .exact_size(224.)
            .resizable(false)
            .frame(egui::Frame::new().fill(INK).inner_margin(16))
            .show(ui, |ui| {
                ui.add_enabled_ui(!waiting, |ui| self.sidebar(ui));
            });
        egui::CentralPanel::default()
            .frame(egui::Frame::new().fill(views::CANVAS).inner_margin(26))
            .show(ui, |ui| {
                ui.add_enabled_ui(!waiting, |ui| self.content(ui));
            });
        if self.pending.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
        }
    }
}
