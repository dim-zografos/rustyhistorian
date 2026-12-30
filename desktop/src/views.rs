// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use crate::{
    client::{Client, Operation, Role},
    settings::{Draft, UNITS},
    style::*,
};
use eframe::egui::{self, *};
use serde_json::Value;
use std::path::Path;

impl Role {
    pub fn title(self) -> &'static str {
        match self {
            Self::Operator => "Operator",
            Self::Reader => "Reader",
            Self::Backup => "Backup",
            Self::TagAdmin => "Tag administrator",
        }
    }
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

fn heading(ui: &mut Ui, i: Icon, title: &str, detail: &str) {
    ui.horizontal_wrapped(|ui| {
        glyph(ui, i, LOGO_ORANGE);
        ui.strong(title);
        ui.separator();
        ui.colored_label(DIM, detail);
    });
    ui.separator();
}

fn item(ui: &mut Ui, icon_kind: Icon, name: &str, value: &str, description: &str, color: Color32) {
    let (r, response) =
        ui.allocate_exact_size(vec2(ui.available_width().max(652.), 34.), Sense::hover());
    if response.hovered() {
        ui.painter()
            .rect_filled(r, 5, Color32::from_white_alpha(12));
    }
    let origin = r.left_center();
    icon(
        ui.painter(),
        origin + vec2(16., 0.),
        icon_kind,
        if color == TEXT { LOGO_ORANGE } else { color },
    );
    label(ui.painter(), origin + vec2(36., 0.), name, TEXT, 14.);
    label(
        ui.painter(),
        origin + vec2(r.width() * 0.35, 0.),
        value,
        color,
        14.,
    );
    label(
        ui.painter(),
        origin + vec2(r.width() * 0.60, 0.),
        description,
        DIM,
        13.,
    );
}

fn group(ui: &mut Ui, s: &str) {
    ui.add_space(6.);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 27.), Sense::hover());
    label(ui.painter(), r.left_center() + vec2(5., 0.), s, DIM, 13.);
    ui.painter()
        .hline(r.x_range(), r.bottom(), Stroke::new(1., LINE));
}

fn active(data: &Value) -> String {
    Draft::from_status(&data["configuration"]).map_or_else(
        |_| "Unknown".into(),
        |d| {
            if d.unit == 0 {
                "Unlimited".into()
            } else {
                let unit = UNITS[d.unit];
                format!(
                    "{} {}",
                    d.value,
                    if d.value == "1" {
                        unit.trim_end_matches('s')
                    } else {
                        unit
                    }
                )
            }
        },
    )
}

pub fn overview(ui: &mut Ui, data: &Value) {
    let s = &data["storage"];
    if !s.is_object() {
        ui.label("Service state unavailable. Refresh to try again.");
        return;
    }
    let (state, color) = match (
        s["native_wal"]["requires_recovery"].as_bool(),
        s["low_space"].as_bool(),
    ) {
        (Some(true), _) => ("Recovery required", ERROR),
        (_, Some(true)) => ("Stopped · low space", ERROR),
        (Some(false), Some(false)) => ("Ready", GOOD),
        _ => ("Unknown", DIM),
    };
    heading(ui, Icon::Home, "Overview", "Local service snapshot");
    ui.spacing_mut().item_spacing.y = 1.;
    group(ui, "Service");
    item(
        ui,
        Icon::Check,
        "Service",
        "Reachable",
        "Authenticated response",
        GOOD,
    );
    item(ui, Icon::Disk, "Writer", state, "Native WAL", color);
    item(
        ui,
        Icon::Recent,
        "Uptime",
        &format!("{} s", text(&data["uptime_seconds"])),
        "Since last start",
        TEXT,
    );
    group(ui, "Recording");
    item(
        ui,
        Icon::Tags,
        "New observations",
        &text(&data["ingest"]["new_observations"]),
        "Since last start",
        TEXT,
    );
    item(
        ui,
        Icon::Refresh,
        "Exact retries",
        &text(&data["ingest"]["replayed_observations"]),
        "Since last start",
        TEXT,
    );
    item(
        ui,
        Icon::Backup,
        "Awaiting archive",
        &text(&s["unarchived_rows"]),
        "Observations",
        if s["unarchived_rows"] == "0" {
            GOOD
        } else {
            GOLD
        },
    );
    group(ui, "Storage & protection");
    item(
        ui,
        Icon::Disk,
        "Available space",
        &bytes(&s["available_bytes"]),
        "Lowest active volume",
        TEXT,
    );
    item(
        ui,
        Icon::Recent,
        "Global retention",
        &active(data),
        "All tags",
        TEXT,
    );
    item(
        ui,
        Icon::Folder,
        "Online backup",
        if data["configuration"]["backup_enabled"] == true {
            "Enabled"
        } else {
            "Disabled"
        },
        "Service setting",
        TEXT,
    );
}

pub fn storage(
    ui: &mut Ui,
    data: &Value,
    draft: &mut Option<Draft>,
    profile: &Path,
    info: &mut String,
) {
    let s = &data["storage"];
    if !s.is_object() {
        ui.label("Refresh service status before changing retention.");
        return;
    }
    heading(ui, Icon::Disk, "Storage & retention", "Local historian");
    ui.spacing_mut().item_spacing.y = 2.;
    item(
        ui,
        Icon::Disk,
        "Available space",
        &bytes(&s["available_bytes"]),
        "Lowest active volume",
        TEXT,
    );
    item(
        ui,
        Icon::Key,
        "Recovery reserve",
        &bytes(&s["recovery_reserve_bytes"]),
        "Protected space",
        TEXT,
    );
    item(
        ui,
        Icon::Folder,
        "Parquet archive",
        &bytes(&s["active_archive_bytes"]),
        "Historical files",
        TEXT,
    );
    item(
        ui,
        Icon::Backup,
        "Awaiting archive",
        &text(&s["unarchived_rows"]),
        "Observations",
        TEXT,
    );
    ui.add_space(9.);
    if let Some(d) = draft {
        panel(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 9.;
            ui.horizontal(|ui| {
                glyph(ui, Icon::Recent, LOGO_ORANGE);
                ui.strong("Global retention");
                ui.colored_label(GOOD, format!("Active · {}", active(data)));
            });
            ui.label("Applies to all tags by UTC event time. Shortening this period permanently expires older values.");
            ui.horizontal(|ui| {
                ui.label("Keep history for");
                ui.add_enabled(
                    d.unit != 0,
                    TextEdit::singleline(&mut d.value).desired_width(86.),
                );
                ComboBox::from_id_salt("retention").width(166.).show_index(
                    ui,
                    &mut d.unit,
                    4,
                    |i| ["Unlimited", "Calendar months", "Calendar years", "Seconds"][i],
                );
                if ui.button("Reset").clicked()
                    && let Ok(current) = Draft::from_status(&data["configuration"])
                {
                    *d = current;
                }
            });
            let cutoff = text(&s["retained_from_ns"]);
            if cutoff != i64::MIN.to_string() {
                ui.colored_label(DIM, format!("Active cutoff  ·  {cutoff} UTC ns"));
            }
            match d.patch() {
                Ok(patch) => {
                    ui.collapsing("Preview settings", |ui| {
                        ui.monospace(patch);
                    });
                    if highlight(ui, "Save settings draft") {
                        *info = match d.save(profile) {
                            Ok(()) => {
                                "Draft saved beside the profile. The running service is unchanged."
                                    .into()
                            }
                            Err(e) => e,
                        };
                    }
                }
                Err(e) => {
                    ui.colored_label(ERROR, e);
                }
            }
        });
        ui.add_space(10.);
        ui.colored_label(DIM,"Back up the store, merge retention.patch.json into the service configuration, validate and restart.");
    }
}

pub fn settings(ui: &mut Ui, clients: &[Client], status: &Value, role: Option<Role>) -> bool {
    heading(ui, Icon::Gear, "Settings", "Local administration");
    ui.spacing_mut().item_spacing.y = 2.;
    group(ui, "Local profile");
    item(
        ui,
        Icon::Home,
        "Endpoint",
        &format!("127.0.0.1:{}", clients[0].port),
        "TLS 1.3",
        TEXT,
    );
    for c in clients {
        item(
            ui,
            Icon::Key,
            c.role.title(),
            "Client certificate",
            if Some(c.role) == role {
                "Primary profile"
            } else {
                "Additional identity"
            },
            TEXT,
        );
    }
    let mut change = false;
    ui.horizontal(|ui| {
        ui.add_space(4.);
        change = ui.button("Change profile…").clicked();
    });
    if let Some(conf) = status.get("configuration") {
        group(ui, "Service configuration");
        item(
            ui,
            Icon::Recent,
            "Archive interval",
            &format!("{} ms", conf["archive_interval_ms"]),
            "Current setting",
            TEXT,
        );
        item(
            ui,
            Icon::Recent,
            "Query timeout",
            &format!("{} ms", conf["query_timeout_ms"]),
            "Current setting",
            TEXT,
        );
        ui.collapsing("Advanced diagnostics", |ui| {
            let s = &status["storage"];
            for (name, value) in [
                ("WAL", bytes(&s["native_wal"]["bytes"])),
                ("WAL budget", bytes(&s["native_wal"]["limit_bytes"])),
                ("Catalogue database", bytes(&s["journal_file_bytes"])),
                ("Committed sequence", text(&s["committed_sequence"])),
                ("Archived sequence", text(&s["archived_sequence"])),
                ("Query timeouts", text(&status["queries"]["timed_out"])),
                (
                    "Archive errors",
                    text(&status["maintenance"]["archive_errors"]),
                ),
            ] {
                item(ui, Icon::Info, name, &value, "", TEXT);
            }
        });
    }
    group(ui, "About");
    item(
        ui,
        Icon::Info,
        "RustyHistorian Admin",
        env!("CARGO_PKG_VERSION"),
        "Apache-2.0",
        TEXT,
    );
    ui.colored_label(DIM, "Created by Dimitrios Zografos");
    change
}

pub fn backup(ui: &mut Ui, name: &mut String, data: &Value) -> Option<Operation> {
    let mut op = None;
    heading(ui, Icon::Backup, "Backups", "Online capture");
    panel(ui, |ui| {
        ui.strong("Create a consistent backup");
        ui.label(
            "Capture the catalogue, archive and recovery state while the service keeps recording.",
        );
        ui.add_space(3.);
        let valid = (1..=64).contains(&name.len())
            && name
                .bytes()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-');
        ui.horizontal(|ui| {
            ui.label("Backup name");
            ui.add(
                TextEdit::singleline(name)
                    .hint_text("before-maintenance")
                    .desired_width(247.),
            );
            ui.add_enabled_ui(valid, |ui| {
                if highlight(ui, "Create backup") {
                    op = Some(Operation::Backup(name.clone()));
                }
            });
        });
        ui.colored_label(
            DIM,
            "Choose a unique name using lowercase letters, digits and hyphens.",
        );
    });
    if let Some(saved) = data["name"].as_str() {
        group(ui, "Last capture in this session");
        item(
            ui,
            Icon::Check,
            saved,
            &bytes(&data["copied_bytes"]),
            "Capture complete",
            GOOD,
        );
        item(
            ui,
            Icon::File,
            "Committed sequence",
            &text(&data["committed_sequence"]),
            "Backup cut",
            TEXT,
        );
        ui.monospace(format!(
            "rustyhistorian restore BACKUP_DIRECTORY/backup-{saved} NEW_STATE"
        ));
    }
    group(ui, "Recovery");
    ui.label("Restore offline into a new directory. Verify the restored copy before changing the service.");
    op
}
#[derive(Default)]
pub struct History {
    tag: String,
    start: String,
    end: String,
    displayed: Option<String>,
}

impl History {
    #[cfg(feature = "screenshots")]
    pub fn synthetic(&mut self) -> Operation {
        self.tag = "1".into();
        self.start = "1767225600000000000".into();
        self.end = "1767225608000000000".into();
        self.compare()
    }

    fn compare(&mut self) -> Operation {
        self.displayed = Some(format!(
            "Tag {}    ·    [{} , {}) UTC ns",
            self.tag, self.start, self.end
        ));
        Operation::Compare {
            tag: self.tag.clone(),
            start: self.start.clone(),
            end: self.end.clone(),
        }
    }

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
                op = Some(self.compare());
            }
        });
        ui.separator();
        if data["original"].is_array()
            && let Some(label) = &self.displayed
        {
            ui.label(label);
        }
        if data["original"].is_null() {
            return op;
        }
        if ui.available_width() >= 880. {
            ui.columns(2, |cols| {
                sample_table(&mut cols[0], data, "original");
                sample_table(&mut cols[1], data, "latest");
            });
        } else {
            sample_table(ui, data, "original");
            sample_table(ui, data, "latest");
        }
        op
    }
}
fn sample_table(ui: &mut Ui, data: &Value, version: &str) {
    let Some(items) = data[version].as_array() else {
        return;
    };
    ui.horizontal(|ui| {
        glyph(ui, Icon::Recent, LOGO_ORANGE);
        ui.strong(version.to_uppercase());
        ui.separator();
        ui.colored_label(DIM, format!("{} samples", items.len()));
    });
    egui::Grid::new(version)
        .striped(true)
        .spacing([14., 6.])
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
                let q = text(&event["quality"]["class"]);
                ui.colored_label(if q == "good" { GOOD } else { GOLD }, q);
                ui.label(text(&row["source"]));
                ui.label(text(&row["position"]["sequence"]));
                ui.end_row();
            }
        });
}
