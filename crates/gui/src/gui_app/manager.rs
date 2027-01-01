// SPDX-License-Identifier: GPL-3.0-or-later
//! Profile-wide results, individual reports and comparisons.
use super::*;
use std::collections::BTreeSet;
use crate::results::exe_side;
use virage_model::exe_id;
use virage_model::html::{LETTERS, MAX_GROUPS};
use workspace::{action, heading, small, title};

fn when(s: &str) -> String {
    s.chars().take(16).collect::<String>().replace('T', " ")
}
fn value(v: Option<f64>) -> String {
    v.map_or_else(|| "—".into(), |v| format!("{v:.1}"))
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
fn cell(ui: &mut Ui, w: f32, label: &str, color: Color32, bold: bool) -> egui::Response {
    let font = if bold {
        font_semibold(14.)
    } else {
        font_regular(13.)
    };
    ui.add_sized(
        [w, 30.],
        egui::Label::new(RichText::new(label).color(color).font(font)).truncate(),
    )
    .on_hover_text(label)
}

impl CompanionApp {
    pub(super) fn result_location(&mut self, ui: &mut Ui, p: &Palette) {
        let hint = self.config.effective_results_root().display().to_string();
        let width = (ui.available_width() - 150.).clamp(295., 605.);
        ui.horizontal_wrapped(|ui| {
            if self.picker.edit(
                ui,
                p,
                PathField::Results,
                &mut self.config.results_root,
                &format!("Default: {hint}"),
                width,
            ) {
                self.dirty = true;
            }
            if action(ui, p, "Open folder", true, false)
                && let Err(e) = open_in_explorer(&self.config.effective_results_root())
            {
                self.set_err(e);
            }
            if !self.config.results_root.is_empty() && action(ui, p, "Use defaults", true, false) {
                self.config.results_root.clear();
                self.dirty = true;
                self.start_results_scan();
            }
        });
        small(
            ui,
            p,
            "Leave this empty to save each build’s results in its own mods folder. All builds appear together in Results.",
        );
    }

    pub(super) fn add_external(&mut self, dir: PathBuf) {
        if let Ok(path) = verified_local_path(&dir)
            && path.is_dir()
        {
            if !self.workspace.external.contains(&path) {
                self.workspace.external.push(path);
            }
            self.workspace.filter.clear();
            self.workspace.search.clear();
            self.workspace.matching = false;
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

    fn export(&mut self, dirs: Vec<PathBuf>) {
        if dirs.len() > MAX_GROUPS {
            self.set_err(format!("Choose at most {MAX_GROUPS} results for a report."));
            return;
        }
        self.start_report_for_dirs(dirs);
    }

    // All consumers (including the CSV and HTML writers) take A from the first
    // selected series. The library display order is independent of this order.
    fn set_reference(&mut self, dir: &Path) {
        if let Some(i) = self.results.iter().position(|r| r.selected && r.dir == dir) {
            let r = self.results.remove(i);
            self.results.insert(0, r);
            self.comparison_dirty = true;
        }
    }

    fn select_matches(&mut self, versions: bool) {
        let Some(base) = self.results.iter().find(|r| r.selected) else {
            return;
        };
        let info = &self.workspace.lib.info;
        let a = &info[&base.dir];
        let mut matches = Vec::new();
        for (i, r) in self.results.iter().enumerate() {
            if r.dir == base.dir || !good(base) || !good(r) || !same_route(base, r) {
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
            if base.valid_docs[0].1["native_mode"] != r.valid_docs[0].1["native_mode"] {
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
                "No other reported version has matching settings."
            } else {
                "No other verified result has the same route, game settings and reported upscaler."
            });
            return;
        }
        let reference = base.dir.clone();
        let total = matches.len() + 1;
        for i in matches.into_iter().take(MAX_GROUPS - 1) {
            self.results[i].selected = true;
        }
        self.set_reference(&reference);
        self.workspace.search.clear();
        self.workspace.filter.clear();
        self.workspace.matching = false;
        self.go(Tab::Compare);
        self.set_ok(format!(
            "Selected {} of {total} results. Check any unconfirmed upscalers.",
            total.min(MAX_GROUPS)
        ));
    }

    fn clear_selection(&mut self) {
        for row in &mut self.results {
            row.selected = false;
        }
        self.comparison_dirty = true;
        self.workspace.matching = false;
    }

    pub(super) fn library_screen(&mut self, ui: &mut Ui, p: &Palette) {
        let count = self.results.iter().filter(|r| r.selected).count();
        let busy = self.pending_scan.is_some();
        if self.workspace.rescan && !busy {
            small(ui, p, "Results will refresh when testing finishes.");
        }
        let mut open = None;
        ui.horizontal_wrapped(|ui| {
            title(ui, p, "Results");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if action(
                    ui,
                    p,
                    &if count > 1 {
                        format!("Compare ({count})")
                    } else {
                        "Compare".to_owned()
                    },
                    (2..=MAX_GROUPS).contains(&count),
                    true,
                ) {
                    self.go(Tab::Compare);
                }
                if action(ui, p, "Reports", true, false) {
                    self.go(Tab::Reports);
                }
                if action(
                    ui,
                    p,
                    if busy { "Scanning…" } else { "Refresh" },
                    !busy,
                    false,
                ) {
                    self.start_results_scan();
                }
            });
        });
        ui.add_space(12.);
        let names: BTreeSet<_> = self
            .workspace
            .lib
            .info
            .values()
            .map(|e| e.build.clone())
            .collect();
        ui.horizontal_wrapped(|ui| {
            small(ui, p, "Build");
            let shown = if self.workspace.filter.is_empty() {
                "All builds"
            } else {
                &self.workspace.filter
            };
            egui::ComboBox::from_id_salt("library_build")
                .width(185.)
                .selected_text(shown)
                .truncate()
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut self.workspace.filter, String::new(), "All builds");
                    for name in names {
                        ui.selectable_value(&mut self.workspace.filter, name.clone(), name);
                    }
                });
            ui.add(
                egui::TextEdit::singleline(&mut self.workspace.search)
                    .hint_text("Search build, route, preset…")
                    .desired_width(200.),
            );
            ui.checkbox(&mut self.workspace.valid_only, "Valid only");
            if count > 0 {
                ui.checkbox(&mut self.workspace.matching, "Same route");
            }
            if count > 0 && action(ui, p, &format!("Clear ({count})"), true, false) {
                self.clear_selection();
            }
        });
        let mut folders = self
            .results
            .iter()
            .enumerate()
            .filter_map(|(i, r)| {
                let info = self.workspace.lib.info.get(&r.dir)?;
                if self.workspace.valid_only && !good(r) {
                    return None;
                }
                if !self.workspace.filter.is_empty() && self.workspace.filter != info.build {
                    return None;
                }
                if self.workspace.matching
                    && let Some(base) = self.results.iter().find(|r| r.selected)
                    && base.dir != r.dir
                    && !same_route(base, r)
                {
                    return None;
                }
                let key = self.workspace.search.trim();
                if !key.is_empty()
                    && !format!(
                        "{} {} {} {} {} {}",
                        info.build, info.date, info.test, info.preset, r.name, r.route
                    )
                    .to_lowercase()
                    .contains(&key.to_lowercase())
                {
                    return None;
                }
                Some(i)
            })
            .collect::<Vec<_>>();
        let w = &self.workspace;
        folders.sort_by(|&i, &j| {
            let (a, b) = (&self.results[i], &self.results[j]);
            let (x, y) = (&w.lib.info[&a.dir], &w.lib.info[&b.dir]);
            let order = match w.fsort {
                1 => x.build.cmp(&y.build),
                2 => x.test.cmp(&y.test),
                3 => b
                    .avg_fps
                    .partial_cmp(&a.avg_fps)
                    .unwrap_or(std::cmp::Ordering::Equal),
                4 => b
                    .low_1pct_fps
                    .partial_cmp(&a.low_1pct_fps)
                    .unwrap_or(std::cmp::Ordering::Equal),
                5 => a
                    .p99_ms
                    .partial_cmp(&b.p99_ms)
                    .unwrap_or(std::cmp::Ordering::Equal),
                _ => y.date.cmp(&x.date),
            };
            if w.reversed { order.reverse() } else { order }
        });
        let hidden = count
            - folders
                .iter()
                .filter(|&&i| self.results[i].selected)
                .count();
        let description = if hidden > 0 {
            format!("{hidden} selected outside this filter. Clear the selection to start over.")
        } else if count >= MAX_GROUPS {
            format!("All {MAX_GROUPS} slots are in use. Uncheck a result to replace it.")
        } else {
            format!(
                "{} results · {} {}    /    Click a build for details. Tick two or more to compare.",
                folders.len(),
                self.workspace.lib.roots,
                if self.workspace.lib.roots == 1 {
                    "folder"
                } else {
                    "folders"
                }
            )
        };
        small(ui, p, description);
        ui.add_space(10.);
        if folders.is_empty() {
            empty_state(
                ui,
                p,
                Icon::Chart,
                if busy {
                    "Finding results…"
                } else if self.results.is_empty() {
                    "No results yet"
                } else {
                    "No matches"
                },
                "Results appear here after a test. You can also drop a series folder here.",
            );
            if self.results.is_empty() {
                if action(ui, p, "Go to Test", true, false) {
                    self.go(Tab::Benchmark);
                }
            } else if action(ui, p, "Reset filters", true, false) {
                self.workspace.filter.clear();
                self.workspace.search.clear();
                self.workspace.matching = false;
                self.workspace.valid_only = false;
            }
        } else {
            let width = ui.available_width();
            let compact = width < 810.;
            let minimal = width < 615.;
            let fixed = if minimal {
                267.
            } else if compact {
                408.
            } else {
                519.
            };
            let flex = (width - fixed).max(170.);
            let build = (flex * 0.47).max(94.);
            let test = (flex - build).max(80.);
            let cols = [
                ("Build", build, 1),
                ("When · UTC", 137., 0),
                ("Test", test, 2),
                ("Avg fps", 68., 3),
                ("1% low", 68., 4),
                ("P99 ms", 68., 5),
            ];
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 6.;
                ui.allocate_space(Vec2::new(25., 22.));
                for (name, size, id) in cols {
                    if (minimal && id == 0) || (compact && id == 5) {
                        continue;
                    }
                    let mark = if self.workspace.fsort != id {
                        ""
                    } else if self.workspace.reversed {
                        " ↑"
                    } else {
                        " ↓"
                    };
                    if ui
                        .add_sized(
                            [size, 28.],
                            egui::Button::new(
                                RichText::new(format!("{name}{mark}"))
                                    .font(font_regular(12.))
                                    .color(p.text_secondary),
                            )
                            .frame(false),
                        )
                        .clicked()
                    {
                        self.workspace.reversed =
                            self.workspace.fsort == id && !self.workspace.reversed;
                        self.workspace.fsort = id;
                    }
                }
                small(ui, p, "Checks");
            });
            hairline(ui, p);
            // Size from the space left after filters and any status banner.
            // Keep the two collapsed sections and the selection actions reachable.
            const ROW_HEIGHT: f32 = 40.;
            let gap = ui.spacing().item_spacing.y;
            let sections = 2. * (ui.spacing().interact_size.y + gap);
            let actions = if count > 0 { 36. + gap } else { 0. };
            let table_height = ui.available_height() - 10. - sections - actions;
            egui::ScrollArea::vertical()
                .id_salt("profile_library")
                .auto_shrink([false, true])
                .max_height(table_height.max(3. * ROW_HEIGHT))
                .show_rows(ui, ROW_HEIGHT, folders.len(), |ui, range| {
                    for index in range {
                        let r = &mut self.results[folders[index]];
                        let e = &self.workspace.lib.info[&r.dir];
                        let color = if r.selected { p.accent } else { p.text_primary };
                        let line = ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.;
                            ui.set_min_height(ROW_HEIGHT);
                            ui.scope(|ui| {
                                ui.visuals_mut().widgets.inactive.bg_stroke =
                                    Stroke::new(1.25_f32, p.text_dim);
                                ui.spacing_mut().icon_width = 18.;
                                let available = r.selected || count < MAX_GROUPS;
                                if !available {
                                    ui.disable();
                                }
                                let choice = ui
                                    .add_sized(
                                        [25., 30.],
                                        egui::Checkbox::without_text(&mut r.selected),
                                    )
                                    .on_hover_text("Select for comparison")
                                    .on_disabled_hover_text("Uncheck another result first");
                                choice.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::WidgetType::Checkbox,
                                        available,
                                        r.selected,
                                        format!("Compare {} {}", e.build, when(&e.date)),
                                    )
                                });
                                if choice.changed() {
                                    self.comparison_dirty = true;
                                }
                            });
                            if ui
                                .add_sized(
                                    [build, 32.],
                                    egui::Button::new(
                                        RichText::new(&e.build)
                                            .font(font_semibold(14.))
                                            .color(color),
                                    )
                                    .truncate()
                                    .frame(false),
                                )
                                .on_hover_text(format!("Open details\n{}", r.dir.display()))
                                .clicked()
                            {
                                open = Some(r.dir.clone());
                            }
                            if !minimal {
                                cell(ui, 137., &when(&e.date), p.text_secondary, false);
                            }
                            let test_label = if e.preset.is_empty() {
                                e.test.clone()
                            } else {
                                format!("{} · {}", e.test, e.preset)
                            };
                            cell(ui, test, &test_label, p.text_secondary, false);
                            cell(ui, 68., &value(r.avg_fps), p.text_primary, true);
                            cell(ui, 68., &value(r.low_1pct_fps), p.text_primary, true);
                            if !compact {
                                cell(ui, 68., &value(r.p99_ms), p.text_secondary, false);
                            }
                            let valid = good(r);
                            cell(
                                ui,
                                if minimal { 54. } else { 90. },
                                if valid {
                                    "Valid"
                                } else if r.has_prewarm && r.measured_runs == 0 {
                                    "Warm-up"
                                } else {
                                    "Check"
                                },
                                if valid { p.emerald } else { p.amber },
                                true,
                            )
                            .on_hover_text(format!(
                                "{} / {} valid · {} / {} verified\n{}",
                                r.valid_runs,
                                r.measured_runs,
                                r.verified_runs,
                                r.total_runs,
                                r.seal
                            ));
                        });
                        ui.painter().hline(
                            line.response.rect.x_range(),
                            line.response.rect.bottom() + 2.,
                            Stroke::new(1.0_f32, p.border_subtle),
                        );
                    }
                });
        }
        if let Some(dir) = open {
            self.workspace.detail = Some(dir);
            self.verify_detail_text.clear();
            self.go(Tab::Detail);
        }
        ui.add_space(10.);
        if count > 0 {
            let dirs = self
                .results
                .iter()
                .filter(|r| r.selected)
                .map(|r| r.dir.clone())
                .collect::<Vec<_>>();
            ui.horizontal_wrapped(|ui| {
                if action(
                    ui,
                    p,
                    "Export HTML / PNG",
                    self.pending_report.is_none() && !dirs.is_empty() && dirs.len() <= MAX_GROUPS,
                    false,
                ) {
                    self.export(dirs.clone());
                }
                if action(
                    ui,
                    p,
                    "Verify selected",
                    dirs.len() == 1 && self.pending_verify.is_none(),
                    false,
                ) {
                    self.verify_one(dirs[0].clone());
                }
                if count == 1 && action(ui, p, "Export ZIP", true, false) {
                    self.workspace.share = Some(ShareDialog::new(dirs[0].clone(), false));
                }
                if count == 1 && action(ui, p, "Match settings", true, false) {
                    self.select_matches(false);
                }
                if count == 1 && action(ui, p, "Other versions", true, false) {
                    self.select_matches(true);
                }
                if count == 1 && action(ui, p, "Find same route", true, false) {
                    self.workspace.matching = true;
                    self.workspace.filter.clear();
                    self.workspace.search.clear();
                }
            });
        }
        if !self.results.is_empty() {
            ui.collapsing("Spreadsheet and CSV export", |ui| {
                if self.comparison_dirty {
                    self.cached_comparison = compare_selected_settings(&self.results);
                    self.cached_csv_matrix = build_csv_matrix(&self.results, &self.workspace.lib);
                    self.comparison_dirty = false;
                }
                self.ui_results_csv_matrix(ui, p);
            });
        }
        ui.collapsing("Add external results",|ui|{
            let width=(ui.available_width()-125.).clamp(260.,540.);
            ui.horizontal_wrapped(|ui|{
                self.picker.edit(ui,p,PathField::External,&mut self.external_folder_input,"Choose a folder or drop it on the app",width);
                if action(ui,p,"Add folder",!self.external_folder_input.trim().is_empty(),false){
                    self.add_external(PathBuf::from(self.external_folder_input.trim()));self.start_results_scan();
                }
            });
            small(ui,p,"These additional folders stay in this session. Configured builds are always included.");
        });
        if !self.verify_detail_text.is_empty() {
            self.verification_box(ui, p);
        }
    }

    fn verification_box(&self, ui: &mut Ui, p: &Palette) {
        ui.colored_label(
            if self.verify_detail_ok == Some(true) {
                p.emerald
            } else {
                p.rose
            },
            &self.verify_detail_title,
        );
        egui::ScrollArea::vertical()
            .id_salt("manager_verification")
            .max_height(190.)
            .show(ui, |ui| {
                ui.monospace(&self.verify_detail_text);
            });
    }

    pub(super) fn reports_screen(&mut self, ui: &mut Ui, p: &Palette) {
        let gone = self.workspace.trash;
        ui.horizontal_wrapped(|ui| {
            title(
                ui,
                p,
                if gone {
                    "Deleted reports"
                } else {
                    "Saved reports"
                },
            );
            if action(ui, p, "Back to results", true, false) {
                self.go(Tab::Results);
            }
            if action(
                ui,
                p,
                if gone {
                    "Saved reports"
                } else {
                    "Deleted reports"
                },
                true,
                false,
            ) {
                self.workspace.trash = !gone;
            }
            if action(ui, p, "Refresh", self.pending_scan.is_none(), false) {
                self.start_results_scan();
            }
        });
        small(
            ui,
            p,
            "HTML reports and comparisons. Deleting a report keeps its original measurements and screenshots.",
        );
        ui.add_space(18.);
        let mut requested = None;
        let mut purge = false;
        let mut view = None;
        let mut total = 0;
        for (i, report) in self
            .workspace
            .lib
            .reports
            .iter()
            .enumerate()
            .filter(|(_, r)| r.removed == gone)
        {
            total += 1;
            ui.push_id(i, |ui| {
                hairline(ui, p);
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - if gone { 259. } else { 190. }).max(160.);
                    ui.allocate_ui_with_layout(
                        Vec2::new(w, 46.),
                        egui::Layout::top_down(egui::Align::Min),
                        |ui| {
                            ui.set_min_width(w);
                            ui.spacing_mut().item_spacing.y = 2.;
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&report.title).font(font_semibold(14.)),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&report.title);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(report.path.display().to_string())
                                        .color(p.text_secondary)
                                        .size(12.),
                                )
                                .truncate(),
                            )
                            .on_hover_text(report.path.display().to_string());
                        },
                    );
                    if !gone && action(ui, p, "Open", true, false) {
                        view = Some(report.path.clone());
                    }
                    if action(
                        ui,
                        p,
                        if gone { "Restore" } else { "Delete" },
                        self.pending_report.is_none()
                            && !self.queue_running
                            && !self.runner.as_ref().is_some_and(SeriesRunner::is_running),
                        false,
                    ) {
                        requested = Some(report.clone());
                    }
                    if gone
                        && action(
                            ui,
                            p,
                            "Delete forever",
                            self.pending_report.is_none(),
                            false,
                        )
                    {
                        requested = Some(report.clone());
                        purge = true;
                    }
                });
            });
        }
        if total == 0 {
            empty_state(
                ui,
                p,
                Icon::Report,
                if gone {
                    "No deleted reports"
                } else {
                    "No saved reports yet"
                },
                "Export a result or comparison to create a report.",
            );
        }
        if let Some(path) = view
            && let Err(e) = open_file_default(&path)
        {
            self.set_err(e);
        }
        if let Some(item) = requested {
            self.workspace.confirm = Some(item);
            self.workspace.permanent = purge;
        }
    }

    pub(super) fn report_dialog(&mut self, ctx: &egui::Context, p: &Palette) {
        let Some(report) = self.workspace.confirm.clone() else {
            return;
        };
        let purge = report.removed && self.workspace.permanent;
        let restore = report.removed && !purge;
        let mut yes = false;
        let mut cancel = false;
        let modal=egui::Modal::new(egui::Id::new("one_report")).show(ctx,|ui|{
            ui.set_width(420.);
            heading(ui,p,if purge{"Permanently delete this report?"}else if restore{"Restore this report?"}else{"Delete this report?"});
            ui.label(&report.title);
            small(ui,p,report.path.display().to_string());
            ui.add_space(8.);
            ui.label(if purge{"This HTML report cannot be recovered. The source measurements will remain."}else if restore{"Restore the original HTML file. A newer report will never be overwritten."}else{"Only this HTML file will move to Deleted reports. Measurements, screenshots and other reports stay in place."});
            ui.add_space(10.);
            ui.horizontal(|ui|{
                cancel=action(ui,p,"Cancel",true,false);
                yes=if restore{action(ui,p,"Restore",true,true)}else{danger_button(ui,p,if purge{"Delete forever"}else{"Delete report"},Some(Icon::Trash),true,true,36.)};
            });
        });
        if cancel || yes || modal.should_close() {
            self.workspace.confirm = None;
        }
        if yes {
            match report.change(purge) {
                Ok(()) => {
                    if self.last_report_path.as_ref() == Some(&report.path) {
                        self.last_report_path = None;
                    }
                    self.set_ok(if purge {
                        "Deleted one HTML report."
                    } else if restore {
                        "Report restored."
                    } else {
                        "Report moved to Deleted reports. You can restore it there."
                    });
                    self.start_results_scan();
                }
                Err(e) => self.set_err(e),
            }
        }
    }
}

use library::Entry;
use serde_json::Value;

fn series_color(p: &Palette, i: usize) -> Color32 {
    let colors: [u32; MAX_GROUPS] = if p.dark {
        [
            0x429af6, 0xff842f, 0x71d4a0, 0xffca4e, 0xd990f7, 0xf87489, 0x6ededf, 0xb0aaf6,
            0xb1de5e, 0xff9fbe, 0x81b6dd, 0xffad6b, 0x72ea75, 0xede381, 0xcca5e2, 0xff6a53,
            0x51c4ad, 0xa78dfc, 0x9eaec2, 0xe6bc8e,
        ]
    } else {
        [
            0x1467bb, 0xb44900, 0x147544, 0x8c5800, 0x8548a0, 0xa32349, 0x006877, 0x4941a7,
            0x537900, 0xb13c72, 0x266589, 0x9a470b, 0x357619, 0x756500, 0x863e89, 0xbc311b,
            0x00715f, 0x6241bb, 0x455b70, 0x815129,
        ]
    };
    let v = colors[i % colors.len()];
    Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

fn comparison_name(entries: &[&Entry], i: usize) -> String {
    let entry = entries[i];
    if entries
        .iter()
        .filter(|e| e.build == entry.build)
        .nth(1)
        .is_some()
    {
        format!(
            "{} · {} · {}",
            char::from(LETTERS[i]),
            when(&entry.date),
            entry.build
        )
    } else {
        entry.build.clone()
    }
}

fn metric(row: &SeriesRow, key: &str) -> Option<f64> {
    let v: Vec<_> = row
        .valid_docs
        .iter()
        .filter_map(|(_, d)| d.get(key)?.as_f64())
        .collect();
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}
fn resolution(row: &SeriesRow) -> String {
    let dim = |path: &str| {
        row.valid_docs
            .first()
            .and_then(|(_, doc)| {
                let d = doc.pointer(path)?.as_array()?;
                Some(format!("{}×{}", d.first()?.as_u64()?, d.get(1)?.as_u64()?))
            })
            .unwrap_or_else(|| "—".into())
    };
    format!(
        "{} → {}",
        dim("/settings/start/applied/render"),
        dim("/settings/start/applied/output")
    )
}

/// Ordering and visible chart lines never change the exported selection or baseline.
#[derive(Default)]
pub(super) struct ComparisonView {
    dirs: Vec<PathBuf>,
    lines: BTreeSet<usize>,
    sort: usize,
}

impl ComparisonView {
    fn sync(&mut self, rows: &[&SeriesRow]) {
        if self.dirs.iter().ne(rows.iter().map(|r| &r.dir)) {
            self.dirs = rows.iter().map(|r| r.dir.clone()).collect();
            self.lines = (0..rows.len().min(4)).collect();
        }
    }

    fn table(
        &mut self,
        ui: &mut Ui,
        p: &Palette,
        rows: &[&SeriesRow],
        entries: &[&Entry],
        same: bool,
    ) {
        let resolutions: Vec<_> = rows.iter().map(|r| resolution(r)).collect();
        let common = resolutions.iter().all(|s| s == &resolutions[0])
            && entries.iter().all(|e| e.upscaler == entries[0].upscaler);
        if common {
            small(
                ui,
                p,
                format!(
                    "Render → output   {}     ·     Upscaler   {}",
                    resolutions[0], entries[0].upscaler
                ),
            );
        }
        let metrics: Vec<_> = rows
            .iter()
            .map(|r| {
                [
                    r.avg_fps,
                    r.low_1pct_fps,
                    r.p99_ms,
                    metric(r, "hitches_50ms"),
                    metric(r, "stutter_pct"),
                ]
            })
            .collect();
        let labels = [
            "Original",
            "Average fps",
            "1% low",
            "P99 ms",
            ">50 ms / run",
            "Stutter %",
        ];
        ui.horizontal_wrapped(|ui| {
            ui.label("Sort by");
            egui::ComboBox::from_id_salt("comparison_sort")
                .width(110.)
                .selected_text(labels[self.sort])
                .show_ui(ui, |ui| {
                    for (i, label) in labels.iter().enumerate() {
                        ui.selectable_value(&mut self.sort, i, *label);
                    }
                });
            if same {
                if ui.button("A only").clicked() {
                    self.lines = BTreeSet::from([0]);
                }
                if ui.button("All curves").clicked() {
                    self.lines = (0..rows.len()).collect();
                }
                small(ui, p, format!("{} / {} curves   ·   Click a letter to toggle its line. Export includes all builds.", self.lines.len(),rows.len()));
            }
        });
        let mut order: Vec<_> = (0..rows.len()).collect();
        if self.sort > 0 {
            let col = self.sort - 1;
            order.sort_by(|&a, &b| match (metrics[a][col], metrics[b][col]) {
                (Some(a), Some(b)) if col < 2 => b.total_cmp(&a),
                (Some(a), Some(b)) => a.total_cmp(&b),
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (Some(_), None) => std::cmp::Ordering::Less,
                _ => std::cmp::Ordering::Equal,
            });
        }
        let width = ui.available_width();
        let narrow = width < 760.;
        let widths = [80., 80., 80., 98., 78.];
        let count = if narrow { 2 } else { widths.len() };
        let show_date = width >= 980.;
        let date_width = if show_date { 138. } else { 0. };
        let build_w = (width
            - date_width
            - widths[..count].iter().sum::<f32>()
            - 46.
            - 86.
            - 6. * (count + 3) as f32)
            .max(85.);
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(6., 2.);
            ui.horizontal(|ui| {
                cell(ui, 40., "ID", p.text_dim, false);
                cell(ui, build_w, "Build", p.text_secondary, false);
                if show_date {
                    cell(ui, 132., "Date", p.text_secondary, false);
                }
                for i in 0..count {
                    cell(
                        ui,
                        widths[i],
                        if i == 0 { "Avg fps" } else { labels[i + 1] },
                        p.text_secondary,
                        false,
                    );
                }
                cell(ui, 86., "FPS vs A", p.text_secondary, false);
            });
            for i in order {
                let e = entries[i];
                let r = rows[i];
                let letter = char::from(LETTERS[i]);
                let color = series_color(p, i);
                let settings = format!("{}   ·   {}", resolutions[i], e.upscaler);
                let delta = match (metrics[0][0], metrics[i][0]) {
                    _ if i == 0 => "Baseline".into(),
                    (Some(a), Some(b)) if a > 0. && same_route(rows[0], r) => {
                        format!("{:+.1}%", 100. * (b - a) / a)
                    }
                    _ => "—".into(),
                };
                let start = ui.cursor().min;
                ui.painter().hline(
                    start.x..=start.x + width,
                    start.y,
                    Stroke::new(1.0_f32, p.border_subtle),
                );
                ui.push_id(&r.dir, |ui| {
                    ui.horizontal(|ui| {
                        if same {
                            let active = self.lines.contains(&i);
                            let name = RichText::new(letter.to_string())
                                .font(font_bold(14.))
                                .color(if active { p.bg_surface } else { color });
                            let button = egui::Button::new(name)
                                .fill(if active { color } else { p.bg_surface })
                                .stroke(Stroke::new(1.0_f32, color));
                            if ui
                                .add_sized([40., 25.], button)
                                .on_hover_text(format!("Toggle curve {letter} · {}", e.build))
                                .clicked()
                            {
                                if !active {
                                    self.lines.insert(i);
                                } else if self.lines.len() > 1 {
                                    self.lines.remove(&i);
                                }
                            }
                        } else {
                            cell(ui, 40., &letter.to_string(), color, true);
                        }
                        ui.add_sized(
                            [build_w, 30.],
                            egui::Label::new(
                                RichText::new(comparison_name(entries, i))
                                    .font(font_semibold(14.))
                                    .color(p.text_primary),
                            )
                            .truncate()
                            .halign(egui::Align::Min),
                        )
                        .on_hover_text(format!(
                            "{}   ·   {}\n{}   ·   {}\n{}\n{}",
                            e.build,
                            when(&e.date),
                            e.test,
                            e.preset,
                            settings,
                            r.dir.display()
                        ));
                        if show_date {
                            cell(ui, 132., &when(&e.date), p.text_secondary, false);
                        }
                        for (k, &w) in widths.iter().enumerate().take(count) {
                            let v = metrics[i][k];
                            let resp = cell(ui, w, &value(v), p.text_primary, true);
                            if i > 0
                                && same_route(rows[0], r)
                                && let (Some(a), Some(b)) = (metrics[0][k], v)
                                && a > 0.
                            {
                                resp.on_hover_text(format!(
                                    "{letter} vs A   {:+.1}%",
                                    100. * (b - a) / a
                                ));
                            }
                        }
                        cell(
                            ui,
                            86.,
                            &delta,
                            if i == 0 { color } else { p.text_primary },
                            true,
                        );
                    });
                    if narrow || !common {
                        ui.horizontal_wrapped(|ui| {
                            ui.add_space(40.);
                            if !common {
                                small(ui, p, &settings);
                            }
                            if narrow {
                                let [_, _, p99, hitches, stutter] = metrics[i];
                                small(
                                    ui,
                                    p,
                                    format!(
                                        "P99 {} ms   ·   >50 ms/run {}   ·   Stutter {}%",
                                        value(p99),
                                        value(hitches),
                                        value(stutter)
                                    ),
                                );
                            }
                        });
                    }
                });
            }
        });
    }
}

// A moving cursor can enter last frame's tooltip. Keep sampling underneath
// that layer, but never through an open dialog or outside a scrolling pane.
fn plot_pointer(ui: &Ui, resp: &egui::Response) -> Option<Pos2> {
    let pos = ui.ctx().pointer_hover_pos()?;
    let layer = ui.ctx().layer_id_at(pos)?;
    (ui.is_enabled()
        && resp.interact_rect.contains(pos)
        && (resp.hovered() || layer.order == egui::Order::Tooltip))
        .then_some(pos)
}

fn chart(ui: &mut Ui, p: &Palette, entries: &[(usize, &Entry)], fps: bool) {
    if entries.iter().all(|(_, e)| e.history.is_empty()) {
        small(ui, p, "Frame data unavailable for this selection.");
        return;
    }
    ui.add_space(16.);
    heading(
        ui,
        p,
        if fps {
            "Frame rate along the route"
        } else {
            "Frame time along the route"
        },
    );
    small(
        ui,
        p,
        if fps {
            "First valid measurement per build · Average fps over short intervals · Hover to inspect"
        } else {
            "First valid measurement · Hover for elapsed time, fps and peak frame time"
        },
    );
    if !fps {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(series_color(p, 0), "● Up to 16.7 ms");
            ui.colored_label(p.amber, "● Over 16.7 ms");
            ui.colored_label(p.rose, "● Peak over 50 ms");
        });
    }
    let (outer, resp) =
        ui.allocate_exact_size(Vec2::new(ui.available_width(), 210.), Sense::hover());
    let rect = Rect::from_min_max(
        outer.min + Vec2::new(37., 12.),
        outer.max - Vec2::new(12., 22.),
    );
    let painter = ui.painter();
    let get = |v: f32| if fps { 1000. / v.max(0.01) } else { v };
    let mut samples = entries
        .iter()
        .flat_map(|(_, e)| e.history.iter().map(|(_, v, _)| get(*v)))
        .collect::<Vec<_>>();
    samples.sort_by(f32::total_cmp);
    let ymax = if fps {
        (samples[samples.len() - 1] / 40.).ceil().max(2.) * 40.
    } else {
        (samples[samples.len() * 98 / 100] / 10.).ceil().max(3.) * 10. + 10.
    };
    let point = |x: f32, y: f32| {
        Pos2::new(
            rect.left() + rect.width() * x,
            rect.bottom() - rect.height() * (y / ymax).clamp(0., 1.),
        )
    };
    for n in 0..=4 {
        let frac = n as f32 / 4.;
        let pos = point(frac, ymax * frac);
        painter.hline(rect.x_range(), pos.y, Stroke::new(1.0_f32, p.border_subtle));
        painter.vline(pos.x, rect.y_range(), Stroke::new(1.0_f32, p.border_subtle));
        painter.text(
            Pos2::new(rect.left() - 6., pos.y),
            egui::Align2::RIGHT_CENTER,
            format!("{:.0}", frac * ymax),
            font_regular(11.),
            p.text_dim,
        );
        painter.text(
            Pos2::new(pos.x, rect.bottom() + 6.),
            egui::Align2::CENTER_TOP,
            format!("{}%", 25 * n),
            font_regular(11.),
            p.text_dim,
        );
    }
    let hover = plot_pointer(ui, &resp)
        .filter(|pos| rect.contains(*pos))
        .map(|mouse| ((mouse.x - rect.left()) / rect.width().max(1.)).clamp(0., 1.));
    if let Some(f) = hover {
        painter.vline(point(f, 0.).x, rect.y_range(), Stroke::new(1.0_f32, p.text_dim));
    }
    let mut readings = Vec::new();
    for &(i, e) in entries {
        let Some(&(end_s, _, _)) = e.history.last() else {
            continue;
        };
        let duration = end_s.max(0.001);
        let mut last = None;
        let mut start = 0.;
        let mut inspected = false;
        for &(t, v, peak) in &e.history {
            let frac = t / duration;
            let pos = point(frac, get(v));
            let ink = if fps {
                series_color(p, i)
            } else if v > 50. {
                p.rose
            } else if v > 16.7 {
                p.amber
            } else {
                series_color(p, 0)
            };
            if !fps {
                let spike = point(frac, peak);
                painter.line_segment(
                    [pos, spike],
                    Stroke::new(
                        1.0_f32,
                        if peak > 50. {
                            p.rose
                        } else {
                            ink.gamma_multiply(0.4)
                        },
                    ),
                );
                if peak > 50. {
                    painter.circle_filled(spike, 2.7, p.rose);
                }
            }
            painter.line_segment(
                [last.unwrap_or(point(0., get(v))), pos],
                Stroke::new(1.8_f32, ink),
            );
            if let Some(f) = hover
                && !inspected
                && frac >= f
            {
                inspected = true;
                painter.circle_filled(point(f, get(v)), 4., ink);
                let name = if entries.len() > 4 {
                    char::from(LETTERS[i]).to_string()
                } else if fps {
                    format!("{} · {}", char::from(LETTERS[i]), e.build)
                } else {
                    e.build.clone()
                };
                readings.push((
                    ink,
                    format!(
                        "{name} · {start:.2}–{t:.2} s · {:.1} fps · {v:.2} ms · {peak:.1} ms peak",
                        1000. / v
                    ),
                ));
            }
            last = Some(pos);
            start = t;
        }
    }
    if let Some(f) = hover {
        egui::Tooltip::for_widget(&resp).at_pointer().show(|ui| {
            ui.strong(format!("{:.1}% of measured time", f * 100.));
            for (color, text) in readings {
                ui.colored_label(color, text);
            }
        });
    }
}

fn scene_bars(ui: &mut Ui, p: &Palette, groups: &[Vec<&SeriesRow>]) {
    let max = groups
        .iter()
        .flatten()
        .filter_map(|r| r.avg_fps)
        .fold(1_f64, f64::max);
    let Some(first) = groups.first() else { return };
    ui.add_space(18.);
    heading(ui, p, "Scenes");
    small(ui, p, "Average fps · The vertical mark shows the 1% low.");
    for scene in first {
        let name = scene.route.replace(['-', '_'], " ");
        ui.horizontal(|ui| {
            cell(
                ui,
                (ui.available_width() * 0.26).min(225.),
                &name,
                p.text_secondary,
                false,
            );
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                for (i, group) in groups.iter().enumerate() {
                    if let Some(r) = group
                        .iter()
                        .find(|r| same_route(scene, r) || r.dir == scene.dir)
                        && let Some(avg) = r.avg_fps
                    {
                        let (rect, resp) = ui.allocate_exact_size(
                            Vec2::new(ui.available_width(), 17.),
                            Sense::hover(),
                        );
                        let scale = (rect.width() - if groups.len() >= 4 { 76. } else { 49. })
                            .max(0.)
                            / (max as f32);
                        let bar = Rect::from_min_size(
                            rect.min + Vec2::new(0., 2.),
                            Vec2::new(avg as f32 * scale, 13.),
                        );
                        ui.painter().rect_filled(
                            bar,
                            3,
                            if groups.len() == 1 {
                                p.emerald
                            } else {
                                series_color(p, i)
                            },
                        );
                        if plot_pointer(ui, &resp).is_some() {
                            egui::Tooltip::for_widget(&resp).at_pointer().show(|ui| {
                                ui.strong(format!("{} · {}", char::from(LETTERS[i]), name));
                                ui.label(format!(
                                    "{avg:.1} fps average · {} fps 1% low · {} ms P99",
                                    value(r.low_1pct_fps),
                                    value(r.p99_ms)
                                ));
                            });
                        }
                        if let Some(low) = r.low_1pct_fps {
                            ui.painter().vline(
                                bar.left() + low.min(avg) as f32 * scale,
                                bar.y_range(),
                                Stroke::new(2.0_f32, p.bg_surface),
                            );
                        }
                        ui.painter().text(
                            bar.right_center() + Vec2::new(6., 0.),
                            egui::Align2::LEFT_CENTER,
                            if groups.len() >= 4 {
                                format!("{} · {avg:.1}", char::from(LETTERS[i]))
                            } else {
                                format!("{avg:.1}")
                            },
                            font_semibold(12.),
                            p.text_primary,
                        );
                    }
                }
            });
        });
    }
}
fn hardware(ui: &mut Ui, p: &Palette, d: &Value) {
    ui.add_space(18.);
    heading(ui, p, "Hardware");
    if let Some(values) = d["gpu_sensors"]["summary"].as_object() {
        small(ui, p, "GPU · Mean / peak of this run");
        for (key, unit) in [
            ("temperature_c", "°C"),
            ("graphics_mhz", "MHz core"),
            ("memory_mhz", "MHz memory"),
            ("power_w", "W"),
        ] {
            if let Some(v) = values.get(key) {
                ui.label(format!(
                    "{} / {} {unit}",
                    value(v["mean"].as_f64()),
                    value(v["max"].as_f64())
                ));
            }
        }
        let gpu = &d["gpu_sensors"];
        ui.colored_label(
            if gpu["non_default_limit"] == true {
                p.amber
            } else {
                p.text_secondary
            },
            format!(
                "Power limit / default   {} / {} W",
                value(gpu["power_limit_w"].as_f64()),
                value(gpu["default_power_limit_w"].as_f64())
            ),
        );
    } else {
        small(ui, p, "GPU sensors · Not available");
    }
    let Some(t) = d.get("telemetry") else { return };
    let cols = t["columns"].as_array();
    let data = t["series"].as_array();
    let fields = [
        ("vram_mb", "Video memory"),
        ("shared_vram_mb", "Shared memory"),
        ("process_ram_mb", "Process RAM"),
        ("commit_mb", "Commit"),
    ];
    let mut traces = Vec::new();
    for (id, (key, name)) in fields.into_iter().enumerate() {
        if let Some(k) = cols.and_then(|cols| cols.iter().position(|v| v == key))
            && let Some(data) = data
        {
            // Null samples must leave a gap rather than shifting later readings.
            let vs = data
                .iter()
                .map(|a| a.get(k)?.as_f64().map(|v| v as f32))
                .collect::<Vec<_>>();
            if vs.iter().any(Option::is_some) {
                traces.push((name, series_color(p, [0, 4, 2, 1][id]), vs));
            }
        }
    }
    let n = if ui.available_width() > 660. { 4 } else { 2 };
    for chunk in traces.chunks(n) {
        ui.columns(chunk.len(), |cols| {
            for ((name, ink, vs), ui) in chunk.iter().zip(cols) {
                let peak = vs.iter().flatten().copied().fold(0.0_f32, f32::max);
                let low = vs.iter().flatten().copied().fold(peak, f32::min);
                ui.colored_label(*ink, *name);
                ui.label(
                    RichText::new(format!("{:.2} GiB peak", peak / 1024.)).font(font_semibold(15.)),
                );
                let (rect, resp) =
                    ui.allocate_exact_size(Vec2::new(ui.available_width(), 44.), Sense::hover());
                let span = vs.len().saturating_sub(1).max(1) as f32;
                let x = |k: usize| rect.left() + k as f32 / span * rect.width();
                let point = |k, v: f32| {
                    Pos2::new(
                        x(k),
                        rect.bottom()
                            - 3.
                            - (v - low) / (peak - low).max(1.) * (rect.height() - 6.),
                    )
                };
                let mut last = None;
                for (k, v) in vs.iter().enumerate() {
                    let pos = v.map(|v| point(k, v));
                    if let Some(cur) = pos {
                        if let Some(prev) = last {
                            ui.painter()
                                .line_segment([prev, cur], Stroke::new(1.8_f32, *ink));
                        } else {
                            ui.painter().circle_filled(cur, 2., *ink);
                        }
                    }
                    last = pos;
                }
                if let Some(mouse) = plot_pointer(ui, &resp) {
                    let f = ((mouse.x - rect.left()) / rect.width().max(1.)).clamp(0., 1.);
                    let k = ((f * span).round() as usize).min(vs.len() - 1);
                    ui.painter()
                        .vline(x(k), rect.y_range(), Stroke::new(1.0_f32, p.text_dim));
                    let value = if let Some(v) = vs[k] {
                        ui.painter().circle_filled(point(k, v), 4., *ink);
                        format!("{:.2} GiB", v / 1024.)
                    } else {
                        "No sample".into()
                    };
                    egui::Tooltip::for_widget(&resp).at_pointer().show(|ui| {
                        ui.strong(format!("{name} · {value}"));
                        ui.label(format!("Sample {} of {}", k + 1, vs.len()));
                    });
                }
            }
        });
    }
    let text = |key| d.pointer(key).and_then(|v| v.as_str()).unwrap_or("Unknown");
    small(
        ui,
        p,
        format!(
            "{}    ·    {}",
            text("/system/gpus/0/name"),
            text("/system/cpu")
        ),
    );
}
fn summary_metric(ui: &mut Ui, p: &Palette, label: &str, val: String) {
    ui.vertical(|ui| {
        small(ui, p, label);
        ui.label(
            RichText::new(val)
                .font(font_bold(23.))
                .color(p.text_primary),
        );
    });
}

impl CompanionApp {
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
    pub(super) fn share_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dialog) = self.workspace.share.take() else {
            return;
        };
        let mut close = false;
        let mut saved = None;
        egui::Modal::new(egui::Id::new("share_zip")).show(ctx,|ui|{
            ui.set_width((ctx.content_rect().width()-90.).clamp(240.,500.));
            ui.heading("Share a verified series");
            ui.label("The ZIP includes a new offline report and filtered copies of the measurements. Your originals stay in place.");
            if ui.checkbox(&mut dialog.images,"Include screenshots").changed() {
                dialog=ShareDialog::new(dialog.dir.clone(),dialog.images);
            }
            if dialog.images{ui.label("Check the images for personal details before sharing. Pixels are not redacted.");}
            if let Some(rx)=&dialog.pending {
                match rx.try_recv(){
                    Ok(preview)=>{dialog.ready=Some(preview);dialog.pending=None;},
                    Err(std::sync::mpsc::TryRecvError::Disconnected)=>{dialog.ready=Some(Err("Export worker stopped.".into()));dialog.pending=None;},
                    Err(std::sync::mpsc::TryRecvError::Empty)=>{ui.spinner();ui.label("Preparing and verifying the ZIP…");ctx.request_repaint_after(std::time::Duration::from_millis(100));}
                }
            }
            if let Some(ready)=&dialog.ready{
                match ready {
                    Err(e)=>{ui.label(e);}
                    Ok(preview)=>{
                        ui.strong(format!("{} files · {:.2} MiB compressed",preview.files.len(),preview.bytes as f64/1048576.));
                        egui::ScrollArea::vertical().max_height(ctx.content_rect().height()*0.32).show(ui,|ui|{
                            for (name,size) in &preview.files{ui.label(format!("{name}    ·    {size} bytes"));}
                        });
                        if ui.button("Save ZIP…").clicked() && let Some(path)=rfd::FileDialog::new().set_title("Save a new ZIP").add_filter("ZIP archive",&["zip"]).set_file_name("VIrage-series.zip").save_file(){
                            match preview.save(&path) {
                                Ok(())=>{saved=Some(path); close=true;},
                                Err(e)=>{dialog.error=format!("{e} · Choose a new file name.");}
                            }
                        }
                    }
                }
            }
            if !dialog.error.is_empty(){ui.label(&dialog.error);}
            if ui.button("Cancel").clicked() || ctx.input(|i|i.key_pressed(egui::Key::Escape)){close=true;}
        });
        if !close {
            self.workspace.share = Some(dialog);
        }
        if let Some(path) = saved {
            self.set_ok(format!("Verified ZIP saved to {}", path.display()));
        }
    }
    pub(super) fn detail_screen(&mut self, ui: &mut Ui, p: &Palette) {
        let Some(index) = self
            .results
            .iter()
            .position(|r| Some(&r.dir) == self.workspace.detail.as_ref())
        else {
            small(ui, p, "This result is no longer available.");
            if action(ui, p, "Back to results", true, false) {
                self.go(Tab::Results);
            }
            return;
        };
        let dir = self.results[index].dir.clone();
        let mut open = false;
        ui.horizontal_wrapped(|ui| {
            if action(ui, p, "‹   Results", true, false) {
                self.go(Tab::Results);
            }
            if action(
                ui,
                p,
                "Compare with…",
                self.results[index].valid_runs > 0,
                false,
            ) {
                self.clear_selection();
                self.results[index].selected = true;
                self.workspace.matching = true;
                self.workspace.filter.clear();
                self.workspace.search.clear();
                self.go(Tab::Results);
            }
            if action(ui, p, "Open folder", true, false)
                && let Err(e) = open_in_explorer(&dir)
            {
                self.set_err(e);
            }
            if action(ui, p, "Verify", self.pending_verify.is_none(), false) {
                self.verify_one(dir.clone());
            }
            if action(
                ui,
                p,
                "Export HTML / PNG",
                self.pending_report.is_none(),
                false,
            ) {
                self.export(vec![dir.clone()]);
            }
            if action(ui, p, "Export ZIP", true, false) {
                self.workspace.share = Some(ShareDialog::new(dir.clone(), false));
            }
            if let Some(report) = self
                .workspace
                .lib
                .reports
                .iter()
                .find(|r| !r.removed && r.path == dir.join("report.html"))
                && action(ui, p, "Delete report", self.pending_report.is_none(), false)
            {
                self.workspace.permanent = false;
                self.workspace.confirm = Some(report.clone());
            }
            open = action(ui, p, "Reports", true, false);
        });
        if open {
            self.go(Tab::Reports);
        }
        let r = &self.results[index];
        let e = &self.workspace.lib.info[&dir];
        ui.add_space(10.);
        title(ui, p, &e.build);
        small(
            ui,
            p,
            format!(
                "{} UTC · {} · {} · {}",
                when(&e.date),
                e.test,
                e.preset,
                resolution(r)
            ),
        );
        ui.add_space(14.);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 34.;
            ui.vertical(|ui| {
                ui.label(
                    RichText::new(value(r.avg_fps))
                        .font(font_bold(57.))
                        .color(p.text_primary),
                );
                ui.colored_label(
                    if good(r) { p.emerald } else { p.amber },
                    if good(r) {
                        "Average fps · Valid"
                    } else if r.measured_runs == 0 {
                        "Warm-up only · No measured runs"
                    } else {
                        "Average fps · Check run"
                    },
                );
            });
            if let Some(cap) = r
                .valid_docs
                .iter()
                .find_map(|(_, d)| virage_model::report::suspected_cap(d))
            {
                ui.colored_label(p.amber, format!("Possible {cap} fps limit"));
            }
            summary_metric(ui, p, "1% low fps", value(r.low_1pct_fps));
            summary_metric(ui, p, "P99 ms", value(r.p99_ms));
            summary_metric(
                ui,
                p,
                "Hitches > 50 ms / run",
                value(metric(r, "hitches_50ms")),
            );
            summary_metric(ui, p, "Stutter %", value(metric(r, "stutter_pct")));
        });
        small(
            ui,
            p,
            format!(
                "{} / {} valid · {} · Upscaler reported by port: {}",
                r.valid_runs, r.measured_runs, r.seal, e.upscaler
            ),
        );
        let side = exe_side(r);
        let exe = exe_id::check(std::slice::from_ref(&side));
        let line = ui
            .scope(|ui| small(ui, p, format!("Port .exe file: {}", exe.texts[0])))
            .response;
        if !side.full().is_empty() {
            line.on_hover_text(format!("SHA-256 {}", side.full()));
        }
        for warning in &exe.warnings {
            ui.colored_label(p.amber, warning);
        }
        if !self.verify_detail_text.is_empty()
            && self.verify_detail_title == dir.display().to_string()
        {
            self.verification_box(ui, p);
        }
        if !r.valid_docs.is_empty() {
            chart(ui, p, &[(0, e)], false);
            scene_bars(ui, p, &[self.siblings(r)]);
            hardware(ui, p, &r.valid_docs[0].1);
        }
        ui.add_space(18.);
        for (name, ptr) in [
            ("Runs", ""),
            ("All numbers", "/measurement"),
            ("Settings in effect", "/settings/start"),
            ("Checks", "/settings/compliance"),
            ("PC and versions", "/system"),
        ] {
            hairline(ui, p);
            ui.collapsing(name, |ui| {
                if ptr == "/settings/compliance" {
                    ui.label(format!(
                        "Verified {} of {} files · Story intro: {}",
                        r.verified_runs, r.total_runs, r.story_intro
                    ));
                    for issue in &r.series_problems {
                        ui.colored_label(p.amber, issue);
                    }
                }
                for (file, d) in &r.valid_docs {
                    if ptr.is_empty() {
                        ui.label(format!(
                            "{file} · {:.1} fps · {:.2} ms P99",
                            d["avg_fps"].as_f64().unwrap_or_default(),
                            d["p99_ms"].as_f64().unwrap_or_default()
                        ));
                    } else if ptr == "/measurement" {
                        ui.label(file);
                        for (k, v) in d
                            .as_object()
                            .into_iter()
                            .flatten()
                            .filter(|(_, v)| v.is_number())
                        {
                            ui.monospace(format!("{k}  {v}"));
                        }
                    } else if let Some(obj) = d.pointer(ptr) {
                        ui.monospace(serde_json::to_string_pretty(obj).unwrap_or_default());
                    }
                }
            });
        }
        hairline(ui, p);
    }

    pub(super) fn compare_screen(&mut self, ui: &mut Ui, p: &Palette) {
        let mut remove = None;
        let mut add = None;
        let mut selected = self.results.iter().filter(|r| r.selected).count();
        if selected > MAX_GROUPS {
            small(
                ui,
                p,
                format!("Choose up to {MAX_GROUPS} results in Results."),
            );
            if action(ui, p, "Change selection", true, false) {
                self.go(Tab::Results);
            }
            return;
        }
        let dense = selected >= 4;
        if !dense {
            ui.horizontal_wrapped(|ui| {
                for (k, (i, r)) in self
                    .results
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| r.selected)
                    .enumerate()
                {
                    let e = &self.workspace.lib.info[&r.dir];
                    let text = format!(
                        "● {}   {}   {}    ×",
                        char::from(LETTERS[k]),
                        e.build,
                        when(&e.date)
                    );
                    if ui
                        .add(
                            egui::Button::new(
                                RichText::new(text)
                                    .font(font_semibold(13.5))
                                    .color(series_color(p, k)),
                            )
                            .min_size(Vec2::new(120., 40.))
                            .corner_radius(10),
                        )
                        .on_hover_text("Remove from comparison")
                        .clicked()
                    {
                        remove = Some(i);
                    }
                }
                if selected < MAX_GROUPS {
                    egui::ComboBox::from_id_salt("comparison_add")
                        .width(176.)
                        .selected_text("+    Add a result")
                        .show_ui(ui, |ui| {
                            for (i, r) in
                                self.results.iter().enumerate().filter(|(_, r)| !r.selected)
                            {
                                let e = &self.workspace.lib.info[&r.dir];
                                if ui
                                    .selectable_label(
                                        false,
                                        format!(
                                            "{}    {}    {}    {}",
                                            e.build,
                                            when(&e.date),
                                            e.test,
                                            e.preset
                                        ),
                                    )
                                    .clicked()
                                {
                                    add = Some(i);
                                }
                            }
                        });
                }
            });
        }
        if let Some(i) = remove {
            self.results[i].selected = false;
            self.comparison_dirty = true;
            selected -= 1;
        }
        if let Some(i) = add {
            self.results[i].selected = true;
            self.comparison_dirty = true;
            selected += 1;
        }
        if selected < 2 {
            ui.add_space(26.);
            title(ui, p, "Choose two results to compare");
            small(
                ui,
                p,
                "Select the same route and picture settings for each build. Use the table to filter all saved results.",
            );
            if action(ui, p, "Choose in Results", true, true) {
                self.go(Tab::Results);
            }
            return;
        }
        let mut next = None;
        ui.horizontal_wrapped(|ui| {
            ui.label("Baseline A");
            let info = &self.workspace.lib.info;
            let mut selected_rows = self.results.iter().filter(|r| r.selected);
            if let Some(first) = selected_rows.next() {
                egui::ComboBox::from_id_salt("comparison_reference")
                    .width(ui.available_width().clamp(150., 320.))
                    .truncate()
                    .selected_text(&info[&first.dir].build)
                    .show_ui(ui, |ui| {
                        for (i, r) in self.results.iter().filter(|r| r.selected).enumerate() {
                            let e = &info[&r.dir];
                            if ui
                                .selectable_label(
                                    i == 0,
                                    format!(
                                        "{}   {}   {}",
                                        char::from(LETTERS[i]),
                                        e.build,
                                        when(&e.date)
                                    ),
                                )
                                .clicked()
                            {
                                next = Some(r.dir.clone());
                            }
                        }
                    });
            }
        });
        if let Some(dir) = next {
            self.set_reference(&dir);
        }
        let dirs = self
            .results
            .iter()
            .filter(|r| r.selected)
            .map(|r| r.dir.clone())
            .collect::<Vec<_>>();
        ui.horizontal_wrapped(|ui| {
            if action(
                ui,
                p,
                if dense {
                    "Add / remove results"
                } else {
                    "Change selection"
                },
                true,
                false,
            ) {
                self.go(Tab::Results);
            }
            if action(
                ui,
                p,
                "Export HTML / PNG",
                self.pending_report.is_none() && selected <= MAX_GROUPS,
                false,
            ) {
                self.export(dirs);
            }
            if action(ui, p, "Clear", true, false) {
                self.clear_selection();
            }
        });
        if self.comparison_dirty {
            self.cached_comparison = compare_selected_settings(&self.results);
            self.cached_csv_matrix = build_csv_matrix(&self.results, &self.workspace.lib);
            self.comparison_dirty = false;
        }
        let Some(cmp) = self.cached_comparison.as_ref() else {
            return;
        };
        let rows: Vec<_> = self.results.iter().filter(|r| r.selected).collect();
        let entries: Vec<_> = rows
            .iter()
            .map(|r| &self.workspace.lib.info[&r.dir])
            .collect();
        let technologies = entries.iter().map(|e| &e.upscaler).collect::<BTreeSet<_>>();
        let uncertainty = entries
            .iter()
            .any(|e| e.upscaler.contains("Unknown") || e.upscaler.is_empty());
        let variation =
            technologies.len() > 1 || entries.iter().any(|e| e.upscaler.contains(" / "));
        let matched = cmp.verdict == settings::FAIR_MATCH
            && cmp.warnings.is_empty()
            && !variation
            && rows.iter().all(|r| good(r) && same_route(rows[0], r));
        ui.add_space(19.);
        let verdict = if !matched {
            "Check the comparison".into()
        } else if rows.len() == 2
            && let (Some(a), Some(b)) = (rows[0].avg_fps, rows[1].avg_fps)
            && a > 0.
        {
            format!(
                "{}  {:+.1}% average fps",
                comparison_name(&entries, 1),
                100. * (b - a) / a
            )
        } else {
            format!("{} results on the same route", rows.len())
        };
        ui.label(
            RichText::new(verdict)
                .font(font_bold(32.))
                .color(p.text_primary),
        );
        small(
            ui,
            p,
            format!(
                "Compared with {} · {}. Averages describe these runs only.",
                comparison_name(&entries, 0),
                entries[0].test
            ),
        );
        ui.add_space(14.);
        let same = rows.iter().all(|r| same_route(rows[0], r));
        let view = &mut self.workspace.comparison;
        view.sync(&rows);
        if rows.len() >= 4 {
            view.table(ui, p, &rows, &entries, same);
        } else {
            let width = ((ui.available_width() - 198.) / rows.len() as f32).max(166.);
            egui::ScrollArea::horizontal()
                .id_salt("summary_scores")
                .show(ui, |ui| {
                    for (i, label) in [
                        "Build",
                        "Render → output",
                        "Port upscaler",
                        "Average fps",
                        "1% low fps",
                        "P99 ms",
                        "Hitches > 50 ms / run",
                        "Stutter %",
                    ]
                    .iter()
                    .enumerate()
                    {
                        ui.horizontal(|ui| {
                            cell(ui, 152., label, p.text_secondary, false);
                            for (k, (r, e)) in rows.iter().zip(&entries).enumerate() {
                                let number = |x: &SeriesRow| match i {
                                    3 => x.avg_fps,
                                    4 => x.low_1pct_fps,
                                    5 => x.p99_ms,
                                    6 => metric(x, "hitches_50ms"),
                                    _ => metric(x, "stutter_pct"),
                                };
                                let mut text = match i {
                                    0 => comparison_name(&entries, k),
                                    1 => resolution(r),
                                    2 => e.upscaler.clone(),
                                    _ => value(number(r)),
                                };
                                if i >= 3
                                    && k > 0
                                    && same_route(rows[0], r)
                                    && let (Some(a), Some(b)) = (number(rows[0]), number(r))
                                    && a > 0.
                                {
                                    text.push_str(&format!("     {:+.1}%", 100. * (b - a) / a));
                                }
                                cell(
                                    ui,
                                    width,
                                    &text,
                                    if i == 0 {
                                        series_color(p, k)
                                    } else {
                                        p.text_primary
                                    },
                                    true,
                                );
                            }
                        });
                        hairline(ui, p);
                    }
                });
        }
        ui.add_space(12.);
        if rows.len() < 4 {
            heading(ui, p, "Settings");
        }
        ui.colored_label(
            if matched { p.emerald } else { p.amber },
            match cmp.verdict.as_str() {
                settings::FAIR_MATCH => "Game settings match",
                settings::MISMATCH => "Game settings differ",
                _ => "Game settings could not be verified",
            },
        );
        if !rows.iter().all(|r| good(r)) {
            ui.colored_label(
                p.amber,
                "At least one result has missing or invalid measurements. Review its checks.",
            );
        }
        if variation {
            ui.colored_label(p.amber,"The ports report different upscaler settings. Check the picture quality before comparing fps.");
        }
        if uncertainty {
            ui.colored_label(p.amber,"Active upscaler not confirmed by every port. Loaded DLLs alone cannot identify it.");
        }
        for warning in &cmp.warnings {
            ui.colored_label(p.amber, warning);
        }
        for note in &cmp.notes {
            small(ui, p, note);
        }
        for d in cmp.differences.iter().take(5) {
            ui.label(format!("{}    {}", d.setting, d.values.join(" / ")));
        }
        ui.add_space(12.);
        if same {
            let curves = view
                .lines
                .iter()
                .map(|&i| (i, entries[i]))
                .collect::<Vec<_>>();
            if rows.len() >= 4 {
                ui.add_space(12.);
                ui.horizontal_wrapped(|ui| {
                    for &(i, e) in &curves {
                        let label = if curves.len() <= 4 {
                            format!("{}  {}", char::from(LETTERS[i]), e.build)
                        } else {
                            char::from(LETTERS[i]).to_string()
                        };
                        ui.colored_label(series_color(p, i), label)
                            .on_hover_text(&e.build);
                    }
                });
            }
            chart(ui, p, &curves, true);
            ui.collapsing("Compare metric bars", |ui| {
                for (idx, label) in [
                    "Average fps · Higher is better",
                    "1% low fps · Higher is better",
                    "P99 ms · Lower is better",
                    "Stutter % · Lower is better",
                ]
                .iter()
                .enumerate()
                {
                    heading(ui, p, label);
                    let values = rows
                        .iter()
                        .map(|r| match idx {
                            0 => r.avg_fps,
                            1 => r.low_1pct_fps,
                            2 => r.p99_ms,
                            _ => metric(r, "stutter_pct"),
                        })
                        .collect::<Vec<_>>();
                    let max = values.iter().flatten().copied().fold(0.01_f64, f64::max);
                    for (i, v) in values.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let name = format!("{} · {}", char::from(LETTERS[i]), entries[i].build);
                            cell(
                                ui,
                                (ui.available_width() * 0.38).min(320.),
                                &name,
                                p.text_primary,
                                false,
                            );
                            let (area, _) = ui.allocate_exact_size(
                                Vec2::new((ui.available_width() - 100.).max(20.), 13.),
                                Sense::hover(),
                            );
                            if let Some(v) = v {
                                ui.painter().rect_filled(
                                    Rect::from_min_size(
                                        area.min,
                                        Vec2::new(
                                            area.width() * (*v / max).clamp(0., 1.) as f32,
                                            area.height(),
                                        ),
                                    ),
                                    3,
                                    series_color(p, i),
                                );
                            }
                            cell(ui, 76., &value(*v), p.text_secondary, true);
                        });
                    }
                }
            });
            scene_bars(
                ui,
                p,
                &rows.iter().map(|r| self.siblings(r)).collect::<Vec<_>>(),
            );
        }
        ui.add_space(18.);
        ui.collapsing("All numbers, settings and CSV export", |ui| {
            self.ui_matrix_details(ui, p)
        });
    }
}

pub(super) struct ShareDialog {
    dir: PathBuf,
    images: bool,
    pending: Option<std::sync::mpsc::Receiver<Result<crate::share::Preview, String>>>,
    ready: Option<Result<crate::share::Preview, String>>,
    error: String,
}
impl ShareDialog {
    fn new(dir: PathBuf, images: bool) -> Self {
        let (tx, rx) = std::sync::mpsc::channel();
        let source = dir.clone();
        std::thread::spawn(move || {
            let _ = tx.send(crate::share::prepare(&source, images).map_err(|e| e.to_string()));
        });
        Self {
            dir,
            images,
            pending: Some(rx),
            ready: None,
            error: String::new(),
        }
    }
}
