// SPDX-License-Identifier: GPL-3.0-or-later
//! All filesystem discovery runs on a worker. A saved report and its source
//! measurements have deliberately separate lifetimes.
use super::*;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;

#[derive(Default)]
pub(super) struct Library {
    pub rows: Vec<SeriesRow>,
    pub info: BTreeMap<PathBuf, Entry>,
    pub reports: Vec<Saved>,
}

#[derive(Default)]
pub(super) struct Entry {
    pub build: String,
    /// Name of the build in Test, without the reported version.
    pub profile: String,
    pub port: String,
    pub version: String,
    pub date: String,
    pub test: String,
    pub preset: String,
    pub upscaler: String,
    pub history: Vec<(f32, f32)>,
    pub example: String,
}

pub(super) fn clean(path: &Path) -> PathBuf {
    let path = std::path::absolute(path).unwrap_or_else(|_| path.to_owned());
    let resolved = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    if let Some(stripped) = resolved.to_str().and_then(|s| s.strip_prefix(r"\\?\"))
        && !stripped.starts_with(r"UNC\")
    {
        return PathBuf::from(stripped);
    }
    path
}

fn root_map(cfg: &GuiConfig, added: &[PathBuf]) -> BTreeMap<PathBuf, Vec<String>> {
    let mut m: BTreeMap<PathBuf, Vec<String>> = BTreeMap::new();
    let mut add = |p: PathBuf, name: &str| {
        if let Ok(local) = verified_local_path(&p)
            && local.is_dir()
        {
            let path = clean(&local);
            if verified_local_path(&path).is_err() {
                return;
            }
            let names = m.entry(path).or_default();
            if !name.is_empty() && !names.iter().any(|n| n == name) {
                names.push(name.to_string());
            }
        }
    };
    add(cfg.effective_results_root(), "");
    for profile in &cfg.profiles {
        if profile.mods_dir.trim().is_empty() {
            continue;
        }
        for base in ["VIrage", "BenchFlight"] {
            add(
                Path::new(profile.mods_dir.trim())
                    .join(base)
                    .join("results"),
                &profile.name,
            );
        }
    }
    for p in added {
        add(p.clone(), "");
    }
    m
}

fn item_text(doc: &serde_json::Value, pointer: &str) -> String {
    doc.pointer(pointer)
        .and_then(|v| v.as_str())
        .unwrap_or_default()
        .trim()
        .to_owned()
}

fn entry(row: &SeriesRow, names: &[String], cfg: &GuiConfig) -> Entry {
    let mut e = Entry::default();
    let folder = if row.name.starts_with("pass_") {
        row.dir.parent().unwrap_or(&row.dir)
    } else {
        &row.dir
    };
    let label = folder.file_name().unwrap_or_default().to_string_lossy();
    let profile = cfg
        .profiles
        .iter()
        .filter(|p| label.contains(&format!("_{}_", CompanionApp::sanitize_slug(&p.name))))
        .max_by_key(|p| p.name.len());
    e.build = profile.map(|p| p.name.clone()).unwrap_or_else(|| {
        if names.len() == 1 {
            names[0].clone()
        } else {
            String::new()
        }
    });
    e.profile = e.build.clone();
    if let Some((file, doc)) = row.valid_docs.first() {
        let port = item_text(doc, "/port_settings/port");
        let version = item_text(doc, "/port_settings/version");
        if e.build.is_empty() && !port.is_empty() {
            e.build = format!("{port} {version}").trim().to_string();
        }
        e.port = port;
        e.version = version;
        if !e.version.is_empty() && !e.build.contains(&e.version) {
            e.build.push_str(&format!(" · {}", e.version));
        }
        e.date = item_text(doc, "/run/started_utc");
        e.preset = item_text(doc, "/config/preset");
        let mut settings = BTreeSet::new();
        for (_, v) in &row.valid_docs {
            let s = item_text(v, "/port_settings/settings/upscaler");
            let mode = item_text(v, "/port_settings/settings/upscaler_mode");
            settings.insert(if s.is_empty() {
                "Unknown".to_owned()
            } else {
                format!("{s} {mode}").trim().to_owned()
            });
        }
        e.upscaler = settings.into_iter().collect::<Vec<_>>().join(" / ");
        e.example = file.rsplit('/').next().unwrap_or_default().into();
        if Path::new(&e.example).components().count() == 1
            && virage_model::folder::run_number(&e.example).is_some()
        {
            let csv = row.dir.join(&e.example).with_extension("csv");
            if let Ok(raw) = fs::read_to_string(csv)
                && let Ok(frames) = virage_model::verify::parse_csv(&raw)
            {
                let stride = frames.len().div_ceil(480).max(1);
                for chunk in frames.chunks(stride) {
                    let mut sum = 0.0f32;
                    let mut count = 0;
                    let mut peak = 0.0f32;
                    for f in chunk.iter().filter(|f| f.live && f.dt_ms > 0.0) {
                        sum += f.dt_ms as f32;
                        count += 1;
                        peak = peak.max(f.dt_ms as f32);
                    }
                    if count > 0 {
                        e.history.push((sum / count as f32, peak));
                    }
                }
            }
        }
    }
    if e.upscaler.is_empty() {
        e.upscaler = "Unknown".to_owned();
    }
    if e.build.is_empty() {
        e.build = label.to_string();
    }
    if e.date.is_empty() {
        e.date = if label.as_bytes().get(10) == Some(&b'T') && label.get(..19).is_some() {
            format!("{}{}", &label[..11], label[11..19].replace('-', ":"))
        } else {
            "—".to_string()
        };
    }
    e.test = row.route.replace(['_', '-'], " ");
    e
}

fn regular(path: &Path) -> bool {
    use std::os::windows::fs::MetadataExt;
    path.symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.file_attributes() & 0x400 == 0)
}

#[derive(Clone, Debug)]
pub(super) struct Saved {
    pub path: PathBuf,
    pub title: String,
    pub removed: bool,
    modified: SystemTime,
    length: u64,
}

const TRASH: &str = ".virage-removed-";
fn html_name(name: &str) -> bool {
    name == "report.html"
        || (name.starts_with("ab_report_") && name.ends_with(".html") && name.is_ascii())
}

fn original_name(name: &str) -> Option<&str> {
    if html_name(name) {
        return Some(name);
    }
    let (ticks, original) = name.strip_prefix(TRASH)?.split_once('_')?;
    (ticks.parse::<u128>().is_ok() && html_name(original)).then_some(original)
}

impl Saved {
    pub fn from_path(path: PathBuf, title: &str) -> Option<Self> {
        let name = path.file_name()?.to_str()?;
        let original = original_name(name)?;
        if !regular(&path) {
            return None;
        }
        let mut buf = [0u8; 512];
        let n = fs::File::open(&path).ok()?.read(&mut buf).ok()?;
        if !String::from_utf8_lossy(&buf[..n]).contains("VIrage offline report") {
            return None;
        }
        let meta = path.metadata().ok()?;
        Some(Self {
            removed: name != original,
            title: if original == "report.html" {
                title.to_owned()
            } else {
                original.to_owned()
            },
            path,
            modified: meta.modified().ok()?,
            length: meta.len(),
        })
    }

    /// Move only a recognised single VIrage HTML within its own directory.
    /// No overwriting an existing file on restore and no recursive removal.
    pub fn change(&self, permanent: bool) -> Result<(), String> {
        let src = verified_local_path(&self.path)?;
        let actual = Self::from_path(src.clone(), "")
            .ok_or("Report is no longer available. Refresh Results.")?;
        if actual.length != self.length || actual.modified != self.modified || clean(&src) != src {
            return Err("The report changed. Refresh Results before trying again.".into());
        }
        let name = src
            .file_name()
            .and_then(|s| s.to_str())
            .and_then(original_name)
            .ok_or("Unrecognised report")?;
        if permanent {
            if !self.removed {
                return Err("Delete a report before removing it permanently.".into());
            }
            return fs::remove_file(&src).map_err(|e| format!("Could not delete report. {e}"));
        }
        let target = if self.removed {
            src.with_file_name(name)
        } else {
            let id = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            src.with_file_name(format!("{TRASH}{id}_{name}"))
        };
        // A hard link is an atomic create-if-absent. Never replace a newer report.
        fs::hard_link(&src,&target).map_err(|e|format!("Could not move report. The target must be free on a drive supporting hard links. {e}"))?;
        fs::remove_file(&src).map_err(|e| format!("Both copies were kept. {e}"))
    }
}

pub(super) fn discover(cfg: &GuiConfig, extra: &[PathBuf]) -> Library {
    let roots = root_map(cfg, extra);
    let mut lib = Library {
        ..Library::default()
    };
    let mut places = BTreeMap::new();
    for (root, names) in &roots {
        places
            .entry(root.clone())
            .or_insert_with(|| "Comparison".to_string());
        for mut row in scan_results_dir(root) {
            row.dir = clean(&row.dir);
            if !row.dir.starts_with(root) || lib.info.contains_key(&row.dir) {
                continue;
            }
            let info = entry(&row, names, cfg);
            let name = format!("{} · {} · {}", info.build, info.test, info.date);
            places.insert(row.dir.clone(), name.clone());
            if row.name.starts_with("pass_")
                && let Some(parent) = row.dir.parent()
            {
                places
                    .entry(parent.to_path_buf())
                    .or_insert_with(|| format!("{} · Track · {}", info.build, info.date));
            }
            lib.info.insert(row.dir.clone(), info);
            lib.rows.push(row);
        }
    }
    for (folder, title) in places {
        for f in fs::read_dir(folder).into_iter().flatten().flatten() {
            if let Some(report) = Saved::from_path(f.path(), &title) {
                lib.reports.push(report);
            }
        }
    }
    lib.rows.sort_by(|a, b| {
        lib.info[&b.dir]
            .date
            .cmp(&lib.info[&a.dir].date)
            .then(a.dir.cmp(&b.dir))
    });
    lib.reports.sort_by_key(|r| std::cmp::Reverse(r.modified));
    lib
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::tests::write_series_fixture;
    pub(crate) struct Temp(pub(crate) PathBuf);
    impl Temp {
        pub(crate) fn new(tag: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "virage-library-{tag}-{}-{}",
                std::process::id(),
                SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            fs::create_dir(&path).unwrap();
            Self(clean(&path))
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn library_combines_all_builds_shared_custom_legacy_and_external_without_duplicates() {
        let root = Temp::new("scan");
        let port = |name: &str| PortProfile {
            name: name.into(),
            mods_dir: root.0.join(name).display().to_string(),
            ..Default::default()
        };
        let custom = root.0.join("custom");
        let external = root.0.join("external");
        let cfg = GuiConfig {
            profiles: vec![port("Build One"), port("Build Two"), port("Build One")],
            results_root: custom.display().to_string(),
            ..Default::default()
        };
        let dirs = [
            root.0.join("Build One/VIrage/results/a"),
            root.0.join("Build Two/BenchFlight/results/b"),
            custom.join("2026_Build_Two_route/pass_01_test"),
            external.clone(),
        ];
        for dir in &dirs {
            fs::create_dir_all(dir).unwrap();
            write_series_fixture(dir, 60.);
        }
        let mut lib = discover(&cfg, &[external, dirs[0].clone()]);
        assert_eq!(lib.rows.len(), 4);
        for dir in &dirs {
            assert!(lib.info.contains_key(dir));
            assert!(!lib.info[dir].history.is_empty());
        }
        assert_eq!(lib.info[&dirs[0]].build, "Build One");
        assert_eq!(lib.info[&dirs[1]].build, "Build Two");
        assert_eq!(lib.info[&dirs[2]].build, "Build Two");
        for row in &mut lib.rows {
            assert!(row.all_passed);
            row.selected = true;
        }
        assert!(compare_selected_settings(&lib.rows).is_some());
    }

    #[test]
    fn deletion_is_individual_reversible_and_never_replaces_newer_report() {
        let root = Temp::new("reports");
        let cfg = GuiConfig {
            results_root: root.0.display().to_string(),
            ..Default::default()
        };
        let a = root.0.join("a");
        let b = root.0.join("b");
        for dir in [&a, &b] {
            fs::create_dir_all(dir).unwrap();
            write_series_fixture(dir, 60.);
        }
        let html = a.join("report.html");
        let other = root.0.join("ab_report_test.html");
        generate_report_for_folders(std::slice::from_ref(&a), &html).unwrap();
        generate_report_for_folders(&[a.clone(), b], &other).unwrap();
        let data = fs::read(&html).unwrap();
        let preserved = fs::read(&other).unwrap();
        let raw = fs::read(a.join("run_01.json")).unwrap();
        fs::write(a.join("shot.png"), b"keep").unwrap();
        let lib = discover(&cfg, &[]);
        assert_eq!(lib.reports.len(), 2);
        let report = lib.reports.iter().find(|r| r.path == html).unwrap();
        assert!(report.change(true).is_err());
        report.change(false).unwrap();
        assert!(!html.exists());
        let rescan = discover(&cfg, &[]);
        assert_eq!(rescan.rows.len(), 2);
        let removed = rescan.reports.iter().find(|r| r.removed).unwrap();
        fs::write(&html, b"newer file").unwrap();
        assert!(removed.change(false).is_err());
        assert_eq!(fs::read(&html).unwrap(), b"newer file");
        fs::remove_file(&html).unwrap();
        removed.change(false).unwrap();
        assert_eq!(fs::read(&html).unwrap(), data);
        Saved::from_path(html.clone(), "")
            .unwrap()
            .change(false)
            .unwrap();
        discover(&cfg, &[])
            .reports
            .iter()
            .find(|r| r.removed)
            .unwrap()
            .change(true)
            .unwrap();
        assert!(!html.exists());
        assert_eq!(fs::read(&other).unwrap(), preserved);
        assert_eq!(fs::read(a.join("run_01.json")).unwrap(), raw);
        assert_eq!(fs::read(a.join("shot.png")).unwrap(), b"keep");
        assert_eq!(discover(&cfg, &[]).reports.len(), 1);
    }
    #[test]
    fn ignores_unrelated_and_replaced_reports() {
        let root = Temp::new("unknown");
        let path = root.0.join("report.html");
        fs::write(&path, "an unrelated file").unwrap();
        assert!(Saved::from_path(path.clone(), "").is_none());
        let foreign = root.0.join("customer.html");
        fs::write(&foreign, "VIrage offline report").unwrap();
        assert!(Saved::from_path(foreign, "").is_none());
        fs::write(&path, "VIrage offline report").unwrap();
        let item = Saved::from_path(path.clone(), "").unwrap();
        fs::write(&path, "VIrage offline report regenerated").unwrap();
        assert!(item.change(false).is_err());
        assert!(path.exists());
    }
}

#[cfg(test)]
mod interaction {
    use super::*;
    use crate::tests::write_series_fixture;

    fn render(
        ctx: &egui::Context,
        app: &mut CompanionApp,
        width: f32,
        events: Vec<egui::Event>,
    ) -> Vec<(String, Pos2)> {
        render_at_size(ctx, app, Vec2::new(width, 765.), events)
    }

    fn render_at_size(
        ctx: &egui::Context,
        app: &mut CompanionApp,
        size: Vec2,
        events: Vec<egui::Event>,
    ) -> Vec<(String, Pos2)> {
        let mut elements = vec![];
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events,
            ..Default::default()
        };
        let output = ctx.run(input, |ctx| {
            app.poll_background_tasks();
            app.draw_workspace(ctx, &Palette::for_mode(app.config.dark_mode));
        });
        for item in output.shapes {
            if let egui::Shape::Text(t) = item.shape {
                let pos = t.pos + 0.5 * t.galley.size();
                if item.clip_rect.contains(pos) {
                    elements.push((t.galley.text().trim().to_string(), pos));
                }
            }
        }
        elements
    }

    fn click(ctx: &egui::Context, app: &mut CompanionApp, width: f32, label: &str) {
        render(ctx, app, width, vec![]);
        let elements = render(ctx, app, width, vec![]);
        let pos = elements
            .iter()
            .find(|(s, _)| s == label)
            .unwrap_or_else(|| panic!("{label} was not available: {elements:?}"))
            .1;
        click_at(ctx, app, width, pos);
    }

    fn click_at(ctx: &egui::Context, app: &mut CompanionApp, width: f32, pos: Pos2) {
        render(ctx, app, width, vec![egui::Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            render(
                ctx,
                app,
                width,
                vec![egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: Default::default(),
                }],
            );
        }
    }

    fn build_library(
        ctx: &egui::Context,
        root: &super::tests::Temp,
        count: usize,
    ) -> CompanionApp {
        install_system_fonts(ctx, &system_root_dir()).unwrap();
        let mut app = CompanionApp::load_workspace(ctx, root.0.join("config.json")).unwrap();
        app.pending_scan = None;
        let mut profiles = vec![];
        for i in 0..count {
            let mods = root.0.join(format!("Build {i:02}"));
            let dir = mods.join("VIrage/results/test");
            fs::create_dir_all(&dir).unwrap();
            write_series_fixture(&dir, 50. + i as f64);
            profiles.push(PortProfile {
                name: format!("Build {i:02}"),
                mods_dir: mods.display().to_string(),
                ..Default::default()
            });
        }
        let mut lib = discover(
            &GuiConfig {
                profiles,
                ..Default::default()
            },
            &[],
        );
        app.results = std::mem::take(&mut lib.rows);
        app.workspace.lib = lib;
        app
    }

    #[test]
    fn the_mouse_wheel_scrolls_a_page_and_the_bar_stays() {
        let root = super::tests::Temp::new("scroll");
        let ctx = egui::Context::default();
        let mut app = build_library(&ctx, &root, 18);
        app.results[0].selected = true;
        app.tab = Tab::Results;
        let size = Vec2::new(1366., 700.);
        let y = |parts: &[(String, Pos2)], s: &str| parts.iter().find(|x| x.0 == s).map(|x| x.1.y);
        render_at_size(&ctx, &mut app, size, vec![]);
        let before = render_at_size(&ctx, &mut app, size, vec![]);
        for _ in 0..40 {
            render_at_size(
                &ctx,
                &mut app,
                size,
                vec![
                    egui::Event::PointerMoved(Pos2::new(700., 350.)),
                    egui::Event::MouseWheel {
                        unit: egui::MouseWheelUnit::Line,
                        delta: Vec2::new(0., -1.),
                        modifiers: Default::default(),
                    },
                ],
            );
        }
        let after = render_at_size(&ctx, &mut app, size, vec![]);
        assert!(y(&before, "Saved reports").is_some() && y(&after, "Saved reports").is_none());
        assert!(y(&before, "Build 17").is_none() && y(&after, "Build 17").is_some());
        assert_eq!(y(&before, "1 selected"), y(&after, "1 selected"));
        assert!(y(&after, "1 selected").is_some());
    }

    #[test]
    fn results_keep_the_visible_rows_when_the_workspace_is_centered() {
        let root = super::tests::Temp::new("wide_results");
        let ctx = egui::Context::default();
        let mut app = build_library(&ctx, &root, 11);
        app.tab = Tab::Results;
        let builds = app
            .workspace
            .lib
            .info
            .values()
            .map(|entry| entry.build.clone())
            .collect::<Vec<_>>();
        assert_eq!(builds.len(), 11);
        for (width, height) in [
            (1600., 900.),
            (1920., 1080.),
            (2560., 1440.),
            (1920., 600.),
            (1920., 900.),
        ] {
            let size = Vec2::new(width, height);
            render_at_size(&ctx, &mut app, size, vec![]);
            let parts = render_at_size(&ctx, &mut app, size, vec![]);
            let visible = parts.iter().filter(|(s, _)| builds.contains(s)).map(|(s, _)| s)
                .collect::<BTreeSet<_>>()
                .len();
            if height >= 900. {
                assert_eq!(visible, 11, "results at {size:?}");
            } else {
                assert!((4..11).contains(&visible), "visible rows: {visible}");
            }
            assert!(parts.iter().any(|(s, _)| s == "Saved reports"));
        }
    }

    #[test]
    fn twenty_builds_keep_their_ids_and_csv_columns_when_charts_are_filtered() {
        let root = super::tests::Temp::new("compare");
        let ctx = egui::Context::default();
        let mut app = build_library(&ctx, &root, 20);
        assert_eq!(app.results.len(), 20);
        for r in &mut app.results {
            r.selected = true;
        }
        app.comparison_dirty = true;
        app.tab = Tab::Compare;
        let has =
            |parts: &[(String, Pos2)], label: &str| parts.iter().any(|(s, _)| s.contains(label));
        render(&ctx, &mut app, 1366., vec![]);
        let parts = render(&ctx, &mut app, 1366., vec![]);
        assert!(has(&parts, "Build 19 is the fastest"));
        let shown = |app: &CompanionApp| app.workspace.comparison.shown();
        assert_eq!(shown(&app), 3, "three colours for 20 results");
        click(&ctx, &mut app, 1366., "Average fps");
        let parts = render(&ctx, &mut app, 1366., vec![]);
        let row = parts.iter().find(|(s, _)| s == "Build 19").expect("fastest first").1;
        click_at(&ctx, &mut app, 1366., Pos2::new(row.x - 60., row.y));
        assert_eq!(shown(&app), 3, "a fourth colour replaces the third");
        assert!(app.workspace.comparison.has(&app.results[19].dir));
        assert!(app.results.iter().all(|r| r.selected));
        let csv = app.cached_csv_matrix.as_ref().unwrap();
        assert_eq!(csv.headers.len(), 20);
        assert!(csv.headers[0].starts_with("A: Build 00"));
        assert!(csv.headers[19].starts_with("T: Build 19"));
        assert!(csv.rows.iter().all(|r| r.cells.len() == 20));
        let dir = app.results[1].dir.clone();
        app.set_reference(&dir);
        render(&ctx, &mut app, 1366., vec![]);
        assert!(app.cached_csv_matrix.as_ref().unwrap().headers[0].starts_with("A: Build 01"));
    }

    #[test]
    fn click_navigation_build_selection_comparison_and_cancel_deletion() {
        let base = std::env::temp_dir().join(format!(
            "virage-ui-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&base).unwrap();
        let base = clean(&base);
        let mut profiles = vec![];
        for name in ["Alpha", "Beta"] {
            let mods = base.join(name);
            let dir = mods.join("VIrage/results/test");
            fs::create_dir_all(&dir).unwrap();
            write_series_fixture(&dir, 60.);
            profiles.push(PortProfile {
                name: name.into(),
                mods_dir: mods.display().to_string(),
                ..Default::default()
            });
        }
        let html = base.join("Alpha/VIrage/results/test/report.html");
        fs::write(&html, "VIrage offline report").unwrap();
        let cfg_path = base.join("config.json");
        let ctx = egui::Context::default();
        install_system_fonts(&ctx, &system_root_dir()).unwrap();
        for (width, dark) in [(720., false), (1366., true)] {
            let cfg = GuiConfig {
                profiles: profiles.clone(),
                dark_mode: dark,
                ..Default::default()
            };
            cfg.save(&cfg_path).unwrap();
            let mut app = CompanionApp::load_workspace(&ctx, cfg_path.clone()).unwrap();
            let wait = |app: &mut CompanionApp| {
                for _ in 0..500 {
                    app.poll_background_tasks();
                    if app.pending_scan.is_none() {
                        return;
                    }
                    thread::sleep(Duration::from_millis(10));
                }
                panic!("results scan timed out");
            };
            wait(&mut app);
            assert_eq!(app.results.len(), 2);
            click(&ctx, &mut app, width, "Beta");
            assert_eq!(app.workspace.builds.len(), 2);
            if width > 990. {
                click(&ctx, &mut app, width, "Results");
            } else {
                app.go(Tab::Results);
            }
            wait(&mut app);
            click(&ctx, &mut app, width, "Alpha");
            assert_eq!(app.tab, Tab::Detail);
            click(&ctx, &mut app, width, "Compare");
            // The sidebar has the same word: the page button selects this result.
            if app.tab == Tab::Compare {
                app.results[0].selected = true;
                app.go(Tab::Results);
            }
            wait(&mut app);
            assert_eq!(app.tab, Tab::Results);
            assert_eq!(app.results.iter().filter(|r| r.selected).count(), 1);
            let missing = if app.results[0].selected { 1 } else { 0 };
            let name = app.workspace.lib.info[&app.results[missing].dir].build.clone();
            render(&ctx, &mut app, width, vec![]);
            let rows = render(&ctx, &mut app, width, vec![]);
            let pos = rows.iter().find(|(s, _)| *s == name).expect("other row").1;
            let left = if width > 990. { 208. + 46. } else { 68. + 20. };
            click_at(&ctx, &mut app, width, Pos2::new(left + 25., pos.y));
            assert_eq!(app.results.iter().filter(|r| r.selected).count(), 2);
            click(&ctx, &mut app, width, "Compare 2");
            assert_eq!(app.tab, Tab::Compare);
            app.go(Tab::Results);
            wait(&mut app);
            assert_eq!(app.results.iter().filter(|r| r.selected).count(), 2);
            click(&ctx, &mut app, width, "Saved reports");
            wait(&mut app);
            assert_eq!(app.tab, Tab::Reports);
            click(&ctx, &mut app, width, "Delete");
            assert!(app.workspace.confirm.is_some());
            click(&ctx, &mut app, width, "Cancel");
            assert!(app.workspace.confirm.is_none());
            assert!(html.is_file());
        }
        fs::remove_dir_all(&base).unwrap();
    }
}
