// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

//! Fields for the existing tag properties panel. The service validates every change.
use eframe::egui::{ComboBox, TextEdit, Ui};
use serde_json::{Value, json};

const MODES: [(&str, &str); 5] = [
    ("all", "All / Forced"),
    ("cyclic", "Cyclic"),
    ("on_change", "On Change"),
    ("absolute_delta", "Absolute Delta"),
    ("percentage_delta", "Percentage Delta"),
];

#[derive(Default)]
pub struct Fields {
    mode: usize,
    interval: String,
    heartbeat: String,
    threshold: String,
    percent: String,
    low: String,
    high: String,
}

fn milliseconds(s: &str) -> Result<u32, &'static str> {
    s.trim()
        .parse::<u32>()
        .ok()
        .filter(|n| *n > 0)
        .ok_or("Enter a positive interval in milliseconds (up to 4294967295).")
}
fn numeric(s: &str) -> Result<f64, &'static str> {
    s.trim()
        .parse::<f64>()
        .ok()
        .filter(|n| n.is_finite())
        .ok_or("Enter a finite number in each field.")
}
fn field(ui: &mut Ui, name: &str, s: &mut String, width: f32) {
    ui.label(name);
    ui.add(
        TextEdit::singleline(s)
            .id_salt(("recording", name))
            .desired_width(width),
    );
}

impl Fields {
    pub fn load(policy: &Value) -> Option<Self> {
        if policy.is_null() {
            return Some(Self::default());
        }
        let rule = &policy["rule"];
        let text = |v: &Value| {
            if v.is_number() {
                v.to_string()
            } else {
                String::new()
            }
        };
        Some(Self {
            mode: MODES.iter().position(|m| rule["mode"] == m.0)?,
            interval: text(&rule["interval_ms"]),
            heartbeat: text(&policy["heartbeat_ms"]),
            threshold: text(&rule["threshold"]),
            percent: text(&rule["percent"]),
            low: text(&rule["low"]),
            high: text(&rule["high"]),
        })
    }
    pub fn value(&self, numerical: bool) -> Result<Value, &'static str> {
        let mut rule = json!({"mode":MODES[self.mode].0});
        match self.mode {
            1 => rule["interval_ms"] = json!(milliseconds(&self.interval)?),
            3 | 4 if !numerical => return Err("Delta policies require a numeric tag."),
            3 => {
                let threshold = numeric(&self.threshold)?;
                if threshold < 0. {
                    return Err("Delta must be zero or greater.");
                }
                rule["threshold"] = json!(threshold);
            }
            4 => {
                let percent = numeric(&self.percent)?;
                let low = numeric(&self.low)?;
                let high = numeric(&self.high)?;
                if !(0.0..=100.0).contains(&percent) || low >= high {
                    return Err("Use 0–100% and a high limit above the low limit.");
                }
                rule["percent"] = json!(percent);
                rule["low"] = json!(low);
                rule["high"] = json!(high);
            }
            _ => {}
        }
        let mut policy = json!({"rule":rule});
        if !self.heartbeat.trim().is_empty() {
            policy["heartbeat_ms"] = json!(milliseconds(&self.heartbeat)?);
        }
        Ok(policy)
    }
    pub fn show(&mut self, ui: &mut Ui, numerical: bool) {
        ui.horizontal_wrapped(|ui| {
            ui.add_sized(
                [92., 28.],
                eframe::egui::Label::new("Live recording").halign(eframe::egui::Align::Min),
            );
            ComboBox::from_id_salt("recording rule")
                .width(158.)
                .selected_text(MODES[self.mode].1)
                .show_ui(ui, |ui| {
                    for (i, (_, label)) in MODES.iter().enumerate() {
                        ui.add_enabled_ui(numerical || i < 3, |ui| {
                            ui.selectable_value(&mut self.mode, i, *label);
                        });
                    }
                });
            ui.label("Heartbeat (ms)")
                .on_hover_text("Record the next actual reading when due. Leave blank to disable.");
            ui.add(
                TextEdit::singleline(&mut self.heartbeat)
                    .desired_width(104.)
                    .hint_text("Off"),
            );
        });
        ui.horizontal_wrapped(|ui| match self.mode {
            1 => field(ui, "UTC interval (ms)", &mut self.interval, 120.),
            3 => field(ui, "Absolute delta", &mut self.threshold, 132.),
            4 => {
                field(ui, "Delta (%)", &mut self.percent, 76.);
                field(ui, "Range low", &mut self.low, 92.);
                field(ui, "Range high", &mut self.high, 92.);
            }
            _ => {}
        });
    }
}
#[test]
fn invalid_fields_cannot_enable_policy_changes() {
    let mut fields = Fields {
        mode: 4,
        low: "-10".into(),
        high: "20".into(),
        percent: "1".into(),
        ..Default::default()
    };
    assert!(fields.value(true).is_ok());
    assert!(fields.value(false).is_err());
    fields.percent = "NaN".into();
    assert!(fields.value(true).is_err());
    fields.mode = 1;
    fields.interval = "0".into();
    assert!(fields.value(false).is_err());
    fields.interval = "50".into();
    fields.heartbeat = "4294967296".into();
    assert!(fields.value(false).is_err());
}
