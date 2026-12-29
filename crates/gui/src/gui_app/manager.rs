// SPDX-License-Identifier: GPL-3.0-or-later
//! Results, saved reports, one result and comparisons. Version 3 of
//! freyandere's mockups in VIrage #167.
use super::kit::{
    Btn, Face, G, Kind, Pen, body, dialog, end_folds, focus_ring, fold, gap, glyph, head, icon_btn,
    item, lift, menu, quiet_note, raised, seg, select, small, tag, tag_at, tick_box, toggle,
};
use super::workspace::{info_rows, route_name, show_facts};
use super::*;
use egui::{Align, Align2, Layout, WidgetInfo, WidgetType};
use library::Entry;
use serde_json::Value;
use std::collections::BTreeSet;
use virage_model::html::MAX_GROUPS;

fn when(s: &str) -> String {
    s.chars().take(16).collect::<String>().replace('T', " ")
}
fn value(v: Option<f64>) -> String {
    v.map_or_else(|| "None".into(), |v| format!("{v:.1}"))
}
fn good(r: &SeriesRow) -> bool {
    r.all_passed && r.valid_runs > 0 && r.valid_runs == r.measured_runs && !r.story_intro_running
}
fn same_route(a: &SeriesRow, b: &SeriesRow) -> bool {
    a.route == b.route
        && !a.route_sha256.is_empty()
        && a.route_sha256 == b.route_sha256
        && a.route_sha256.len() == 1
}
fn metric(row: &SeriesRow, key: &str) -> Option<f64> {
    let v: Vec<_> = row
        .valid_docs
        .iter()
        .filter_map(|(_, d)| d.get(key)?.as_f64())
        .collect();
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}
/// Difference between the fastest and slowest valid run, in percent. `None`
/// with fewer than two runs, the same rule as the HTML report.
fn spread(row: &SeriesRow) -> Option<f64> {
    let v: Vec<_> = row
        .valid_docs
        .iter()
        .filter_map(|(_, d)| d.get("avg_fps")?.as_f64())
        .collect();
    if v.len() < 2 {
        return None;
    }
    let mean = v.iter().sum::<f64>() / v.len() as f64;
    let (lo, hi) = v
        .iter()
        .fold((f64::MAX, f64::MIN), |(l, h), x| (l.min(*x), h.max(*x)));
    (mean > 0.).then(|| 100. * (hi - lo) / mean)
}
fn resolution(row: &SeriesRow) -> String {
    let dim = |path: &str| {
        row.valid_docs.first().and_then(|(_, doc)| {
            let d = doc.pointer(path)?.as_array()?;
            Some(format!(
                "{} x {}",
                d.first()?.as_u64()?,
                d.get(1)?.as_u64()?
            ))
        })
    };
    match (
        dim("/settings/start/applied/render"),
        dim("/settings/start/applied/output"),
    ) {
        (Some(a), Some(b)) if a == b => a,
        (Some(a), Some(b)) => format!("{a}, shown at {b}"),
        (Some(a), None) | (None, Some(a)) => a,
        _ => "Unknown resolution".into(),
    }
}
fn preset_name(key: &str) -> String {
    match key {
        "" => String::new(),
        "custom" => "Custom".into(),
        "1080p-standard" => "1080p".into(),
        "1440p-high" => "1440p".into(),
        "portwatch-series-x" => "Series X, 4K".into(),
        "portwatch-series-s" => "Series S, 1080p".into(),
        k => k.to_owned(),
    }
}
fn state(r: &SeriesRow) -> &'static str {
    if good(r) {
        "Valid"
    } else if r.has_prewarm && r.measured_runs == 0 {
        "Warm-up only"
    } else {
        "Check it"
    }
}

/// Three colours at most, also with 20 results: the others stay grey.
fn slot_color(p: &Palette, i: usize) -> Color32 {
    let c: [[u8; 3]; 3] = if p.dark {
        [[51, 140, 237], [231, 102, 36], [0, 168, 136]]
    } else {
        [[37, 125, 224], [224, 96, 28], [0, 163, 131]]
    };
    let [r, g, b] = c[i % 3];
    Color32::from_rgb(r, g, b)
}

struct Verdict {
    head: String,
    note: String,
}
fn verdict(a: &SeriesRow, b: &SeriesRow, an: &str, bn: &str, other_settings: bool) -> Verdict {
    let (Some(x), Some(y)) = (a.avg_fps, b.avg_fps) else {
        return Verdict {
            head: "No measured runs".into(),
            note: "One of them has no valid result.".into(),
        };
    };
    let (Some(sa), Some(sb)) = (spread(a), spread(b)) else {
        let few = if spread(a).is_none() { an } else { bn };
        return Verdict {
            head: "Not enough runs to tell".into(),
            note: format!(
                "{few} has one measured run. Test it at least twice, so a real difference can be told from noise."
            ),
        };
    };
    let (noise, d) = (sa.max(sb), 100. * (y - x) / x);
    if d.abs() <= noise {
        return Verdict {
            head: "No clear difference".into(),
            note: format!(
                "They are {:.1}% apart, and runs vary by up to {noise:.1}%.",
                d.abs()
            ),
        };
    }
    let (win, pct) = if d > 0. {
        (bn, d)
    } else {
        (an, 100. * (x - y) / y)
    };
    Verdict {
        head: format!("{win} is {pct:.0}% faster"),
        note: format!(
            "More than the {noise:.1}% that runs vary by{}.",
            if other_settings {
                ", but part of it may come from the settings below"
            } else {
                ""
            }
        ),
    }
}

/// Which results are in colour, and how the long table is sorted. Neither
/// changes the exported selection or the reference.
#[derive(Default)]
pub(super) struct ComparisonView {
    dirs: Vec<PathBuf>,
    slots: [Option<PathBuf>; 3],
    sort: usize,
    reversed: bool,
}
impl ComparisonView {
    fn sync(&mut self, rows: &[&SeriesRow]) {
        let now: BTreeSet<_> = rows.iter().map(|r| &r.dir).collect();
        if self.dirs.iter().collect::<BTreeSet<_>>() != now || rows.len() <= 3 {
            self.slots = [0, 1, 2].map(|i| rows.get(i).map(|r| r.dir.clone()));
            self.dirs = rows.iter().map(|r| r.dir.clone()).collect();
        }
    }
    #[cfg(test)]
    pub(super) fn shown(&self) -> usize {
        self.slots.iter().flatten().count()
    }
    #[cfg(test)]
    pub(super) fn has(&self, dir: &Path) -> bool {
        self.slot(dir).is_some()
    }
    fn slot(&self, dir: &Path) -> Option<usize> {
        self.slots.iter().position(|s| s.as_deref() == Some(dir))
    }
    fn flip(&mut self, dir: &Path) {
        if let Some(i) = self.slot(dir) {
            if self.slots.iter().flatten().count() > 1 {
                self.slots[i] = None;
            }
        } else {
            let i = self.slots.iter().position(Option::is_none).unwrap_or(2);
            self.slots[i] = Some(dir.to_owned());
        }
    }
}

struct Curve<'a> {
    name: String,
    color: Option<Color32>,
    parts: Vec<&'a [(f32, f32)]>,
}

fn sample(part: &[(f32, f32)], i: usize, fps: bool) -> f32 {
    if !fps {
        return part[i].0;
    }
    let (a, b) = (i.saturating_sub(3), (i + 4).min(part.len()));
    let w = &part[a..b];
    1000. * w.len() as f32 / w.iter().map(|x| x.0).sum::<f32>().max(0.001)
}

/// Frame rate or frame time along the route. Scenes sit side by side, a click
/// on one zooms in, and the values follow the mouse.
fn chart(
    ui: &mut Ui,
    p: &Palette,
    names: &[String],
    curves: &[Curve<'_>],
    fps: bool,
    zoom: &mut Option<usize>,
) {
    if curves.iter().all(|c| c.parts.iter().all(|x| x.is_empty())) {
        body(ui, p, "The frame data of this result is not available.");
        return;
    }
    let (outer, resp) = ui.allocate_exact_size(
        Vec2::new(ui.available_width(), if fps { 226. } else { 250. }),
        Sense::click(),
    );
    let r = Rect::from_min_max(
        outer.min + Vec2::new(34., if fps { 8. } else { 26. }),
        outer.max - Vec2::new(0., 28.),
    );
    let scenes: Vec<usize> = match *zoom {
        Some(z) if z < names.len() => vec![z],
        _ => (0..names.len()).collect(),
    };
    let mut v: Vec<f32> = curves
        .iter()
        .flat_map(|c| scenes.iter().filter_map(|&s| c.parts.get(s)))
        .flat_map(|x| {
            x.iter()
                .map(|y| if fps { 1000. / y.0.max(0.01) } else { y.0 })
        })
        .collect();
    v.sort_by(f32::total_cmp);
    let top = v
        .get(v.len().saturating_sub(1) * 99 / 100)
        .copied()
        .unwrap_or(1.);
    let step = if fps {
        if top > 170. {
            60.
        } else if top > 80. {
            40.
        } else {
            20.
        }
    } else if top > 45. {
        20.
    } else {
        10.
    };
    let ymax = if fps {
        ((top * 1.03) / step).ceil() * step
    } else {
        ((top + 6.) / step).ceil().max(4.) * step
    };
    let painter = ui.painter();
    let pen = Pen { painter };
    let grid = Stroke::new(1.0_f32, p.border_subtle);
    let y = |v: f32| r.bottom() - r.height() * (v / ymax).clamp(0., 1.);
    let w = r.width() / scenes.len() as f32;
    let mut t = 0.;
    while t <= ymax + 0.1 {
        painter.hline(r.x_range(), y(t), grid);
        pen.text(
            Pos2::new(r.left() - 8., y(t)),
            Align2::RIGHT_CENTER,
            &format!("{t:.0}"),
            Face::Body,
            12.,
            p.text_dim,
            40.,
        );
        t += step;
    }
    let x = |k: usize, i: usize, len: usize| {
        r.left() + w * (k as f32 + i as f32 / (len.max(2) - 1) as f32)
    };
    let hover = resp.hover_pos().filter(|m| m.x >= r.left());
    for (k, &s) in scenes.iter().enumerate() {
        let left = r.left() + w * k as f32;
        if k > 0 {
            painter.vline(left, r.top()..=outer.bottom() - 4., grid);
        }
        let label = if zoom.is_some() {
            format!("{} (show all scenes)", names[s])
        } else {
            names[s].clone()
        };
        let here = hover.is_some_and(|m| m.x >= left && m.x < left + w && m.y > r.bottom());
        pen.text(
            Pos2::new(left + 8., outer.bottom() - 10.),
            Align2::LEFT_CENTER,
            &label,
            Face::Body,
            12.25,
            if here { p.text_primary } else { p.text_dim },
            w - 12.,
        );
    }
    if !fps {
        let y60 = y(16.667);
        painter.add(egui::Shape::dashed_line(
            &[Pos2::new(r.left(), y60), Pos2::new(r.right(), y60)],
            Stroke::new(1.25_f32, p.text_secondary),
            6.,
            4.,
        ));
    }
    let ghost = p.text_primary.gamma_multiply(0.16);
    // Grey curves first, so the coloured ones stay on top.
    for pass in [false, true] {
        for c in curves.iter().filter(|c| c.color.is_some() == pass) {
            for (k, &s) in scenes.iter().enumerate() {
                let Some(part) = c.parts.get(s) else { continue };
                let n = part.len();
                let at = |i: usize| Pos2::new(x(k, i, n), y(sample(part, i, fps)));
                if !fps {
                    for (i, &(_, peak)) in part.iter().enumerate().filter(|(_, q)| q.1 <= 50.) {
                        painter.vline(at(i).x, y(peak)..=at(i).y, Stroke::new(1.0_f32, ghost));
                    }
                }
                painter.add(egui::Shape::line(
                    (0..n).map(at).collect(),
                    Stroke::new(if fps { 2.0_f32 } else { 1.6 }, c.color.unwrap_or(ghost)),
                ));
                if !fps {
                    let mut slow = vec![];
                    for i in 0..=n {
                        if i < n && part[i].0 > 16.667 {
                            slow.push(at(i));
                        } else if slow.len() > 1 {
                            painter.add(egui::Shape::line(
                                std::mem::take(&mut slow),
                                Stroke::new(2.0_f32, p.amber),
                            ));
                        } else {
                            slow.clear();
                        }
                    }
                    for (i, &(_, peak)) in part.iter().enumerate().filter(|(_, q)| q.1 > 50.) {
                        let (a, b) = (at(i), Pos2::new(at(i).x, y(peak)));
                        painter.line_segment([a, b], Stroke::new(2.0_f32, p.rose));
                        painter.circle_filled(b, 4.5, p.rose);
                        pen.text(
                            b - Vec2::new(0., 14.),
                            Align2::CENTER_CENTER,
                            &format!("{peak:.0} ms"),
                            Face::Body,
                            12.,
                            p.text_primary,
                            60.,
                        );
                    }
                }
            }
        }
    }
    if !fps {
        // On its own background, because the curve often runs through it.
        let c = Pos2::new(r.right() - 48., y(16.667) - 11.);
        painter.rect_filled(
            Rect::from_center_size(c, Vec2::new(96., 16.)),
            4,
            p.bg_surface.gamma_multiply(0.85),
        );
        pen.text(
            c,
            Align2::CENTER_CENTER,
            "60 fps, 16.7 ms",
            Face::Body,
            12.,
            p.text_primary,
            96.,
        );
    }
    if let Some(m) = hover {
        ui.ctx().request_repaint();
        let f = ((m.x - r.left()) / w).clamp(0., scenes.len() as f32 - 0.0001);
        let (k, inner) = (f as usize, f.fract());
        painter.vline(m.x, r.y_range(), Stroke::new(1.0_f32, p.text_secondary));
        let mut lines: Vec<(Option<Color32>, String)> = vec![];
        for c in curves.iter().filter(|c| c.color.is_some()) {
            let Some(part) = c.parts.get(scenes[k]).filter(|x| !x.is_empty()) else {
                continue;
            };
            let i = (inner * (part.len() - 1) as f32).round() as usize;
            if fps {
                lines.push((
                    c.color,
                    format!("{:.0} fps   {}", sample(part, i, true), c.name),
                ));
            } else {
                lines.push((
                    None,
                    format!("{:.1} ms, {:.0} fps", part[i].0, 1000. / part[i].0),
                ));
                lines.push((None, format!("Slowest frame here {:.1} ms", part[i].1)));
            }
        }
        lines.push((None, format!("{}, {:.0}%", names[scenes[k]], inner * 100.)));
        tip(ui, p, m, &lines);
        if names.len() > 1 {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if resp.clicked() && names.len() > 1 {
            *zoom = if zoom.is_some() {
                None
            } else {
                Some(scenes[k])
            };
        }
    }
    resp.widget_info(|| {
        WidgetInfo::labeled(
            WidgetType::Image,
            true,
            if fps {
                "Frame rate along the route"
            } else {
                "Frame time along the route"
            },
        )
    });
}

/// Values next to the mouse, without egui's delay.
fn tip(ui: &Ui, p: &Palette, at: Pos2, lines: &[(Option<Color32>, String)]) {
    let painter = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        egui::Id::new("chart_tip"),
    ));
    let g: Vec<_> = lines
        .iter()
        .map(|(_, s)| painter.layout_no_wrap(s.clone(), font_regular(12.75), p.text_primary))
        .collect();
    let key = if lines.iter().any(|l| l.0.is_some()) {
        18.
    } else {
        0.
    };
    let w = g.iter().map(|g| g.size().x).fold(0., f32::max) + 24. + key;
    let h = 19. * lines.len() as f32 + 14.;
    let screen = ui.ctx().content_rect();
    let x = if at.x + 16. + w > screen.right() - 16. {
        at.x - 14. - w
    } else {
        at.x + 16.
    };
    let r = Rect::from_min_size(
        Pos2::new(x, (at.y - h - 6.).max(screen.top() + 8.)),
        Vec2::new(w, h),
    );
    lift(
        &painter,
        p,
        r,
        10,
        if p.dark {
            p.bg_elevated
        } else {
            Color32::WHITE
        },
    );
    for (i, ((c, _), g)) in lines.iter().zip(g).enumerate() {
        let y = r.top() + 16.5 + 19. * i as f32;
        if let Some(c) = c {
            painter.rect_filled(
                Rect::from_center_size(Pos2::new(r.left() + 17., y), Vec2::splat(10.)),
                3,
                *c,
            );
        }
        let ink = if i + 1 == lines.len() {
            p.text_secondary
        } else {
            p.text_primary
        };
        painter.galley_with_override_text_color(
            Pos2::new(r.left() + 12. + key, y - g.size().y / 2.),
            g,
            ink,
        );
    }
}

/// Average per scene. One result: the slowest scene is amber.
fn scene_bars(
    ui: &mut Ui,
    p: &Palette,
    names: &[String],
    groups: &[(Option<Color32>, Vec<Option<&SeriesRow>>)],
) {
    let all = || groups.iter().flat_map(|g| g.1.iter().flatten());
    let max = all().filter_map(|r| r.avg_fps).fold(1_f64, f64::max);
    let slowest = all().filter_map(|r| r.avg_fps).fold(f64::MAX, f64::min);
    let one = groups.len() == 1;
    for (i, name) in names.iter().enumerate() {
        let h = if one {
            33.
        } else {
            16. * groups.len() as f32 + 12.
        };
        let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
        let left = (r.width() * 0.2).clamp(120., 215.);
        let painter = ui.painter();
        let pen = Pen { painter };
        pen.text(
            r.left_center(),
            Align2::LEFT_CENTER,
            name,
            Face::Body,
            14.,
            p.text_primary,
            left - 10.,
        );
        let room = r.width() - left - 48.;
        let mut said = name.clone();
        for (k, (c, rows)) in groups.iter().enumerate() {
            let Some((s, avg)) = rows
                .get(i)
                .copied()
                .flatten()
                .and_then(|s| Some((s, s.avg_fps?)))
            else {
                continue;
            };
            let y = r.top() + if one { 9.5 } else { 6. + 16. * k as f32 };
            let b = Rect::from_min_size(
                Pos2::new(r.left() + left, y),
                Vec2::new(room * (avg / max) as f32, 14.),
            );
            let fill = c.unwrap_or(if names.len() > 1 && avg <= slowest {
                p.amber
            } else {
                p.text_secondary
            });
            painter.rect_filled(
                b,
                CornerRadius {
                    nw: 0,
                    sw: 0,
                    ne: 4,
                    se: 4,
                },
                fill,
            );
            if let (true, Some(low)) = (one, s.low_1pct_fps) {
                let x = b.left() + room * (low.min(avg) / max) as f32;
                painter.rect_filled(
                    Rect::from_center_size(Pos2::new(x, b.center().y), Vec2::new(5., 22.)),
                    0,
                    p.bg_surface,
                );
                painter.vline(
                    x,
                    b.top() - 3.0..=b.bottom() + 3.,
                    Stroke::new(2.0_f32, p.text_primary),
                );
            }
            pen.text(
                b.right_center() + Vec2::new(8., 0.),
                Align2::LEFT_CENTER,
                &format!("{avg:.0}"),
                Face::Head,
                13.,
                p.text_primary,
                40.,
            );
            said.push_str(&format!(", {avg:.0} fps"));
        }
        resp.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &said));
    }
}

fn hardware(ui: &mut Ui, p: &Palette, d: &Value) {
    let Some(t) = d.get("telemetry") else { return };
    let (cols, data) = (t["columns"].as_array(), t["series"].as_array());
    let num = |k: &str| d.pointer(k).and_then(Value::as_f64);
    let tiles = [
        ("vram_mb", "Video memory", num("/telemetry/vram_budget_mb")),
        ("shared_vram_mb", "Shared video memory", None),
        ("process_ram_mb", "Game memory", None),
        ("commit_mb", "Reserved memory", None),
    ]
    .into_iter()
    .filter_map(|(key, name, total)| {
        let k = cols?.iter().position(|v| v == key)?;
        let v: Vec<f32> = data?
            .iter()
            .filter_map(|a| a.get(k)?.as_f64().map(|v| v as f32 / 1024.))
            .collect();
        (v.len() > 1).then_some((name, total.map(|t| t as f32 / 1024.), v))
    })
    .collect::<Vec<_>>();
    if tiles.is_empty() {
        return;
    }
    gap(ui);
    title_line(ui, p, "Hardware", "Same route, left to right");
    let n = if ui.available_width() > 700. { 4 } else { 2 };
    for chunk in tiles.chunks(n) {
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 118.), Sense::hover());
        let w = (r.width() - 12. * (n - 1) as f32) / n as f32;
        for (i, (name, total, v)) in chunk.iter().enumerate() {
            let b = Rect::from_min_size(
                r.min + Vec2::new(i as f32 * (w + 12.), 0.),
                Vec2::new(w, 112.),
            );
            lift(ui.painter(), p, b, 14, raised(p));
            let peak = v.iter().copied().fold(0., f32::max);
            let pen = Pen {
                painter: ui.painter(),
            };
            pen.text(
                b.min + Vec2::new(16., 20.),
                Align2::LEFT_CENTER,
                name,
                Face::Body,
                12.75,
                p.text_secondary,
                w - 32.,
            );
            let t = pen.text(
                b.min + Vec2::new(16., 42.),
                Align2::LEFT_CENTER,
                &format!("{peak:.1} GB"),
                Face::Head,
                18.,
                p.text_primary,
                w - 32.,
            );
            let note = total.map_or("peak".into(), |t| format!("peak, limit {t:.0} GB"));
            pen.text(
                t.right_center() + Vec2::new(6., 2.),
                Align2::LEFT_CENTER,
                &note,
                Face::Body,
                12.5,
                p.text_secondary,
                b.right() - t.right() - 18.,
            );
            // The scale starts at zero, so a small change looks small.
            let g = Rect::from_min_max(b.min + Vec2::new(16., 60.), b.max - Vec2::new(16., 14.));
            ui.painter().hline(
                g.x_range(),
                g.bottom(),
                Stroke::new(1.0_f32, p.border_subtle),
            );
            let top = total.unwrap_or(peak * 1.15).max(peak).max(0.01);
            let at = |k: usize| {
                Pos2::new(
                    g.left() + g.width() * k as f32 / (v.len() - 1) as f32,
                    g.bottom() - g.height() * v[k] / top,
                )
            };
            ui.painter().add(egui::Shape::line(
                (0..v.len()).map(at).collect(),
                Stroke::new(1.5_f32, p.text_secondary),
            ));
            let resp = ui.interact(b, ui.id().with(name), Sense::hover());
            resp.widget_info(|| {
                WidgetInfo::labeled(
                    WidgetType::Label,
                    true,
                    format!("{name}, {peak:.1} GB {note}"),
                )
            });
            if let Some(m) = resp.hover_pos() {
                let f = ((m.x - g.left()) / g.width()).clamp(0., 1.);
                let k = (f * (v.len() - 1) as f32).round() as usize;
                ui.painter().circle_filled(at(k), 3.5, p.text_primary);
                tip(
                    ui,
                    p,
                    m,
                    &[
                        (None, format!("{:.2} GB", v[k])),
                        (None, format!("{:.0}% of the route", f * 100.)),
                    ],
                );
            }
        }
    }
}

fn title_line(ui: &mut Ui, p: &Palette, name: &str, note: &str) {
    ui.horizontal(|ui| {
        head(ui, p, name, 18.);
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(note)
                        .font(font_regular(12.75))
                        .color(p.text_secondary),
                )
                .truncate(),
            );
        });
    });
    ui.add_space(4.);
}

fn plain(key: &str) -> String {
    let s = key.replace(['_', '.', '/'], " ");
    let mut c = s.trim().chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}
/// Nested measurements as readable pairs instead of raw JSON.
fn flatten(v: &Value, name: &str, out: &mut Vec<(String, String)>) {
    let join = |k: &str| {
        if name.is_empty() {
            k.to_owned()
        } else {
            format!("{name} {k}")
        }
    };
    match v {
        Value::Object(o) => o.iter().for_each(|(k, v)| flatten(v, &join(k), out)),
        Value::Array(a) if a.iter().any(|x| x.is_object() || x.is_array()) => {
            a.iter()
                .enumerate()
                .for_each(|(i, v)| flatten(v, &join(&(i + 1).to_string()), out));
        }
        Value::Array(a) => {
            let s = a
                .iter()
                .map(|x| x.as_str().map_or_else(|| x.to_string(), str::to_owned))
                .collect::<Vec<_>>();
            out.push((
                plain(name),
                if s.is_empty() {
                    "None".into()
                } else {
                    s.join(", ")
                },
            ));
        }
        Value::Bool(b) => out.push((plain(name), if *b { "Yes" } else { "No" }.into())),
        Value::Null => out.push((plain(name), "Unknown".into())),
        Value::String(s) => out.push((plain(name), s.clone())),
        Value::Number(n) => out.push((
            plain(name),
            n.as_f64().filter(|_| n.is_f64()).map_or_else(
                || n.to_string(),
                |x| {
                    format!("{x:.3}")
                        .trim_end_matches('0')
                        .trim_end_matches('.')
                        .to_owned()
                },
            ),
        )),
    }
}

/// Table header that sorts. `cols` are name, right edge or left edge, and id.
fn sort_header(
    ui: &mut Ui,
    p: &Palette,
    r: Rect,
    cols: &[(&str, f32, bool, usize)],
    sort: &mut usize,
    reversed: &mut bool,
) {
    for &(name, x, right, id) in cols {
        let on = *sort == id;
        let (align, dx) = if right {
            (Align2::RIGHT_CENTER, 0.)
        } else {
            (Align2::LEFT_CENTER, 0.)
        };
        let g = ui
            .painter()
            .layout_no_wrap(name.to_owned(), font_regular(12.75), p.text_secondary);
        let b = align.anchor_size(Pos2::new(x + dx, r.center().y), g.size());
        let hit = b.expand2(Vec2::new(6., 8.));
        let resp = if id == usize::MAX {
            None
        } else {
            Some(ui.interact(hit, ui.id().with(("sort", id)), Sense::click()))
        };
        let ink = if on || resp.as_ref().is_some_and(egui::Response::hovered) {
            p.text_primary
        } else {
            p.text_secondary
        };
        ui.painter().galley_with_override_text_color(b.min, g, ink);
        if let Some(resp) = resp {
            focus_ring(ui, p, hit, &resp, 6);
            if on {
                let c = if right {
                    b.left() - 9.
                } else {
                    b.right() + 10.
                };
                glyph(
                    ui.painter(),
                    Pos2::new(c, r.center().y),
                    13.,
                    if *reversed { G::Up } else { G::Down },
                    p.text_primary,
                );
            }
            resp.widget_info(|| {
                WidgetInfo::labeled(WidgetType::Button, true, format!("Sort by {name}"))
            });
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                *reversed = on && !*reversed;
                *sort = id;
            }
        }
    }
}

impl CompanionApp {
    pub(super) fn add_external(&mut self, dir: PathBuf) {
        if let Ok(path) = verified_local_path(&dir)
            && path.is_dir()
        {
            if !self.workspace.external.contains(&path) {
                self.workspace.external.push(path);
            }
            self.workspace.filter.clear();
            self.workspace.search.clear();
            self.workspace.valid_only = false;
            self.external_folder_input.clear();
        } else {
            self.set_err("Choose a local results folder or drop it here.");
        }
    }

    fn verify_one(&mut self, dir: PathBuf) {
        if self.pending_verify.is_some() {
            return;
        }
        let slot: PendingResult<VerifyOutcome> = Arc::new(Mutex::new(None));
        let bg = Arc::clone(&slot);
        self.verify_detail_text.clear();
        thread::spawn(move || {
            let answer = verify_folder_detail(&dir);
            if let Ok(mut g) = bg.lock() {
                *g = Some((dir.display().to_string(), answer));
            }
        });
        self.pending_verify = Some(slot);
    }

    pub(super) fn set_reference(&mut self, dir: &Path) {
        if let Some(i) = self.results.iter().position(|r| r.selected && r.dir == dir) {
            let r = self.results.remove(i);
            self.results.insert(0, r);
            self.comparison_dirty = true;
        }
    }

    fn export(&mut self, dirs: Vec<PathBuf>) {
        if dirs.len() > MAX_GROUPS {
            self.set_err(format!("Choose at most {MAX_GROUPS} results for a report."));
            return;
        }
        self.start_report_for_dirs(dirs);
    }

    fn picked(&self) -> Vec<PathBuf> {
        self.results
            .iter()
            .filter(|r| r.selected)
            .map(|r| r.dir.clone())
            .collect()
    }

    /// Selects results with the same route and settings as the reference,
    /// and optionally only other versions of the same build.
    fn select_matches(&mut self, versions: bool) {
        let Some(base) = self.results.iter().find(|r| r.selected) else {
            return;
        };
        let info = &self.workspace.lib.info;
        let a = &info[&base.dir];
        let mut matches = Vec::new();
        for (i, r) in self.results.iter().enumerate() {
            if r.selected || !good(base) || !good(r) || !same_route(base, r) {
                continue;
            }
            let b = &info[&r.dir];
            if versions
                && (a.port.is_empty()
                    || !a.port.eq_ignore_ascii_case(&b.port)
                    || a.version.is_empty()
                    || b.version.is_empty()
                    || a.version == b.version)
            {
                continue;
            }
            if a.upscaler != b.upscaler || a.upscaler.contains(" / ") {
                continue;
            }
            let pairs = base
                .valid_docs
                .iter()
                .chain(&r.valid_docs)
                .map(|(f, d)| (f.as_str(), d))
                .collect::<Vec<_>>();
            if settings::compare(&pairs)["verdict"] == settings::FAIR_MATCH {
                matches.push(i);
            }
        }
        if matches.is_empty() {
            self.set_err(if versions {
                "No other version has a valid result with the same route and settings."
            } else {
                "No other valid result has the same route, settings and upscaler."
            });
            return;
        }
        let room = MAX_GROUPS - self.results.iter().filter(|r| r.selected).count();
        for i in matches.into_iter().take(room) {
            self.results[i].selected = true;
        }
        self.comparison_dirty = true;
    }

    fn clear_selection(&mut self) {
        for row in &mut self.results {
            row.selected = false;
        }
        self.comparison_dirty = true;
    }

    fn refresh_comparison(&mut self) {
        if self.comparison_dirty {
            self.cached_comparison = compare_selected_settings(&self.results);
            self.cached_csv_matrix = build_csv_matrix(&self.results, &self.workspace.lib);
            self.comparison_dirty = false;
        }
    }

    fn copy_csv(&mut self, ctx: &egui::Context) {
        self.refresh_comparison();
        let Some(m) = &self.cached_csv_matrix else {
            return;
        };
        let line = |a: &str, b: &[String]| {
            std::iter::once(csv_escape(a))
                .chain(b.iter().map(|x| csv_escape(x)))
                .collect::<Vec<_>>()
                .join(",")
        };
        let with = |cells: &[String], last: &str| {
            let mut v = cells.to_vec();
            if m.has_ab {
                v.push(last.to_owned());
            }
            v
        };
        let text = std::iter::once(line("Metric", &with(&m.headers, "Delta (B vs A)")))
            .chain(
                m.rows
                    .iter()
                    .map(|r| line(r.label, &with(&r.cells, &r.delta_text))),
            )
            .collect::<Vec<_>>()
            .join("\n");
        ctx.copy_text(text);
        self.set_ok("Copied as CSV. Paste it into a spreadsheet.");
    }

    pub(super) fn selection_bar(&mut self, ui: &mut Ui, p: &Palette) {
        let n = self.results.iter().filter(|r| r.selected).count();
        let Some((first, date, build)) = self.results.iter().find(|r| r.selected).map(|r| {
            let e = &self.workspace.lib.info[&r.dir];
            (e.build.clone(), when(&e.date), e.profile.clone())
        }) else {
            return;
        };
        let label = if n > 1 {
            format!("Compare {n}")
        } else {
            "Select one more".into()
        };
        if Btn::new(&label, Kind::Main)
            .enabled((2..=MAX_GROUPS).contains(&n))
            .show(ui, p)
            .clicked()
        {
            self.go(Tab::Compare);
        }
        menu(ui, p, "Add matching", G::Up, |ui| {
            if item(
                ui,
                p,
                "Same settings",
                "Valid results with the same route",
                true,
            ) {
                self.select_matches(false);
            }
            if item(
                ui,
                p,
                "Other versions",
                &format!("Of {build}, with the same settings"),
                true,
            ) {
                self.select_matches(true);
            }
        });
        if Btn::new("Clear", Kind::Quiet).show(ui, p).clicked() {
            self.clear_selection();
        }
        let r = ui.available_rect_before_wrap();
        let pen = Pen {
            painter: ui.painter(),
        };
        let full = if n >= MAX_GROUPS {
            ", the most that fit"
        } else {
            ""
        };
        pen.text(
            r.left_center() - Vec2::new(0., 11.),
            Align2::LEFT_CENTER,
            &format!("{n} selected{full}"),
            Face::Head,
            18.,
            p.text_primary,
            r.width(),
        );
        pen.text(
            r.left_center() + Vec2::new(0., 13.),
            Align2::LEFT_CENTER,
            &format!("{first}, {date} is the reference"),
            Face::Body,
            12.75,
            p.text_secondary,
            r.width(),
        );
    }

    pub(super) fn library_screen(&mut self, ui: &mut Ui, p: &Palette) {
        let reports = self.tab == Tab::Reports;
        ui.horizontal(|ui| {
            head(ui, p, "Results", 26.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                menu(ui, p, "More", G::Down, |ui| {
                    let root = self.config.effective_results_root();
                    if item(
                        ui,
                        p,
                        "Open results folder",
                        &root.display().to_string(),
                        true,
                    ) && let Err(e) = open_in_explorer(&root)
                    {
                        self.set_err(e);
                    }
                    if item(
                        ui,
                        p,
                        "Add results",
                        "From another folder or another PC",
                        true,
                    ) {
                        self.workspace.adding = true;
                    }
                    if item(
                        ui,
                        p,
                        "Look for new results",
                        "Reads the results folders again",
                        self.pending_scan.is_none(),
                    ) {
                        self.start_results_scan();
                    }
                    if item(
                        ui,
                        p,
                        "Copy as table",
                        "CSV of the selected results",
                        !self.results.is_empty(),
                    ) {
                        self.copy_csv(ui.ctx());
                    }
                });
                if self.pending_scan.is_some() {
                    small(ui, p, "Looking for results…");
                }
            });
        });
        ui.add_space(10.);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.;
            let w = ui.available_width();
            let picked = ui
                .allocate_ui_with_layout(Vec2::new(290., 40.), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(290.);
                    seg(
                        ui,
                        p,
                        &[("Results", String::new()), ("Saved reports", String::new())],
                        Some(usize::from(reports)),
                        32.,
                    )
                })
                .inner;
            if let Some(i) = picked {
                self.go(if i == 0 { Tab::Results } else { Tab::Reports });
            }
            if reports {
                return;
            }
            let wide = w > 760.;
            let rest = w - 302. - if wide { 330. } else { 0. };
            kit::field(ui, p, &mut self.workspace.search, "Search", rest.max(120.));
            if wide {
                let names: BTreeSet<_> = self
                    .workspace
                    .lib
                    .info
                    .values()
                    .map(|e| e.build.clone())
                    .collect();
                let shown = if self.workspace.filter.is_empty() {
                    "All builds".to_owned()
                } else {
                    self.workspace.filter.clone()
                };
                select(ui, "library_build", 180., &shown, |ui| {
                    ui.selectable_value(&mut self.workspace.filter, String::new(), "All builds");
                    for n in names {
                        ui.selectable_value(&mut self.workspace.filter, n.clone(), n);
                    }
                });
                ui.spacing_mut().item_spacing.x = 8.;
                body(ui, p, "Valid only");
                toggle(ui, p, &mut self.workspace.valid_only, "Valid only");
            }
        });
        ui.add_space(8.);
        if self.workspace.adding && !reports {
            let mut close = false;
            kit::card(ui, p, "", |ui| {
                kit::row(
                    ui,
                    p,
                    "Add results",
                    "Choose a folder, or drop it onto the window. It stays until you close the app.",
                    |ui, w| {
                        close = icon_btn(ui, p, G::X, "Close", true).clicked();
                        if self.picker.edit(
                            ui,
                            p,
                            PathField::External,
                            &mut self.external_folder_input,
                            "No folder chosen",
                            w - 44.,
                        ) && Path::new(self.external_folder_input.trim()).is_dir()
                        {
                            self.add_external(PathBuf::from(self.external_folder_input.trim()));
                            self.start_results_scan();
                        }
                    },
                );
            });
            self.workspace.adding = !close;
        }
        if reports {
            self.reports(ui, p);
        } else {
            self.result_table(ui, p);
        }
    }

    fn result_table(&mut self, ui: &mut Ui, p: &Palette) {
        let w = &self.workspace;
        let key = w.search.trim().to_lowercase();
        let mut list: Vec<usize> = (0..self.results.len())
            .filter(|&i| {
                let r = &self.results[i];
                w.lib.info.get(&r.dir).is_some_and(|e| {
                    (!w.valid_only || good(r))
                        && (w.filter.is_empty() || w.filter == e.build)
                        && (key.is_empty()
                            || format!(
                                "{} {} {} {} {} {}",
                                e.build,
                                e.date,
                                e.test,
                                preset_name(&e.preset),
                                r.name,
                                r.route
                            )
                            .to_lowercase()
                            .contains(&key))
                })
            })
            .collect();
        let down = |a: Option<f64>, b: Option<f64>| {
            b.unwrap_or(f64::MIN).total_cmp(&a.unwrap_or(f64::MIN))
        };
        list.sort_by(|&i, &j| {
            let (a, b) = (&self.results[i], &self.results[j]);
            let (x, y) = (&w.lib.info[&a.dir], &w.lib.info[&b.dir]);
            let o = match w.fsort {
                1 => x.build.cmp(&y.build),
                2 => down(a.avg_fps, b.avg_fps),
                3 => down(a.low_1pct_fps, b.low_1pct_fps),
                4 => down(b.p99_ms, a.p99_ms),
                _ => y.date.cmp(&x.date),
            };
            if w.reversed { o.reverse() } else { o }
        });
        if list.is_empty() {
            ui.add_space(40.);
            if self.results.is_empty() {
                head(
                    ui,
                    p,
                    if self.pending_scan.is_some() {
                        "Looking for results…"
                    } else {
                        "No results yet"
                    },
                    22.,
                );
                body(
                    ui,
                    p,
                    "Results appear here after a test. You can also drop a result folder onto the window.",
                );
                ui.add_space(8.);
                if Btn::new("Go to Test", Kind::Raised).show(ui, p).clicked() {
                    self.go(Tab::Benchmark);
                }
            } else {
                head(ui, p, "Nothing matches", 22.);
                ui.add_space(8.);
                if Btn::new("Show all results", Kind::Raised)
                    .show(ui, p)
                    .clicked()
                {
                    self.workspace.search.clear();
                    self.workspace.filter.clear();
                    self.workspace.valid_only = false;
                }
            }
            return;
        }
        let full = ui.available_width();
        let wide = full > 760.;
        let (h, _) = ui.allocate_exact_size(Vec2::new(full, 32.), Sense::hover());
        let l = h.left();
        // Left edges of text, right edges of numbers.
        let (c_when, c_test) = (l + full * 0.24, l + full * 0.36);
        let (c_avg, c_low, c_p99) = if wide {
            (l + full * 0.69, l + full * 0.79, l + full * 0.875)
        } else {
            (l + full * 0.7, 0., 0.)
        };
        let mut cols = vec![
            ("Build", l + 52., false, 1),
            ("Average fps", c_avg, true, 2),
        ];
        if wide {
            cols.extend([
                ("When, UTC", c_when, false, 0),
                ("Test", c_test, false, usize::MAX),
                ("1% low fps", c_low, true, 3),
                ("P99 ms", c_p99, true, 4),
            ]);
        }
        sort_header(
            ui,
            p,
            h,
            &cols,
            &mut self.workspace.fsort,
            &mut self.workspace.reversed,
        );
        let count = self.results.iter().filter(|r| r.selected).count();
        let mut open = None;
        ui.spacing_mut().item_spacing.y = 0.;
        for i in list {
            let row = &mut self.results[i];
            let e = &self.workspace.lib.info[&row.dir];
            let (r, resp) = ui.allocate_exact_size(Vec2::new(full, 48.), Sense::click());
            if !ui.is_rect_visible(r) {
                continue;
            }
            if row.selected {
                lift(
                    ui.painter(),
                    p,
                    r.shrink2(Vec2::new(0., 1.5)),
                    12,
                    raised(p),
                );
            } else {
                if resp.hovered() {
                    ui.painter()
                        .rect_filled(r, 12, raised(p).gamma_multiply(0.6));
                }
                ui.painter()
                    .hline(r.x_range(), r.top(), Stroke::new(1.0_f32, p.border_subtle));
            }
            focus_ring(ui, p, r, &resp, 11);
            let pen = Pen {
                painter: ui.painter(),
            };
            let y = r.center().y;
            pen.text(
                Pos2::new(l + 52., y),
                Align2::LEFT_CENTER,
                &e.build,
                Face::Head,
                15.,
                p.text_primary,
                if wide { full * 0.24 - 62. } else { full * 0.45 },
            );
            let num = |x: f32, v: Option<f64>| {
                pen.text(
                    Pos2::new(x, y),
                    Align2::RIGHT_CENTER,
                    &value(v),
                    Face::Head,
                    14.5,
                    p.text_primary,
                    90.,
                );
            };
            num(c_avg, row.avg_fps);
            if wide {
                pen.text(
                    Pos2::new(c_when, y),
                    Align2::LEFT_CENTER,
                    &when(&e.date),
                    Face::Body,
                    13.5,
                    p.text_secondary,
                    full * 0.12 - 8.,
                );
                let preset = preset_name(&e.preset);
                let test = if preset.is_empty() {
                    route_name(&e.test)
                } else {
                    format!("{}, {preset}", route_name(&e.test))
                };
                pen.text(
                    Pos2::new(c_test, y),
                    Align2::LEFT_CENTER,
                    &test,
                    Face::Body,
                    13.5,
                    p.text_secondary,
                    full * 0.245,
                );
                num(c_low, row.low_1pct_fps);
                num(c_p99, row.p99_ms);
            }
            tag_at(
                ui.painter(),
                p,
                r.right_center() - Vec2::new(12., 0.),
                good(row),
                state(row),
                full * 0.12,
            );
            let name = format!("{}, {}", e.build, when(&e.date));
            resp.widget_info(|| {
                WidgetInfo::labeled(WidgetType::Button, true, format!("Open {name}"))
            });
            let allowed = row.selected || count < MAX_GROUPS;
            let b = Rect::from_center_size(Pos2::new(l + 25., y), Vec2::new(44., 44.));
            let tick = ui.interact(
                b,
                ui.id().with(("pick", &row.dir)),
                if allowed {
                    Sense::click()
                } else {
                    Sense::hover()
                },
            );
            tick_box(ui.painter(), p, b.center(), row.selected);
            focus_ring(ui, p, b.shrink(6.), &tick, 7);
            let on = row.selected;
            tick.widget_info(|| {
                WidgetInfo::selected(WidgetType::Checkbox, allowed, on, format!("Select {name}"))
            });
            if tick.clicked() {
                row.selected = !row.selected;
                self.comparison_dirty = true;
            } else if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                open = Some(row.dir.clone());
            }
        }
        if let Some(dir) = open {
            self.workspace.detail = Some(dir);
            self.verify_detail_text.clear();
            self.go(Tab::Detail);
        }
    }

    fn reports(&mut self, ui: &mut Ui, p: &Palette) {
        let free = self.pending_report.is_none() && !self.is_testing();
        let mut ask = None;
        let mut view = None;
        let row = |ui: &mut Ui, r: &library::Saved| -> (bool, bool) {
            let (b, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 62.), Sense::hover());
            ui.painter()
                .hline(b.x_range(), b.top(), Stroke::new(1.0_f32, p.border_subtle));
            let pen = Pen {
                painter: ui.painter(),
            };
            pen.text(
                b.left_center() - Vec2::new(0., 10.),
                Align2::LEFT_CENTER,
                &r.title.trim_end_matches('Z').replace(" · ", ", "),
                Face::Head,
                15.,
                p.text_primary,
                b.width() - 270.,
            );
            pen.text(
                b.left_center() + Vec2::new(0., 12.),
                Align2::LEFT_CENTER,
                &r.path.display().to_string(),
                Face::Body,
                12.5,
                p.text_secondary,
                b.width() - 270.,
            );
            let mut c = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(&r.path)
                    .max_rect(b)
                    .layout(Layout::right_to_left(Align::Center)),
            );
            let main = Btn::new(if r.removed { "Restore" } else { "Open" }, Kind::Raised)
                .show(&mut c, p)
                .clicked();
            let del = Btn::new(
                if r.removed {
                    "Delete forever"
                } else {
                    "Delete"
                },
                Kind::Quiet,
            )
            .enabled(free)
            .show(&mut c, p)
            .clicked();
            (main, del)
        };
        let all = &self.workspace.lib.reports;
        if all.iter().all(|r| r.removed) {
            body(
                ui,
                p,
                "Export a result or a comparison as a report, and it is kept here.",
            );
        }
        for r in all.iter().filter(|r| !r.removed) {
            let (open, del) = row(ui, r);
            if open {
                view = Some(r.path.clone());
            }
            if del {
                ask = Some((r.clone(), false));
            }
        }
        let gone = all.iter().filter(|r| r.removed).count();
        if gone > 0 {
            gap(ui);
            fold(
                ui,
                p,
                "Deleted reports",
                &gone.to_string(),
                p.text_secondary,
                |ui| {
                    for r in all.iter().filter(|r| r.removed) {
                        let (back, purge) = row(ui, r);
                        if back || purge {
                            ask = Some((r.clone(), purge));
                        }
                    }
                },
            );
            end_folds(ui, p);
        }
        if let Some(f) = view
            && let Err(e) = open_file_default(&f)
        {
            self.set_err(e);
        }
        if let Some((r, purge)) = ask {
            self.workspace.confirm = Some(r);
            self.workspace.permanent = purge;
        }
    }

    pub(super) fn report_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(report) = self.workspace.confirm.clone() else {
            return;
        };
        let purge = report.removed && self.workspace.permanent;
        let restore = report.removed && !purge;
        let (mut yes, mut cancel) = (false, false);
        let (title, text, act) = if purge {
            (
                "Delete this report forever?",
                "This HTML file cannot be recovered. The measurements stay.",
                "Delete forever",
            )
        } else if restore {
            (
                "Restore this report?",
                "A newer report is never overwritten.",
                "Restore",
            )
        } else {
            (
                "Delete this report?",
                "Only this HTML file moves to Deleted reports. Measurements, pictures and other reports stay.",
                "Delete report",
            )
        };
        let away = dialog(ctx, p, "one_report", 440., |ui| {
            head(ui, p, title, 18.);
            ui.add_space(4.);
            ui.label(&report.title);
            body(ui, p, text);
            ui.add_space(12.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                yes = Btn::new(act, Kind::Raised).show(ui, p).clicked();
                cancel = Btn::new("Cancel", Kind::Quiet).show(ui, p).clicked();
            });
        });
        if yes || cancel || away {
            self.workspace.confirm = None;
        }
        if yes {
            match report.change(purge) {
                Ok(()) => {
                    if self.last_report_path.as_ref() == Some(&report.path) {
                        self.last_report_path = None;
                    }
                    self.set_ok(if purge {
                        "The report was deleted."
                    } else if restore {
                        "The report was restored."
                    } else {
                        "The report is in Deleted reports. You can restore it there."
                    });
                    self.start_results_scan();
                }
                Err(e) => self.set_err(e),
            }
        }
    }

    /// The passes of one track run, in order. Any other result stands alone.
    fn siblings(&self, row: &SeriesRow) -> Vec<&SeriesRow> {
        let mut rows = self
            .results
            .iter()
            .filter(|r| {
                r.dir == row.dir
                    || (row.name.starts_with("pass_")
                        && r.name.starts_with("pass_")
                        && r.dir.parent() == row.dir.parent())
            })
            .collect::<Vec<_>>();
        rows.sort_by(|a, b| a.name.cmp(&b.name));
        rows
    }

    pub(super) fn detail_screen(&mut self, ui: &mut Ui, p: &Palette) {
        let Some(index) = self
            .results
            .iter()
            .position(|r| Some(&r.dir) == self.workspace.detail.as_ref())
        else {
            head(ui, p, "This result is no longer available", 22.);
            ui.add_space(8.);
            if Btn::new("Back to results", Kind::Raised)
                .show(ui, p)
                .clicked()
            {
                self.go(Tab::Results);
            }
            return;
        };
        let dir = self.results[index].dir.clone();
        let build = self.workspace.lib.info[&dir].build.clone();
        ui.horizontal(|ui| {
            if icon_btn(ui, p, G::Back, "Back to results", true).clicked() {
                self.go(Tab::Results);
            }
            head(ui, p, &build, 26.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if Btn::new("Compare", Kind::Raised)
                    .enabled(self.results[index].valid_runs > 0)
                    .show(ui, p)
                    .clicked()
                {
                    self.clear_selection();
                    self.results[index].selected = true;
                    self.go(Tab::Results);
                }
                menu(ui, p, "Export", G::Down, |ui| {
                    if item(
                        ui,
                        p,
                        "Report",
                        "One HTML file, with image export inside",
                        self.pending_report.is_none(),
                    ) {
                        self.export(vec![dir.clone()]);
                    }
                });
                menu(ui, p, "More", G::Down, |ui| {
                    if item(
                        ui,
                        p,
                        "Open folder",
                        "The original files of this result",
                        true,
                    ) && let Err(e) = open_in_explorer(&dir)
                    {
                        self.set_err(e);
                    }
                    if item(
                        ui,
                        p,
                        "Check files again",
                        "Finds changed or damaged result files",
                        self.pending_verify.is_none(),
                    ) {
                        self.verify_one(dir.clone());
                    }
                });
            });
        });
        let mut zoom = self.workspace.zoom;
        let r = &self.results[index];
        let e = &self.workspace.lib.info[&dir];
        let group = self.siblings(r);
        let names: Vec<String> = group.iter().map(|r| route_name(&r.route)).collect();
        body(
            ui,
            p,
            [
                when(&e.date) + " UTC",
                route_name(&e.test),
                preset_name(&e.preset),
                resolution(r),
            ]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", "),
        );
        ui.add_space(14.);

        // The main numbers.
        let (h, resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 118.), Sense::hover());
        let pen = Pen {
            painter: ui.painter(),
        };
        let big = pen.text(
            h.left_top() + Vec2::new(0., 40.),
            Align2::LEFT_CENTER,
            &value(r.avg_fps),
            Face::Head,
            74.,
            p.text_primary,
            260.,
        );
        let cap = pen.text(
            h.left_top() + Vec2::new(1., 100.),
            Align2::LEFT_CENTER,
            "Average fps",
            Face::Body,
            12.75,
            p.text_secondary,
            120.,
        );
        let ok = good(r);
        let ink = if ok { p.emerald } else { p.amber };
        glyph(
            ui.painter(),
            cap.right_center() + Vec2::new(18., 0.),
            16.,
            if ok { G::Check } else { G::Warn },
            ink,
        );
        pen.text(
            cap.right_center() + Vec2::new(30., 0.),
            Align2::LEFT_CENTER,
            state(r),
            Face::Semi,
            12.75,
            ink,
            120.,
        );
        let x = big.right().max(h.left() + 190.) + 44.;
        let slow = group
            .iter()
            .filter_map(|r| Some((r.avg_fps?, &r.route)))
            .min_by(|a, b| a.0.total_cmp(&b.0));
        let line = match slow {
            _ if !ok => "Something is off with this result. See Checks below.".to_owned(),
            Some((v, route)) if group.len() > 1 => format!(
                "{} was the slowest scene, at {v:.0} fps.",
                route_name(route)
            ),
            _ => match spread(r) {
                Some(s) => format!("{} runs, {s:.1}% apart.", r.valid_runs),
                None => "One run. Test it at least twice before you compare it.".into(),
            },
        };
        pen.text(
            Pos2::new(x, h.top() + 18.),
            Align2::LEFT_CENTER,
            &line,
            Face::Head,
            19.,
            p.text_primary,
            h.right() - x,
        );
        let worst = metric(r, "worst_ms");
        let facts = [
            ("1% low", value(r.low_1pct_fps), "fps".to_owned()),
            ("P99", value(r.p99_ms), "ms".into()),
            (
                "Hitches",
                metric(r, "hitches_50ms").map_or("None".into(), |v| format!("{v:.0}")),
                worst.map_or(String::new(), |w| format!("worst {w:.0} ms")),
            ),
            (
                "Stutter",
                metric(r, "stutter_pct").map_or("None".into(), |v| format!("{v:.2}")),
                "%".into(),
            ),
        ];
        let step = ((h.right() - x) / 4.).min(150.);
        for (i, (name, v, unit)) in facts.iter().enumerate() {
            let at = Pos2::new(x + step * i as f32, h.top() + 60.);
            pen.text(
                at,
                Align2::LEFT_CENTER,
                name,
                Face::Body,
                12.75,
                p.text_secondary,
                step - 6.,
            );
            let t = pen.text(
                at + Vec2::new(0., 24.),
                Align2::LEFT_CENTER,
                v,
                Face::Head,
                25.,
                p.text_primary,
                step - 6.,
            );
            pen.text(
                t.right_center() + Vec2::new(5., 3.),
                Align2::LEFT_CENTER,
                unit,
                Face::Body,
                12.5,
                p.text_secondary,
                step - t.width() - 12.,
            );
        }
        resp.widget_info(|| {
            WidgetInfo::labeled(
                WidgetType::Label,
                true,
                format!("Average {} fps, {}. {line}", value(r.avg_fps), state(r)),
            )
        });

        if !r.valid_docs.is_empty() {
            gap(ui);
            title_line(
                ui,
                p,
                "Frame time along the route",
                if names.len() > 1 {
                    "Milliseconds, lower is better. Amber is slower than 60 fps, red is a hitch. Select a scene to zoom in."
                } else {
                    "Milliseconds, lower is better. Amber is slower than 60 fps, red is a hitch."
                },
            );
            let parts = group
                .iter()
                .map(|r| self.workspace.lib.info[&r.dir].history.as_slice())
                .collect();
            chart(
                ui,
                p,
                &names,
                &[Curve {
                    name: build,
                    color: Some(p.text_primary),
                    parts,
                }],
                false,
                &mut zoom,
            );
            gap(ui);
            title_line(
                ui,
                p,
                "Scenes",
                if names.len() > 1 {
                    "Average fps. The mark shows the 1% low, amber the slowest scene."
                } else {
                    "Average fps. The mark shows the 1% low."
                },
            );
            scene_bars(
                ui,
                p,
                &names,
                &[(None, group.iter().map(|r| Some(*r)).collect())],
            );
            hardware(ui, p, &r.valid_docs[0].1);
        }
        gap(ui);
        let dim = p.text_secondary;
        fold(
            ui,
            p,
            "Runs",
            &spread(r).map_or("1 run".into(), |s| format!("{s:.1}% apart")),
            dim,
            |ui| {
                let rows: Vec<_> = r
                    .valid_docs
                    .iter()
                    .enumerate()
                    .map(|(i, (_, d))| {
                        let n = |k: &str| d[k].as_f64().unwrap_or_default();
                        (
                            format!("Run {}", i + 1),
                            format!(
                                "{:.1} fps, 1% low {:.1} fps, P99 {:.1} ms",
                                n("avg_fps"),
                                n("low_1pct_avg_fps"),
                                n("p99_ms")
                            ),
                        )
                    })
                    .collect();
                show_facts(ui, p, &rows, None);
            },
        );
        let from = |ptr: &str| {
            let mut out = vec![];
            if let Some(v) = r.valid_docs.first().and_then(|(_, d)| d.pointer(ptr)) {
                flatten(v, "", &mut out);
            }
            out
        };
        fold(ui, p, "All numbers", "", dim, |ui| {
            let rows: Vec<_> = r
                .valid_docs
                .first()
                .and_then(|(_, d)| d.as_object())
                .into_iter()
                .flatten()
                .filter(|(_, v)| v.is_number())
                .map(|(k, v)| {
                    let mean = metric(r, k).unwrap_or_default();
                    (
                        plain(k),
                        if v.is_f64() {
                            format!("{mean:.2}")
                        } else {
                            v.to_string()
                        },
                    )
                })
                .collect();
            show_facts(ui, p, &rows, None);
        });
        fold(ui, p, "Settings in effect", "", dim, |ui| {
            show_facts(ui, p, &from("/settings/start"), None)
        });
        fold(ui, p, "Checks", state(r), ink, |ui| {
            tag(
                ui,
                p,
                r.verified_runs == r.total_runs,
                &format!(
                    "{} of {} result files are unchanged",
                    r.verified_runs, r.total_runs
                ),
            );
            tag(
                ui,
                p,
                r.valid_runs == r.measured_runs && r.valid_runs > 0,
                &format!(
                    "{} of {} measured runs are valid",
                    r.valid_runs, r.measured_runs
                ),
            );
            tag(
                ui,
                p,
                !r.story_intro_running,
                if r.story_intro_running {
                    "The story intro was running"
                } else {
                    "No story intro was running"
                },
            );
            let known = !e.upscaler.contains("Unknown");
            tag(
                ui,
                p,
                known,
                &if known {
                    format!("The build reports its upscaler: {}", e.upscaler)
                } else {
                    "The build does not report its upscaler".into()
                },
            );
            for x in &r.series_problems {
                tag(ui, p, false, x);
            }
            if !self.verify_detail_text.is_empty()
                && self.verify_detail_title == dir.display().to_string()
            {
                ui.add_space(6.);
                ui.label(
                    RichText::new(&self.verify_detail_text)
                        .font(font_mono(12.))
                        .color(p.text_secondary),
                );
            }
        });
        fold(ui, p, "PC and versions", "", dim, |ui| {
            let mut rows = info_rows(&[
                ("Build", e.build.clone()),
                ("Upscaler files loaded", r.upscalers.clone()),
                ("Settings check", r.seal.clone()),
            ]);
            rows.extend(from("/system"));
            show_facts(ui, p, &rows, None);
        });
        end_folds(ui, p);
        self.workspace.zoom = std::mem::take(&mut zoom);
    }

    /// Puts another result into place `slot` of the comparison.
    fn replace(&mut self, slot: usize, dir: &Path) {
        let old = self
            .results
            .iter()
            .enumerate()
            .filter(|(_, r)| r.selected)
            .nth(slot)
            .map(|x| x.0);
        let new = self.results.iter().position(|r| r.dir == dir);
        if let (Some(a), Some(b)) = (old, new) {
            self.results[a].selected = false;
            self.results[b].selected = true;
            self.results.swap(a, b);
            self.comparison_dirty = true;
        }
    }

    pub(super) fn compare_screen(&mut self, ui: &mut Ui, p: &Palette) {
        let n = self.results.iter().filter(|r| r.selected).count();
        if !(2..=MAX_GROUPS).contains(&n) {
            ui.add_space(ui.available_height() * 0.2);
            head(ui, p, "Choose what to compare", 26.);
            body(
                ui,
                p,
                format!("Select 2 to {MAX_GROUPS} results with the same route and settings."),
            );
            ui.add_space(12.);
            if Btn::new("Open Results", Kind::Main).show(ui, p).clicked() {
                self.go(Tab::Results);
            }
            return;
        }
        self.refresh_comparison();
        let dense = n > 3;
        self.compare_header(ui, p, dense);
        if self.results.iter().filter(|r| r.selected).count() < 2 {
            return;
        }
        self.refresh_comparison();
        let mut view = std::mem::take(&mut self.workspace.comparison);
        let mut zoom = self.workspace.zoom;
        self.compare_body(ui, p, &mut view, &mut zoom);
        self.workspace.comparison = view;
        self.workspace.zoom = zoom;
    }

    fn compare_header(&mut self, ui: &mut Ui, p: &Palette, dense: bool) {
        let list: Vec<_> = self
            .results
            .iter()
            .filter(|r| r.selected)
            .map(|r| r.dir.clone())
            .collect();
        let name = |s: &Self, d: &Path| {
            let e = &s.workspace.lib.info[d];
            format!("{}, {}", e.build, when(&e.date))
        };
        let mut change = None;
        let mut drop = None;
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                menu(ui, p, "Export", G::Down, |ui| {
                    if item(
                        ui,
                        p,
                        "Report",
                        "One HTML file, with image export inside",
                        self.pending_report.is_none(),
                    ) {
                        self.export(self.picked());
                    }
                    if item(ui, p, "Copy as table", "CSV for a spreadsheet", true) {
                        self.copy_csv(ui.ctx());
                    }
                });
                ui.with_layout(
                    Layout::left_to_right(Align::Center).with_main_wrap(true),
                    |ui| {
                        if dense {
                            body(ui, p, "Compared with");
                            select(ui, "reference", 290., &name(self, &list[0]), |ui| {
                                for d in &list {
                                    if ui.selectable_label(*d == list[0], name(self, d)).clicked() {
                                        change = Some((usize::MAX, d.clone()));
                                    }
                                }
                            });
                        } else {
                            let w = if list.len() == 3 { 212. } else { 262. };
                            for (i, d) in list.iter().enumerate() {
                                if i == 1 {
                                    body(ui, p, "against");
                                }
                                let (k, _) =
                                    ui.allocate_exact_size(Vec2::new(12., 38.), Sense::hover());
                                ui.painter().rect_filled(
                                    Rect::from_center_size(k.center(), Vec2::splat(12.)),
                                    3,
                                    slot_color(p, i),
                                );
                                select(ui, &format!("slot{i}"), w, &name(self, d), |ui| {
                                    for r in
                                        self.results.iter().filter(|r| !r.selected || r.dir == *d)
                                    {
                                        if ui
                                            .selectable_label(r.dir == *d, name(self, &r.dir))
                                            .clicked()
                                        {
                                            change = Some((i, r.dir.clone()));
                                        }
                                    }
                                });
                                if list.len() > 2
                                    && icon_btn(
                                        ui,
                                        p,
                                        G::X,
                                        &format!("Remove {}", name(self, d)),
                                        true,
                                    )
                                    .clicked()
                                {
                                    drop = Some(d.clone());
                                }
                            }
                        }
                        let (label, icon) = if dense {
                            ("Change selection", None)
                        } else {
                            ("Add results", Some(G::Plus))
                        };
                        let mut b = Btn::new(label, Kind::Quiet);
                        if let Some(g) = icon {
                            b = b.icon(g);
                        }
                        if b.show(ui, p).clicked() {
                            self.go(Tab::Results);
                        }
                    },
                );
            });
        });
        if let Some((i, d)) = change {
            if i == usize::MAX {
                self.set_reference(&d);
            } else {
                self.replace(i, &d);
            }
        }
        if let Some(d) = drop
            && let Some(r) = self.results.iter_mut().find(|r| r.dir == d)
        {
            r.selected = false;
            self.comparison_dirty = true;
        }
    }

    fn compare_body(
        &self,
        ui: &mut Ui,
        p: &Palette,
        view: &mut ComparisonView,
        zoom: &mut Option<usize>,
    ) {
        let rows: Vec<&SeriesRow> = self.results.iter().filter(|r| r.selected).collect();
        let info: Vec<&Entry> = rows
            .iter()
            .map(|r| &self.workspace.lib.info[&r.dir])
            .collect();
        let Some(cmp) = self.cached_comparison.as_ref() else {
            return;
        };
        view.sync(&rows);
        let n = rows.len();
        let dense = n > 3;
        let label = |i: usize| {
            if info.iter().filter(|e| e.build == info[i].build).count() > 1 {
                format!("{}, {}", info[i].build, when(&info[i].date))
            } else {
                info[i].build.clone()
            }
        };
        let route = rows.iter().all(|r| same_route(rows[0], r));
        let valid = rows.iter().all(|r| good(r));
        let match_ok = cmp.verdict == settings::FAIR_MATCH;
        let differ = cmp.verdict == settings::MISMATCH;

        // The answer first.
        let v = if !route {
            Verdict {
                head: "They drove different routes".into(),
                note: "Compare results of the same route.".into(),
            }
        } else if n == 2 {
            verdict(rows[0], rows[1], &label(0), &label(1), !match_ok)
        } else {
            let mut o: Vec<usize> = (0..n).filter(|&i| rows[i].avg_fps.is_some()).collect();
            o.sort_by(|&a, &b| {
                rows[b]
                    .avg_fps
                    .unwrap_or(0.)
                    .total_cmp(&rows[a].avg_fps.unwrap_or(0.))
            });
            match o[..] {
                [a, b, ..] => {
                    let mut v = verdict(rows[b], rows[a], &label(b), &label(a), !match_ok);
                    if v.head.ends_with("faster") {
                        let pct = 100.
                            * (rows[a].avg_fps.unwrap_or(0.) / rows[b].avg_fps.unwrap_or(1.) - 1.);
                        v.head = format!("{} is the fastest", label(a));
                        v.note = format!("{pct:.0}% ahead of {}. {}", label(b), v.note);
                    } else if v.head.starts_with("No clear") {
                        v.head = "No clear winner".into();
                        v.note = format!("{} and {} lead. {}", label(a), label(b), v.note);
                    }
                    v
                }
                _ => Verdict {
                    head: "No measured runs".into(),
                    note: String::new(),
                },
            }
        };
        ui.add_space(22.);
        head(ui, p, &v.head, 42.);
        ui.label(
            RichText::new(&v.note)
                .font(font_regular(15.5))
                .color(p.text_secondary),
        );
        gap(ui);

        let delta = |i: usize, f: &dyn Fn(&SeriesRow) -> Option<f64>| -> String {
            match (f(rows[0]), f(rows[i])) {
                _ if i == 0 || !route => String::new(),
                (Some(a), Some(b)) if a > 0. => format!("{:+.1}%", 100. * (b - a) / a),
                _ => String::new(),
            }
        };
        let hitches = |r: &SeriesRow| metric(r, "hitches_50ms");
        let stutter = |r: &SeriesRow| metric(r, "stutter_pct");
        if dense {
            self.long_table(ui, p, view, &rows, &info, &|i| delta(i, &|r| r.avg_fps));
        } else {
            let w = ui.available_width();
            let left = (w * 0.24).min(220.);
            let col = (w - left) / n as f32;
            let right = |r: Rect, i: usize| r.left() + left + col * (i + 1) as f32;
            let (h, _) = ui.allocate_exact_size(Vec2::new(w, 32.), Sense::hover());
            for i in 0..n {
                let t = Pen {
                    painter: ui.painter(),
                }
                .text(
                    Pos2::new(right(h, i), h.center().y),
                    Align2::RIGHT_CENTER,
                    &label(i),
                    Face::Body,
                    12.75,
                    p.text_secondary,
                    col - 30.,
                );
                ui.painter().rect_filled(
                    Rect::from_center_size(t.left_center() - Vec2::new(13., 0.), Vec2::splat(12.)),
                    3,
                    slot_color(p, i),
                );
            }
            type Get<'a> = &'a dyn Fn(&SeriesRow) -> Option<f64>;
            let lines: [(&str, Get<'_>, usize, bool); 5] = [
                ("Average fps", &|r| r.avg_fps, 1, true),
                ("1% low fps", &|r| r.low_1pct_fps, 1, true),
                ("P99 ms", &|r| r.p99_ms, 1, true),
                ("Hitches", &hitches, 0, false),
                ("Stutter %", &stutter, 2, false),
            ];
            for (name, get, dec, pct) in lines {
                let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 58.), Sense::hover());
                ui.painter()
                    .hline(r.x_range(), r.top(), Stroke::new(1.0_f32, p.border_subtle));
                let pen = Pen {
                    painter: ui.painter(),
                };
                pen.text(
                    r.left_top() + Vec2::new(0., 20.),
                    Align2::LEFT_CENTER,
                    name,
                    Face::Body,
                    14.,
                    p.text_primary,
                    left,
                );
                let mut said = name.to_owned();
                for i in 0..n {
                    let v = get(rows[i]).map_or("None".into(), |v| format!("{v:.dec$}"));
                    let x = right(r, i);
                    pen.text(
                        Pos2::new(x, r.top() + 20.),
                        Align2::RIGHT_CENTER,
                        &v,
                        Face::Head,
                        14.5,
                        p.text_primary,
                        col,
                    );
                    let d = if pct {
                        delta(i, get)
                    } else {
                        match (get(rows[0]), get(rows[i])) {
                            (Some(a), Some(b)) if i > 0 && (b - a).abs() < 0.005 => "Same".into(),
                            (Some(a), Some(b)) if i > 0 => format!("{:+.dec$}", b - a),
                            _ => String::new(),
                        }
                    };
                    pen.text(
                        Pos2::new(x, r.top() + 41.),
                        Align2::RIGHT_CENTER,
                        &d,
                        Face::Body,
                        12.75,
                        p.text_secondary,
                        col,
                    );
                    said.push_str(&format!(", {} {v} {d}", label(i)));
                }
                resp.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, &said));
            }
            if n > 2 {
                small(ui, p, format!("Differences are against {}.", label(0)));
            }
        }
        gap(ui);

        // Settings after the numbers, as one label with plain details.
        ui.horizontal(|ui| {
            head(ui, p, "Settings", 18.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                tag(
                    ui,
                    p,
                    match_ok && valid && route,
                    if !route {
                        "Different routes"
                    } else if !valid {
                        "Check the results"
                    } else if match_ok {
                        "Fair match"
                    } else if differ {
                        "Settings differ"
                    } else {
                        "Could not be checked"
                    },
                );
            });
        });
        let picture: BTreeSet<_> = rows.iter().map(|r| resolution(r)).collect();
        if match_ok {
            body(
                ui,
                p,
                format!(
                    "All game settings are the same. Picture: {}.",
                    picture.iter().cloned().collect::<Vec<_>>().join(" and ")
                ),
            );
        }
        if !cmp.differences.is_empty() {
            let mut d: Vec<_> = cmp
                .differences
                .iter()
                .take(6)
                .map(|d| {
                    (
                        if d.setting == "applied.render" {
                            "Rendered at".into()
                        } else {
                            plain(&d.setting)
                        },
                        {
                            let mut seen: Vec<&String> = vec![];
                            for v in &d.values {
                                if !seen.contains(&v) {
                                    seen.push(v);
                                }
                            }
                            seen.into_iter()
                                .cloned()
                                .collect::<Vec<_>>()
                                .join(if n == 2 { " against " } else { ", " })
                        },
                    )
                })
                .collect();
            if cmp.differences.len() > 6 {
                d.push((
                    format!("{} more", cmp.differences.len() - 6),
                    "The full list is in the exported report".into(),
                ));
            }
            show_facts(ui, p, &d, None);
        }
        ui.add_space(4.);
        if !valid {
            let bad: Vec<_> = (0..n).filter(|&i| !good(rows[i])).map(label).collect();
            quiet_note(
                ui,
                p,
                &format!(
                    "Not every run of {} is valid. Open the result to see its checks.",
                    bad.join(" and ")
                ),
            );
        }
        let tech: BTreeSet<_> = info.iter().map(|e| &e.upscaler).collect();
        if info.iter().any(|e| e.upscaler.contains("Unknown")) {
            quiet_note(
                ui,
                p,
                "Not every build reports the upscaler it uses. Compare the pictures before you rely on the numbers.",
            );
        } else if tech.len() > 1 {
            quiet_note(
                ui,
                p,
                &format!(
                    "The upscalers differ: {}.",
                    tech.into_iter().cloned().collect::<Vec<_>>().join(" and ")
                ),
            );
        }

        if route {
            gap(ui);
            let color = |r: &SeriesRow| view.slot(&r.dir).map(|i| slot_color(p, i));
            let groups: Vec<_> = rows.iter().map(|r| self.siblings(r)).collect();
            let names: Vec<String> = groups[0].iter().map(|r| route_name(&r.route)).collect();
            let find = |g: &[&'_ SeriesRow], k: usize| -> Option<PathBuf> {
                g.iter()
                    .find(|r| same_route(groups[0][k], r))
                    .map(|r| r.dir.clone())
            };
            ui.horizontal(|ui| {
                head(ui, p, "Frame rate along the route", 18.);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    for i in (0..n).rev() {
                        if let Some(c) = color(rows[i]) {
                            small(ui, p, label(i));
                            let (k, _) = ui.allocate_exact_size(Vec2::splat(12.), Sense::hover());
                            ui.painter().rect_filled(k, 3, c);
                        }
                    }
                });
            });
            ui.add_space(4.);
            let curves: Vec<_> = groups
                .iter()
                .enumerate()
                .map(|(i, g)| Curve {
                    name: label(i),
                    color: color(rows[i]),
                    parts: (0..names.len())
                        .map(|k| {
                            find(g, k)
                                .map_or(&[][..], |d| self.workspace.lib.info[&d].history.as_slice())
                        })
                        .collect(),
                })
                .collect();
            chart(ui, p, &names, &curves, true, zoom);
            gap(ui);
            title_line(
                ui,
                p,
                "Scenes",
                if dense {
                    "Average fps of the results in colour"
                } else {
                    "Average fps"
                },
            );
            let bars: Vec<_> = groups
                .iter()
                .enumerate()
                .filter_map(|(i, g)| {
                    let c = color(rows[i])?;
                    Some((
                        Some(c),
                        (0..names.len())
                            .map(|k| g.iter().find(|r| same_route(groups[0][k], r)).copied())
                            .collect(),
                    ))
                })
                .collect();
            scene_bars(ui, p, &names, &bars);
        }
        gap(ui);
        fold(
            ui,
            p,
            "All numbers",
            "0.1% lows, slowest frame, memory, checks",
            p.text_secondary,
            |ui| {
                let Some(m) = &self.cached_csv_matrix else {
                    return;
                };
                egui::ScrollArea::horizontal()
                    .id_salt("all_numbers")
                    .show(ui, |ui| {
                        let first = 170.;
                        let col = ((ui.available_width() - first) / n as f32).max(170.);
                        let mut line = |name: &str, cells: &[String], top: bool| {
                            let (r, _) = ui.allocate_exact_size(
                                Vec2::new(first + col * n as f32, 36.),
                                Sense::hover(),
                            );
                            if !top {
                                ui.painter().hline(
                                    r.x_range(),
                                    r.top(),
                                    Stroke::new(1.0_f32, p.border_subtle),
                                );
                            }
                            let pen = Pen {
                                painter: ui.painter(),
                            };
                            pen.text(
                                r.left_center(),
                                Align2::LEFT_CENTER,
                                name,
                                Face::Body,
                                13.5,
                                p.text_secondary,
                                first - 8.,
                            );
                            for (i, c) in cells.iter().enumerate() {
                                pen.text(
                                    Pos2::new(
                                        r.left() + first + col * (i + 1) as f32,
                                        r.center().y,
                                    ),
                                    Align2::RIGHT_CENTER,
                                    c,
                                    Face::Body,
                                    13.5,
                                    if top {
                                        p.text_secondary
                                    } else {
                                        p.text_primary
                                    },
                                    col - 14.,
                                );
                            }
                        };
                        line("", &(0..n).map(label).collect::<Vec<_>>(), true);
                        for r in &m.rows {
                            line(r.label, &r.cells, false);
                        }
                    });
            },
        );
        end_folds(ui, p);
    }

    fn long_table(
        &self,
        ui: &mut Ui,
        p: &Palette,
        view: &mut ComparisonView,
        rows: &[&SeriesRow],
        info: &[&Entry],
        delta: &dyn Fn(usize) -> String,
    ) {
        let w = ui.available_width();
        let (h, _) = ui.allocate_exact_size(Vec2::new(w, 32.), Sense::hover());
        let x = |f: f32| h.left() + w * f;
        let wide = w > 720.;
        let mut cols = vec![
            ("Build", h.left() + 44., false, 1),
            ("Average fps", x(0.5), true, 2),
            ("Against reference", x(0.655), true, usize::MAX),
            ("1% low fps", x(0.765), true, 3),
        ];
        if wide {
            cols.extend([
                ("P99 ms", x(0.85), true, 4),
                ("Hitches", x(0.925), true, 5),
                ("Stutter %", x(1.), true, 6),
            ]);
        }
        sort_header(ui, p, h, &cols, &mut view.sort, &mut view.reversed);
        let get = |r: &SeriesRow, c: usize| match c {
            2 => r.avg_fps,
            3 => r.low_1pct_fps,
            4 => r.p99_ms,
            5 => metric(r, "hitches_50ms"),
            _ => metric(r, "stutter_pct"),
        };
        let mut order: Vec<usize> = (0..rows.len()).collect();
        if view.sort > 0 {
            order.sort_by(|&a, &b| {
                let o = match view.sort {
                    1 => info[a].build.cmp(&info[b].build),
                    c @ (2 | 3) => get(rows[b], c)
                        .unwrap_or(f64::MIN)
                        .total_cmp(&get(rows[a], c).unwrap_or(f64::MIN)),
                    c => get(rows[a], c)
                        .unwrap_or(f64::MAX)
                        .total_cmp(&get(rows[b], c).unwrap_or(f64::MAX)),
                };
                if view.reversed { o.reverse() } else { o }
            });
        }
        ui.spacing_mut().item_spacing.y = 0.;
        for i in order {
            let (row, e) = (rows[i], info[i]);
            let (r, resp) = ui.allocate_exact_size(Vec2::new(w, 45.), Sense::hover());
            ui.painter()
                .hline(r.x_range(), r.top(), Stroke::new(1.0_f32, p.border_subtle));
            let slot = view.slot(&row.dir);
            let b = Rect::from_center_size(r.left_center() + Vec2::new(14., 0.), Vec2::splat(28.));
            let pin = ui.interact(b, ui.id().with(("pin", &row.dir)), Sense::click());
            let key = Rect::from_center_size(b.center(), Vec2::splat(12.));
            if let Some(s) = slot {
                lift(ui.painter(), p, b, 9, raised(p));
                ui.painter().rect_filled(key, 3, slot_color(p, s));
            } else {
                ui.painter().rect_filled(b, 9, p.bg_console);
                ui.painter().rect_stroke(
                    key,
                    3,
                    Stroke::new(1.5_f32, p.text_dim),
                    egui::StrokeKind::Inside,
                );
            }
            focus_ring(ui, p, b.expand(2.), &pin, 9);
            let name = format!("{}, {}", e.build, when(&e.date));
            pin.widget_info(|| {
                WidgetInfo::selected(
                    WidgetType::Checkbox,
                    true,
                    slot.is_some(),
                    format!("Show {name} in colour"),
                )
            });
            if pin
                .on_hover_cursor(CursorIcon::PointingHand)
                .on_hover_text("Show in colour")
                .clicked()
            {
                view.flip(&row.dir);
            }
            let y = r.center().y;
            let pen = Pen {
                painter: ui.painter(),
            };
            let t = pen.text(
                Pos2::new(r.left() + 44., y),
                Align2::LEFT_CENTER,
                &e.build,
                Face::Head,
                15.,
                p.text_primary,
                w * 0.25,
            );
            pen.text(
                t.right_center() + Vec2::new(9., 1.),
                Align2::LEFT_CENTER,
                &when(&e.date),
                Face::Body,
                12.75,
                p.text_secondary,
                x(0.42) - t.right() - 12.,
            );
            let num = |fx: f32, s: &str| {
                pen.text(
                    Pos2::new(x(fx), y),
                    Align2::RIGHT_CENTER,
                    s,
                    Face::Head,
                    14.5,
                    p.text_primary,
                    80.,
                );
            };
            num(0.5, &value(row.avg_fps));
            pen.text(
                Pos2::new(x(0.655), y),
                Align2::RIGHT_CENTER,
                &if i == 0 { "Reference".into() } else { delta(i) },
                Face::Body,
                13.5,
                p.text_secondary,
                100.,
            );
            num(0.765, &value(row.low_1pct_fps));
            if wide {
                num(0.85, &value(row.p99_ms));
                num(
                    0.925,
                    &get(row, 5).map_or("None".into(), |v| format!("{v:.0}")),
                );
                num(
                    1.,
                    &get(row, 6).map_or("None".into(), |v| format!("{v:.2}")),
                );
            }
            resp.widget_info(|| {
                WidgetInfo::labeled(
                    WidgetType::Label,
                    true,
                    format!("{name}, {} fps {}", value(row.avg_fps), delta(i)),
                )
            });
        }
        ui.add_space(6.);
        small(
            ui,
            p,
            "Pick up to three to show in colour. The others stay grey in the graph.",
        );
        ui.spacing_mut().item_spacing.y = 6.;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(fps: &[f64]) -> SeriesRow {
        SeriesRow {
            dir: PathBuf::new(),
            name: String::new(),
            route: String::new(),
            valid_runs: fps.len(),
            measured_runs: fps.len(),
            has_prewarm: true,
            avg_fps: Some(fps.iter().sum::<f64>() / fps.len() as f64),
            low_1pct_fps: None,
            p99_ms: None,
            seal: String::new(),
            upscalers: String::new(),
            story_intro: String::new(),
            story_intro_running: false,
            route_sha256: BTreeSet::new(),
            verified_runs: fps.len(),
            total_runs: fps.len(),
            series_problems: vec![],
            all_passed: true,
            selected: true,
            valid_docs: fps
                .iter()
                .map(|v| (String::new(), serde_json::json!({ "avg_fps": v })))
                .collect(),
        }
    }

    #[test]
    fn a_winner_is_only_named_beyond_the_spread_of_the_runs() {
        let said = |a: &[f64], b: &[f64]| verdict(&row(a), &row(b), "Cider", "Porter", false).head;
        assert_eq!(said(&[60., 60.6], &[66., 66.5]), "Porter is 10% faster");
        assert_eq!(said(&[66., 66.5], &[60., 60.6]), "Cider is 10% faster");
        assert_eq!(said(&[60., 61.], &[60.5, 61.2]), "No clear difference");
        assert_eq!(said(&[60.], &[90., 91.]), "Not enough runs to tell");
        assert_eq!(said(&[90., 91.], &[60.]), "Not enough runs to tell");
    }
}
