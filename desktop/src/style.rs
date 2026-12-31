// Copyright 2026 Dimitrios Zografos
// SPDX-License-Identifier: Apache-2.0

use eframe::egui::{self, *};

pub const TEXT: Color32 = Color32::from_rgb(240, 239, 243);
pub const DIM: Color32 = Color32::from_rgb(181, 179, 187);
pub const LINE: Color32 = Color32::from_rgba_premultiplied(26, 26, 26, 26);
pub const LOGO_ORANGE: Color32 = Color32::from_rgb(255, 96, 46);
pub const CONTROL_ACCENT: Color32 = Color32::from_rgb(221, 164, 244);
pub const GOOD: Color32 = Color32::from_rgb(119, 220, 174);
pub const ERROR: Color32 = Color32::from_rgb(255, 154, 144);
pub const GOLD: Color32 = Color32::from_rgb(244, 194, 111);
pub const BLUE: Color32 = Color32::from_rgb(144, 192, 246);

pub fn theme(ctx: &Context) {
    ctx.set_theme(Theme::Dark);
    ctx.global_style_mut(|s| {
        s.spacing.item_spacing = vec2(10., 7.);
        s.spacing.button_padding = vec2(11., 6.);
        s.spacing.interact_size.y = 28.;
        s.visuals.override_text_color = Some(TEXT);
        s.visuals.panel_fill = Color32::TRANSPARENT;
        s.visuals.window_fill = Color32::from_gray(31);
        s.visuals.extreme_bg_color = Color32::from_black_alpha(62);
        s.visuals.widgets.inactive.bg_fill = Color32::from_white_alpha(16);
        s.visuals.widgets.inactive.bg_stroke = Stroke::new(1., Color32::from_white_alpha(34));
        s.visuals.widgets.hovered.bg_fill = Color32::from_gray(55);
        s.visuals.widgets.hovered.bg_stroke = Stroke::new(1., Color32::from_gray(96));
        s.visuals.widgets.active.bg_fill = Color32::from_gray(74);
        s.visuals.widgets.noninteractive.bg_stroke = Stroke::new(1., LINE);
        s.visuals.selection.bg_fill = Color32::from_rgb(83, 61, 97);
        s.visuals.selection.stroke = Stroke::new(1., CONTROL_ACCENT);
        for (style, sz) in [
            (TextStyle::Small, 12.),
            (TextStyle::Body, 14.),
            (TextStyle::Button, 14.),
            (TextStyle::Heading, 18.),
        ] {
            s.text_styles.insert(style, FontId::proportional(sz));
        }
    });
}

// One translucent window surface. A quiet reflection remains visible on
// compositors that flatten window alpha. Controls and labels stay opaque.
pub fn glass(p: &Painter, r: Rect) {
    let mut m = Mesh::default();
    let bands = 144u32;
    let slices = 54u32;
    for j in 0..=slices {
        let v = j as f32 / slices as f32;
        for i in 0..=bands {
            let u = i as f32 / bands as f32;
            let x = u + 0.58 * v - 0.09 * (v * 5.).sin();
            let shine = |center: f32, width: f32| (-((x - center) / width).powi(2)).exp();
            let b = (12.
                + 9. * shine(0.35, 0.28)
                + 14. * shine(0.66, 0.14)
                + 10. * shine(0.51, 0.038)
                + 8. * shine(0.92 + 0.12 * (v * 6.).cos(), 0.022) * (1. - v * 0.7)
                + 4. * shine(1.38, 0.18)) as u8;
            m.colored_vertex(
                r.min + vec2(u * r.width(), v * r.height()),
                Color32::from_rgba_unmultiplied(b, b, b + 1, 226),
            );
            if i > 0 && j > 0 {
                let k = j * (bands + 1) + i;
                m.add_triangle(k - bands - 2, k - bands - 1, k);
                m.add_triangle(k, k - 1, k - bands - 2);
            }
        }
    }
    p.add(Shape::mesh(m));
    p.rect_stroke(
        r,
        7,
        Stroke::new(1., Color32::from_white_alpha(50)),
        StrokeKind::Inside,
    );
}

#[derive(Clone, Copy)]
pub enum Icon {
    Home,
    Tags,
    Source,
    Disk,
    Backup,
    Gear,
    Recent,
    Folder,
    Search,
    Refresh,
    Plus,
    Menu,
    Profile,
    Close,
    Min,
    Max,
    Check,
    Edit,
    Info,
    Grid,
    Key,
    Sort,
    File,
    Dot,
}

pub fn icon(p: &Painter, center: Pos2, i: Icon, c: Color32) {
    let a = |x: f32, y: f32| center + vec2(x, y);
    let s = Stroke::new(1.42, c);
    let path = |pts: &[(f32, f32)]| {
        p.line(pts.iter().map(|(x, y)| a(*x, *y)).collect(), s);
    };
    let circle = |x, y, r| {
        p.circle_stroke(a(x, y), r, s);
    };
    let rect = |x, y, w, h| {
        p.rect_stroke(
            Rect::from_min_size(a(x, y), vec2(w, h)),
            2,
            s,
            StrokeKind::Inside,
        );
    };
    use Icon::*;
    match i {
        Home => path(&[
            (-7., -1.),
            (0., -7.),
            (7., -1.),
            (7., 6.),
            (2., 6.),
            (2., 1.),
            (-2., 1.),
            (-2., 6.),
            (-7., 6.),
            (-7., -1.),
        ]),
        Tags => {
            path(&[
                (-7., -7.),
                (0., -7.),
                (7., 0.),
                (0., 7.),
                (-7., 0.),
                (-7., -7.),
            ]);
            circle(-3., -3., 1.);
        }
        Source => {
            rect(-7., -7., 14., 6.);
            rect(-7., 1., 14., 6.);
            for y in [-4., 4.] {
                path(&[(-4., y), (-2., y)]);
            }
        }
        Disk => {
            rect(-8., -6., 16., 12.);
            path(&[(-7., 0.), (7., 0.)]);
            path(&[(3., 3.), (5., 3.)]);
        }
        Backup => {
            rect(-7., -4., 14., 11.);
            rect(-8., -7., 16., 4.);
            path(&[(-2., 0.), (2., 0.)]);
        }
        Recent => {
            circle(0., 0., 6.7);
            path(&[(0., -4.), (0., 0.), (3., 2.)]);
        }
        Gear => {
            circle(0., 0., 2.2);
            circle(0., 0., 5.6);
            for n in 0..8 {
                let v = Vec2::angled(n as f32 * std::f32::consts::FRAC_PI_4);
                p.line_segment([center + v * 5.7, center + v * 8.], Stroke::new(2., c));
            }
        }
        Folder => path(&[
            (-7., 5.),
            (-7., -6.),
            (-2., -6.),
            (0., -4.),
            (7., -4.),
            (7., 5.),
            (-7., 5.),
        ]),
        Search => {
            circle(-1., -1., 5.);
            path(&[(2.5, 2.5), (7., 7.)]);
        }
        Refresh => {
            path(&[(6., -6.), (6., -1.), (1., -1.)]);
            path(
                &(0..26)
                    .map(|k| {
                        let v = Vec2::angled(-0.2 - k as f32 * 0.215) * 6.2;
                        (v.x, v.y)
                    })
                    .collect::<Vec<_>>(),
            );
        }
        Plus => {
            path(&[(-6., 0.), (6., 0.)]);
            path(&[(0., -6.), (0., 6.)]);
        }
        Menu => {
            rect(-7., -6., 14., 12.);
            path(&[(-2., -5.), (-2., 5.)]);
        }
        Profile => {
            circle(0., -3.5, 3.3);
            path(&[
                (-6., 7.),
                (-6., 5.),
                (-5., 3.),
                (-3., 2.),
                (3., 2.),
                (5., 3.),
                (6., 5.),
                (6., 7.),
            ]);
        }
        Close => {
            path(&[(-5., -5.), (5., 5.)]);
            path(&[(-5., 5.), (5., -5.)]);
        }
        Min => path(&[(-5., 0.), (5., 0.)]),
        Max => rect(-5., -5., 11., 11.),
        Check => path(&[(-5., 0.), (-1., 4.), (6., -4.)]),
        Edit => path(&[
            (-6., 6.),
            (-5., 2.),
            (4., -7.),
            (7., -4.),
            (-2., 5.),
            (-6., 6.),
        ]),
        Grid => {
            for x in [-7., 1.] {
                for y in [-7., 1.] {
                    rect(x, y, 6., 6.);
                }
            }
        }
        Info => {
            circle(0., 0., 7.);
            path(&[(0., -1.), (0., 4.)]);
            p.circle_filled(a(0., -4.), 1., c);
        }
        Key => {
            circle(-3., -3., 4.);
            path(&[(0., 0.), (6., 6.), (7., 4.)]);
        }
        Sort => {
            path(&[(-6., -4.), (6., -4.)]);
            path(&[(-6., 0.), (3., 0.)]);
            path(&[(-6., 4.), (0., 4.)]);
        }
        File => {
            rect(-6., -7., 12., 14.);
            path(&[(-3., 0.), (3., 0.)]);
            path(&[(-3., 3.), (1., 3.)]);
        }
        Dot => {
            p.circle_filled(center, 3.8, c);
        }
    }
}

pub fn label(p: &Painter, pos: Pos2, s: &str, color: Color32, size: f32) {
    p.text(
        pos,
        Align2::LEFT_CENTER,
        s,
        FontId::proportional(size),
        color,
    );
}

pub fn tool(ui: &mut Ui, i: Icon, title: &str) -> bool {
    let (r, response) = ui.allocate_exact_size(vec2(29., 28.), Sense::click());
    let hover = response.hovered() || response.has_focus();
    if hover {
        ui.painter().rect_filled(r, 5, LINE);
    }
    icon(
        ui.painter(),
        r.center(),
        i,
        if ui.is_enabled() { TEXT } else { DIM },
    );
    response
        .widget_info(|| WidgetInfo::labeled(eframe::egui::Role::Button, ui.is_enabled(), title));
    response.on_hover_text(title).clicked()
}

pub fn glyph(ui: &mut Ui, i: Icon, c: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(17., 20.), Sense::hover());
    icon(ui.painter(), r.center(), i, c);
}

pub fn highlight(ui: &mut Ui, title: &str) -> bool {
    ui.add(
        egui::Button::new(RichText::new(title).color(Color32::from_gray(22)))
            .fill(CONTROL_ACCENT)
            .stroke(Stroke::NONE)
            .corner_radius(5),
    )
    .clicked()
}

pub fn panel(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    egui::Frame::new()
        .fill(Color32::from_white_alpha(5))
        .stroke(Stroke::new(1., LINE))
        .corner_radius(8)
        .inner_margin(16)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            content(ui);
        });
}
