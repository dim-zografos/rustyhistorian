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

fn window_controls(ui: &mut Ui, r: Rect) {
    let drag = Rect::from_min_max(
        pos2(r.left() + 248., r.top()),
        pos2(r.right() - 145., r.bottom()),
    );
    let response = ui.interact(drag, ui.scope_id().with("drag"), Sense::click_and_drag());
    if response.double_clicked() {
        maximize(ui.ctx());
    }
    if response.drag_started() {
        ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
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
        if page == Page::Settings { DIM } else { ACCENT },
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
        window_controls(ui, area);
        let y = area.center().y;
        let menu = Rect::from_center_size(pos2(area.left() + 22., y), vec2(32., 28.));
        let resp = ui.interact(menu, ui.scope_id().with("side"), Sense::click());
        if resp.hovered() {
            ui.painter().rect_filled(menu, 5, LINE);
        }
        icon(ui.painter(), menu.center(), Icon::Menu, TEXT);
        if resp.on_hover_text("Toggle navigation").clicked() {
            self.collapsed = !self.collapsed;
        }
        let tab = Rect::from_min_size(
            pos2(area.left() + 44., area.top() + 4.),
            vec2(197., area.height() - 4.),
        );
        ui.painter()
            .rect_filled(tab, 7, Color32::from_white_alpha(17));
        ui.painter()
            .rect_stroke(tab, 7, Stroke::new(1., LINE), StrokeKind::Inside);
        icon(
            ui.painter(),
            tab.left_center() + vec2(19., 0.),
            self.page.icon(),
            ACCENT,
        );
        label(
            ui.painter(),
            tab.left_center() + vec2(36., 0.),
            self.page.title(),
            TEXT,
            14.,
        );
        let mark = area.center() - vec2(59., 0.);
        for (idx, color) in [TEXT, Color32::from_rgb(255, 96, 46), TEXT]
            .into_iter()
            .enumerate()
        {
            let points = (0..=24)
                .map(|i| {
                    let t = i as f32 / 24.;
                    mark + vec2(
                        t * 17.,
                        idx as f32 * 6. - 6. + (t * std::f32::consts::TAU).sin() * 1.3,
                    )
                })
                .collect();
            ui.painter()
                .add(Shape::line(points, Stroke::new(2.6, color)));
        }
        label(
            ui.painter(),
            mark + vec2(26., 0.),
            "RustyHistorian",
            DIM,
            14.,
        );
    }

    fn toolbar(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            ui.spacing_mut().item_spacing.x = 6.;
            ui.add_enabled_ui(!self.back.is_empty(), |ui| {
                if tool(ui, Icon::Back, "Back")
                    && let Some(p) = self.back.pop()
                {
                    self.forward.push(self.page);
                    self.open(p);
                }
            });
            ui.add_enabled_ui(!self.forward.is_empty(), |ui| {
                if tool(ui, Icon::Next, "Forward")
                    && let Some(p) = self.forward.pop()
                {
                    self.back.push(self.page);
                    self.open(p);
                }
            });
            if !matches!(self.page, Page::Backup | Page::History | Page::Setup)
                && tool(ui, Icon::Refresh, "Refresh service data")
            {
                self.refresh();
            }
            let searchable = matches!(self.page, Page::Tags | Page::Sources);
            let width = ui.available_width() - if searchable { 302. } else { 68. };
            Frame::new()
                .corner_radius(17)
                .inner_margin(Margin::symmetric(13, 1))
                .fill(Color32::from_black_alpha(30))
                .stroke(Stroke::new(1., LINE))
                .show(ui, |ui| {
                    ui.set_width((width - 28.).max(200.));
                    ui.horizontal(|ui| {
                        if tool(ui, Icon::Home, "Start page") {
                            self.visit(self.home());
                        }
                        glyph(ui, Icon::Chevron, DIM);
                        ui.label("Local historian");
                        glyph(ui, Icon::Chevron, DIM);
                        ui.strong(self.page.title());
                    });
                });
            if searchable {
                let r = ui.add(
                    TextEdit::singleline(&mut self.filter)
                        .desired_width(181.)
                        .hint_text("Search tag names"),
                );
                if tool(ui, Icon::Search, "Search by name")
                    || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)))
                {
                    self.tags.reset();
                    self.refresh();
                }
            }
            ui.menu_button("Profile", |ui| {
                if let Some(clients) = &self.clients {
                    ui.label(format!("127.0.0.1:{}", clients[0].port));
                    ui.separator();
                    if ui.button("Settings").clicked() {
                        self.visit(Page::Settings);
                        ui.close();
                    }
                    if ui.button("Change profile…").clicked() {
                        self.change_profile(ui.ctx());
                        ui.close();
                    }
                } else {
                    ui.label("Choose a local profile");
                }
            });
        });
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
        region(ui, at(0., 0., w, 37.), "header", |ui| self.header(ui));
        region(ui, at(5., 40., w - 14., 42.), "toolbar", |ui| {
            if busy {
                ui.disable();
            }
            self.toolbar(ui);
        });
        if !self.collapsed {
            region(ui, at(4., 86., left - 13., h - 88.), "sidebar", |ui| {
                if busy {
                    ui.disable();
                }
                self.sidebar(ui);
            });
        }
        let main = at(left, 86., w - left - 3., h - 89.);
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
