// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use crate::{
    client::Operation,
    settings::{Draft, UNITS},
};
use eframe::egui::{self, Color32, RichText, Ui};
use serde_json::Value;
use std::path::Path;

pub const INK: Color32 = Color32::from_rgb(22, 31, 42);
pub const ORANGE: Color32 = Color32::from_rgb(255, 96, 46);
pub const MUTED: Color32 = Color32::from_rgb(92, 109, 128);
pub const GOOD: Color32 = Color32::from_rgb(11, 112, 84);
pub const ERROR: Color32 = Color32::from_rgb(172, 45, 24);
pub const CANVAS: Color32 = Color32::from_rgb(243, 246, 249);

pub fn theme(ctx: &egui::Context) {
    ctx.set_theme(egui::Theme::Light);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = egui::vec2(12., 10.);
        s.spacing.button_padding = egui::vec2(14., 8.);
        s.spacing.interact_size.y = 30.;
        s.visuals.override_text_color = Some(INK);
        s.visuals.panel_fill = CANVAS;
        s.visuals.extreme_bg_color = Color32::WHITE;
        s.visuals.widgets.inactive.bg_fill = Color32::from_rgb(224, 231, 237);
        s.visuals.selection.bg_fill = Color32::from_rgb(255, 213, 196);
        s.visuals.selection.stroke = egui::Stroke::new(1., INK);
        s.text_styles
            .insert(egui::TextStyle::Body, egui::FontId::proportional(15.));
        s.text_styles
            .insert(egui::TextStyle::Button, egui::FontId::proportional(15.));
    });
}

// Render the project's three ribbons using the same normalized geometry at
// both window and sidebar resolution. No runtime network or asset discovery.
pub fn mark(ui: &mut Ui) {
    let (area, _) = ui.allocate_exact_size(egui::vec2(38., 38.), egui::Sense::hover());
    let painter = ui.painter();
    for (row, color) in [Color32::WHITE, ORANGE, Color32::WHITE]
        .into_iter()
        .enumerate()
    {
        let points = (0..=32)
            .map(|i| {
                let x = i as f32 / 32.;
                let wave = (x * std::f32::consts::TAU).sin() * 2.2;
                area.left_top() + egui::vec2(4. + x * 30., 8. + row as f32 * 11. + wave)
            })
            .collect();
        painter.add(egui::Shape::line(points, egui::Stroke::new(5., color)));
    }
}

pub fn panel(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(Color32::WHITE)
        .stroke(egui::Stroke::new(1., Color32::from_rgb(218, 225, 230)))
        .corner_radius(10)
        .inner_margin(20)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            content(ui);
        });
}

fn text(v: &Value) -> String {
    v.as_str().unwrap_or("—").to_owned()
}
fn bytes(v: &Value) -> String {
    let Some(n) = v.as_str().and_then(|n| n.parse::<u64>().ok()) else {
        return "—".into();
    };
    if n >= 1 << 30 {
        format!("{:.2} GiB", n as f64 / 1073741824.)
    } else if n >= 1 << 20 {
        format!("{:.1} MiB", n as f64 / 1048576.)
    } else {
        format!("{n} B")
    }
}

fn rows(ui: &mut Ui, id: &str, values: &[(&str, String)]) {
    egui::Grid::new(id)
        .striped(true)
        .min_col_width(195.)
        .spacing([34., 10.])
        .show(ui, |ui| {
            for (label, value) in values {
                ui.colored_label(MUTED, *label);
                ui.strong(value);
                ui.end_row();
            }
        });
}

pub fn operations(ui: &mut Ui, data: &Value, storage: bool) {
    let s = &data["storage"];
    if !s.is_object() {
        ui.label("Refresh service status to view this section.");
        return;
    }
    let wal = &s["native_wal"];
    let (state, color) = match (wal["requires_recovery"].as_bool(), s["low_space"].as_bool()) {
        (Some(true), _) => ("Recovery required", ERROR),
        (_, Some(true)) => ("New writes stopped · low disk space", ERROR),
        (Some(false), Some(false)) => ("Writer ready", GOOD),
        _ => ("Check service version", MUTED),
    };
    panel(ui, |ui| {
        ui.label(RichText::new(state).size(19.).strong().color(color));
        ui.separator();
        if storage {
            rows(
                ui,
                "space",
                &[
                    ("Available space", bytes(&s["available_bytes"])),
                    ("Recovery reserve", bytes(&s["recovery_reserve_bytes"])),
                    ("Parquet archive", bytes(&s["active_archive_bytes"])),
                    ("Native WAL", bytes(&wal["bytes"])),
                    ("WAL budget", bytes(&wal["limit_bytes"])),
                    ("Catalogue database", bytes(&s["journal_file_bytes"])),
                    ("Catalogue WAL", bytes(&s["wal_file_bytes"])),
                    ("Active segments", text(&s["active_segments"])),
                    ("Retired segments", text(&s["retired_segments"])),
                ],
            );
        } else {
            rows(
                ui,
                "progress",
                &[
                    ("Committed sequence", text(&s["committed_sequence"])),
                    ("Archived sequence", text(&s["archived_sequence"])),
                    ("Live observations", text(&s["live_rows"])),
                    ("Awaiting archive", text(&s["unarchived_rows"])),
                    (
                        "Service uptime",
                        format!("{} s", text(&data["uptime_seconds"])),
                    ),
                ],
            );
        }
    });
    let config = &data["configuration"];
    let active = Draft::from_status(config).map_or_else(
        |_| "Unavailable".into(),
        |d| {
            if d.unit == 0 {
                "Unlimited".into()
            } else {
                format!(
                    "{} {}",
                    d.value,
                    if d.value == "1" {
                        UNITS[d.unit].trim_end_matches('s')
                    } else {
                        UNITS[d.unit]
                    }
                )
            }
        },
    );
    panel(ui, |ui| {
        ui.strong("Service settings");
        rows(
            ui,
            "settings",
            &[
                ("Global retention", active),
                (
                    "Archive interval",
                    format!("{} ms", config["archive_interval_ms"]),
                ),
                (
                    "Query timeout",
                    format!("{} ms", config["query_timeout_ms"]),
                ),
                (
                    "Online backup",
                    if config["backup_enabled"] == true {
                        "Enabled"
                    } else {
                        "Disabled"
                    }
                    .into(),
                ),
            ],
        );
    });
}

pub fn retention(ui: &mut Ui, draft: &mut Draft, profile: &Path, info: &mut String) {
    panel(ui, |ui| {
        ui.strong("Keep measurements for all tags");
        ui.label("The cutoff uses source time in UTC. Shortening retention permanently expires older values.");
        ui.horizontal(|ui| {
            ui.add_enabled(
                draft.unit != 0,
                egui::TextEdit::singleline(&mut draft.value).desired_width(100.),
            );
            egui::ComboBox::from_id_salt("retention").show_index(ui, &mut draft.unit, 4, |i| {
                ["Unlimited", "Calendar months", "Calendar years", "Seconds"][i]
            });
        });
        match draft.patch() {
            Ok(patch) => {
                ui.monospace(patch);
                if ui.button("Save settings draft").clicked() {
                    *info = match draft.save(profile) {
                        Ok(()) => "Draft saved beside the profile. The service configuration is unchanged.".into(),
                        Err(e) => e,
                    };
                }
            }
            Err(e) => {
                ui.colored_label(ERROR, e);
            }
        }
    });
    ui.label("Back up the store. Merge the draft fields into the service JSON, check the file and restart the service. Extending retention cannot bring back expired observations.");
    ui.monospace("rustyhistorian check-config server.json");
}

#[derive(Default)]
pub struct History {
    tag: String,
    start: String,
    end: String,
    displayed: Option<String>,
}

impl History {
    pub fn show(&mut self, ui: &mut Ui, data: &Value) -> Option<Operation> {
        let mut op = None;
        ui.horizontal_wrapped(|ui| {
            for (name, field, width) in [
                ("Tag ID", &mut self.tag, 85.),
                ("Start UTC ns", &mut self.start, 178.),
                ("End UTC ns (exclusive)", &mut self.end, 178.),
            ] {
                ui.vertical(|ui| {
                    ui.label(name);
                    ui.add(egui::TextEdit::singleline(field).desired_width(width));
                });
            }
            if ui.button("Compare").clicked() {
                self.displayed = Some(format!(
                    "Tag {}   /   [{} , {}) UTC ns",
                    self.tag, self.start, self.end
                ));
                op = Some(Operation::Compare {
                    tag: self.tag.clone(),
                    start: self.start.clone(),
                    end: self.end.clone(),
                });
            }
        });
        ui.separator();
        if data["original"].is_array()
            && let Some(label) = &self.displayed
        {
            ui.label(label);
        }
        for version in ["original", "latest"] {
            let Some(items) = data[version].as_array() else {
                continue;
            };
            ui.strong(format!(
                "{}    ·    {} samples",
                version.to_uppercase(),
                items.len()
            ));
            egui::Grid::new(version)
                .striped(true)
                .spacing([20., 8.])
                .show(ui, |ui| {
                    for label in [
                        "Event time (UTC ns)",
                        "Value",
                        "Quality",
                        "Source",
                        "Sequence",
                    ] {
                        ui.strong(label);
                    }
                    ui.end_row();
                    for row in items {
                        let event = &row["event"];
                        ui.monospace(text(&event["event_time"]["unix_nanos"]));
                        let value = &event["value"]["value"];
                        ui.strong(
                            value
                                .as_str()
                                .map_or_else(|| value.to_string(), str::to_owned),
                        );
                        ui.label(text(&event["quality"]["class"]));
                        ui.label(text(&row["source"]));
                        ui.label(text(&row["position"]["sequence"]));
                        ui.end_row();
                    }
                });
        }
        op
    }
}
