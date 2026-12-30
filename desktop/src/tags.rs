// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use crate::{client::Operation, style::*};
use eframe::egui::{self, *};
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
    recording: crate::recording::Fields,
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
            recording: crate::recording::Fields::load(&row["recording"])?,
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
                json!({"operation":"update","tag":self.id,"expected_revision":rev,"metadata":meta,"recording":self.recording.value(self.kind<3).ok()})
            }
            None => {
                json!({"operation":"create","tag":self.id,"source":self.source,"kind":KINDS[self.kind],"metadata":meta,"recording":self.recording.value(self.kind<3).ok()})
            }
        }
    }

    fn show(&mut self, ui: &mut Ui) -> Option<Operation> {
        ui.strong(if self.revision.is_some() {
            "Edit tag"
        } else {
            "New tag"
        });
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
        for (label, field) in [
            ("Name", &mut self.name),
            ("Unit", &mut self.unit),
            ("Description", &mut self.description),
        ] {
            ui.horizontal(|ui| {
                ui.add_sized([92., 28.], Label::new(label).halign(Align::Min));
                let width = ui.available_width().min(464.);
                ui.add(
                    TextEdit::singleline(field)
                        .id(Id::unique(("tag field", &self.id, label)))
                        .desired_width(width),
                );
            });
        }
        self.recording.show(ui, self.kind < 3);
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
            "Save changes"
        } else {
            "Create tag"
        };
        if !self.retiring
            && let Err(message) = self.recording.value(self.kind < 3)
        {
            ui.colored_label(ERROR, message);
            ui.add_enabled_ui(false, |ui| highlight(ui, label));
            return None;
        }
        highlight(ui, label).then(|| Operation::Tags(self.action()))
    }
}

#[derive(Default)]
pub struct Tags {
    editor: Option<Editor>,
    pub source: Option<String>,
    column: usize,
    descending: bool,
    selected: Option<String>,
}

fn sources(data: &Value) -> std::collections::BTreeMap<&str, Vec<&str>> {
    let mut groups = std::collections::BTreeMap::new();
    if let Some(tags) = data["tags"].as_array() {
        for tag in tags {
            if let (Some(id), Some(name)) = (
                tag["definition"]["source"].as_str(),
                tag["metadata"]["name"].as_str(),
            ) {
                groups.entry(id).or_insert_with(Vec::new).push(name);
            }
        }
    }
    groups
}

fn table_row(
    ui: &mut Ui,
    columns: &[(&str, f32)],
    pic: (Icon, Color32),
    selected: bool,
) -> Response {
    let (r, response) =
        ui.allocate_exact_size(vec2(ui.available_width().max(638.), 33.), Sense::click());
    if selected || response.hovered() || response.has_focus() {
        ui.painter().rect_filled(
            r,
            5,
            Color32::from_white_alpha(if selected { 25 } else { 14 }),
        );
    }
    icon(ui.painter(), r.left_center() + vec2(16., 0.), pic.0, pic.1);
    for (n, (val, start)) in columns.iter().enumerate() {
        let x = r.left() + start * r.width() + if n == 0 { 33. } else { 5. };
        let end = columns
            .get(n + 1)
            .map_or(r.right(), |col| r.left() + col.1 * r.width())
            - 5.;
        let clip = Rect::from_min_max(pos2(x, r.top()), pos2(end, r.bottom()));
        let color = if *val == "Active" {
            GOOD
        } else if n == 0 {
            TEXT
        } else {
            DIM
        };
        label(
            &ui.painter().with_clip_rect(clip),
            pos2(x, r.center().y),
            val,
            color,
            14.,
        );
    }
    response.widget_info(|| {
        WidgetInfo::labeled(eframe::egui::Role::Button, ui.is_enabled(), columns[0].0)
    });
    response
}

impl Tags {
    #[cfg(feature = "screenshots")]
    pub fn preview_editor(&mut self, data: &Value) {
        let row = data["tags"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["recording"]["rule"]["mode"] == "percentage_delta")
            .expect("Synthetic live recording policy");
        let edit = Editor::load(row).expect("Synthetic tag");
        self.selected = Some(edit.id.clone());
        self.editor = Some(edit);
    }

    pub fn sources(&mut self, ui: &mut Ui, data: &Value) -> Option<String> {
        ui.horizontal(|ui| {
            glyph(ui, Icon::Source, LOGO_ORANGE);
            ui.strong("Data sources");
            ui.separator();
            ui.colored_label(DIM, "From matching active tags");
        });
        ui.separator();
        let groups = sources(data);
        if groups.is_empty() {
            ui.label("No sources in the current selection.");
            return None;
        }
        ui.spacing_mut().item_spacing.y = 1.;
        columns(
            ui,
            &[
                ("Source ID", 0.),
                ("Active tags", 0.16),
                ("Tag names", 0.32),
            ],
        );
        for (src, names) in groups {
            if table_row(
                ui,
                &[
                    (src, 0.),
                    (&names.len().to_string(), 0.16),
                    (&names.join(", "), 0.32),
                ],
                (Icon::Source, LOGO_ORANGE),
                false,
            )
            .on_hover_text(format!("Open associated tags\n{}", names.join(", ")))
            .clicked()
            {
                return Some(src.into());
            }
        }
        None
    }

    pub fn show(&mut self, ui: &mut Ui, data: &Value) -> Option<Operation> {
        let top = ui.cursor().min;
        let mut action = None;
        let mut rows: Vec<_> = data["tags"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_else(|| {
                if data["revision"].is_string() {
                    std::slice::from_ref(data)
                } else {
                    &[]
                }
            })
            .iter()
            .filter(|row| {
                self.source
                    .as_ref()
                    .is_none_or(|src| row["definition"]["source"] == *src)
            })
            .collect();
        let selected = rows
            .iter()
            .find(|r| {
                self.selected
                    .as_ref()
                    .is_some_and(|id| r["definition"]["id"] == *id)
            })
            .copied();
        ui.horizontal_wrapped(|ui| {
            let add = tool(ui, Icon::Plus, "Create tag");
            if ui.button("New tag").clicked() || add {
                self.editor = Some(Editor::default());
                self.selected = None;
            }
            ui.separator();
            ui.add_enabled_ui(selected.is_some_and(|row| row["retired"] == false), |ui| {
                let edit = tool(ui, Icon::Edit, "Edit selected tag");
                if ui.button("Properties").clicked() || edit {
                    self.editor = selected.and_then(Editor::load);
                }
            });
            if self.source.is_some() && ui.button("All sources").clicked() {
                self.source = None;
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if tool(ui, Icon::Sort, "Reverse sort order") {
                    self.descending = !self.descending;
                }
                ui.colored_label(DIM, format!("{} shown", rows.len()));
            });
        });
        ui.separator();
        if let Some(edit) = self.editor.as_mut() {
            let mut cancel = false;
            panel(ui, |ui| {
                action = edit.show(ui);
                cancel = ui.button("Cancel").clicked();
            });
            if cancel {
                self.editor = None;
            }
        }
        ui.spacing_mut().item_spacing.y = 1.;
        let headers = [
            ("Name", 0.),
            ("Type", 0.34),
            ("Unit", 0.49),
            ("Source", 0.60),
            ("ID", 0.71),
            ("Revision", 0.8),
            ("State", 0.91),
        ];
        if let Some(index) = columns(ui, &headers) {
            self.descending = index == self.column && !self.descending;
            self.column = index;
        }
        if rows.is_empty() {
            ui.label("No matching tags. Search by name or create a tag.");
        }
        let field = [
            "/metadata/name",
            "/definition/kind",
            "/metadata/engineering_unit",
            "/definition/source",
            "/definition/id",
            "/revision",
            "/retired",
        ][self.column];
        rows.sort_by(|a, b| {
            let x = &a.pointer(field).unwrap_or(&Value::Null);
            let y = &b.pointer(field).unwrap_or(&Value::Null);
            let ord = if (3..=5).contains(&self.column) {
                x.as_str()
                    .and_then(|v| v.parse::<u64>().ok())
                    .cmp(&y.as_str().and_then(|v| v.parse::<u64>().ok()))
            } else if self.column == 6 {
                x.as_bool().cmp(&y.as_bool())
            } else {
                x.as_str().cmp(&y.as_str())
            };
            if self.descending { ord.reverse() } else { ord }
        });
        for row in rows {
            let d = &row["definition"];
            let m = &row["metadata"];
            let val = |v: &Value| v.as_str().unwrap_or("—").to_owned();
            let id = val(&d["id"]);
            let kind = val(&d["kind"]);
            let pic = match kind.as_str() {
                "boolean" => (Icon::Check, GOOD),
                "text" => (Icon::File, BLUE),
                "unsigned" | "signed" => (Icon::Grid, LOGO_ORANGE),
                _ => (Icon::Tags, GOLD),
            };
            let r = table_row(
                ui,
                &[
                    (&val(&m["name"]), 0.),
                    (&kind, 0.34),
                    (&val(&m["engineering_unit"]), 0.49),
                    (&val(&d["source"]), 0.60),
                    (&id, 0.71),
                    (&val(&row["revision"]), 0.8),
                    (
                        if row["retired"] == true {
                            "Retired"
                        } else {
                            "Active"
                        },
                        0.91,
                    ),
                ],
                pic,
                self.selected.as_ref() == Some(&id),
            );
            if r.clicked() {
                self.selected = Some(id);
            }
            if r.double_clicked() {
                self.editor = Editor::load(row);
                ui.scroll_to_rect(Rect::from_min_size(top, Vec2::splat(1.)), Some(Align::Min));
            }
            if let Some(desc) = m["description"].as_str() {
                r.on_hover_text(desc);
            }
        }
        action
    }

    pub fn reset(&mut self) {
        *self = Self::default();
    }
}

fn columns(ui: &mut Ui, items: &[(&str, f32)]) -> Option<usize> {
    let mut selected = None;
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width().max(638.), 31.), Sense::hover());
    for (i, (title, x)) in items.iter().enumerate() {
        let origin = r.left_center() + vec2(x * r.width() + 5., 0.);
        label(ui.painter(), origin, title, DIM, 13.);
        let rect = Rect::from_min_size(origin - vec2(0., 13.), vec2(65., 26.));
        if items.len() > 3
            && ui
                .interact(rect, ui.scope_id().with(title), Sense::click())
                .on_hover_text("Sort by this column")
                .clicked()
        {
            selected = Some(i);
        }
    }
    ui.painter()
        .hline(r.x_range(), r.bottom(), Stroke::new(1., LINE));
    selected
}

#[test]
fn source_groups_use_the_tag_source_and_preserve_distinct_sources() {
    let tags = json!({"tags":[{"definition":{"source":"11"},"metadata":{"name":"A"}},{"definition":{"source":"1"},"metadata":{"name":"B"}},{"definition":{"source":"11"},"metadata":{"name":"C"}}]});
    let groups = sources(&tags);
    assert_eq!(groups["11"], ["A", "C"]);
    assert_eq!(groups["1"], ["B"]);
}

#[test]
fn editor_fields_are_readable_at_minimum_width() {
    let ctx = Context::default();
    let mut tag = Editor::default();
    for _ in 0..4 {
        let mut result = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(660., 480.))),
                ..Default::default()
            },
            |ui| {
                panel(ui, |ui| {
                    tag.show(ui);
                });
            },
        );
        result.textures_delta.clear();
    }
    for field in ["Name", "Description", "Unit"] {
        let r = ctx
            .read_response(Id::unique(("tag field", &tag.id, field)))
            .unwrap();
        assert!(r.rect.width() >= 300., "{field} too narrow: {:?}", r.rect);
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

#[test]
fn editor_roundtrips_recording_without_losing_revision_or_precision() {
    let policy = json!({"rule":{"mode":"percentage_delta","percent":0.0123456789012345,"low":-10.0,"high":300.0},"heartbeat_ms":60000});
    let row = json!({"definition":{"kind":"float","id":"8","source":"1"},"metadata":{"name":"Pressure"},"revision":"7","retired":false,"recording":policy});
    let editor = Editor::load(&row).unwrap();
    assert_eq!(editor.action()["recording"], policy);
    assert_eq!(editor.action()["expected_revision"], "7");
    assert_eq!(
        Editor::default().action()["recording"],
        json!({"rule":{"mode":"all"}})
    );
}
