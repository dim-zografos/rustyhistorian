// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use super::*;

fn region(ui: &mut Ui, r: Rect, id: &str, f: impl FnOnce(&mut Ui)) {
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(id)
            .max_rect(r)
            .layout(Layout::top_down(Align::Min)),
    );
    child.set_clip_rect(r);
    f(&mut child);
}

fn maximize(ctx: &Context) {
    let max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
    ctx.send_viewport_cmd(ViewportCommand::Maximized(!max));
}

fn header_button(ui: &mut Ui, r: Rect, kind: Icon, title: &str) -> bool {
    let response = ui.interact(r, ui.scope_id().with(title), Sense::click());
    response
        .widget_info(|| WidgetInfo::labeled(eframe::egui::Role::Button, ui.is_enabled(), title));
    let active = response.hovered() || response.has_focus();
    if active {
        ui.painter().rect_filled(r, 6, LINE);
    }
    icon(
        ui.painter(),
        r.center(),
        kind,
        if active { TEXT } else { DIM },
    );
    response.on_hover_text(title).clicked()
}

fn window_controls(ui: &mut Ui, r: Rect, drag: Rect) {
    let brand = Rect::from_min_size(r.min, vec2(165., r.height()));
    for (part, area) in [("brand", brand), ("title", drag)] {
        let response = ui.interact(area, ui.scope_id().with(part), Sense::click_and_drag());
        if response.double_clicked() {
            maximize(ui.ctx());
        }
        if response.drag_started() {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
    }
    for (n, (button, title)) in [
        (Icon::Close, "Close window"),
        (Icon::Max, "Maximize or restore"),
        (Icon::Min, "Minimize"),
    ]
    .iter()
    .enumerate()
    {
        let area = Rect::from_min_size(
            pos2(r.right() - 45. * (n + 1) as f32, r.top()),
            vec2(45., r.height()),
        );
        let resp = ui.interact(area, ui.scope_id().with(title), Sense::click());
        if resp.hovered() || resp.has_focus() {
            ui.painter().rect_filled(
                area,
                3,
                if n == 0 {
                    Color32::from_rgb(180, 42, 54)
                } else {
                    LINE
                },
            );
        }
        icon(ui.painter(), area.center(), *button, TEXT);
        resp.widget_info(|| WidgetInfo::labeled(eframe::egui::Role::Button, true, *title));
        if resp.on_hover_text(*title).clicked() {
            match n {
                0 => ui.ctx().send_viewport_cmd(ViewportCommand::Close),
                1 => maximize(ui.ctx()),
                _ => ui.ctx().send_viewport_cmd(ViewportCommand::Minimized(true)),
            }
        }
    }
}

fn resize_edges(ui: &mut Ui, r: Rect) {
    if ui.input(|i| i.viewport().maximized.unwrap_or(false)) {
        return;
    }
    use eframe::egui::viewport::ResizeDirection::*;
    let (w, h) = (r.width(), r.height());
    for (n, (x, y, dx, dy, direction, cursor)) in [
        (7., 0., w - 14., 4., North, CursorIcon::ResizeVertical),
        (7., h - 4., w - 14., 4., South, CursorIcon::ResizeVertical),
        (0., 7., 4., h - 14., West, CursorIcon::ResizeHorizontal),
        (w - 4., 7., 4., h - 14., East, CursorIcon::ResizeHorizontal),
        (0., 0., 7., 7., NorthWest, CursorIcon::ResizeNwSe),
        (w - 7., h - 7., 7., 7., SouthEast, CursorIcon::ResizeNwSe),
        (w - 7., 0., 7., 7., NorthEast, CursorIcon::ResizeNeSw),
        (0., h - 7., 7., 7., SouthWest, CursorIcon::ResizeNeSw),
    ]
    .into_iter()
    .enumerate()
    {
        let area = Rect::from_min_size(r.min + vec2(x, y), vec2(dx, dy));
        if ui
            .interact(area, ui.scope_id().with(("resize", n)), Sense::drag())
            .on_hover_cursor(cursor)
            .drag_started()
        {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::BeginResize(direction));
        }
    }
}

fn entry(ui: &mut Ui, page: Page, selected: bool) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.), Sense::click());
    if selected || response.hovered() || response.has_focus() {
        ui.painter().rect_filled(
            r,
            9,
            Color32::from_white_alpha(if selected { 23 } else { 14 }),
        );
        if selected || response.has_focus() {
            ui.painter().rect_stroke(
                r,
                9,
                Stroke::new(1., Color32::from_white_alpha(66)),
                StrokeKind::Inside,
            );
        }
    }
    let origin = r.left_center();
    icon(
        ui.painter(),
        origin + vec2(17., 0.),
        page.icon(),
        if page == Page::Settings {
            DIM
        } else {
            LOGO_ORANGE
        },
    );
    label(
        ui.painter(),
        origin + vec2(34., 0.),
        page.title(),
        TEXT,
        14.,
    );
    response.widget_info(|| {
        WidgetInfo::labeled(eframe::egui::Role::Button, ui.is_enabled(), page.title())
    });
    response.clicked()
}

impl Console {
    fn sidebar(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 4.;
        ui.add_space(8.);
        let sections = [
            (
                "Historian",
                &[Page::Overview, Page::Tags, Page::Sources][..],
            ),
            (
                "Management",
                &[Page::Storage, Page::Backup, Page::History][..],
            ),
        ];
        for (group, pages) in sections {
            if !pages.iter().any(|&page| self.allowed(page)) {
                continue;
            }
            ui.horizontal(|ui| {
                ui.add_space(8.);
                ui.label(RichText::new(group).size(12.).color(DIM));
            });
            for &page in pages {
                if self.allowed(page) && entry(ui, page, self.page == page) {
                    self.visit(page);
                }
            }
            ui.add_space(16.);
        }
        if self.clients.is_none() {
            entry(ui, Page::Setup, true);
        } else {
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
                ui.add_space(4.);
                if entry(ui, Page::Settings, self.page == Page::Settings) {
                    self.visit(Page::Settings);
                }
                ui.separator();
            });
        }
    }

    fn header(&mut self, ui: &mut Ui) {
        let area = ui.max_rect();
        let y = area.center().y;
        let searchable = matches!(self.page, Page::Tags | Page::Sources);
        let refresh = matches!(
            self.page,
            Page::Overview | Page::Tags | Page::Sources | Page::Storage | Page::Settings
        );
        let role = self.current_role();
        let edge = area.right() - 148.;
        let mut x = edge;
        let mut slot = |width: f32| {
            let rect = Rect::from_center_size(pos2(x - width / 2., y), vec2(width, 32.));
            x -= width + 10.;
            rect
        };
        let profile = role.map(|r| (r, slot(if r == Role::TagAdmin { 181. } else { 125. })));
        let reload = refresh.then(|| slot(32.));
        let search = searchable.then(|| slot((area.width() - 716.).clamp(208., 272.)));
        let drag = Rect::from_min_max(pos2(area.left() + 211., area.top()), pos2(x, area.bottom()));
        window_controls(ui, area, drag);

        let p = ui.painter();
        let mark = area.left_center() + vec2(16., 0.);
        for (idx, color) in [TEXT, LOGO_ORANGE, TEXT].into_iter().enumerate() {
            let points = (0..=32)
                .map(|i| {
                    let t = i as f32 / 32.;
                    mark + vec2(
                        t * 23.,
                        idx as f32 * 7.5 - 7.5 + (t * std::f32::consts::TAU).sin() * 1.75,
                    )
                })
                .collect();
            p.add(Shape::line(points, Stroke::new(3.4, color)));
        }
        label(p, mark + vec2(34., 0.), "RustyHistorian", TEXT, 17.);
        p.vline(
            area.left() + 212.,
            y - 11. ..=y + 11.,
            Stroke::new(1., LINE),
        );
        label(
            p,
            area.left_center() + vec2(225., 0.),
            "Administration",
            DIM,
            15.,
        );
        if role.is_some() {
            p.vline(edge + 6., y - 11. ..=y + 11., Stroke::new(1., LINE));
        }
        let menu = Rect::from_center_size(area.left_center() + vec2(185., 0.), vec2(30., 32.));
        if header_button(ui, menu, Icon::Menu, "Toggle navigation") {
            self.collapsed = !self.collapsed;
        }

        if self.pending.is_some() {
            ui.disable();
        }
        if let Some((role, button)) = profile {
            let resp = ui.interact(button, ui.scope_id().with("profile"), Sense::click());
            resp.widget_info(|| {
                WidgetInfo::labeled(eframe::egui::Role::Button, ui.is_enabled(), "Profile")
            });
            if resp.hovered() || resp.has_focus() {
                ui.painter().rect_filled(button, 7, LINE);
            }
            let start = button.left_center();
            icon(
                ui.painter(),
                start + vec2(17., 0.),
                Icon::Profile,
                LOGO_ORANGE,
            );
            label(ui.painter(), start + vec2(35., 0.), role.title(), TEXT, 14.);
            let tip = button.right_center() - vec2(15., 0.);
            ui.painter().line(
                vec![
                    tip + vec2(-4., -2.),
                    tip + vec2(0., 2.),
                    tip + vec2(4., -2.),
                ],
                Stroke::new(1.4, DIM),
            );
            Popup::menu(&resp).show(|ui| {
                if let Some(all) = &self.clients {
                    ui.label(format!("127.0.0.1:{}", all[0].port));
                }
                ui.separator();
                if ui.button("Settings").clicked() {
                    self.visit(Page::Settings);
                    ui.close();
                }
                if ui.button("Change profile…").clicked() {
                    self.change_profile(ui.ctx());
                    ui.close();
                }
            });
        }
        if let Some(r) = reload
            && header_button(ui, r, Icon::Refresh, "Refresh service data")
        {
            self.refresh();
        }
        if let Some(r) = search {
            self.header_search(ui, r);
        }
    }

    fn header_search(&mut self, ui: &mut Ui, area: Rect) {
        let id = Id::unique("header search");
        let p = ui.painter();
        p.rect_filled(area, 7, Color32::from_black_alpha(52));
        p.rect_stroke(
            area,
            7,
            Stroke::new(
                1.,
                if ui.memory(|m| m.has_focus(id)) {
                    CONTROL_ACCENT
                } else {
                    LINE
                },
            ),
            StrokeKind::Inside,
        );
        let action = Rect::from_center_size(area.left_center() + vec2(16., 0.), vec2(30., 30.));
        let search = header_button(ui, action, Icon::Search, "Search by name");
        let edit = Rect::from_min_max(area.min + vec2(32., 2.), area.max - vec2(28., 2.));
        let response = ui.put(
            edit,
            TextEdit::singleline(&mut self.filter)
                .id(id)
                .frame(Frame::NONE)
                .align(Align2::LEFT_CENTER)
                .desired_width(edit.width())
                .hint_text("Search tag names"),
        );
        let clear = !self.filter.is_empty()
            && header_button(
                ui,
                action.translate(vec2(area.width() - 32., 0.)),
                Icon::Close,
                "Clear search",
            );
        if clear {
            self.filter.clear();
        }
        if clear || search || (response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
            self.tags.reset();
            self.refresh();
        }
    }

    fn footer(&self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 7.;
            let current = self.refreshed.is_some() && self.error.is_empty();
            glyph(
                ui,
                Icon::Dot,
                if self.pending.is_some() {
                    GOLD
                } else if current && self.refreshed.is_some_and(|t| t.elapsed().as_secs() < 30) {
                    GOOD
                } else {
                    DIM
                },
            );
            let status = if self.pending.is_some() {
                "Request in progress"
            } else if current {
                "Local HTTPS"
            } else if self.clients.is_none() {
                "Local profile"
            } else {
                "Status unknown"
            };
            ui.colored_label(DIM, status);
            if let Some(clients) = &self.clients {
                ui.separator();
                ui.colored_label(DIM, format!("127.0.0.1:{}", clients[0].port));
                ui.separator();
                ui.colored_label(DIM, self.current_role().unwrap_or(clients[0].role).title());
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if current && let Some(time) = self.refreshed {
                    ui.colored_label(DIM, format!("Updated {} s ago", time.elapsed().as_secs()));
                }
                if let Some(rows) = self.data["tags"].as_array() {
                    ui.separator();
                    ui.label(format!("{} tags", rows.len()));
                }
            });
        });
    }

    pub(super) fn layout(&mut self, ui: &mut Ui) {
        let full = ui.max_rect();
        glass(ui.painter(), full);
        let r = full.shrink(5.);
        let at = |x, y, w, h| Rect::from_min_size(r.min + vec2(x, y), vec2(w, h));
        let (w, h) = (r.width(), r.height());
        let left = if self.collapsed { 4. } else { 212. };
        let busy = self.pending.is_some();
        region(ui, at(0., 0., w, 52.), "header", |ui| self.header(ui));
        if !self.collapsed {
            region(ui, at(4., 56., left - 13., h - 58.), "sidebar", |ui| {
                if busy {
                    ui.disable();
                }
                self.sidebar(ui);
            });
        }
        let main = at(left, 56., w - left - 3., h - 59.);
        ui.painter()
            .rect_filled(main, 8, Color32::from_black_alpha(64));
        ui.painter()
            .rect_stroke(main, 8, Stroke::new(1., LINE), StrokeKind::Inside);
        let bar = main.bottom() - 32.;
        ui.painter()
            .hline(main.x_range(), bar, Stroke::new(1., LINE));
        region(
            ui,
            Rect::from_min_max(main.min + vec2(14., 10.), main.max - vec2(14., 38.)),
            "main",
            |ui| {
                ScrollArea::both()
                    .auto_shrink([false, false])
                    .id_salt(("scroll", self.page.title()))
                    .show(ui, |ui| self.content(ui));
            },
        );
        region(
            ui,
            Rect::from_min_max(pos2(main.left() + 14., bar), main.max - vec2(14., 0.)),
            "status",
            |ui| self.footer(ui),
        );
        resize_edges(ui, full);
    }
}

#[test]
fn single_title_strip_keeps_search_contextual_at_minimum_width() {
    for page in [Page::Tags, Page::Sources, Page::Storage, Page::Setup] {
        let ctx = Context::default();
        theme(&ctx);
        let mut console = Console {
            page,
            ..Default::default()
        };
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(934., 530.))),
                ..Default::default()
            },
            |ui| console.layout(ui),
        );
        output.textures_delta.clear();
        let words: Vec<_> = output
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                Shape::Text(t) if t.pos.y < 86. => Some(t.galley.text()),
                _ => None,
            })
            .collect();
        assert!(
            words.contains(&"RustyHistorian") && words.contains(&"Administration"),
            "{words:?}"
        );
        assert!(!words.contains(&"Local historian"));
        let search = ctx.read_response(Id::unique("header search"));
        assert_eq!(search.is_some(), matches!(page, Page::Tags | Page::Sources));
        if let Some(r) = search {
            assert!(
                r.rect.width() >= 140. && r.rect.top() >= 0. && r.rect.bottom() < 60.,
                "{:?}",
                r.rect
            );
        }
    }
}

#[test]
fn title_bar_actions_do_not_navigate_or_drag_the_window() {
    let ctx = Context::default();
    theme(&ctx);
    let mut console = Console {
        page: Page::Tags,
        filter: "Feed".into(),
        ..Console::default()
    };
    let mut frame = |events: Vec<Event>| {
        let mut output = ctx.run_ui(
            RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(934., 530.))),
                events,
                ..Default::default()
            },
            |ui| console.layout(ui),
        );
        output.textures_delta.clear();
        assert!(
            !output
                .viewport_output
                .values()
                .flat_map(|v| &v.commands)
                .any(|c| matches!(c, ViewportCommand::StartDrag | ViewportCommand::Close))
        );
    };
    frame(vec![]);
    let field = ctx.read_response(Id::unique("header search")).unwrap().rect;
    for pos in [pos2(field.right() + 12., field.center().y), pos2(190., 31.)] {
        for pressed in [true, false] {
            frame(vec![
                Event::PointerMoved(pos),
                Event::PointerButton {
                    pos,
                    button: PointerButton::Primary,
                    pressed,
                    modifiers: Modifiers::NONE,
                },
            ]);
        }
    }
    assert!(console.filter.is_empty());
    assert!(console.collapsed);
    assert_eq!(console.page, Page::Tags);
}

#[test]
fn navigation_uses_the_orange_from_the_product_mark() {
    let ctx = Context::default();
    theme(&ctx);
    let mut frame = ctx.run_ui(RawInput::default(), |ui| {
        entry(ui, Page::Sources, false);
    });
    frame.textures_delta.clear();
    let strokes: Vec<_> = frame
        .shapes
        .iter()
        .filter_map(|s| match &s.shape {
            Shape::Rect(r) if r.rect.width() == 14. && r.rect.height() == 6. => {
                Some(r.stroke.color)
            }
            _ => None,
        })
        .collect();
    let mark = include_str!("../../../assets/brand/mark.svg");
    assert!(mark.contains("#FF602E"));
    assert_eq!(strokes, [Color32::from_rgb(255, 96, 46); 2]);
}
