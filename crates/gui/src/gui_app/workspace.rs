// SPDX-License-Identifier: GPL-3.0-or-later
//! Workspace based on freyandere's mockups in VIrage #167.
use super::*;
use crate::heap_setup::{HeapSetup, Stage};
use std::collections::BTreeSet;
use virage_model::shader_heap::HeapState;

#[derive(Default)]
pub(super) struct Workspace {
    pub lib: library::Library,
    pub builds: BTreeSet<usize>,
    pub comparison: manager::ComparisonView,
    pub share: Option<manager::ShareDialog>,
    /// Per selected file: the program whose driver profile counts, and its value.
    heap_cache: std::collections::BTreeMap<PathBuf, (Option<PathBuf>, HeapState)>,
    heap_setup: Option<HeapSetup>,
    pub external: Vec<PathBuf>,
    pub rescan: bool,
    pub search: String,
    pub filter: String,
    pub valid_only: bool,
    pub detail: Option<PathBuf>,
    pub trash: bool,
    pub permanent: bool,
    pub confirm: Option<library::Saved>,
    pub advanced: bool,
    pub queue_open: bool,
    pub fsort: usize,
    pub reversed: bool,
    pub matching: bool,
    pub toast: Option<std::time::Instant>,
    /// Other mods of a build, looked for again every few seconds.
    mods_seen: std::collections::HashMap<(String, String), (std::time::Instant, crate::other_mods::Found)>,
    pub(super) plans: Vec<(PortProfile, RunSettings, String, Result<(), String>)>,
}

pub(super) fn title(ui: &mut Ui, p: &Palette, label: &str) {
    ui.label(
        RichText::new(label)
            .font(font_bold(25.))
            .color(p.text_primary),
    );
}
pub(super) fn small(ui: &mut Ui, p: &Palette, label: impl Into<String>) {
    ui.label(
        RichText::new(label.into())
            .font(font_regular(13.))
            .color(p.text_secondary),
    );
}
pub(super) fn heading(ui: &mut Ui, p: &Palette, label: &str) {
    ui.label(
        RichText::new(label)
            .font(font_bold(18.))
            .color(p.text_primary),
    );
}
pub(super) fn action(ui: &mut Ui, p: &Palette, label: &str, enabled: bool, primary: bool) -> bool {
    let ink = if primary { p.on_accent } else { p.text_primary };
    let fill = if primary {
        p.accent_fill
    } else if p.dark {
        p.bg_surface_alt
    } else {
        Color32::WHITE
    };
    let button = egui::Button::new(
        RichText::new(label)
            .font(font_semibold(if primary { 15. } else { 13.5 }))
            .color(ink),
    )
    .min_size(egui::vec2(
        if primary { 126. } else { 0. },
        if primary { 46. } else { 36. },
    ))
    .corner_radius(if primary { 13 } else { 10 })
    .fill(fill)
    .stroke(Stroke::new(
        1.0_f32,
        if primary { fill } else { p.border_subtle },
    ));
    ui.add_enabled(enabled, button)
        .on_hover_cursor(CursorIcon::PointingHand)
        .clicked()
}

fn side_button(
    ui: &mut Ui,
    p: &Palette,
    label: &str,
    icon: Icon,
    active: bool,
    compact: bool,
) -> bool {
    let color = if active {
        p.text_primary
    } else {
        p.text_secondary
    };
    let fill = if !active {
        Color32::TRANSPARENT
    } else if p.dark {
        p.bg_surface_alt
    } else {
        Color32::WHITE
    };
    let b = egui::Button::new(
        RichText::new(format!("       {label}"))
            .font(font_regular(14.))
            .color(color),
    )
    .min_size(egui::vec2(
        ui.available_width(),
        if compact { 34. } else { 44. },
    ))
    .corner_radius(11)
    .fill(fill)
    .stroke(Stroke::NONE);
    let response = ui.add(b).on_hover_cursor(CursorIcon::PointingHand);
    let r = response.rect;
    if response.hovered() || response.has_focus() {
        ui.painter().rect_stroke(
            r,
            11,
            Stroke::new(
                1.0_f32,
                if response.has_focus() {
                    p.accent
                } else {
                    p.border_strong
                },
            ),
            egui::StrokeKind::Inside,
        );
    }
    paint_icon(
        ui.painter(),
        Rect::from_center_size(Pos2::new(r.left() + 19., r.center().y), Vec2::splat(18.)),
        icon,
        color,
    );
    response.clicked()
}

fn segments(
    ui: &mut Ui,
    p: &Palette,
    labels: &[&str],
    current: usize,
    height: f32,
) -> Option<usize> {
    let mut next = None;
    let base = if p.dark {
        p.bg_console
    } else {
        p.bg_surface_alt
    };
    let mark = if p.dark {
        p.bg_surface_alt
    } else {
        Color32::WHITE
    };
    Frame::new()
        .fill(base)
        .inner_margin(4)
        .corner_radius(13)
        .show(ui, |ui| {
            ui.spacing_mut().item_spacing.x = 3.;
            let width =
                (ui.available_width() - 3. * (labels.len() - 1) as f32) / labels.len() as f32;
            ui.horizontal(|ui| {
                for (i, label) in labels.iter().enumerate() {
                    let selected = i == current;
                    let b =
                        egui::Button::new(RichText::new(*label).font(font_semibold(13.5)).color(
                            if selected {
                                p.text_primary
                            } else {
                                p.text_secondary
                            },
                        ))
                        .fill(if selected { mark } else { Color32::TRANSPARENT })
                        .corner_radius(10)
                        .stroke(Stroke::NONE);
                    let r = ui
                        .add_sized([width, height], b)
                        .on_hover_cursor(CursorIcon::PointingHand);
                    if r.hovered() || r.has_focus() {
                        ui.painter().rect_stroke(
                            r.rect,
                            10,
                            Stroke::new(1.0_f32, p.border_strong),
                            egui::StrokeKind::Inside,
                        );
                    }
                    if r.clicked() {
                        next = Some(i);
                    }
                }
            });
        });
    next
}
impl CompanionApp {
    pub(super) fn go(&mut self, tab: Tab) {
        if self.tab == Tab::Profiles && tab != Tab::Profiles {
            self.workspace
                .builds
                .retain(|i| *i < self.config.profiles.len());
            if self.workspace.builds.len() <= 1 {
                self.workspace.builds = BTreeSet::from([self.config.selected_profile]);
            }
            self.workspace.plans.clear();
            if tab == Tab::Benchmark {
                self.start_results_scan();
            }
        }
        if tab == Tab::Results
            || tab == Tab::Reports
            || (tab == Tab::Compare && self.results.is_empty())
        {
            self.start_results_scan();
        }
        self.tab = tab;
    }

    fn sidebar(&mut self, ui: &mut Ui, p: &Palette) {
        let compact = ui.available_height() < 575.;
        ui.spacing_mut().item_spacing.y = 4.;
        ui.horizontal(|ui| {
            ui.add_space(5.);
            ui.set_min_height(if compact { 36. } else { 52. });
            wordmark::show(ui, p);
        });
        ui.add_space(if compact { 2. } else { 10. });
        for (tab, name, icon) in [
            (Tab::Benchmark, "Test", Icon::Gauge),
            (Tab::Results, "Results", Icon::Chart),
            (Tab::Compare, "Compare", Icon::Queue),
        ] {
            let active = self.tab == tab
                || (tab == Tab::Results && matches!(self.tab, Tab::Detail | Tab::Reports));
            if side_button(ui, p, name, icon, active, compact) {
                self.go(tab);
            }
        }
        ui.with_layout(egui::Layout::bottom_up(egui::Align::Min), |ui| {
            if side_button(ui, p, "GitHub", Icon::Repo, false, compact) {
                self.open_link(URL_VIRAGE_REPO)
            }
            if side_button(ui, p, "Fluxer", Icon::Community, false, compact) {
                self.open_link(URL_FLUXER)
            }
            hairline(ui, p);
            if side_button(ui, p, "About", Icon::Info, self.tab == Tab::About, compact) {
                self.go(Tab::About)
            }
            if side_button(
                ui,
                p,
                "Settings",
                Icon::Sliders,
                self.tab == Tab::Profiles,
                compact,
            ) {
                self.go(Tab::Profiles)
            }
            let (text, icon) = if p.dark {
                ("Light theme", Icon::Sun)
            } else {
                ("Dark theme", Icon::Moon)
            };
            if side_button(ui, p, text, icon, false, compact) {
                self.config.dark_mode = !p.dark;
                self.dirty = true;
            }
            if self.dirty && side_button(ui, p, "Save", Icon::Save, false, compact) {
                self.save_config();
            }
        });
    }

    pub(super) fn draw_workspace(&mut self, ctx: &egui::Context, p: &Palette) {
        self.share_dialog(ctx);
        self.heap_setup_dialog(ctx, p);
        let compact = ctx.content_rect().width() < 990.;
        let width = if compact { 153. } else { 208. };
        let pad = if compact { 14 } else { 32 };
        let screen = ctx.content_rect();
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
            .exact_width(width)
            .show_separator_line(false)
            .frame(
                Frame::new()
                    .fill(p.bg_canvas)
                    .inner_margin(Margin::same(if compact { 7 } else { 12 })),
            )
            .show(ctx, |ui| self.sidebar(ui, p));
        egui::CentralPanel::default()
            .frame(Frame::new().fill(p.bg_canvas).inner_margin(Margin {
                left: 0,
                right: 12,
                top: 12,
                bottom: 12,
            }))
            .show(ctx, |ui| {
                let bounds = ui.max_rect();
                ui.painter().rect_filled(bounds, 20, p.bg_surface);
                let mut inside = bounds.shrink2(egui::vec2(pad as f32, 0.));
                if self.tab == Tab::Benchmark {
                    let foot = if screen.width() < 1000. { 108. } else { 86. };
                    let mut footer = inside;
                    footer.min.y = footer.bottom() - foot;
                    inside.max.y = footer.top();
                    ui.painter().hline(
                        bounds.x_range(),
                        footer.top(),
                        Stroke::new(1.0_f32, p.border_subtle),
                    );
                    ui.scope_builder(
                        egui::UiBuilder::new().max_rect(footer.shrink2(egui::vec2(0., 10.))),
                        |ui| self.test_actions(ui, p),
                    );
                }
                let toast = !self.status_is_error
                    && self
                        .workspace
                        .toast
                        .is_some_and(|t| t.elapsed() < Duration::from_secs(5));
                let mut banner = inside;
                banner.max.y = banner.top() + 37.;
                // An error stays until it is dismissed, so it gets its own
                // line. A short message lies over the page: the page must not
                // move when it comes and goes.
                if self.status_is_error {
                    inside.min.y = banner.bottom();
                }
                ui.scope_builder(egui::UiBuilder::new().max_rect(inside), |ui| {
                    ui.set_clip_rect(inside);
                    egui::ScrollArea::vertical()
                        .id_salt(("page", self.tab as u8, self.workspace.detail.as_ref()))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            centered_workspace(ui, 1380., |ui| {
                                ui.add_space(12.);
                                match self.tab {
                                    Tab::Benchmark => self.test_screen(ui, p),
                                    Tab::Profiles => self.settings_screen(ui, p),
                                    Tab::About => self.about_screen(ui, p),
                                    Tab::Results => self.library_screen(ui, p),
                                    Tab::Reports => self.reports_screen(ui, p),
                                    Tab::Compare => self.compare_screen(ui, p),
                                    Tab::Detail => self.detail_screen(ui, p),
                                }
                                ui.add_space(24.);
                            });
                        });
                });
                if self.status_is_error || toast {
                    if toast {
                        ui.painter().rect_filled(banner, 0, p.bg_surface);
                    }
                    ui.scope_builder(
                        egui::UiBuilder::new()
                            .max_rect(banner)
                            .layout(egui::Layout::right_to_left(egui::Align::Center)),
                        |ui| {
                            if ui.small_button("Dismiss").clicked() {
                                self.status_is_error = false;
                                self.workspace.toast = None;
                            }
                            ui.add(
                                egui::Label::new(RichText::new(&self.status_line).color(
                                    if self.status_is_error {
                                        p.rose
                                    } else {
                                        p.emerald
                                    },
                                ))
                                .truncate(),
                            )
                            .on_hover_text(&self.status_line);
                        },
                    );
                }
            });
        self.report_dialog(ctx, p);
    }

    fn settings_screen(&mut self, ui: &mut Ui, p: &Palette) {
        ui.horizontal_wrapped(|ui| {
            title(ui, p, "Builds and settings");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if action(ui, p, "Back to test", true, true) {
                    self.go(Tab::Benchmark);
                }
                if action(ui, p, "Save", self.dirty, false) {
                    self.save_config();
                }
            });
        });
        small(
            ui,
            p,
            "Choose the port executable and mods folder, then install or update VIrage. Your game folder is read-only.",
        );
        ui.add_space(14.);
        let before = (self.config.selected_profile, self.config.profiles.len());
        self.ui_profiles_tab(ui, p);
        if before != (self.config.selected_profile, self.config.profiles.len()) {
            self.workspace.builds = BTreeSet::from([self.config.selected_profile]);
        }
        ui.add_space(14.);
        heading(ui, p, "Where to save results");
        self.result_location(ui, p);
    }

    fn about_screen(&mut self, ui: &mut Ui, p: &Palette) {
        title(ui, p, "VIrage and BenchFlight");
        small(
            ui,
            p,
            format!(
                "Version {} · Free software under GPL-3.0 or later",
                env!("CARGO_PKG_VERSION")
            ),
        );
        ui.add_space(14.);
        ui.label("Fly the same route in each build and compare performance and image quality.");
        ui.horizontal_wrapped(|ui| {
            for (label, url) in [
                ("Community on Fluxer", URL_FLUXER),
                ("GitHub", URL_VIRAGE_REPO),
                ("Report a problem", URL_VIRAGE_ISSUES),
                ("Discussions", URL_VIRAGE_DISCUSSIONS),
            ] {
                if action(ui, p, label, true, false) {
                    self.open_link(url)
                }
            }
        });
        ui.add_space(24.);
        heading(ui, p, "Made by");
        ui.columns(2, |cols| {
            for (i, (name, job, url)) in [
                (
                    "FiXaFAiL",
                    "Co-owner · Measurement engine, verifier, app and reports.",
                    URL_FIXAFAIL,
                ),
                (
                    "enzofrnt",
                    "Co-owner · Test runner, direct launch, routes, port support and releases.",
                    URL_ENZO,
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let ui = &mut cols[i];
                ui.label(RichText::new(name).font(font_bold(16.)));
                small(ui, p, job);
                if action(ui, p, "GitHub profile", true, false) {
                    self.open_link(url)
                }
            }
        });
        ui.add_space(22.);
        heading(ui, p, "Design and contributions");
        for (name, work, url) in [
            (
                "freyandere",
                "Interface design and original mockups · #167",
                URL_FREY,
            ),
            (
                "BenchFlight",
                "Original measurement engine, companion app and report",
                URL_BENCHFLIGHT_REPO,
            ),
            (
                "ScriptHook VI and NativeDB",
                "Script addresses and conventions · CC BY 4.0",
                URL_SCRIPTHOOK_VI,
            ),
            (
                "GTAVI-Bench by Kiloutre",
                "Camera-only benchmark drive",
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
            hairline(ui, p);
            ui.horizontal_wrapped(|ui| {
                let w = (ui.available_width() * 0.32).max(145.);
                ui.allocate_ui(Vec2::new(w, 25.), |ui| {
                    ui.set_min_width(w);
                    if url.is_empty() {
                        ui.label(name);
                    } else if ui.link(name).clicked() {
                        self.open_link(url)
                    }
                });
                small(ui, p, work);
            });
        }
        ui.add_space(20.);
        heading(ui, p, "Privacy and licences");
        small(
            ui,
            p,
            "Results stay on your computer. VIrage does not upload reports. Background monitoring does not record window titles or other program names.",
        );
        if let Some(path) = self.licenses_path.clone()
            && action(ui, p, "Open licences", true, false)
            && let Err(e) = open_file_default(&path)
        {
            self.set_err(e)
        }
        ui.collapsing("All credits and project information", |ui| {
            self.ui_full_credits(ui, p)
        });
    }
}

impl CompanionApp {
    fn check_build(&mut self, profile: &PortProfile) -> Result<(), String> {
        if let Some((_, _, _, out)) = self.workspace.plans.iter().find(|(pr, s, d, _)| {
            pr == profile && s == &self.config.settings && d == &self.config.results_root
        }) {
            return out.clone();
        }
        let result = (|| {
            if profile.port_exe.trim().is_empty() {
                return Err("Choose a port executable".into());
            }
            let dir = self.preview_dir_for(profile)?;
            if profile.mods_dir.trim().is_empty() {
                return Err("Choose a mods folder".into());
            }
            build_launch_plan(profile, &self.config.settings, &dir)?;
            if !Path::new(profile.mods_dir.trim())
                .join(crate::installer::ASI_NAME)
                .is_file()
            {
                return Err("Install VIrage in the mods folder".into());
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

    fn duration_text(&self, n: usize) -> String {
        let s = &self.config.settings;
        let builds = if n == 1 {
            "1 build".into()
        } else {
            format!("{n} builds")
        };
        if s.preset.is_portwatch_short() {
            return format!("1 pass · {builds} · about {} min", 4 * n);
        }
        if s.preset.is_portwatch() {
            return format!("7 passes · {builds} · about {} min", 25 * n);
        }
        let Some(route) = self
            .route_meta
            .iter()
            .find(|m| m.rel_path.replace('\\', "/") == s.route.replace('\\', "/"))
        else {
            return format!("{} runs · {builds}", s.measured_runs);
        };
        let runs = s.measured_runs + u32::from(s.prewarm_first);
        let seconds = ((runs as f64 * route.duration_s
            + runs.saturating_sub(1) as f64 * s.between_runs_pause_s)
            * n as f64)
            .round() as u64;
        format!("{} min {:02} s · {builds}", seconds / 60, seconds % 60)
    }

    fn schedule_selection(&mut self, builds: &[usize], start: bool, busy: bool, waiting: bool) {
        if builds.is_empty()
            || self.queue_running
            || self.queue_waiting_idle
            || self.runner.as_ref().is_some_and(SeriesRunner::is_running)
        {
            return;
        }
        self.workspace.plans.clear();
        for &idx in builds {
            let Some(profile) = self.config.profiles.get(idx).cloned() else {
                return;
            };
            if let Err(e) = self.check_build(&profile) {
                self.set_err(format!("{} · {e}", profile.name));
                return;
            }
        }
        let prev = self.config.selected_profile;
        if start && self.config.idle_limits.block_launch_when_busy && busy {
            self.set_err(
                "Wait for the background load to drop or adjust the limits in Advanced options.",
            );
            return;
        }
        if start && builds.len() == 1 {
            self.config.selected_profile = builds[0];
            self.start_single_benchmark_series(busy, waiting);
            self.config.selected_profile = prev;
            return;
        }
        if start && self.queue.iter().any(|j| j.status == QueueStatus::Pending) {
            self.workspace.queue_open = true;
            self.set_err("There are already tests in the queue. Add these builds and start the queue, or clear it first.");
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
        self.workspace.queue_open = true;
        if start {
            self.queue_running = true;
            self.start_next_queued_job();
        }
    }

    /// The state of the test and what to know about it. It keeps its height
    /// from the start of a test to its end: the page below must not move when
    /// a message comes in or the test ends.
    fn run_status(&mut self, ui: &mut Ui, p: &Palette, snap: &crate::orchestrator::ExecutionSnapshot) {
        let done = snap.finished_ok == Some(true);
        let (state, color) = if snap.running {
            (format!("Running step {} of {}", snap.current_step, snap.total_steps), p.text_primary)
        } else if snap.cancelled {
            ("Test cancelled".into(), p.rose)
        } else if done {
            ("Test finished".into(), p.emerald)
        } else {
            ("Test failed".into(), p.rose)
        };
        ui.horizontal(|ui| {
            ui.allocate_ui_with_layout(Vec2::new(150., 34.), egui::Layout::left_to_right(egui::Align::Center), |ui| {
                ui.set_min_width(150.);
                ui.add(egui::Label::new(RichText::new(state).color(color)).truncate());
            });
            if action(ui, p, "View results", !snap.running, false) {
                self.go(Tab::Results);
            }
            if action(ui, p, "Execution log", true, false) {
                self.workspace.queue_open = true;
            }
        });
        let mut messages: Vec<String> = Vec::new();
        if !snap.running && !snap.cancelled && !done {
            messages.push(
                snap.failure
                    .clone()
                    .or_else(|| snap.log.iter().rev().find(|l| l.contains("FAILED") || l.contains("ERROR:")).cloned())
                    .unwrap_or_else(|| "Check the execution log.".into()),
            );
        }
        // The run goes on: a mismatch only costs the rating, and Cancel test is
        // on this page. A failed setup is the failure already named.
        messages.extend(
            snap.notices.iter().filter(|n| n.kind != virage_model::notices::Kind::SetupFailed).map(|n| n.text.clone()),
        );
        messages.extend(snap.screenshot_warning.clone());
        let text = messages.join("\n");
        let font = font_regular(13.);
        let height = 2. * ui.fonts_mut(|f| f.row_height(&font)) + 2.;
        let (rect, response) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
        let failed = !snap.running && !snap.cancelled && !done;
        let mut job = egui::text::LayoutJob::simple(text.clone(), font, if failed { p.rose } else { p.amber }, rect.width());
        job.wrap.max_rows = 2;
        let galley = ui.painter().layout_job(job);
        ui.painter().galley(rect.min, galley, p.amber);
        if !text.is_empty() {
            response.on_hover_text(text);
        }
    }

    /// While a test runs, the folders are not looked through again and again.
    fn show_other_mods(&mut self, ui: &mut Ui, p: &Palette, selected: &[usize], running: bool) {
        for profile in selected.iter().filter_map(|i| self.config.profiles.get(*i)) {
            let key = (profile.port_exe.trim().to_owned(), profile.mods_dir.trim().to_owned());
            let old = self.workspace.mods_seen.get(&key).is_none_or(|(at, _)| !running && at.elapsed() > Duration::from_secs(5));
            if old {
                let found = crate::other_mods::scan(Path::new(&key.0), Path::new(&key.1));
                self.workspace.mods_seen.insert(key.clone(), (std::time::Instant::now(), found));
            }
            for (serious, text) in self.workspace.mods_seen[&key].1.messages() {
                ui.colored_label(if serious { p.rose } else { p.amber }, format!("{} · {text}", profile.name));
            }
        }
    }

    fn show_shader_heap(&mut self, ui: &mut Ui, p: &Palette, selected: &[usize], running: bool) {
        let mut set_up = None;
        for i in selected {
            let Some(profile) = self.config.profiles.get(*i) else {
                continue;
            };
            let path = Path::new(profile.port_exe.trim());
            if !self.workspace.heap_cache.contains_key(path) && !path.is_file() {
                continue;
            }
            let (program, state) = self
                .workspace
                .heap_cache
                .entry(path.to_owned())
                .or_insert_with(|| {
                    let program = crate::orchestrator::heap_program(path);
                    let state = program
                        .as_deref()
                        .map_or(HeapState::Unavailable, crate::orchestrator::heap_state);
                    (program, state)
                })
                .clone();
            let Some(program) = program else {
                small(
                    ui,
                    p,
                    format!(
                        "{} · NVIDIA shader heap · Read during the run (the start script names no single port program)",
                        profile.name
                    ),
                );
                continue;
            };
            let known = crate::orchestrator::is_title_runner(&program);
            let line = format!("{} · {}", profile.name, shader_heap_note(state, state.is_low(&program), known));
            if !state.is_low(&program) {
                small(ui, p, line);
                continue;
            }
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(p.amber, line);
                // The driver profile must not change under a running test.
                if known && action(ui, p, "Set up driver…", !running, false) {
                    set_up = Some(program);
                }
            });
        }
        if !self.workspace.heap_cache.is_empty()
            && ui.add_enabled(!running, egui::Button::new("Refresh driver settings").small()).clicked()
        {
            self.workspace.heap_cache.clear();
        }
        if let Some(program) = set_up {
            self.workspace.heap_setup = Some(HeapSetup::new(program));
        }
    }

    fn heap_setup_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(mut setup) = self.workspace.heap_setup.take() else {
            return;
        };
        setup.poll();
        let (mut close, mut start) = (false, false);
        let name = setup
            .program
            .file_name()
            .map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let modal = egui::Modal::new(egui::Id::new("heap_setup")).show(ctx, |ui| {
            ui.set_width((ctx.content_rect().width() - 90.).clamp(240., 520.));
            heading(ui, p, "Set up the NVIDIA driver");
            small(ui, p, setup.program.display().to_string());
            ui.add_space(8.);
            match &setup.stage {
                Stage::Asking(_) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label(format!("Asking {name} for its setup command…"));
                    });
                    close = action(ui, p, "Cancel", true, false);
                }
                Stage::Ready(args) => {
                    let command = setup.command_text(args);
                    ui.label(format!(
                        "This runs the setup command of {name} itself. It raises the NVIDIA shader heap to 2048 MiB in the driver profile of this program. Windows asks for administrator rights first."
                    ));
                    ui.add_space(6.);
                    ui.label(
                        "Other ports that share this driver profile get the new value too. Runs from before and after the change should not be compared.",
                    );
                    if args.len() == 1 {
                        ui.add_space(6.);
                        ui.label(
                            "This port also sets a cache folder for the account that confirms the prompt. If Windows asks for another account's password, use the port's own launcher instead.",
                        );
                    }
                    ui.add_space(8.);
                    ui.add(egui::Label::new(RichText::new(&command).font(font_mono(12.))).wrap());
                    ui.add_space(10.);
                    ui.horizontal_wrapped(|ui| {
                        close = action(ui, p, "Cancel", true, false);
                        if action(ui, p, "Copy command", true, false) {
                            ctx.copy_text(command);
                        }
                        start = action(ui, p, "Set up now", true, true);
                    });
                }
                Stage::Running(_) => {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.label("Confirm the Windows prompt. Waiting for the setup command…");
                    });
                }
                Stage::Done(result) => {
                    match result {
                        Ok(text) => ui.colored_label(p.emerald, text),
                        Err(text) => ui.colored_label(p.amber, text),
                    };
                    ui.add_space(10.);
                    close = action(ui, p, "Close", true, false);
                }
            }
        });
        let running = matches!(setup.stage, Stage::Running(_));
        if start {
            setup.start();
        }
        if matches!(setup.stage, Stage::Asking(_) | Stage::Running(_)) {
            ctx.request_repaint_after(Duration::from_millis(100));
        }
        // An open administrator prompt cannot be taken back: wait for it.
        if !start && !running && (close || modal.should_close()) {
            self.workspace.heap_cache.clear();
        } else {
            self.workspace.heap_setup = Some(setup);
        }
    }

    fn test_actions(&mut self, ui: &mut Ui, p: &Palette) {
        let selected = self.workspace.builds.iter().copied().collect::<Vec<_>>();
        let mut error = None;
        for &i in &selected {
            if let Some(pr) = self.config.profiles.get(i).cloned()
                && let Err(why) = self.check_build(&pr)
            {
                error = Some((i, format!("{} · {why}", pr.name)));
                break;
            }
        }
        let running = self.runner.as_ref().is_some_and(SeriesRunner::is_running);
        let active = running || self.queue_running || self.queue_waiting_idle;
        let (busy, waiting, load) = match self.host_load() {
            Some(Ok((s, busy))) => (
                busy,
                false,
                format!(
                    "Background load   CPU {:.0}%   GPU {}",
                    s.background_cpu_pct,
                    s.background_gpu_pct
                        .map_or("—".into(), |v| format!("{v:.0}%"))
                ),
            ),
            Some(Err(_)) => (true, false, "Background counters unavailable".into()),
            None => (true, true, "Measuring background load…".into()),
        };
        let duration = self.duration_text(selected.len());
        let (first, second, tint) = if active {
            (
                "Test in progress".into(),
                if self.queue_waiting_idle {
                    "Waiting for background load to drop".into()
                } else {
                    "Keep the game in the foreground for screenshots.".into()
                },
                p.text_primary,
            )
        } else if let Some((_, msg)) = &error {
            ("Finish setup".into(), msg.clone(), p.amber)
        } else if selected.is_empty() {
            (
                "Select a build".into(),
                "Choose one or more builds above.".into(),
                p.text_primary,
            )
        } else if busy && !waiting {
            (
                format!("The PC is busy · {duration}"),
                format!(
                    "{} · {}",
                    load,
                    if self.config.idle_limits.block_launch_when_busy {
                        "Start blocked by your limits"
                    } else {
                        "Results may be affected"
                    }
                ),
                p.amber,
            )
        } else {
            (
                duration,
                format!("{load} · Excludes launch time"),
                p.text_primary,
            )
        };
        let narrow = ui.available_width() < 700.;
        let text = |ui: &mut Ui| {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.;
                ui.add(
                    egui::Label::new(RichText::new(&first).font(font_bold(17.5)).color(tint))
                        .truncate(),
                )
                .on_hover_text(&first);
                ui.add(
                    egui::Label::new(
                        RichText::new(&second)
                            .font(font_regular(12.5))
                            .color(p.text_secondary),
                    )
                    .truncate(),
                )
                .on_hover_text(&second);
            });
        };
        if narrow {
            text(ui);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if active {
                if action(ui, p, "Cancel test", true, false) {
                    self.cancel_active_run_or_queue(running);
                }
            } else if let Some((idx, _)) = error {
                if action(ui, p, "Set up build", true, true) {
                    self.config.selected_profile = idx;
                    self.go(Tab::Profiles);
                }
                if action(ui, p, "Recheck", true, false) {
                    self.workspace.plans.clear();
                }
            } else {
                if action(
                    ui,
                    p,
                    "Start test",
                    !selected.is_empty()
                        && !(busy && self.config.idle_limits.block_launch_when_busy),
                    true,
                ) {
                    self.schedule_selection(&selected, true, busy, waiting);
                }
                if action(ui, p, "Add to queue", !selected.is_empty(), false) {
                    self.schedule_selection(&selected, false, busy, waiting);
                }
            }
            if !narrow {
                ui.allocate_ui_with_layout(
                    Vec2::new(ui.available_width(), 48.),
                    egui::Layout::top_down(egui::Align::Min),
                    text,
                );
            }
        });
    }

    fn test_screen(&mut self, ui: &mut Ui, p: &Palette) {
        let running = self.runner.as_ref().is_some_and(SeriesRunner::is_running);
        ui.horizontal_wrapped(|ui| {
            title(ui, p, "Choose what to test");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if action(ui, p, "+   Add a build", !running, false) {
                    let i = self.config.profiles.len();
                    self.config.profiles.push(PortProfile {
                        name: format!("Build {}", i + 1),
                        ..Default::default()
                    });
                    self.config.selected_profile = i;
                    self.workspace.builds = BTreeSet::from([i]);
                    self.dirty = true;
                    self.go(Tab::Profiles);
                }
            });
        });
        if let Some(snap) = self.runner.as_ref().map(SeriesRunner::snapshot) {
            self.run_status(ui, p, &snap);
        }
        ui.add_space(19.);
        let narrow = ui.available_width() < 685.;
        for idx in 0..self.config.profiles.len() {
            let name = self.config.profiles[idx].name.clone();
            let mut selected = self.workspace.builds.contains(&idx);
            let fill = if !selected {
                Color32::TRANSPARENT
            } else if p.dark {
                p.bg_surface_alt
            } else {
                Color32::WHITE
            };
            let mut edit = false;
            ui.push_id(("build", idx), |ui| {
                Frame::new()
                    .fill(fill)
                    .stroke(Stroke::new(
                        1.0_f32,
                        if selected {
                            p.border_subtle
                        } else {
                            Color32::TRANSPARENT
                        },
                    ))
                    .corner_radius(14)
                    .inner_margin(Margin::symmetric(14, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.set_min_height(32.);
                            let w =
                                (ui.available_width() - if narrow { 50. } else { 205. }).max(112.);
                            ui.scope(|ui| {
                                ui.spacing_mut().icon_width = 19.;
                                ui.spacing_mut().icon_spacing = 14.;
                                ui.set_max_width(w);
                                ui.visuals_mut().widgets.inactive.bg_stroke =
                                    Stroke::new(1.5_f32, p.text_dim);
                                ui.visuals_mut().widgets.inactive.fg_stroke = Stroke::new(
                                    1.8_f32,
                                    if selected {
                                        p.bg_surface
                                    } else {
                                        p.text_primary
                                    },
                                );
                                ui.visuals_mut().widgets.inactive.bg_fill = if selected {
                                    p.text_primary
                                } else {
                                    Color32::TRANSPARENT
                                };
                                ui.visuals_mut().widgets.inactive.weak_bg_fill = if selected {
                                    p.text_primary
                                } else {
                                    Color32::TRANSPARENT
                                };
                                ui.add(egui::Checkbox::new(
                                    &mut selected,
                                    RichText::new(&name)
                                        .font(font_semibold(15.))
                                        .color(p.text_primary),
                                ))
                                .on_hover_text(&name);
                            });
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    edit = icon_button(ui, p, Icon::Sliders, "Edit this build");
                                    if !narrow {
                                        let last = self
                                            .results
                                            .iter()
                                            .find(|r| {
                                                self.workspace
                                                    .lib
                                                    .info
                                                    .get(&r.dir)
                                                    .is_some_and(|e| e.build == name)
                                            })
                                            .and_then(|r| r.avg_fps);
                                        small(
                                            ui,
                                            p,
                                            last.map_or("No results yet".to_owned(), |v| {
                                                format!("Last average    {v:.1} fps")
                                            }),
                                        );
                                    }
                                },
                            );
                        });
                    });
            });
            if selected && self.workspace.builds.insert(idx) {
                self.config.selected_profile = idx;
                self.dirty = true;
            }
            if !selected {
                self.workspace.builds.remove(&idx);
            }
            if edit {
                self.config.selected_profile = idx;
                self.go(Tab::Profiles);
            }
        }
        if !self
            .workspace
            .builds
            .contains(&self.config.selected_profile)
            && let Some(&next) = self.workspace.builds.first()
        {
            self.config.selected_profile = next;
        }
        if !self.workspace.builds.is_empty() {
            ui.add_space(6.);
            let selected = self.workspace.builds.iter().copied().collect::<Vec<_>>();
            let running = running || self.queue_running || self.queue_waiting_idle;
            self.show_other_mods(ui, p, &selected, running);
            self.show_shader_heap(ui, p, &selected, running);
        }
        ui.add_space(20.);
        let before = self.config.settings.clone();
        let s = &mut self.config.settings;
        let mut pic = match s.preset {
            Preset::Standard1080 | Preset::PortWatchSeriesS | Preset::PortWatchShortSeriesS => 0,
            Preset::High1440 => 1,
            Preset::High4k | Preset::PortWatchSeriesX | Preset::PortWatchShortSeriesX => 2,
            _ => 3,
        };
        let mut kind = if s.preset.is_portwatch() {
            1
        } else if s.preset == Preset::Custom {
            2
        } else {
            0
        };
        let (old_pic, old_kind) = (pic, kind);
        let mut fill = |ui: &mut Ui, i: usize| {
            if i == 0 {
                heading(ui, p, "Picture");
                if let Some(j) = segments(ui, p, &["1080p", "1440p", "4K"], pic, 43.) {
                    pic = j;
                    // PortWatch has no 1440p output.
                    kind = usize::from(old_kind == 1 && j != 1);
                }
                small(
                    ui,
                    p,
                    match pic {
                        0 if kind == 1 => "720p → 1080p · Series S · RT Low",
                        0 => "1080p · Series S",
                        1 => "1440p · Series X",
                        2 if kind == 1 => "1440p → 4K · Series X · RT Low",
                        2 => "4K · Series X",
                        _ => "Use the port’s own resolution",
                    },
                );
            } else {
                heading(ui, p, "Settings");
                if let Some(j) = segments(ui, p, &["Standard", "PortWatch", "Custom"], kind, 43.) {
                    kind = j;
                }
                small(ui, p, "Set graphics in the port. VIrage checks them.");
            }
        };
        if narrow {
            fill(ui, 0);
            ui.add_space(8.);
            fill(ui, 1);
        } else {
            ui.columns(2, |cols| {
                fill(&mut cols[0], 0);
                fill(&mut cols[1], 1);
            });
        }
        if (pic, kind) != (old_pic, old_kind) {
            // Another picture keeps the chosen PortWatch length.
            let short = s.preset.is_portwatch_short();
            s.select_preset(preset_for(kind, pic).with_portwatch_length(short));
        }
        ui.add_space(18.);
        heading(ui, p, "Length");
        if s.preset.is_portwatch() {
            let length = usize::from(s.preset.is_portwatch_short());
            if let Some(i) = segments(
                ui,
                p,
                &["Full\n7 passes · 25 min", "Short\nDowntown · 4 min"],
                length,
                52.,
            ) {
                s.select_preset(s.preset.with_portwatch_length(i == 1));
            }
            let short = s.preset.is_portwatch_short();
            small(
                ui,
                p,
                if short {
                    "1 warm-up and 1 measured run. Compare short runs only with short runs. Turn off motion blur and frame generation."
                } else {
                    "1 warm-up and 1 measured run per pass. Times are from the reference system. Turn off motion blur and frame generation."
                },
            );
            if !short {
                ui.horizontal_wrapped(|ui| {
                    for label in [
                        "Abismo Key Road",
                        "Downtown",
                        "Atlantic Coast",
                        "Port Gellhorn",
                        "Jason’s House",
                        "150 km/h",
                        "220 km/h",
                    ] {
                        ui.label(RichText::new(label).color(p.text_secondary).size(12.));
                    }
                });
            }
        } else {
            let options = [
                (r"routes\city_30s_smoke.flight", 1),
                (r"routes\city_60s.flight", 3),
                (r"routes\city_60s.flight", 5),
            ];
            let current = options
                .iter()
                .position(|(r, n)| *r == s.route && *n == s.measured_runs)
                .unwrap_or(3);
            if current == 3 {
                small(
                    ui,
                    p,
                    "Custom route and length selected. Choose a preset below to replace them.",
                );
            }
            if let Some(i) = segments(
                ui,
                p,
                &["Quick\n1 × 30 s", "Standard\n3 × 60 s", "Full\n5 × 60 s"],
                current,
                52.,
            ) {
                s.route = options[i].0.into();
                s.measured_runs = options[i].1;
            }
            if let Some(m) = self.route_meta.iter().find(|r| r.rel_path == s.route) {
                let route = m.file.trim_end_matches(".flight").replace('_', " ");
                let clock = m
                    .time_of_day
                    .map_or_else(String::new, |(h, min)| format!(" · {h:02}:{min:02}"));
                small(
                    ui,
                    p,
                    format!(
                        "{route}  ·  {} × {:.0} s  ·  {}  ·  {:.0} km/h  ·  {}{clock}",
                        s.measured_runs,
                        m.duration_s,
                        m.mode.replace('_', " "),
                        m.speed_kmh,
                        m.weather
                            .as_deref()
                            .unwrap_or("route weather")
                            .replace('_', " ")
                    ),
                );
            } else {
                small(ui, p, &s.route);
            }
            self.dirty |= ui
                .checkbox(&mut s.prewarm_first, "Warm up before measuring")
                .changed();
        }
        if s.proof_screenshots {
            small(ui, p, SCREENSHOT_REMINDER);
        }
        if *s != before {
            self.dirty = true;
        }
        ui.add_space(17.);
        hairline(ui, p);
        let mut advanced = self.workspace.advanced;
        if disclosure(
            ui,
            p,
            "Advanced options",
            self.config.settings.preset.display_name(),
            advanced,
        ) {
            advanced = !advanced;
        }
        self.workspace.advanced = advanced;
        if advanced {
            let prev = self.config.selected_profile;
            self.ui_benchmark_left(ui, p);
            if self.config.selected_profile != prev {
                self.workspace.builds = BTreeSet::from([self.config.selected_profile]);
            }
        }
        hairline(ui, p);
        let q = self
            .queue
            .iter()
            .filter(|j| j.status == QueueStatus::Pending)
            .count();
        // Opened by a test, it stays open when the test ends.
        self.workspace.queue_open |= running || self.queue_running;
        let open = self.workspace.queue_open;
        if disclosure(
            ui,
            p,
            "Queue, background load and log",
            &format!("{q} queued"),
            open,
        ) {
            self.workspace.queue_open = !open;
        }
        if open {
            self.ui_benchmark_right(ui, p, running);
        }
    }
}

fn disclosure(ui: &mut Ui, p: &Palette, name: &str, summary: &str, open: bool) -> bool {
    let label = if open { "−" } else { "+" };
    let r = ui
        .add_sized(
            [ui.available_width(), 35.],
            egui::Button::new(RichText::new(name).color(Color32::TRANSPARENT)).frame(false),
        )
        .on_hover_cursor(CursorIcon::PointingHand);
    let rect = r.rect;
    ui.painter().text(
        rect.left_center(),
        egui::Align2::LEFT_CENTER,
        name,
        font_semibold(14.),
        p.text_primary,
    );
    let right = if rect.width() > 470. {
        format!("{summary}     {label}")
    } else {
        label.into()
    };
    ui.painter().text(
        rect.right_center(),
        egui::Align2::RIGHT_CENTER,
        right,
        font_semibold(13.),
        p.text_secondary,
    );
    r.clicked()
}

/// `known`: a port program VIrage can ask for its own setup command.
fn shader_heap_note(state: HeapState, low: bool, known: bool) -> String {
    let hint = if known {
        "Most ports need 2048 MiB."
    } else {
        "Most ports need 2048 MiB: set it up with the port's own launcher."
    };
    match state {
        HeapState::NotSet => format!(
            "NVIDIA shader heap · Not set up yet, the driver uses its own default (512 MiB). {hint}"
        ),
        HeapState::Set(n) if low => {
            format!("NVIDIA shader heap · {} MiB, not what this port asks for. {hint}", n / 1_048_576)
        }
        HeapState::Set(n) => format!("NVIDIA shader heap · {} MiB", n / 1_048_576),
        HeapState::Unavailable => {
            "NVIDIA shader heap · Not available (no NVIDIA driver, or it could not be read)".to_owned()
        }
    }
}

#[test]
fn a_fresh_build_is_told_apart_from_an_unreadable_driver() {
    assert!(shader_heap_note(HeapState::NotSet, true, true).contains("Not set up yet"));
    assert!(shader_heap_note(HeapState::NotSet, true, false).contains("own launcher"));
    assert!(shader_heap_note(HeapState::Set(1024 << 20), true, true).contains("1024 MiB, not"));
    assert!(!shader_heap_note(HeapState::Set(2048 << 20), false, true).contains("need"));
    assert!(shader_heap_note(HeapState::Unavailable, false, true).contains("Not available"));
}

/// The preset for the two choices: `kind` 0 Standard, 1 PortWatch, 2 Custom;
/// `pic` 0 1080p, 1 1440p, 2 4K, 3 none.
fn preset_for(kind: usize, pic: usize) -> Preset {
    match (kind, pic) {
        (2, _) => Preset::Custom,
        (1, 0) => Preset::PortWatchSeriesS,
        (1, _) => Preset::PortWatchSeriesX,
        (_, 0) => Preset::Standard1080,
        (_, 2) => Preset::High4k,
        _ => Preset::High1440,
    }
}

#[test]
fn a_picture_size_never_switches_to_portwatch_by_itself() {
    let standard = [0, 1, 2, 3].map(|pic| preset_for(0, pic));
    assert_eq!(standard, [Preset::Standard1080, Preset::High1440, Preset::High4k, Preset::High1440]);
    assert_eq!(preset_for(1, 2), Preset::PortWatchSeriesX);
    assert_eq!(preset_for(1, 0), Preset::PortWatchSeriesS);
    assert_eq!(preset_for(2, 2), Preset::Custom);
}
