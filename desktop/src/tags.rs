// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use crate::client::Operation;
use eframe::egui::{self, Ui};
use serde_json::{Value, json};

#[derive(Default)]
struct Editor {
    id: String,
    source: String,
    kind: usize,
    name: String,
    description: String,
    unit: String,
    revision: Option<String>,
    retiring: bool,
}

const KINDS: [&str; 5] = ["float", "signed", "unsigned", "boolean", "text"];

fn string(v: &Value) -> String {
    v.as_str().unwrap_or_default().into()
}

impl Editor {
    fn load(row: &Value) -> Option<Self> {
        let def = &row["definition"];
        let m = &row["metadata"];
        if row["retired"].as_bool()? {
            return None;
        }
        Some(Self {
            id: string(&def["id"]),
            source: string(&def["source"]),
            kind: KINDS.iter().position(|k| def["kind"] == *k)?,
            name: string(&m["name"]),
            unit: string(&m["engineering_unit"]),
            description: string(&m["description"]),
            revision: Some(row["revision"].as_str()?.into()),
            retiring: false,
        })
    }

    fn action(&self) -> Value {
        let opt = |s: &str| (!s.is_empty()).then(|| s.to_owned());
        let meta = json!({"name":self.name.trim(),"engineering_unit":opt(self.unit.trim()),"description":opt(&self.description)});
        match &self.revision {
            Some(rev) if self.retiring => {
                json!({"operation":"retire","tag":self.id,"expected_revision":rev})
            }
            Some(rev) => {
                json!({"operation":"update","tag":self.id,"expected_revision":rev,"metadata":meta})
            }
            None => {
                json!({"operation":"create","tag":self.id,"source":self.source,"kind":KINDS[self.kind],"metadata":meta})
            }
        }
    }

    fn show(&mut self, ui: &mut Ui) -> Option<Operation> {
        ui.strong(if self.revision.is_some() {
            "Edit tag"
        } else {
            "New tag"
        });
        egui::Grid::new("editor").spacing([18., 8.]).show(ui, |ui| {
            ui.add_enabled_ui(self.revision.is_none(), |ui| {
                ui.horizontal(|ui| {
                    ui.label("Tag ID");
                    ui.add(egui::TextEdit::singleline(&mut self.id).desired_width(80.));
                    ui.label("Source ID");
                    ui.add(egui::TextEdit::singleline(&mut self.source).desired_width(80.));
                    egui::ComboBox::from_id_salt("type").show_index(
                        ui,
                        &mut self.kind,
                        KINDS.len(),
                        |i| KINDS[i],
                    );
                });
            });
            ui.end_row();
        });
        egui::Grid::new("metadata")
            .spacing([18., 8.])
            .show(ui, |ui| {
                for (label, field) in [
                    ("Name", &mut self.name),
                    ("Unit", &mut self.unit),
                    ("Description", &mut self.description),
                ] {
                    ui.label(label);
                    ui.add(egui::TextEdit::singleline(field).desired_width(340.));
                    ui.end_row();
                }
            });
        if let Some(rev) = &self.revision {
            ui.label(format!("Editing revision {rev}"));
            ui.checkbox(
                &mut self.retiring,
                "Retire this tag and keep its existing history",
            );
        }
        let label = if self.retiring {
            "Confirm retirement"
        } else if self.revision.is_some() {
            "Save metadata"
        } else {
            "Create tag"
        };
        ui.button(label)
            .clicked()
            .then(|| Operation::Tags(self.action()))
    }
}

#[derive(Default)]
pub struct Tags {
    filter: String,
    editor: Option<Editor>,
}

impl Tags {
    pub fn show(&mut self, ui: &mut Ui, data: &Value) -> Option<Operation> {
        let mut action = None;
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Name or description"));
            if ui.button("Search").clicked() {
                self.editor = None;
                action = Some(Operation::Tags(
                    json!({"operation":"search","contains":self.filter,"max_rows":100}),
                ));
            }
            if ui.button("New tag").clicked() {
                self.editor = Some(Editor::default());
            }
        });
        if let Some(edit) = self.editor.as_mut() {
            ui.separator();
            if let Some(change) = edit.show(ui) {
                action = Some(change);
            }
            if ui.button("Cancel").clicked() {
                self.editor = None;
            }
        }
        let rows = data["tags"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_else(|| {
                if data["revision"].is_string() {
                    std::slice::from_ref(data)
                } else {
                    &[]
                }
            });
        ui.separator();
        if rows.is_empty() {
            ui.weak("Search for a tag or register one for an existing source.");
        }
        egui::Grid::new("tags")
            .striped(true)
            .spacing([20., 9.])
            .show(ui, |ui| {
                for s in ["ID", "Name", "Type", "Unit", "Revision", "State"] {
                    ui.strong(s);
                }
                ui.end_row();
                for item in rows {
                    let def = &item["definition"];
                    let meta = &item["metadata"];
                    ui.monospace(string(&def["id"]));
                    ui.label(string(&meta["name"]));
                    ui.label(string(&def["kind"]));
                    ui.label(string(&meta["engineering_unit"]));
                    ui.label(string(&item["revision"]));
                    if item["retired"] == true {
                        ui.weak("Retired");
                    } else if ui.button("Edit").clicked() {
                        self.editor = Editor::load(item);
                    }
                    ui.end_row();
                }
            });
        action
    }

    pub fn reset(&mut self) {
        self.editor = None;
    }
}

#[test]
fn edits_and_retirement_use_the_captured_revision() {
    let mut tag = Editor::load(&json!({"definition":{"kind":"float","id":"8","source":"1"},
        "metadata":{"name":"Pressure"},"revision":"7","retired":false}))
    .unwrap();
    assert_eq!(tag.action()["expected_revision"], "7");
    tag.retiring = true;
    assert_eq!(
        tag.action(),
        json!({"tag":"8","operation":"retire","expected_revision":"7"})
    );
}
