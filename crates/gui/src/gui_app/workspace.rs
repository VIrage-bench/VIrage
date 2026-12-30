// SPDX-License-Identifier: GPL-3.0-or-later
//! App frame, Test, Build, Settings and About. Version 3 of freyandere's
//! mockups in VIrage #167.
use super::kit::{
    Btn, Face, G, Kind, Pen, body, card, dialog, end_folds, facts, field, focus_ring, fold, gap,
    glyph, head, icon_at, icon_btn, item, lift, menu, number, quiet_note, raised, row, seg, select,
    small, strip, tick_box, toggle,
};
use super::*;
use egui::{Align, Align2, Layout, UiBuilder, WidgetInfo, WidgetType};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Workspace {
    pub lib: library::Library,
    pub builds: BTreeSet<usize>,
    pub comparison: manager::ComparisonView,
    pub external: Vec<PathBuf>,
    pub rescan: bool,
    pub search: String,
    pub filter: String,
    pub valid_only: bool,
    pub detail: Option<PathBuf>,
    pub permanent: bool,
    pub confirm: Option<library::Saved>,
    pub fsort: usize,
    pub reversed: bool,
    pub toast: Option<std::time::Instant>,
    pub zoom: Option<usize>,
    pub adding: bool,
    dirty_since: Option<std::time::Instant>,
    show_queue: bool,
    show_load: bool,
    show_log: bool,
    /// Whether the last finished series left a measured run behind.
    measured: Option<(PathBuf, bool)>,
    plans: Vec<(PortProfile, RunSettings, String, Result<(), String>)>,
}

/// Friendly name for a route file, such as "City 60s".
pub(super) fn route_name(route: &str) -> String {
    let stem = Path::new(route)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(route)
        .replace(['_', '-'], " ");
    let mut c = stem.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// A measured run in the series folder or in one of its track passes.
fn has_measured_run(dir: &Path) -> bool {
    let found = |d: &Path| {
        virage_model::folder::run_documents(d)
            .0
            .iter()
            .any(|(name, _)| name != "prewarm.json")
    };
    found(dir)
        || std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().starts_with("pass_") && found(&e.path()))
}

fn minutes(seconds: f64) -> String {
    let s = seconds.round() as u64;
    if s < 60 {
        format!("{s} s")
    } else if s < 3600 {
        let (m, r) = (s / 60, s % 60);
        if r == 0 {
            format!("{m} min")
        } else {
            format!("{m} min {r} s")
        }
    } else {
        format!("{} h {} min", s / 3600, s % 3600 / 60)
    }
}

const SCENES: [&str; 7] = [
    "Abismo Key Road",
    "Vice City Downtown",
    "Atlantic Coast",
    "Port Gellhorn Road",
    "Jason’s House",
    "150 km/h",
    "220 km/h",
];
const LENGTHS: [(&str, &str, u32, u32); 3] = [
    ("Quick", r"routes\city_30s_smoke.flight", 1, 30),
    ("Standard", r"routes\city_60s.flight", 3, 60),
    ("Full", r"routes\city_60s.flight", 5, 60),
];

impl CompanionApp {
    pub(super) fn go(&mut self, tab: Tab) {
        if self.tab == Tab::Profiles && tab != Tab::Profiles {
            self.workspace
                .builds
                .retain(|i| *i < self.config.profiles.len());
            self.workspace.plans.clear();
            if tab == Tab::Benchmark {
                self.start_results_scan();
            }
        }
        if matches!(tab, Tab::Results | Tab::Reports)
            || (tab == Tab::Compare && self.results.is_empty())
        {
            self.start_results_scan();
        }
        self.workspace.zoom = None;
        self.tab = tab;
    }

    pub(super) fn is_testing(&self) -> bool {
        self.runner.as_ref().is_some_and(SeriesRunner::is_running)
            || self.queue_running
            || self.queue_waiting_idle
    }

    /// Changes are saved by themselves, a moment after the last one.
    pub(super) fn autosave(&mut self) {
        if !self.dirty {
            self.workspace.dirty_since = None;
        } else if self
            .workspace
            .dirty_since
            .get_or_insert_with(std::time::Instant::now)
            .elapsed()
            > Duration::from_millis(1200)
        {
            self.dirty = false;
            self.workspace.dirty_since = None;
            if let Err(e) = self.config.save(&self.config_path) {
                self.set_err(format!("Settings could not be saved. {e}"));
            }
        }
    }

    fn nav(&mut self, ui: &mut Ui, p: &Palette, tab: Tab, name: &str, g: G, slim: bool) {
        let on = self.tab == tab
            || (tab == Tab::Results && matches!(self.tab, Tab::Detail | Tab::Reports))
            || (tab == Tab::Benchmark && self.tab == Tab::Profiles);
        let (r, resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.), Sense::click());
        if on {
            lift(ui.painter(), p, r, 12, raised(p));
        } else if resp.hovered() {
            ui.painter().rect_filled(r, 12, p.bg_surface);
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        focus_ring(ui, p, r, &resp, 11);
        let ink = if on || resp.hovered() {
            p.text_primary
        } else {
            p.text_secondary
        };
        let x = if slim { r.center().x } else { r.left() + 22. };
        glyph(ui.painter(), Pos2::new(x, r.center().y), 20., g, ink);
        if !slim {
            Pen {
                painter: ui.painter(),
            }
            .text(
                Pos2::new(r.left() + 44., r.center().y),
                Align2::LEFT_CENTER,
                name,
                Face::Body,
                14.,
                ink,
                r.width() - 50.,
            );
        }
        resp.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, on, name));
        if resp.clicked() {
            self.go(tab);
        }
    }

    fn sidebar(&mut self, ui: &mut Ui, p: &Palette, slim: bool) {
        ui.spacing_mut().item_spacing.y = 4.;
        let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 66.), Sense::hover());
        let volt = if p.dark {
            p.accent_fill
        } else {
            Color32::from_rgb(139, 156, 0)
        };
        let k = 0.57;
        let o = Pos2::new(r.left() + if slim { 0. } else { 12. }, r.top() + 13.);
        let at = |x: f32, y: f32| o + Vec2::new(x * k, y * k);
        // The road bend of the official wordmark, from its outline.
        let mut pts = vec![at(0., 4.5), at(17., 4.5)];
        for (a, b, c, d) in [
            ((17., 4.5), (21., 4.5), (23., 5.9), (25., 9.5)),
            ((34., 25.5), (36., 29.1), (40., 29.1), (42., 25.5)),
            ((51.5, 8.5), (53., 5.8), (54.5, 4.5), (57.5, 4.5)),
        ] {
            for i in 0..=8 {
                let t = i as f32 / 8.;
                let u = 1. - t;
                let f = |a: f32, b: f32, c: f32, d: f32| {
                    u * u * u * a + 3. * u * u * t * b + 3. * u * t * t * c + t * t * t * d
                };
                pts.push(at(f(a.0, b.0, c.0, d.0), f(a.1, b.1, c.1, d.1)));
            }
        }
        pts.push(at(59.5, 4.5));
        ui.painter()
            .add(egui::Shape::line(pts, Stroke::new(8. * k, volt)));
        ui.painter()
            .rect_filled(Rect::from_min_max(at(63.5, 0.5), at(71.5, 33.5)), 0, volt);
        if !slim {
            Pen {
                painter: ui.painter(),
            }
            .text(
                at(75., 16.5),
                Align2::LEFT_CENTER,
                "rage",
                Face::Head,
                25.,
                p.text_primary,
                90.,
            );
        }
        self.nav(ui, p, Tab::Benchmark, "Test", G::Route, slim);
        self.nav(ui, p, Tab::Results, "Results", G::Bars, slim);
        self.nav(ui, p, Tab::Compare, "Compare", G::Lines, slim);
        ui.with_layout(Layout::bottom_up(Align::Min), |ui| {
            let links = [
                ("Fluxer", G::Chat, URL_FLUXER),
                ("GitHub", G::Git, URL_VIRAGE_REPO),
            ];
            if slim {
                if icon_btn(ui, p, G::Theme, "Light or dark theme", true).clicked() {
                    self.config.dark_mode = !p.dark;
                    self.dirty = true;
                }
                for (name, g, url) in links {
                    if icon_btn(ui, p, g, name, true).clicked() {
                        self.open_link(url);
                    }
                }
            } else {
                let (r, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.), Sense::hover());
                let w = (r.width() - 38.) / 2.;
                for (i, (name, g, url)) in links.into_iter().enumerate() {
                    let b =
                        Rect::from_min_size(r.min + Vec2::new(i as f32 * w, 0.), Vec2::new(w, 40.));
                    let resp = ui.interact(b, ui.id().with(name), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(b, 12, p.bg_surface);
                        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
                    }
                    focus_ring(ui, p, b, &resp, 10);
                    let ink = if resp.hovered() {
                        p.text_primary
                    } else {
                        p.text_secondary
                    };
                    glyph(
                        ui.painter(),
                        b.left_center() + Vec2::new(14., 0.),
                        18.,
                        g,
                        ink,
                    );
                    Pen {
                        painter: ui.painter(),
                    }
                    .text(
                        b.left_center() + Vec2::new(28., 0.),
                        Align2::LEFT_CENTER,
                        name,
                        Face::Body,
                        12.75,
                        ink,
                        w - 28.,
                    );
                    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, name));
                    if resp.clicked() {
                        self.open_link(url);
                    }
                }
                let b =
                    Rect::from_min_size(Pos2::new(r.right() - 36., r.top() + 3.), Vec2::splat(34.));
                if icon_at(
                    ui,
                    p,
                    b,
                    ui.id().with("theme"),
                    G::Theme,
                    "Light or dark theme",
                )
                .clicked()
                {
                    self.config.dark_mode = !p.dark;
                    self.dirty = true;
                }
            }
            hairline(ui, p);
            self.nav(ui, p, Tab::About, "About", G::Info, slim);
            self.nav(ui, p, Tab::Settings, "Settings", G::Gear, slim);
        });
    }

    pub(super) fn draw_workspace(&mut self, ctx: &egui::Context, p: &Palette) {
        let screen = ctx.content_rect();
        let slim = screen.width() < 990.;
        let pad = if screen.width() < 850. { 20. } else { 46. };
        let dropped = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect::<Vec<_>>()
        });
        if !dropped.is_empty() && self.workspace.confirm.is_none() {
            for mut path in dropped {
                if path.is_file() {
                    path.pop();
                }
                self.add_external(path);
            }
            self.go(Tab::Results);
        }
        egui::SidePanel::left("virage_navigation")
            .resizable(false)
            .exact_width(if slim { 68. } else { 208. })
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(p.bg_canvas)
                    .inner_margin(Margin::same(12)),
            )
            .show(ctx, |ui| self.sidebar(ui, p, slim));
        egui::CentralPanel::default()
            .frame(Frame::new().fill(p.bg_canvas).inner_margin(Margin {
                left: 0,
                right: 12,
                top: 12,
                bottom: 12,
            }))
            .show(ctx, |ui| {
                let bounds = ui.max_rect();
                let shadow = egui::epaint::Shadow {
                    offset: [0, 10],
                    blur: 32,
                    spread: 0,
                    color: Color32::from_black_alpha(if p.dark { 90 } else { 24 }),
                };
                ui.painter()
                    .add(shadow.as_shape(bounds, CornerRadius::same(20)));
                ui.painter().rect_filled(bounds, 20, p.bg_surface);
                let testing = self.tab == Tab::Benchmark && self.is_testing();
                let picked = self.results.iter().filter(|r| r.selected).count();
                let dock = (self.tab == Tab::Benchmark && !testing)
                    || (self.tab == Tab::Results && picked > 0);
                let mut inside = bounds;
                if dock {
                    let mut foot = bounds;
                    foot.min.y = foot.bottom() - 84.;
                    inside.max.y = foot.top();
                    ui.painter().hline(
                        bounds.x_range(),
                        foot.top(),
                        Stroke::new(1.0_f32, p.border_subtle),
                    );
                    let area = foot.shrink2(Vec2::new(pad, 0.));
                    // Keep the bar in line with the centred page above it.
                    let area = Rect::from_center_size(
                        area.center(),
                        Vec2::new(area.width().min(1180.), area.height()),
                    );
                    let mut child = ui.new_child(
                        UiBuilder::new()
                            .id_salt("dock")
                            .max_rect(area)
                            .layout(Layout::right_to_left(Align::Center)),
                    );
                    child.spacing_mut().item_spacing.x = 8.;
                    if self.tab == Tab::Results {
                        self.selection_bar(&mut child, p);
                    } else {
                        self.test_bar(&mut child, p);
                    }
                }
                self.banner(ui, p, &mut inside, pad);
                let mut page = ui.new_child(
                    UiBuilder::new()
                        .id_salt(("page", self.tab as u8))
                        .max_rect(inside),
                );
                page.set_clip_rect(inside.intersect(ui.clip_rect()));
                egui::ScrollArea::vertical()
                    .id_salt(("page", self.tab as u8, self.workspace.detail.as_ref()))
                    .auto_shrink([false, false])
                    .show(&mut page, |ui| {
                        let side = ((ui.available_width() - 1180.) / 2.).max(pad);
                        let mut area = ui.available_rect_before_wrap();
                        area.min.x += side;
                        area.max.x -= side;
                        ui.scope_builder(
                            UiBuilder::new()
                                .max_rect(area)
                                .layout(Layout::top_down(Align::Min)),
                            |ui| {
                                ui.set_width(area.width());
                                ui.spacing_mut().item_spacing.y = 6.;
                                ui.add_space(28.);
                                match self.tab {
                                    Tab::Benchmark if testing => self.running_screen(ui, p),
                                    Tab::Benchmark => self.test_screen(ui, p),
                                    Tab::Profiles => self.build_screen(ui, p),
                                    Tab::Settings => self.settings_screen(ui, p),
                                    Tab::About => self.about_screen(ui, p),
                                    Tab::Results | Tab::Reports => self.library_screen(ui, p),
                                    Tab::Compare => self.compare_screen(ui, p),
                                    Tab::Detail => self.detail_screen(ui, p),
                                }
                                ui.add_space(30.);
                            },
                        );
                    });
            });
        self.report_dialog(ctx, p);
        self.test_dialogs(ctx, p);
        self.autosave();
    }

    fn banner(&mut self, ui: &mut Ui, p: &Palette, inside: &mut Rect, pad: f32) {
        let fresh = self
            .workspace
            .toast
            .is_some_and(|t| t.elapsed() < Duration::from_secs(5));
        if !self.status_is_error && !fresh {
            return;
        }
        let r = Rect::from_min_size(
            inside.min + Vec2::new(pad, 12.),
            Vec2::new(inside.width() - 2. * pad, 42.),
        );
        inside.min.y = r.bottom();
        lift(ui.painter(), p, r, 12, raised(p));
        let (g, c) = if self.status_is_error {
            (G::Warn, p.amber)
        } else {
            (G::Check, p.emerald)
        };
        glyph(
            ui.painter(),
            r.left_center() + Vec2::new(20., 0.),
            17.,
            g,
            c,
        );
        Pen {
            painter: ui.painter(),
        }
        .text(
            r.left_center() + Vec2::new(38., 0.),
            Align2::LEFT_CENTER,
            &self.status_line,
            Face::Body,
            13.5,
            p.text_primary,
            r.width() - 90.,
        );
        ui.interact(r, ui.id().with("status"), Sense::hover())
            .on_hover_text(&self.status_line);
        let x = Rect::from_center_size(r.right_center() - Vec2::new(22., 0.), Vec2::splat(30.));
        if icon_at(ui, p, x, ui.id().with("dismiss"), G::X, "Dismiss").clicked() {
            self.status_is_error = false;
            self.workspace.toast = None;
        }
    }

    fn check_build(&mut self, profile: &PortProfile) -> Result<(), String> {
        let profile = &self.config.with_game(profile);
        if let Some((_, _, _, out)) = self.workspace.plans.iter().find(|(pr, s, d, _)| {
            pr == profile && s == &self.config.settings && d == &self.config.results_root
        }) {
            return out.clone();
        }
        let result = (|| {
            if profile.port_exe.trim().is_empty() {
                return Err("No program chosen".into());
            }
            let dir = self.preview_dir_for(profile)?;
            if profile.mods_dir.trim().is_empty() {
                return Err("No mods folder chosen".into());
            }
            build_launch_plan(profile, &self.config.settings, &dir)?;
            if !Path::new(profile.mods_dir.trim())
                .join(crate::installer::ASI_NAME)
                .is_file()
            {
                return Err("The benchmark files are not installed".into());
            }
            Ok(())
        })();
        self.workspace
            .plans
            .retain(|(pr, _, _, _)| pr.name != profile.name);
        self.workspace.plans.push((
            profile.clone(),
            self.config.settings.clone(),
            self.config.results_root.clone(),
            result.clone(),
        ));
        result
    }

    /// Expected time of one build in seconds, without the game's own start.
    fn seconds_per_build(&self) -> Option<f64> {
        let s = &self.config.settings;
        if s.preset.is_portwatch() {
            return Some(25. * 60.);
        }
        let route = self
            .route_meta
            .iter()
            .find(|m| m.rel_path.replace('\\', "/") == s.route.replace('\\', "/"))?;
        let runs = s.measured_runs + u32::from(s.prewarm_first);
        Some(
            f64::from(runs) * route.duration_s
                + f64::from(runs.saturating_sub(1)) * s.between_runs_pause_s,
        )
    }

    fn schedule_selection(&mut self, builds: &[usize], start: bool, busy: bool, waiting: bool) {
        if builds.is_empty() || self.is_testing() {
            return;
        }
        self.workspace.plans.clear();
        for &idx in builds {
            let Some(profile) = self.config.profiles.get(idx).cloned() else {
                return;
            };
            if let Err(e) = self.check_build(&profile) {
                self.set_err(format!("{}: {e}", profile.name));
                return;
            }
        }
        let prev = self.config.selected_profile;
        if start && self.config.idle_limits.block_launch_when_busy && busy {
            self.set_err("Wait until the PC is less busy, or change the limits in Settings.");
            return;
        }
        if start && builds.len() == 1 {
            self.config.selected_profile = builds[0];
            self.start_single_benchmark_series(busy, waiting);
            self.config.selected_profile = prev;
            return;
        }
        let before = self.queue.len();
        for &idx in builds {
            self.config.selected_profile = idx;
            let size = self.queue.len();
            self.enqueue_current();
            if self.queue.len() == size {
                self.queue.truncate(before);
                self.config.selected_profile = prev;
                return;
            }
        }
        self.config.selected_profile = prev;
        if start {
            self.queue_running = true;
            self.start_next_queued_job();
        }
    }

    fn load_state(&self) -> (bool, bool, String) {
        match self.idle_monitor.latest() {
            Some(Ok(s)) => (
                !evaluate_idle(&s, &self.idle_args()).0,
                false,
                format!(
                    "Background load {:.0}% CPU, {} GPU",
                    s.background_cpu_pct,
                    s.background_gpu_pct
                        .map_or("unknown".into(), |v| format!("{v:.0}%"))
                ),
            ),
            Some(Err(_)) => (true, false, "Background load unknown".into()),
            None => (true, true, "Measuring background load".into()),
        }
    }

    fn test_bar(&mut self, ui: &mut Ui, p: &Palette) {
        let picked = self.workspace.builds.iter().copied().collect::<Vec<_>>();
        let mut miss = None;
        for &i in &picked {
            if let Some(pr) = self.config.profiles.get(i).cloned()
                && let Err(why) = self.check_build(&pr)
            {
                miss = Some((i, pr.name, why));
                break;
            }
        }
        let (busy, waiting, load) = self.load_state();
        let block = self.config.idle_limits.block_launch_when_busy;
        let queued = self
            .queue
            .iter()
            .filter(|j| j.status == QueueStatus::Pending)
            .count();
        let n = picked.len();
        let builds = if n == 1 {
            "1 build".to_owned()
        } else {
            format!("{n} builds")
        };
        let (title, note, warn) = if queued > 0 {
            (
                format!("{queued} queued test{}", if queued == 1 { "" } else { "s" }),
                "Runs one after another, without you.".to_owned(),
                false,
            )
        } else if let Some((_, name, why)) = &miss {
            (format!("{name} is not ready"), format!("{why}."), true)
        } else if n == 0 {
            (
                "No build selected".into(),
                "Select at least one build.".into(),
                false,
            )
        } else if busy && !waiting {
            (
                "The PC is busy".into(),
                if block {
                    "The test can start when this is below your limit.".into()
                } else {
                    "You can start, but the result may be affected.".into()
                },
                true,
            )
        } else {
            (
                self.seconds_per_build().map_or_else(
                    || builds.clone(),
                    |s| format!("{} for {builds}", minutes(s * n as f64)),
                ),
                "Plus the time the game needs to start.".into(),
                false,
            )
        };
        if queued > 0 {
            if Btn::new("Start queue", Kind::Main)
                .enabled(!(busy && block))
                .show(ui, p)
                .clicked()
            {
                self.queue_running = true;
                self.start_next_queued_job();
            }
            if Btn::new("Add to queue", Kind::Quiet)
                .enabled(n > 0 && miss.is_none())
                .show(ui, p)
                .clicked()
            {
                self.schedule_selection(&picked, false, busy, waiting);
            }
            if Btn::new(&format!("Queue ({queued})"), Kind::Quiet)
                .show(ui, p)
                .clicked()
            {
                self.workspace.show_queue = true;
            }
        } else if let Some((i, _, _)) = miss {
            if Btn::new("Set up build", Kind::Main).show(ui, p).clicked() {
                self.config.selected_profile = i;
                self.go(Tab::Profiles);
            }
            if Btn::new("Check again", Kind::Quiet).show(ui, p).clicked() {
                self.workspace.plans.clear();
            }
        } else {
            if Btn::new("Start test", Kind::Main)
                .enabled(n > 0 && !(busy && block))
                .show(ui, p)
                .clicked()
            {
                self.schedule_selection(&picked, true, busy, waiting);
            }
            if Btn::new("Add to queue", Kind::Quiet)
                .enabled(n > 0)
                .show(ui, p)
                .clicked()
            {
                self.schedule_selection(&picked, false, busy, waiting);
            }
        }
        // Left side: what happens next, and the load as a link.
        let r = ui.available_rect_before_wrap();
        let mut x = r.left();
        let y = r.center().y;
        let ink = if warn { p.amber } else { p.text_primary };
        if warn {
            glyph(ui.painter(), Pos2::new(x + 9., y - 11.), 19., G::Warn, ink);
            x += 25.;
        }
        let pen = Pen {
            painter: ui.painter(),
        };
        pen.text(
            Pos2::new(x, y - 11.),
            Align2::LEFT_CENTER,
            &title,
            Face::Head,
            18.,
            ink,
            r.right() - x,
        );
        let t = pen.text(
            Pos2::new(r.left(), y + 13.),
            Align2::LEFT_CENTER,
            &note,
            Face::Body,
            12.75,
            p.text_secondary,
            r.width(),
        );
        let room = r.right() - t.right() - 14.;
        if room > 150. {
            let l = pen.text(
                Pos2::new(t.right() + 8., y + 13.),
                Align2::LEFT_CENTER,
                &load,
                Face::Body,
                12.75,
                p.text_secondary,
                room,
            );
            ui.painter().hline(
                l.x_range(),
                l.bottom() + 1.,
                Stroke::new(1.0_f32, p.text_dim),
            );
            let resp = ui.interact(l.expand(4.), ui.id().with("load"), Sense::click());
            resp.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, &load));
            focus_ring(ui, p, l.expand(5.), &resp, 6);
            if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.workspace.show_load = true;
            }
        }
    }

    fn add_build(&mut self, profile: PortProfile) {
        self.config.profiles.push(profile);
        self.config.selected_profile = self.config.profiles.len() - 1;
        self.dirty = true;
        self.go(Tab::Profiles);
    }

    fn test_screen(&mut self, ui: &mut Ui, p: &Palette) {
        ui.horizontal(|ui| {
            head(ui, p, "Choose what to test", 26.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if Btn::new("Add a build", Kind::Quiet)
                    .icon(G::Plus)
                    .show(ui, p)
                    .clicked()
                {
                    let name = format!("Build {}", self.config.profiles.len() + 1);
                    self.add_build(PortProfile {
                        name,
                        ..Default::default()
                    });
                }
            });
        });
        ui.add_space(10.);
        self.last_run(ui, p);
        for idx in 0..self.config.profiles.len() {
            self.build_row(ui, p, idx);
        }
        gap(ui);

        let s = &mut self.config.settings;
        let before = s.clone();
        head(ui, p, "Picture", 18.);
        ui.add_space(4.);
        const PICTURES: [(Preset, &str, &str, &str); 5] = [
            (
                Preset::Standard1080,
                "1080p",
                "Standard",
                "Runs at 1080p. Set it in the build.",
            ),
            (
                Preset::High1440,
                "1440p",
                "Standard",
                "Runs at 1440p. Set it in the build.",
            ),
            (
                Preset::PortWatchSeriesS,
                "Series S",
                "PortWatch, 1080p",
                "Renders 720p, shown at 1080p. Set it in the build.",
            ),
            (
                Preset::PortWatchSeriesX,
                "Series X",
                "PortWatch, 4K",
                "Renders 1440p, shown at 4K. Set it in the build.",
            ),
            (
                Preset::Custom,
                "Custom",
                "Your own choice",
                "Uses whatever the build is set to.",
            ),
        ];
        let at = PICTURES.iter().position(|x| x.0 == s.preset);
        let items = PICTURES.map(|x| (x.1, x.2.to_owned()));
        if let Some(i) = seg(ui, p, &items, at, 52.) {
            s.select_preset(PICTURES[i].0);
        }
        ui.add_space(2.);
        let mut note = format!(
            "{} VIrage checks it and never changes it.",
            PICTURES[at.unwrap_or(4)].3
        );
        if let Some(level) = s.preset.rt_shadow_quality() {
            note.push_str(&format!(" Set both ray traced shadows to {level}, and turn off motion blur and frame generation."));
        }
        small(ui, p, note);
        gap(ui);

        head(ui, p, "Length", 18.);
        ui.add_space(4.);
        if s.preset.is_portwatch() {
            strip(ui, p, &SCENES.map(str::to_owned), None);
            small(
                ui,
                p,
                "The PortWatch reference: 7 passes, each with one warm-up and one measured run. About 25 min per build.",
            );
        } else {
            let at = LENGTHS
                .iter()
                .position(|l| l.1 == s.route && l.2 == s.measured_runs);
            let items = LENGTHS.map(|l| (l.0, format!("{} × {} s", l.2, l.3)));
            if let Some(i) = seg(ui, p, &items, at, 52.) {
                s.route = LENGTHS[i].1.into();
                s.measured_runs = LENGTHS[i].2;
            }
            ui.add_space(8.);
            strip(ui, p, &[route_name(&s.route)], None);
            let mut note = String::new();
            if let Some(m) = self.route_meta.iter().find(|r| r.rel_path == s.route) {
                let time = m
                    .time_of_day
                    .map_or_else(String::new, |(h, min)| format!(", {h:02}:{min:02}"));
                let sky = m
                    .weather
                    .as_deref()
                    .unwrap_or("route weather")
                    .trim_start_matches("am_")
                    .trim_start_matches("pm_")
                    .replace('_', " ");
                let moves = match m.mode.as_str() {
                    "player_flight" => "moves the player",
                    "static_camera" => "the camera stands still",
                    _ => "moves only the camera",
                };
                note = format!("{:.0} km/h, {sky}{time}, {moves}. ", m.speed_kmh);
            }
            if at.is_none() {
                note.push_str(&format!("{} × your own route or length. ", s.measured_runs));
            }
            note.push_str(if s.prewarm_first {
                "Starts with a warm-up."
            } else {
                "No warm-up."
            });
            small(ui, p, note);
        }
        if *s != before {
            self.dirty = true;
        }
        gap(ui);
        let changed = self.changed_options();
        let (note, ink) = if changed == 0 {
            ("Standard".to_owned(), p.text_secondary)
        } else {
            (format!("{changed} changed"), p.amber)
        };
        fold(ui, p, "Advanced options", &note, ink, |ui| {
            self.advanced(ui, p)
        });
        end_folds(ui, p);
    }

    fn changed_options(&self) -> usize {
        let (s, d) = (&self.config.settings, RunSettings::default());
        if s.preset.is_portwatch() {
            return 0;
        }
        [
            !LENGTHS
                .iter()
                .any(|l| l.1 == s.route && l.2 == s.measured_runs),
            s.prewarm_first != d.prewarm_first,
            s.run_mode != d.run_mode,
            s.between_runs_pause_s != d.between_runs_pause_s,
            s.max_streaming_pause_ms != d.max_streaming_pause_ms,
            s.strict_sys_pause,
            s.proof_screenshots,
        ]
        .into_iter()
        .filter(|x| *x)
        .count()
    }

    fn build_row(&mut self, ui: &mut Ui, p: &Palette, idx: usize) {
        let name = self.config.profiles[idx].name.clone();
        let exe = self.config.profiles[idx].port_exe.trim();
        let ready = crate::orchestrator::is_port_exe(exe);
        let missing = if exe.is_empty() {
            "No program chosen"
        } else {
            "Program not found"
        };
        let on = self.workspace.builds.contains(&idx);
        let last = self.results.iter().find_map(|r| {
            let e = self.workspace.lib.info.get(&r.dir)?;
            (e.profile == name).then_some((r.avg_fps?, e.version.clone()))
        });
        let (r, resp) =
            ui.allocate_exact_size(Vec2::new(ui.available_width(), 52.), Sense::click());
        if on {
            lift(ui.painter(), p, r, 14, raised(p));
        } else if resp.hovered() {
            ui.painter()
                .rect_filled(r, 14, p.bg_canvas.lerp_to_gamma(p.bg_surface, 0.5));
        }
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        focus_ring(ui, p, r, &resp, 13);
        tick_box(ui.painter(), p, r.left_center() + Vec2::new(26., 0.), on);
        let pen = Pen {
            painter: ui.painter(),
        };
        let mid = r.width() * 0.45;
        let t = pen.text(
            r.left_center() + Vec2::new(52., 0.),
            Align2::LEFT_CENTER,
            &name,
            Face::Head,
            16.,
            p.text_primary,
            mid,
        );
        if let Some((_, v)) = &last
            && !v.is_empty()
            && !name.contains(v.as_str())
        {
            pen.text(
                t.right_center() + Vec2::new(7., 1.),
                Align2::LEFT_CENTER,
                v,
                Face::Body,
                13.5,
                p.text_secondary,
                90.,
            );
        }
        let right = r.right_center() - Vec2::new(60., 0.);
        if !ready {
            pen.text(
                right,
                Align2::RIGHT_CENTER,
                missing,
                Face::Body,
                12.75,
                p.amber,
                200.,
            );
        } else if let Some((v, _)) = last {
            let u = pen.text(
                right,
                Align2::RIGHT_CENTER,
                "fps",
                Face::Body,
                12.75,
                p.text_secondary,
                40.,
            );
            let n = pen.text(
                u.left_center() - Vec2::new(5., 0.),
                Align2::RIGHT_CENTER,
                &format!("{v:.1}"),
                Face::Head,
                15.5,
                p.text_primary,
                80.,
            );
            if r.width() > 520. {
                pen.text(
                    n.left_center() - Vec2::new(8., 0.),
                    Align2::RIGHT_CENTER,
                    "Last average",
                    Face::Body,
                    12.75,
                    p.text_secondary,
                    100.,
                );
            }
        } else {
            pen.text(
                right,
                Align2::RIGHT_CENTER,
                "Not tested yet",
                Face::Body,
                12.75,
                p.text_secondary,
                140.,
            );
        }
        resp.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, &name));
        let gear = Rect::from_center_size(r.right_center() - Vec2::new(29., 0.), Vec2::splat(34.));
        if icon_at(
            ui,
            p,
            gear,
            ui.id().with(("options", idx)),
            G::Gear,
            &format!("Options for {name}"),
        )
        .clicked()
        {
            self.config.selected_profile = idx;
            self.go(Tab::Profiles);
        } else if resp.clicked() {
            if on {
                self.workspace.builds.remove(&idx);
            } else {
                self.workspace.builds.insert(idx);
                self.config.selected_profile = idx;
            }
            self.dirty = true;
        }
        ui.add_space(-2.);
    }

    /// How the last test ended, until it is dismissed.
    fn last_run(&mut self, ui: &mut Ui, p: &Palette) {
        let Some(snap) = self.runner.as_ref().map(SeriesRunner::snapshot) else {
            return;
        };
        // A launcher can close cleanly without a test ever running.
        if self
            .workspace
            .measured
            .as_ref()
            .is_none_or(|(d, _)| *d != snap.series_dir)
        {
            self.workspace.measured =
                Some((snap.series_dir.clone(), has_measured_run(&snap.series_dir)));
        }
        let ended = snap.finished_ok == Some(true);
        let good = ended && self.workspace.measured.as_ref().is_some_and(|m| m.1);
        let title = if good {
            "Test finished"
        } else if ended {
            "No result was recorded"
        } else if snap.cancelled {
            "Test stopped"
        } else {
            "The test failed"
        };
        let why = snap
            .log
            .iter()
            .rev()
            .find(|l| l.contains("FAILED") || l.contains("error:"))
            .filter(|_| !ended)
            .cloned()
            .or_else(|| {
                (ended && !good).then(|| {
                    "The program closed before anything was measured. Check the mods folder, and try again without other mods: some of them stop VIrage from starting.".to_owned()
                })
            });
        let mut close = false;
        card(ui, p, "", |ui| {
            ui.horizontal(|ui| {
                kit::tag(ui, p, good, title);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = icon_btn(ui, p, G::X, "Dismiss", true).clicked();
                    if Btn::new("Results", Kind::Raised).show(ui, p).clicked() {
                        self.go(Tab::Results);
                    }
                    if Btn::new("Log", Kind::Quiet).show(ui, p).clicked() {
                        self.workspace.show_log = true;
                    }
                });
            });
            if let Some(w) = why.or(snap.screenshot_warning) {
                small(ui, p, w);
            }
        });
        if close {
            self.runner = None;
        }
    }

    fn advanced(&mut self, ui: &mut Ui, p: &Palette) {
        let pw = self.config.settings.preset.is_portwatch();
        let before = self.config.settings.clone();
        let s = &mut self.config.settings;
        card(ui, p, "What is tested", |ui| {
            ui.add_enabled_ui(!pw, |ui| {
                row(
                    ui,
                    p,
                    "Route",
                    if pw {
                        "Fixed by PortWatch."
                    } else {
                        "Drive another route."
                    },
                    |ui, w| {
                        select(ui, "route", w, &route_name(&s.route), |ui| {
                            for m in &self.route_meta {
                                ui.selectable_value(
                                    &mut s.route,
                                    m.rel_path.clone(),
                                    format!("{}, {:.0} s", route_name(&m.rel_path), m.duration_s),
                                );
                            }
                        });
                    },
                );
            });
        });
        card(ui, p, "How it is repeated", |ui| {
            ui.add_enabled_ui(!pw, |ui| {
                row(
                    ui,
                    p,
                    "Measured runs",
                    "At least 2 are needed to tell a real difference from noise.",
                    |ui, _| {
                        number(ui, p, &mut s.measured_runs, 1..=100, "runs");
                    },
                );
                row(
                    ui,
                    p,
                    "Warm-up",
                    "One drive before measuring, so shaders are ready.",
                    |ui, _| {
                        toggle(ui, p, &mut s.prewarm_first, "Warm-up");
                    },
                );
                row(
                    ui,
                    p,
                    "Game start",
                    "A fresh start for every run is the strictest, and takes longest.",
                    |ui, w| {
                        let name = |m| match m {
                            RunMode::SameSession => "One session",
                            RunMode::RestartAfterPrewarm => "Restart after warm-up",
                            RunMode::FreshProcessPerRun => "New start for every run",
                        };
                        select(ui, "start", w, name(s.run_mode), |ui| {
                            for m in RunMode::ALL {
                                ui.selectable_value(&mut s.run_mode, m, name(m));
                            }
                        });
                    },
                );
            });
            row(ui, p, "Pause between runs", "", |ui, _| {
                number(ui, p, &mut s.between_runs_pause_s, 0.0..=600., "seconds");
            });
        });
        card(ui, p, "Checks and labels", |ui| {
            row(
                ui,
                p,
                "Longest loading pause",
                "A run with a longer pause is rejected.",
                |ui, _| {
                    let mut sec = s.max_streaming_pause_ms / 1000.;
                    if number(ui, p, &mut sec, 0.0..=60., "seconds") {
                        s.max_streaming_pause_ms = sec * 1000.;
                    }
                },
            );
            row(ui, p, "Reject any loading pause", "", |ui, _| {
                toggle(ui, p, &mut s.strict_sys_pause, "Reject any loading pause");
            });
            ui.add_enabled_ui(!pw, |ui| {
                row(ui, p, "Picture check", "Saves full-size pictures after each run, to see if both builds draw the same. Keep the game in front.", |ui, _| {
                    toggle(ui, p, &mut s.proof_screenshots, "Picture check");
                });
            });
            row(ui, p, "Label", "Shown with the result.", |ui, w| {
                field(ui, p, &mut s.label, "For example: new-driver", w);
            });
        });
        self.refresh_plan_cache_if_needed();
        card(ui, p, "What will run", |ui| match &self.cached_plan_steps {
            Ok(steps) => {
                for (i, s) in steps.iter().enumerate() {
                    body(ui, p, format!("{}.  {s}", i + 1));
                }
            }
            Err(e) => {
                body(ui, p, e);
            }
        });
        if self.changed_options() > 0
            && Btn::new("Reset to standard", Kind::Raised)
                .show(ui, p)
                .clicked()
        {
            let old = &self.config.settings;
            self.config.settings = RunSettings {
                preset: old.preset,
                label: old.label.clone(),
                overlay: old.overlay,
                hotkey: old.hotkey.clone(),
                auto_start_delay_s: old.auto_start_delay_s,
                ..RunSettings::default()
            };
            self.config.settings.route = LENGTHS[1].1.into();
        }
        if self.config.settings != before {
            self.dirty = true;
        }
    }

    fn running_screen(&mut self, ui: &mut Ui, p: &Palette) {
        let job = self
            .queue
            .iter()
            .find(|j| Some(j.id) == self.active_queue_job_id)
            .map(|j| (j.profile.name.clone(), j.settings.clone()));
        let (name, settings) = job.unwrap_or_else(|| {
            let i = self
                .workspace
                .builds
                .first()
                .copied()
                .unwrap_or(self.config.selected_profile);
            (
                self.config
                    .profiles
                    .get(i)
                    .map(|x| x.name.clone())
                    .unwrap_or_default(),
                self.config.settings.clone(),
            )
        });
        let snap = self.runner.as_ref().map(SeriesRunner::snapshot);
        let left = self
            .queue
            .iter()
            .filter(|j| j.status == QueueStatus::Pending)
            .count();
        ui.add_space((ui.available_height() * 0.1).max(0.));
        let w = ui.available_width().min(560.);
        let x = (ui.available_width() - w) / 2.;
        ui.horizontal(|ui| {
            ui.add_space(x);
            ui.allocate_ui_with_layout(Vec2::new(w, 0.), Layout::top_down(Align::Min), |ui| {
                ui.set_width(w);
                card(ui, p, "", |ui| {
                    ui.horizontal(|ui| {
                        head(ui, p, &name, 18.);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if left > 0 {
                                small(ui, p, format!("{left} more in the queue"));
                            }
                        });
                    });
                    ui.add_space(12.);
                    let (step, total) = snap
                        .as_ref()
                        .map_or((0, 0), |s| (s.current_step, s.total_steps));
                    if self.queue_waiting_idle {
                        head(ui, p, "Waiting for the PC", 36.);
                        body(
                            ui,
                            p,
                            "The next test starts when the background load is below your limit.",
                        );
                    } else {
                        head(
                            ui,
                            p,
                            &format!("Step {} of {}", step.max(1), total.max(1)),
                            36.,
                        );
                        body(
                            ui,
                            p,
                            format!(
                                "{} on {}",
                                if settings.preset.is_portwatch() {
                                    "PortWatch"
                                } else {
                                    "Measuring"
                                },
                                route_name(&settings.route)
                            ),
                        );
                    }
                    ui.add_space(14.);
                    let names = if settings.preset.is_portwatch() {
                        SCENES.map(str::to_owned).to_vec()
                    } else {
                        vec![route_name(&settings.route)]
                    };
                    strip(
                        ui,
                        p,
                        &names,
                        Some(step.saturating_sub(1) as f32 / total.max(1) as f32),
                    );
                    ui.add_space(10.);
                    small(
                        ui,
                        p,
                        "Please don’t use the mouse or keyboard, and keep the game in front.",
                    );
                    ui.add_space(12.);
                    ui.horizontal(|ui| {
                        if Btn::new("Stop test", Kind::Raised).show(ui, p).clicked() {
                            let running =
                                self.runner.as_ref().is_some_and(SeriesRunner::is_running);
                            self.cancel_active_run_or_queue(running);
                        }
                        if Btn::new("Log", Kind::Quiet).show(ui, p).clicked() {
                            self.workspace.show_log = true;
                        }
                    });
                });
            });
        });
    }

    fn test_dialogs(&mut self, ctx: &egui::Context, p: &Palette) {
        if self.workspace.show_log {
            let log = self
                .runner
                .as_ref()
                .map(|r| r.snapshot().log)
                .unwrap_or_default();
            let mut close = false;
            close |= dialog(ctx, p, "log", 700., |ui| {
                head(ui, p, "Log", 18.);
                ui.add_space(8.);
                Frame::new()
                    .fill(p.bg_console)
                    .corner_radius(12)
                    .inner_margin(14)
                    .show(ui, |ui| {
                        list_scroll("run_log", 320.)
                            .stick_to_bottom(true)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                for l in &log {
                                    ui.label(
                                        RichText::new(l)
                                            .font(font_mono(12.))
                                            .color(p.text_secondary),
                                    );
                                }
                            });
                    });
                ui.add_space(12.);
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close |= Btn::new("Close", Kind::Raised).show(ui, p).clicked();
                    if Btn::new("Copy", Kind::Quiet).show(ui, p).clicked() {
                        ui.ctx().copy_text(log.join("\n"));
                    }
                });
            });
            self.workspace.show_log = !close;
        }
        if self.workspace.show_load {
            self.load_dialog(ctx, p);
        }
        if self.workspace.show_queue {
            self.queue_dialog(ctx, p);
        }
    }

    fn load_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let mut close = false;
        let mut limits = false;
        let args = self.idle_args();
        let latest = self.idle_monitor.latest();
        close |= dialog(ctx, p, "load", 520., |ui| {
            head(ui, p, "Background load", 18.);
            small(
                ui,
                p,
                "What other programs use right now. Their names are never read. The mark is your limit.",
            );
            ui.add_space(6.);
            let meter = |ui: &mut Ui,
                         name: &str,
                         text: String,
                         part: f32,
                         limit: Option<f32>,
                         over: bool| {
                let (r, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 46.), Sense::hover());
                let ink = if over { p.amber } else { p.text_primary };
                let pen = Pen {
                    painter: ui.painter(),
                };
                pen.text(
                    r.left_top() + Vec2::new(0., 13.),
                    Align2::LEFT_CENTER,
                    name,
                    Face::Body,
                    13.75,
                    p.text_primary,
                    200.,
                );
                pen.text(
                    r.right_top() + Vec2::new(0., 13.),
                    Align2::RIGHT_CENTER,
                    &text,
                    Face::Body,
                    13.5,
                    ink,
                    280.,
                );
                let bar = Rect::from_min_size(r.min + Vec2::new(0., 29.), Vec2::new(r.width(), 6.));
                ui.painter().rect_filled(bar, 3, p.bg_console);
                let mut fill = bar;
                fill.set_width(bar.width() * part.clamp(0., 1.));
                ui.painter()
                    .rect_filled(fill, 3, if over { p.amber } else { p.text_secondary });
                if let Some(l) = limit {
                    let x = bar.left() + bar.width() * l.clamp(0., 1.);
                    ui.painter().vline(
                        x,
                        bar.top() - 4.0..=bar.bottom() + 4.,
                        Stroke::new(2.0_f32, p.text_primary),
                    );
                }
            };
            match latest {
                Some(Ok(s)) => {
                    let (c, g) = (s.background_cpu_pct, s.background_gpu_pct);
                    meter(
                        ui,
                        "Processor",
                        format!("{c:.0}%, limit {:.0}%", args.max_cpu_pct),
                        (c / 100.) as f32,
                        Some((args.max_cpu_pct / 100.) as f32),
                        c > args.max_cpu_pct,
                    );
                    let v = g.unwrap_or_default();
                    meter(
                        ui,
                        "Graphics card",
                        g.map_or("unknown".into(), |v| {
                            format!("{v:.0}%, limit {:.0}%", args.max_gpu_pct)
                        }),
                        (v / 100.) as f32,
                        Some((args.max_gpu_pct / 100.) as f32),
                        v > args.max_gpu_pct,
                    );
                    let (free, all) = (s.ram_available_mib / 1024., s.ram_total_mib / 1024.);
                    meter(
                        ui,
                        "Memory",
                        format!("{free:.0} of {all:.0} GB free"),
                        (1. - free / all.max(1.)) as f32,
                        None,
                        s.ram_available_mib < args.min_ram_mib,
                    );
                }
                Some(Err(e)) => {
                    body(ui, p, format!("Windows did not give the numbers. {e}"));
                }
                None => {
                    body(ui, p, "Measuring…");
                }
            }
            ui.add_space(12.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close |= Btn::new("Close", Kind::Raised).show(ui, p).clicked();
                limits = Btn::new("Change limits", Kind::Quiet).show(ui, p).clicked();
            });
        });
        self.workspace.show_load = !close && !limits;
        if limits {
            self.go(Tab::Settings);
        }
    }

    fn queue_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let mut close = false;
        let mut swap = None;
        let mut drop = None;
        let mut clear = false;
        close |= dialog(ctx, p, "queue", 560., |ui| {
            head(ui, p, "Queue", 18.);
            small(ui, p, "Runs one after another, without you.");
            ui.add_space(6.);
            for (i, job) in self.queue.iter().enumerate() {
                let (r, _) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 54.), Sense::hover());
                ui.painter()
                    .hline(r.x_range(), r.top(), Stroke::new(1.0_f32, p.border_subtle));
                let pen = Pen {
                    painter: ui.painter(),
                };
                pen.text(
                    r.left_center() - Vec2::new(0., 9.),
                    Align2::LEFT_CENTER,
                    &job.profile.name,
                    Face::Head,
                    15.,
                    p.text_primary,
                    r.width() - 130.,
                );
                let what = if job.status == QueueStatus::Pending {
                    format!(
                        "{}, {} × {}",
                        job.settings.preset.display_name(),
                        job.settings.measured_runs,
                        route_name(&job.settings.route)
                    )
                } else {
                    format!("{}. {}", job.status.label(), job.note)
                };
                pen.text(
                    r.left_center() + Vec2::new(0., 11.),
                    Align2::LEFT_CENTER,
                    &what,
                    Face::Body,
                    12.75,
                    p.text_secondary,
                    r.width() - 130.,
                );
                let at = |k: f32| {
                    Rect::from_center_size(
                        r.right_center() - Vec2::new(17. + 36. * k, 0.),
                        Vec2::splat(34.),
                    )
                };
                let id = ui.id().with(("q", job.id));
                if icon_at(ui, p, at(0.), id.with("x"), G::X, "Remove").clicked() {
                    drop = Some(i);
                }
                if i + 1 < self.queue.len()
                    && icon_at(ui, p, at(1.), id.with("d"), G::Down, "Move down").clicked()
                {
                    swap = Some((i, i + 1));
                }
                if i > 0 && icon_at(ui, p, at(2.), id.with("u"), G::Up, "Move up").clicked() {
                    swap = Some((i, i - 1));
                }
            }
            ui.add_space(12.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close |= Btn::new("Done", Kind::Raised).show(ui, p).clicked();
                clear = Btn::new("Clear queue", Kind::Quiet).show(ui, p).clicked();
            });
        });
        if let Some((a, b)) = swap {
            self.queue.swap(a, b);
        }
        if let Some(i) = drop {
            self.queue.remove(i);
        }
        if clear {
            self.queue.clear();
        }
        self.workspace.show_queue = !close && !self.queue.is_empty();
    }

    fn build_screen(&mut self, ui: &mut Ui, p: &Palette) {
        let idx = self
            .config
            .selected_profile
            .min(self.config.profiles.len().saturating_sub(1));
        let (mut copy, mut remove) = (false, false);
        ui.horizontal(|ui| {
            if icon_btn(ui, p, G::Back, "Back to Test", true).clicked() {
                self.go(Tab::Benchmark);
            }
            head(ui, p, &self.config.profiles[idx].name.clone(), 26.);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                menu(ui, p, "More", G::Down, |ui| {
                    copy = item(
                        ui,
                        p,
                        "Duplicate",
                        "The same build with other options",
                        true,
                    );
                    remove = item(
                        ui,
                        p,
                        "Remove from the list",
                        "No files are deleted",
                        self.config.profiles.len() > 1,
                    );
                });
            });
        });
        ui.add_space(14.);
        if copy {
            let mut c = self.config.profiles[idx].clone();
            c.name.push_str(" (copy)");
            self.add_build(c);
            return;
        }
        if remove {
            self.config.profiles.remove(idx);
            // Indices above the removed build move down by one.
            self.workspace.builds = self
                .workspace
                .builds
                .iter()
                .filter(|&&i| i != idx)
                .map(|&i| if i > idx { i - 1 } else { i })
                .collect();
            self.config.selected_profile = 0;
            self.dirty = true;
            self.go(Tab::Benchmark);
            return;
        }
        let before = self.config.profiles[idx].clone();
        let shared = self.config.game_dir.trim().to_owned();
        let picker = &mut self.picker;
        let b = &mut self.config.profiles[idx];
        card(ui, p, "Where it is", |ui| {
            row(ui, p, "Name", "Shown in lists and results.", |ui, w| {
                field(ui, p, &mut b.name, "Name of the build", w);
            });
            row(
                ui,
                p,
                "Program",
                "The file that starts the build.",
                |ui, w| {
                    picker.edit(
                        ui,
                        p,
                        PathField::Port,
                        &mut b.port_exe,
                        "No program chosen",
                        w,
                    );
                },
            );
            row(
                ui,
                p,
                "Mods folder",
                "The benchmark files go here.",
                |ui, w| {
                    picker.edit(
                        ui,
                        p,
                        PathField::Mods,
                        &mut b.mods_dir,
                        "No folder chosen",
                        w,
                    );
                },
            );
            let needed = crate::orchestrator::is_title_runner(Path::new(b.port_exe.trim()));
            row(
                ui,
                p,
                "Game folder",
                if needed {
                    "This build needs it. VIrage never writes to it."
                } else {
                    "Protected: VIrage never writes to it."
                },
                |ui, w| {
                    picker.edit(
                        ui,
                        p,
                        PathField::Game,
                        &mut b.game_dir,
                        if !shared.is_empty() {
                            "From Settings"
                        } else if needed {
                            "No folder chosen"
                        } else {
                            "Optional"
                        },
                        w,
                    );
                },
            );
        });
        let (mods, game) = (
            b.mods_dir.clone(),
            if b.game_dir.trim().is_empty() {
                shared
            } else {
                b.game_dir.clone()
            },
        );
        self.refresh_target_cache_if_needed(&mods, &game);
        let installed = self.cached_target_asi_installed;
        let backups = self.cached_backups.len();
        let state = match &self.cached_target_safety {
            _ if mods.trim().is_empty() => "Choose a mods folder first.".to_owned(),
            Err(e) => e.clone(),
            Ok(()) if !installed && !self.cached_source_asi_exists => {
                "VIrage.asi was not found next to the app. Choose it in Settings.".into()
            }
            Ok(()) if installed => "They do nothing when you play normally.".into(),
            Ok(()) => "An existing VIrage.ini is backed up first.".into(),
        };
        let safe = self.cached_target_safety.is_ok();
        let mut act = 0;
        card(ui, p, "Benchmark files", |ui| {
            row(
                ui,
                p,
                if installed {
                    "Installed"
                } else {
                    "Not installed"
                },
                &state,
                |ui, _| {
                    if installed {
                        if Btn::new("Remove", Kind::Raised)
                            .enabled(safe)
                            .show(ui, p)
                            .clicked()
                        {
                            act = 2;
                        }
                        if Btn::new("Update", Kind::Quiet)
                            .enabled(safe && self.cached_source_asi_exists)
                            .show(ui, p)
                            .clicked()
                        {
                            act = 1;
                        }
                    } else if Btn::new("Install now", Kind::Raised)
                        .enabled(safe && self.cached_source_asi_exists)
                        .show(ui, p)
                        .clicked()
                    {
                        act = 1;
                    }
                },
            );
            if backups > 0 {
                row(
                    ui,
                    p,
                    "Old settings file",
                    &format!(
                        "{backups} backup{} of VIrage.ini.",
                        if backups == 1 { "" } else { "s" }
                    ),
                    |ui, _| {
                        if Btn::new("Restore", Kind::Raised).show(ui, p).clicked() {
                            act = 3;
                        }
                    },
                );
            }
        });
        let mods_path = PathBuf::from(mods.trim());
        let game_path = (!game.trim().is_empty()).then(|| PathBuf::from(game.trim()));
        match act {
            1 => self.install_active_profile(&mods_path, game_path.as_deref()),
            2 => self.uninstall_active_profile(&mods_path, game_path.as_deref()),
            3 => {
                match restore_latest_ini_backup(&mods_path, game_path.as_deref()) {
                    Ok(f) => self.set_ok(format!("Restored VIrage.ini from {}", f.display())),
                    Err(e) => self.set_err(e),
                }
                self.cached_target_dirty = true;
            }
            _ => {}
        }
        if act > 0 {
            self.workspace.plans.clear();
        }
        let b = &mut self.config.profiles[idx];
        card(ui, p, "Start options", |ui| {
            row(
                ui,
                p,
                "Launch arguments",
                "Added every time this build is tested. They are recorded with the result.",
                |ui, w| {
                    field(ui, p, &mut b.extra_args, "None", w);
                },
            );
            row(
                ui,
                p,
                "Label",
                "Added to every result of this build.",
                |ui, w| {
                    field(ui, p, &mut b.label, "None", w);
                },
            );
        });
        if *b != before {
            self.dirty = true;
        }
    }

    fn settings_screen(&mut self, ui: &mut Ui, p: &Palette) {
        head(ui, p, "Settings", 26.);
        body(ui, p, "Changes are saved by themselves.");
        ui.add_space(12.);
        let before = self.config.clone();
        card(ui, p, "App", |ui| {
            row(ui, p, "Theme", "", |ui, w| {
                select(
                    ui,
                    "theme",
                    w,
                    if p.dark { "Dark" } else { "Light" },
                    |ui| {
                        ui.selectable_value(&mut self.config.dark_mode, true, "Dark");
                        ui.selectable_value(&mut self.config.dark_mode, false, "Light");
                    },
                );
            });
            row(
                ui,
                p,
                "Game folder",
                "Used by every build that has none of its own. VIrage never writes to it.",
                |ui, w| {
                    self.picker.edit(
                        ui,
                        p,
                        PathField::SharedGame,
                        &mut self.config.game_dir,
                        "No folder chosen",
                        w,
                    );
                },
            );
            row(
                ui,
                p,
                "Results folder",
                "Empty: each build keeps its results in its own mods folder.",
                |ui, w| {
                    self.picker.edit(
                        ui,
                        p,
                        PathField::Results,
                        &mut self.config.results_root,
                        "With each build",
                        w,
                    );
                },
            );
            row(
                ui,
                p,
                "Benchmark files",
                "The VIrage.asi that is installed into a build.",
                |ui, w| {
                    if self.picker.edit(
                        ui,
                        p,
                        PathField::Source,
                        &mut self.source_asi_path,
                        "Not found",
                        w,
                    ) {
                        let f = self.source_asi_path.trim();
                        self.cached_source_asi_exists = !f.is_empty() && Path::new(f).is_file();
                    }
                },
            );
        });
        let l = &mut self.config.idle_limits;
        card(ui, p, "Before a test", |ui| {
            small(
                ui,
                p,
                "Other programs can slow the game down. VIrage measures how busy the PC is, and never records their names.",
            );
            row(ui, p, "Processor load allowed", "", |ui, _| {
                number(ui, p, &mut l.max_cpu_pct, 0.0..=100., "%");
            });
            row(ui, p, "Graphics load allowed", "", |ui, _| {
                number(ui, p, &mut l.max_gpu_pct, 0.0..=100., "%");
            });
            row(ui, p, "Free memory needed", "", |ui, _| {
                let mut gb = l.min_ram_mib / 1024.;
                if number(ui, p, &mut gb, 0.0..=256., "GB") {
                    l.min_ram_mib = gb * 1024.;
                }
            });
            row(
                ui,
                p,
                "Wait until the PC is idle",
                "Off: the test starts, and the bar shows a warning.",
                |ui, _| {
                    toggle(
                        ui,
                        p,
                        &mut l.block_launch_when_busy,
                        "Wait until the PC is idle",
                    );
                },
            );
        });
        let s = &mut self.config.settings;
        card(ui, p, "During a test", |ui| {
            row(
                ui,
                p,
                "Status in the game",
                "Between runs keeps the picture free while frames are measured.",
                |ui, w| {
                    let name = |m| match m {
                        OverlayMode::On => "Always",
                        OverlayMode::BetweenRuns => "Between runs",
                        OverlayMode::Off => "Never",
                    };
                    select(ui, "overlay", w, name(s.overlay), |ui| {
                        for m in [OverlayMode::BetweenRuns, OverlayMode::On, OverlayMode::Off] {
                            ui.selectable_value(&mut s.overlay, m, name(m));
                        }
                    });
                },
            );
            row(
                ui,
                p,
                "Wait after loading",
                "Time before the drive starts.",
                |ui, _| {
                    number(ui, p, &mut s.auto_start_delay_s, 0.0..=300., "seconds");
                },
            );
            row(
                ui,
                p,
                "Start key",
                "Starts a test from inside the game.",
                |ui, w| {
                    let shown = s.hotkey.clone();
                    select(ui, "hotkey", w, &shown, |ui| {
                        for k in ["F5", "F6", "F7", "F8", "F9", "F10", "F11"] {
                            ui.selectable_value(&mut s.hotkey, k.to_owned(), k);
                        }
                    });
                },
            );
        });
        if self.config != before {
            self.dirty = true;
        }
    }

    fn about_screen(&mut self, ui: &mut Ui, p: &Palette) {
        head(ui, p, "VIrage and BenchFlight", 26.);
        body(
            ui,
            p,
            concat!(
                "Version ",
                env!("CARGO_PKG_VERSION"),
                ". Free software under GPL-3.0 or later."
            ),
        );
        ui.add_space(12.);
        ui.label("Drives the same route in every build, so the results can be compared.");
        ui.add_space(4.);
        let mut open = None;
        ui.horizontal_wrapped(|ui| {
            for (name, url, kind) in [
                ("Community on Fluxer", URL_FLUXER, Kind::Raised),
                ("GitHub", URL_VIRAGE_REPO, Kind::Raised),
                ("Report a problem", URL_VIRAGE_ISSUES, Kind::Raised),
                ("Discussions", URL_VIRAGE_DISCUSSIONS, Kind::Quiet),
            ] {
                if Btn::new(name, kind).show(ui, p).clicked() {
                    open = Some(url);
                }
            }
        });
        gap(ui);
        head(ui, p, "Made by", 18.);
        ui.columns(2, |cols| {
            for (ui, (name, job, url)) in cols.iter_mut().zip([
                ("FiXaFAiL", "Co-owner. Measuring engine, result checks, this app and the report.", URL_FIXAFAIL),
                ("enzofrnt", "Co-owner. Test runner, direct start, routes, support for many builds and releases.", URL_ENZO),
            ]) {
                ui.vertical(|ui| {
                    head(ui, p, name, 16.);
                    body(ui, p, job);
                    ui.add_space(4.);
                    ui.push_id(name, |ui| {
                        if Btn::new("GitHub profile", Kind::Raised).show(ui, p).clicked() {
                            open = Some(url);
                        }
                    });
                });
            }
        });
        gap(ui);
        head(ui, p, "Design and contributions", 18.);
        ui.add_space(4.);
        for (name, work, url) in [
            (
                "freyandere",
                "Interface design and original mockups",
                URL_FREY,
            ),
            (
                "BenchFlight",
                "The original measuring engine, app and report",
                URL_BENCHFLIGHT_REPO,
            ),
            (
                "ScriptHook VI and NativeDB",
                "Script addresses and conventions, CC BY 4.0",
                URL_SCRIPTHOOK_VI,
            ),
            (
                "GTAVI-Bench by Kiloutre",
                "The idea of a camera-only benchmark drive",
                URL_GTAVI_BENCH,
            ),
            ("Victory and Kelvaroq", "Loading support in the builds", ""),
            ("Androtim", "MiniXS detection, settings and log support", ""),
            (
                "Rust projects",
                "egui, eframe, AccessKit, rfd and other dependencies",
                "",
            ),
        ] {
            let (r, _) =
                ui.allocate_exact_size(Vec2::new(ui.available_width(), 42.), Sense::hover());
            ui.painter()
                .hline(r.x_range(), r.top(), Stroke::new(1.0_f32, p.border_subtle));
            let pen = Pen {
                painter: ui.painter(),
            };
            let split = r.width() * 0.34;
            let t = pen.text(
                r.left_center(),
                Align2::LEFT_CENTER,
                name,
                Face::Body,
                14.,
                p.text_primary,
                split - 8.,
            );
            pen.text(
                r.left_center() + Vec2::new(split, 0.),
                Align2::LEFT_CENTER,
                work,
                Face::Body,
                14.,
                p.text_secondary,
                r.width() - split,
            );
            if !url.is_empty() {
                ui.painter().hline(
                    t.x_range(),
                    t.bottom() + 1.,
                    Stroke::new(1.0_f32, p.text_dim),
                );
                let resp = ui.interact(t.expand(4.), ui.id().with(name), Sense::click());
                resp.widget_info(|| WidgetInfo::labeled(WidgetType::Link, true, name));
                focus_ring(ui, p, t.expand(5.), &resp, 6);
                if resp.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                    open = Some(url);
                }
            }
        }
        gap(ui);
        head(ui, p, "Privacy and licences", 18.);
        body(
            ui,
            p,
            "Works offline and sends nothing. Reads how busy the PC is, but never the names of other programs or windows.",
        );
        if let Some(f) = self.licenses_path.clone() {
            ui.add_space(4.);
            if Btn::new("Open licences", Kind::Raised)
                .show(ui, p)
                .clicked()
                && let Err(e) = open_file_default(&f)
            {
                self.set_err(e);
            }
        }
        if let Some(url) = open {
            self.open_link(url);
        }
    }
}

pub(super) fn info_rows(rows: &[(&str, String)]) -> Vec<(String, String)> {
    rows.iter()
        .map(|(a, b)| ((*a).to_owned(), b.clone()))
        .collect()
}
pub(super) fn show_facts(ui: &mut Ui, p: &Palette, rows: &[(String, String)], note: Option<&str>) {
    facts(ui, p, rows);
    if let Some(n) = note {
        quiet_note(ui, p, n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_clean_exit_without_a_measured_run_is_not_a_result() {
        let dir = library::tests::Temp::new("no_result");
        assert!(!has_measured_run(&dir.0));
        std::fs::write(dir.0.join("prewarm.json"), "{}").unwrap();
        assert!(!has_measured_run(&dir.0));
        let pass = dir.0.join("pass_01");
        std::fs::create_dir(&pass).unwrap();
        std::fs::write(pass.join("run_01.json"), "{}").unwrap();
        assert!(has_measured_run(&dir.0));
    }
}
