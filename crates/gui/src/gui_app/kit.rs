// SPDX-License-Identifier: GPL-3.0-or-later
//! Components of the version 3 design by freyandere (#167): raised buttons and
//! cards, recessed fields, one accent action per screen, colour only for meaning.
use super::*;
use egui::text::{LayoutJob, TextWrapping};
use egui::{Align, Align2, Galley, Layout, Painter, Response, UiBuilder, WidgetInfo, WidgetType};

pub(super) fn raised(p: &Palette) -> Color32 {
    if p.dark {
        p.bg_surface_alt
    } else {
        Color32::WHITE
    }
}

/// A raised surface: soft shadow, fill, and a thin light edge on top.
pub(super) fn lift(painter: &Painter, p: &Palette, rect: Rect, radius: u8, fill: Color32) {
    let shadow = egui::epaint::Shadow {
        offset: [0, 2],
        blur: 7,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 105 } else { 42 }),
    };
    painter.add(shadow.as_shape(rect, CornerRadius::same(radius)));
    painter.rect_filled(rect, radius, fill);
    if p.dark {
        let r = f32::from(radius) * 0.75;
        painter.hline(
            rect.left() + r..=rect.right() - r,
            rect.top() + 0.5,
            Stroke::new(1.0_f32, Color32::from_white_alpha(20)),
        );
    }
}

fn ring(painter: &Painter, p: &Palette, rect: Rect, radius: u8) {
    painter.rect_stroke(
        rect.expand(3.),
        radius + 3,
        Stroke::new(2.0_f32, p.accent),
        egui::StrokeKind::Middle,
    );
}

/// Lays a text out on one line and shortens it to `width`.
fn line(painter: &Painter, s: &str, font: egui::FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::simple_singleline(s.to_owned(), font, color);
    job.wrap = TextWrapping::truncate_at_width(width.max(8.));
    painter.layout_job(job)
}

fn put(painter: &Painter, pos: Pos2, align: Align2, g: Arc<Galley>, strong: bool) -> Rect {
    let r = align.anchor_size(pos, g.size());
    // Windows ships Bahnschrift as one variable font and egui only draws its
    // regular weight. A second pass a third of a point aside gives the semi-bold.
    if strong {
        painter.galley(
            r.min + Vec2::new(0.35, 0.),
            Arc::clone(&g),
            Color32::PLACEHOLDER,
        );
    }
    painter.galley(r.min, g, Color32::PLACEHOLDER);
    r
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Face {
    Head,
    Semi,
    Body,
}

pub(super) struct Pen<'a> {
    pub painter: &'a Painter,
}
impl Pen<'_> {
    #[allow(clippy::too_many_arguments)]
    pub fn text(
        &self,
        pos: Pos2,
        align: Align2,
        s: &str,
        face: Face,
        size: f32,
        color: Color32,
        width: f32,
    ) -> Rect {
        let font = match face {
            Face::Head => font_bold(size),
            Face::Semi => font_semibold(size),
            Face::Body => font_regular(size),
        };
        put(
            self.painter,
            pos,
            align,
            line(self.painter, s, font, color, width),
            face == Face::Head,
        )
    }
}

/// Heading that wraps and is exposed to screen readers.
pub(super) fn head(ui: &mut Ui, p: &Palette, s: &str, size: f32) -> Response {
    let g = ui.painter().layout(
        s.to_owned(),
        font_bold(size),
        p.text_primary,
        ui.available_width(),
    );
    let (r, resp) = ui.allocate_exact_size(g.size(), Sense::hover());
    put(ui.painter(), r.min, Align2::LEFT_TOP, g, true);
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, s));
    resp
}
pub(super) fn small(ui: &mut Ui, p: &Palette, s: impl Into<String>) -> Response {
    ui.label(
        RichText::new(s.into())
            .font(font_regular(12.75))
            .color(p.text_secondary),
    )
}
pub(super) fn body(ui: &mut Ui, p: &Palette, s: impl Into<String>) -> Response {
    ui.label(
        RichText::new(s.into())
            .font(font_regular(14.))
            .color(p.text_secondary),
    )
}
pub(super) fn gap(ui: &mut Ui) {
    ui.add_space(26.);
}

/// 20-unit line icons of the mockup.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum G {
    Route,
    Bars,
    Lines,
    Gear,
    Info,
    Check,
    Warn,
    Down,
    Up,
    X,
    Back,
    Plus,
    Theme,
    Chat,
    Git,
}

pub(super) fn glyph(painter: &Painter, c: Pos2, size: f32, g: G, color: Color32) {
    let k = size / 20.;
    let at = |x: f32, y: f32| c + Vec2::new((x - 10.) * k, (y - 10.) * k);
    let st = Stroke::new((1.5 * k).max(1.25), color);
    let path = |pts: &[(f32, f32)]| {
        painter.add(egui::Shape::line(
            pts.iter().map(|&(x, y)| at(x, y)).collect(),
            st,
        ));
    };
    let curve = |a: (f32, f32), b: (f32, f32), d: (f32, f32), e: (f32, f32)| {
        painter.add(egui::epaint::CubicBezierShape::from_points_stroke(
            [at(a.0, a.1), at(b.0, b.1), at(d.0, d.1), at(e.0, e.1)],
            false,
            Color32::TRANSPARENT,
            st,
        ));
    };
    let circle = |x: f32, y: f32, r: f32| {
        painter.circle_stroke(at(x, y), r * k, st);
    };
    match g {
        G::Route => {
            circle(4.5, 15.5, 2.);
            circle(15.5, 4.5, 2.);
            path(&[(6.5, 15.5), (12., 15.5)]);
            curve((12., 15.5), (16., 15.5), (16., 9.5), (12., 9.5));
            path(&[(12., 9.5), (8., 9.5)]);
            curve((8., 9.5), (4.7, 9.5), (4.7, 4.5), (8., 4.5));
            path(&[(8., 4.5), (13.5, 4.5)]);
        }
        G::Bars => {
            for (x, y) in [(3., 9.5), (8., 4.), (13., 7.5), (18., 12.)] {
                path(&[(x, 16.), (x, y)]);
            }
        }
        G::Lines => {
            curve((2.5, 13.), (6., 13.), (5.5, 6.), (8.5, 6.));
            curve((8.5, 6.), (11.5, 6.), (11.5, 11.), (17.5, 11.));
            curve((2.5, 16.), (8., 16.), (9., 11.), (17.5, 7.));
        }
        G::Gear => {
            path(&[(3., 6.), (10., 6.)]);
            path(&[(14., 6.), (17., 6.)]);
            path(&[(3., 14.), (6., 14.)]);
            path(&[(10., 14.), (17., 14.)]);
            circle(12., 6., 2.);
            circle(8., 14., 2.);
        }
        G::Info => {
            circle(10., 10., 7.);
            path(&[(10., 9.), (10., 13.5)]);
            painter.circle_filled(at(10., 6.4), 0.95 * k, color);
        }
        G::Check => path(&[(4.5, 10.5), (8., 14.), (15.5, 6.)]),
        G::Warn => {
            path(&[(10., 3.), (17.5, 16.5), (2.5, 16.5), (10., 3.), (10.5, 3.9)]);
            path(&[(10., 8.), (10., 12.)]);
            painter.circle_filled(at(10., 14.3), 0.95 * k, color);
        }
        G::Down => path(&[(5., 8.), (10., 13.), (15., 8.)]),
        G::Up => path(&[(5., 12.), (10., 7.), (15., 12.)]),
        G::X => {
            path(&[(5., 5.), (15., 15.)]);
            path(&[(15., 5.), (5., 15.)]);
        }
        G::Back => path(&[(12., 5.), (7., 10.), (12., 15.)]),
        G::Plus => {
            path(&[(10., 4.), (10., 16.)]);
            path(&[(4., 10.), (16., 10.)]);
        }
        G::Theme => {
            circle(10., 10., 6.5);
            let half = (0..=20)
                .map(|i| {
                    let a = std::f32::consts::PI * (i as f32 / 20. - 0.5);
                    at(10. + 6.5 * a.cos(), 10. + 6.5 * a.sin())
                })
                .collect();
            painter.add(egui::Shape::convex_polygon(half, color, Stroke::NONE));
        }
        G::Chat => {
            path(&[
                (4., 4.5),
                (16., 4.5),
                (17.5, 6.),
                (17.5, 13.),
                (16., 14.5),
                (9.5, 14.5),
                (6., 17.5),
                (6., 14.5),
                (4., 14.5),
                (2.5, 13.),
                (2.5, 6.),
                (4., 4.5),
                (4.6, 4.5),
            ]);
            path(&[(6.5, 8.), (13.5, 8.)]);
            path(&[(6.5, 11.), (11., 11.)]);
        }
        G::Git => {
            circle(6., 4.5, 1.8);
            circle(6., 15.5, 1.8);
            circle(14., 7., 1.8);
            path(&[(6., 6.3), (6., 13.7)]);
            curve((14., 8.8), (14., 12.5), (6., 10.), (6., 13.7));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Main,
    Raised,
    Quiet,
}

pub(super) struct Btn<'a> {
    label: &'a str,
    kind: Kind,
    icon: Option<G>,
    trail: Option<G>,
    enabled: bool,
}
impl<'a> Btn<'a> {
    pub fn new(label: &'a str, kind: Kind) -> Self {
        Self {
            label,
            kind,
            icon: None,
            trail: None,
            enabled: true,
        }
    }
    pub fn icon(mut self, g: G) -> Self {
        self.icon = Some(g);
        self
    }
    pub fn trail(mut self, g: G) -> Self {
        self.trail = Some(g);
        self
    }
    pub fn enabled(mut self, on: bool) -> Self {
        self.enabled = on;
        self
    }
    pub fn show(self, ui: &mut Ui, p: &Palette) -> Response {
        let main = self.kind == Kind::Main;
        let (h, pad, radius) = if main { (50., 30., 16) } else { (38., 15., 12) };
        let font = if main {
            font_bold(17.)
        } else {
            font_semibold(13.75)
        };
        let ink = match (self.enabled, self.kind) {
            (false, _) => p.text_dim.gamma_multiply(0.75),
            (_, Kind::Main) => p.on_accent,
            (_, Kind::Raised) => p.text_primary,
            (_, Kind::Quiet) => p.text_secondary,
        };
        let extra = 22. * (u8::from(self.icon.is_some()) + u8::from(self.trail.is_some())) as f32;
        let probe = ui
            .painter()
            .layout_no_wrap(self.label.to_owned(), font.clone(), ink);
        let size = Vec2::new(probe.size().x + extra + 2. * pad, h);
        let sense = if self.enabled {
            Sense::click()
        } else {
            Sense::hover()
        };
        let (rect, resp) = ui.allocate_exact_size(size, sense);
        let hot = self.enabled && resp.hovered();
        if hot {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        let ink = if hot && self.kind == Kind::Quiet {
            p.text_primary
        } else {
            ink
        };
        let painter = ui.painter();
        if main && self.enabled {
            let glow = egui::epaint::Shadow {
                offset: [0, 5],
                blur: 26,
                spread: 0,
                color: p
                    .accent_fill
                    .gamma_multiply(if p.dark { 0.22 } else { 0.35 }),
            };
            painter.add(glow.as_shape(rect, CornerRadius::same(radius)));
            painter.rect_filled(
                rect,
                radius,
                if hot {
                    p.accent_fill_hover
                } else {
                    p.accent_fill
                },
            );
        } else if main || self.kind == Kind::Raised {
            if self.enabled {
                let on_card = ui.visuals().widgets.noninteractive.bg_fill == raised(p) && p.dark;
                let base = if on_card { p.bg_elevated } else { raised(p) };
                lift(
                    painter,
                    p,
                    rect,
                    radius,
                    if hot {
                        base.lerp_to_gamma(p.text_primary, 0.06)
                    } else {
                        base
                    },
                );
            } else {
                painter.rect_filled(rect, radius, raised(p));
            }
        } else if hot {
            painter.rect_filled(rect, radius, raised(p));
        }
        if resp.has_focus() {
            ring(painter, p, rect, radius);
        }
        let mut x = rect.left() + pad;
        if let Some(g) = self.icon {
            glyph(painter, Pos2::new(x + 7., rect.center().y), 16., g, ink);
            x += 22.;
        }
        let g = painter.layout_no_wrap(self.label.to_owned(), font, ink);
        let w = g.size().x;
        put(
            painter,
            Pos2::new(x, rect.center().y),
            Align2::LEFT_CENTER,
            g,
            main,
        );
        if let Some(g) = self.trail {
            glyph(
                painter,
                Pos2::new(x + w + 14., rect.center().y),
                15.,
                g,
                ink,
            );
        }
        let (name, on) = (self.label.to_owned(), self.enabled);
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, on, &name));
        resp
    }
}

pub(super) fn icon_btn(ui: &mut Ui, p: &Palette, g: G, name: &str, enabled: bool) -> Response {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(34.), sense);
    paint_icon_btn(ui, p, rect, &resp, g, enabled);
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, name));
    resp.on_hover_text(name)
}
fn paint_icon_btn(ui: &Ui, p: &Palette, rect: Rect, resp: &Response, g: G, enabled: bool) {
    if enabled && resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        ui.painter().rect_filled(rect, 10, p.bg_elevated);
    }
    if resp.has_focus() {
        ring(ui.painter(), p, rect.shrink(2.), 9);
    }
    let ink = if !enabled {
        p.text_dim.gamma_multiply(0.4)
    } else if resp.hovered() {
        p.text_primary
    } else {
        p.text_secondary
    };
    glyph(ui.painter(), rect.center(), 19., g, ink);
}
/// An icon button at a fixed place inside a row that is painted by hand.
pub(super) fn icon_at(
    ui: &Ui,
    p: &Palette,
    rect: Rect,
    id: egui::Id,
    g: G,
    name: &str,
) -> Response {
    let resp = ui.interact(rect, id, Sense::click());
    paint_icon_btn(ui, p, rect, &resp, g, true);
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
    resp.on_hover_text(name)
}

pub(super) fn tick_box(painter: &Painter, p: &Palette, c: Pos2, on: bool) {
    let r = Rect::from_center_size(c, Vec2::splat(20.));
    if on {
        painter.rect_filled(r, 6, p.text_primary);
        glyph(painter, c, 16., G::Check, p.bg_surface);
    } else {
        painter.rect_stroke(
            r,
            6,
            Stroke::new(1.5_f32, p.text_dim),
            egui::StrokeKind::Inside,
        );
    }
}

pub(super) fn focus_ring(ui: &Ui, p: &Palette, rect: Rect, resp: &Response, radius: u8) {
    if resp.has_focus() {
        ring(ui.painter(), p, rect.shrink(2.), radius);
    }
}

/// Recessed track with one raised choice. Each entry is a title and a small line.
pub(super) fn seg(
    ui: &mut Ui,
    p: &Palette,
    items: &[(&str, String)],
    current: Option<usize>,
    height: f32,
) -> Option<usize> {
    let mut picked = None;
    let (outer, _) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), height + 8.), Sense::hover());
    ui.painter().rect_filled(outer, 14, p.bg_console);
    let inner = outer.shrink(4.);
    let w = (inner.width() - 4. * (items.len() - 1) as f32) / items.len() as f32;
    for (i, (name, sub)) in items.iter().enumerate() {
        let r = Rect::from_min_size(
            inner.min + Vec2::new(i as f32 * (w + 4.), 0.),
            Vec2::new(w, height),
        );
        let resp = ui.interact(r, ui.id().with(("seg", items[0].0, i)), Sense::click());
        let on = current == Some(i);
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if on {
            lift(ui.painter(), p, r, 10, raised(p));
        }
        focus_ring(ui, p, r, &resp, 9);
        let ink = if on || resp.hovered() {
            p.text_primary
        } else {
            p.text_secondary
        };
        let pen = Pen {
            painter: ui.painter(),
        };
        let c = r.center();
        if sub.is_empty() {
            pen.text(
                c,
                Align2::CENTER_CENTER,
                name,
                Face::Semi,
                13.75,
                ink,
                w - 8.,
            );
        } else {
            pen.text(
                c - Vec2::new(0., 9.),
                Align2::CENTER_CENTER,
                name,
                Face::Semi,
                13.75,
                ink,
                w - 8.,
            );
            let ink = if on { p.text_secondary } else { p.text_dim };
            pen.text(
                c + Vec2::new(0., 10.),
                Align2::CENTER_CENTER,
                sub,
                Face::Body,
                12.5,
                ink,
                w - 8.,
            );
        }
        resp.widget_info(|| {
            WidgetInfo::selected(WidgetType::RadioButton, true, on, format!("{name} {sub}"))
        });
        if resp.clicked() {
            picked = Some(i);
        }
    }
    picked
}

pub(super) fn toggle(ui: &mut Ui, p: &Palette, on: &mut bool, name: &str) -> bool {
    let enabled = ui.is_enabled();
    let (r, mut resp) = ui.allocate_exact_size(Vec2::new(46., 26.), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    if resp.hovered() && enabled {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let x = ui.ctx().animate_bool_with_time(resp.id, *on, 0.1);
    let painter = ui.painter();
    if *on {
        painter.rect_filled(r, 13, p.text_primary);
    } else {
        painter.rect_filled(r, 13, p.bg_console);
        painter.rect_stroke(
            r,
            13,
            Stroke::new(1.5_f32, p.text_dim),
            egui::StrokeKind::Inside,
        );
    }
    painter.circle_filled(
        Pos2::new(r.left() + 13. + 20. * x, r.center().y),
        8.,
        if *on { p.bg_surface } else { p.text_secondary },
    );
    if resp.has_focus() {
        ring(painter, p, r, 13);
    }
    let v = *on;
    resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, enabled, v, name));
    resp.changed()
}

/// Recessed select. The closure adds the entries.
pub(super) fn select(ui: &mut Ui, id: &str, width: f32, shown: &str, add: impl FnOnce(&mut Ui)) {
    egui::ComboBox::from_id_salt(id)
        .width(width)
        .truncate()
        .selected_text(RichText::new(shown).font(font_regular(13.75)))
        .icon(|ui, rect, visuals, _open| {
            glyph(
                ui.painter(),
                rect.center(),
                15.,
                G::Down,
                visuals.text_color(),
            );
        })
        .show_ui(ui, |ui| {
            ui.spacing_mut().button_padding = Vec2::new(10., 7.);
            add(ui);
        });
}

pub(super) fn field(
    ui: &mut Ui,
    p: &Palette,
    value: &mut String,
    hint: &str,
    width: f32,
) -> Response {
    ui.add_sized(
        [width, 38.],
        egui::TextEdit::singleline(value)
            .vertical_align(Align::Center)
            .margin(Margin::symmetric(12, 4))
            .font(font_regular(13.75))
            .hint_text(RichText::new(hint).italics().color(p.text_dim)),
    )
}

pub(super) fn number<N: egui::emath::Numeric>(
    ui: &mut Ui,
    p: &Palette,
    value: &mut N,
    range: std::ops::RangeInclusive<N>,
    unit: &str,
) -> bool {
    let r = ui.add_sized(
        [104., 38.],
        egui::DragValue::new(value)
            .range(range)
            .speed(0.2)
            .max_decimals(1)
            .custom_formatter(|v, _| {
                if v.fract().abs() < 0.05 {
                    format!("{v:.0}")
                } else {
                    format!("{v:.1}")
                }
            }),
    );
    body(ui, p, unit);
    r.changed()
}

/// Raised group with its own title. Options inside have no dividers.
pub(super) fn card<R>(ui: &mut Ui, p: &Palette, title: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    let shadow = ui.painter().add(egui::Shape::Noop);
    let top = ui.painter().add(egui::Shape::Noop);
    let out = Frame::new()
        .corner_radius(16)
        .inner_margin(Margin {
            left: 22,
            right: 22,
            top: 16,
            bottom: 14,
        })
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 4.;
            // Tells raised buttons that they sit on a raised surface.
            ui.visuals_mut().widgets.noninteractive.bg_fill = raised(p);
            if !title.is_empty() {
                head(ui, p, title, 18.);
                ui.add_space(4.);
            }
            add(ui)
        });
    let rect = out.response.rect;
    let sh = egui::epaint::Shadow {
        offset: [0, 2],
        blur: 7,
        spread: 0,
        color: Color32::from_black_alpha(if p.dark { 105 } else { 42 }),
    };
    ui.painter()
        .set(shadow, sh.as_shape(rect, CornerRadius::same(16)));
    ui.painter()
        .set(top, egui::epaint::RectShape::filled(rect, 16, raised(p)));
    if p.dark {
        ui.painter().hline(
            rect.left() + 12.0..=rect.right() - 12.,
            rect.top() + 0.5,
            Stroke::new(1.0_f32, Color32::from_white_alpha(20)),
        );
    }
    ui.add_space(8.);
    out.inner
}

/// Option row: name and short help on the left, its control on the right.
pub(super) fn row(
    ui: &mut Ui,
    p: &Palette,
    name: &str,
    help: &str,
    add: impl FnOnce(&mut Ui, f32),
) {
    let w = ui.available_width();
    let stacked = w < 540.;
    let ctrl_w = if stacked { w } else { 340f32.min(w * 0.46) };
    let text_w = if stacked {
        w
    } else {
        (w - ctrl_w - 24.).min(470.)
    };
    let ink = |c: Color32| {
        if ui.is_enabled() {
            c
        } else {
            c.gamma_multiply(0.5)
        }
    };
    let title = ui.painter().layout(
        name.to_owned(),
        font_semibold(13.75),
        ink(p.text_primary),
        text_w,
    );
    let sub = (!help.is_empty()).then(|| {
        ui.painter().layout(
            help.to_owned(),
            font_regular(12.75),
            ink(p.text_secondary),
            text_w,
        )
    });
    let th = title.size().y + sub.as_ref().map_or(0., |g| g.size().y + 1.);
    let h = if stacked { th + 48. } else { th.max(38.) + 10. };
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
    let y = if stacked {
        rect.top() + 2.
    } else {
        rect.center().y - th / 2.
    };
    let th1 = title.size().y;
    ui.painter()
        .galley(Pos2::new(rect.left(), y), title, p.text_primary);
    if let Some(g) = sub {
        ui.painter()
            .galley(Pos2::new(rect.left(), y + th1 + 1.), g, p.text_secondary);
    }
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, name));
    let area = if stacked {
        Rect::from_min_size(
            Pos2::new(rect.left(), rect.bottom() - 42.),
            Vec2::new(w, 38.),
        )
    } else {
        Rect::from_center_size(
            Pos2::new(rect.right() - ctrl_w / 2., rect.center().y),
            Vec2::new(ctrl_w, 38.),
        )
    };
    let mut child = ui.new_child(
        UiBuilder::new()
            .id_salt(name)
            .max_rect(area)
            .layout(Layout::left_to_right(Align::Center)),
    );
    child.spacing_mut().item_spacing.x = 8.;
    add(&mut child, ctrl_w);
}

/// Folded section between two thin lines. Returns whether it is open.
pub(super) fn fold(
    ui: &mut Ui,
    p: &Palette,
    name: &str,
    note: &str,
    note_color: Color32,
    add: impl FnOnce(&mut Ui),
) {
    let id = ui.make_persistent_id(("fold", name));
    let mut open = ui.data_mut(|d| *d.get_persisted_mut_or(id, false));
    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 50.), Sense::click());
    if resp.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_persisted(id, open));
    }
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    ui.painter()
        .hline(r.x_range(), r.top(), Stroke::new(1.0_f32, p.border_subtle));
    focus_ring(ui, p, r, &resp, 8);
    let pen = Pen {
        painter: ui.painter(),
    };
    let l = pen.text(
        r.left_center(),
        Align2::LEFT_CENTER,
        name,
        Face::Semi,
        14.,
        p.text_primary,
        r.width() * 0.6,
    );
    glyph(
        ui.painter(),
        r.right_center() - Vec2::new(10., 0.),
        17.,
        if open { G::Up } else { G::Down },
        p.text_secondary,
    );
    pen.text(
        r.right_center() - Vec2::new(28., 0.),
        Align2::RIGHT_CENTER,
        note,
        Face::Body,
        12.75,
        note_color,
        r.width() - l.width() - 50.,
    );
    resp.widget_info(|| WidgetInfo::selected(WidgetType::CollapsingHeader, true, open, name));
    if open {
        ui.push_id(id, |ui| {
            ui.add_space(2.);
            add(ui);
            ui.add_space(10.);
        });
    }
}
pub(super) fn end_folds(ui: &mut Ui, p: &Palette) {
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.), Sense::hover());
    ui.painter()
        .hline(r.x_range(), r.top(), Stroke::new(1.0_f32, p.border_subtle));
}

/// Button that opens a menu.
pub(super) fn menu(ui: &mut Ui, p: &Palette, name: &str, trail: G, add: impl FnOnce(&mut Ui)) {
    let r = Btn::new(name, Kind::Quiet).trail(trail).show(ui, p);
    egui::Popup::menu(&r).gap(6.).width(280.).show(|ui| {
        ui.spacing_mut().item_spacing.y = 0.;
        add(ui);
    });
}
pub(super) fn item(ui: &mut Ui, p: &Palette, name: &str, help: &str, enabled: bool) -> bool {
    let sense = if enabled {
        Sense::click()
    } else {
        Sense::hover()
    };
    let (r, resp) = ui.allocate_exact_size(Vec2::new(272., 50.), sense);
    if enabled && (resp.hovered() || resp.has_focus()) {
        ui.painter().rect_filled(r, 10, p.bg_elevated);
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let pen = Pen {
        painter: ui.painter(),
    };
    let dim = |c: Color32| if enabled { c } else { c.gamma_multiply(0.5) };
    pen.text(
        r.left_center() + Vec2::new(12., -9.),
        Align2::LEFT_CENTER,
        name,
        Face::Semi,
        13.75,
        dim(p.text_primary),
        250.,
    );
    pen.text(
        r.left_center() + Vec2::new(12., 10.),
        Align2::LEFT_CENTER,
        help,
        Face::Body,
        12.5,
        dim(p.text_secondary),
        250.,
    );
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, name));
    if resp.clicked() {
        ui.close();
        return true;
    }
    false
}

/// State with an icon, so it never relies on colour alone.
pub(super) fn tag(ui: &mut Ui, p: &Palette, good: bool, text: &str) {
    let (g, c) = if good {
        (G::Check, p.emerald)
    } else {
        (G::Warn, p.amber)
    };
    let t = line(
        ui.painter(),
        text,
        font_semibold(12.75),
        c,
        ui.available_width() - 22.,
    );
    let (r, resp) = ui.allocate_exact_size(Vec2::new(t.size().x + 22., 24.), Sense::hover());
    glyph(ui.painter(), r.left_center() + Vec2::new(8., 0.), 16., g, c);
    put(
        ui.painter(),
        r.left_center() + Vec2::new(22., 0.),
        Align2::LEFT_CENTER,
        t,
        false,
    );
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, text));
}
pub(super) fn tag_at(
    painter: &Painter,
    p: &Palette,
    right: Pos2,
    good: bool,
    text: &str,
    width: f32,
) {
    let (g, c) = if good {
        (G::Check, p.emerald)
    } else {
        (G::Warn, p.amber)
    };
    let r = Pen { painter }.text(
        right,
        Align2::RIGHT_CENTER,
        text,
        Face::Semi,
        12.75,
        c,
        width - 20.,
    );
    glyph(painter, Pos2::new(r.left() - 12., right.y), 16., g, c);
}
pub(super) fn quiet_note(ui: &mut Ui, p: &Palette, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.;
        let (r, _) = ui.allocate_exact_size(Vec2::splat(17.), Sense::hover());
        glyph(ui.painter(), r.center(), 16., G::Info, p.text_secondary);
        ui.add(
            egui::Label::new(
                RichText::new(text)
                    .font(font_regular(12.75))
                    .color(p.text_secondary),
            )
            .wrap(),
        );
    });
}

/// Route as equal parts, filled up to `done` (0 to 1) while a test runs.
pub(super) fn strip(ui: &mut Ui, p: &Palette, names: &[String], done: Option<f32>) {
    let n = names.len().max(1) as f32;
    let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 34.), Sense::hover());
    let w = (r.width() - 2. * (n - 1.)) / n;
    let painter = ui.painter();
    for (i, name) in names.iter().enumerate() {
        let x = r.left() + i as f32 * (w + 2.);
        let b = Rect::from_min_size(Pos2::new(x, r.top()), Vec2::new(w, 10.));
        let (a, z) = (
            if i == 0 { 5 } else { 0 },
            if i + 1 == names.len() { 5 } else { 0 },
        );
        let cr = CornerRadius {
            nw: a,
            sw: a,
            ne: z,
            se: z,
        };
        painter.rect_filled(
            b,
            cr,
            if done.is_some() {
                p.border_subtle
            } else {
                p.text_dim.gamma_multiply(0.5)
            },
        );
        if let Some(d) = done {
            let f = (d * n - i as f32).clamp(0., 1.);
            if f > 0. {
                let mut b = b;
                b.set_width(w * f);
                painter.rect_filled(b, cr, p.accent_fill);
            }
        }
        Pen { painter }.text(
            Pos2::new(x, r.top() + 24.),
            Align2::LEFT_CENTER,
            name,
            Face::Body,
            12.75,
            p.text_secondary,
            w - 4.,
        );
    }
}

/// Two-column facts, the quiet replacement for raw JSON.
pub(super) fn facts(ui: &mut Ui, p: &Palette, rows: &[(String, String)]) {
    for (i, (k, v)) in rows.iter().enumerate() {
        let w = ui.available_width();
        let left = (w * 0.36).min(360.);
        let g = ui
            .painter()
            .layout(v.clone(), font_regular(13.5), p.text_primary, w - left - 8.);
        let (r, resp) =
            ui.allocate_exact_size(Vec2::new(w, g.size().y.max(18.) + 14.), Sense::hover());
        if i > 0 {
            ui.painter()
                .hline(r.x_range(), r.top(), Stroke::new(1.0_f32, p.border_subtle));
        }
        Pen {
            painter: ui.painter(),
        }
        .text(
            r.left_top() + Vec2::new(0., 16.),
            Align2::LEFT_CENTER,
            k,
            Face::Body,
            13.5,
            p.text_secondary,
            left - 10.,
        );
        ui.painter()
            .galley(Pos2::new(r.left() + left, r.top() + 7.), g, p.text_primary);
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, format!("{k}: {v}")));
    }
}

pub(super) fn dialog(
    ctx: &egui::Context,
    p: &Palette,
    id: &str,
    width: f32,
    add: impl FnOnce(&mut Ui),
) -> bool {
    egui::Modal::new(egui::Id::new(id))
        .frame(
            Frame::new()
                .fill(p.bg_surface)
                .corner_radius(20)
                .inner_margin(Margin::same(24))
                .shadow(ctx.style().visuals.window_shadow),
        )
        .show(ctx, |ui| {
            ui.set_width(width.min(ctx.content_rect().width() - 80.));
            add(ui);
        })
        .should_close()
}
