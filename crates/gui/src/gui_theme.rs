// SPDX-License-Identifier: GPL-3.0-or-later
//! Modern precision-telemetry visual design system, native Windows font loader,
//! procedural window icon, and crisp custom-painted vector widgets for the
//! BenchFlight × VIrage companion GUI.
//!
//! Uses zero `unsafe` code, zero external icon/font assets (loads only native
//! Windows system fonts from `%SystemRoot%\Fonts`), and zero network access.

use std::path::Path;
use std::sync::{Arc, LazyLock};

use eframe::egui::{
    self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Margin, Sense,
    Stroke, TextStyle, Ui, Vec2, Visuals, epaint::Shadow,
};

/// Font family name registered for Segoe UI Semibold (falls back cleanly to regular).
pub const FONT_SEMIBOLD: &str = "semibold";
/// Font family name registered for Segoe UI Bold (falls back cleanly to semibold/regular).
pub const FONT_BOLD: &str = "bold";

static FAMILY_SEMIBOLD: LazyLock<FontFamily> =
    LazyLock::new(|| FontFamily::Name(Arc::from(FONT_SEMIBOLD)));
static FAMILY_BOLD: LazyLock<FontFamily> = LazyLock::new(|| FontFamily::Name(Arc::from(FONT_BOLD)));

/// Semantic design tokens for VIrage Dark ("Obsidian Volt") and Light ("Chalk Volt") themes,
/// derived directly from `assets/brand/virage-wordmark.png` (`#101018` obsidian, `#E0F050`
/// volt-lime `VI` mark, `#F4F4EE` warm alabaster text).
#[derive(Clone, Copy, Debug)]
#[allow(dead_code)] // The full colour set stays covered by the contrast test.
pub struct Palette {
    pub dark: bool,
    pub bg_canvas: Color32,
    pub bg_surface: Color32,
    pub bg_surface_alt: Color32,
    pub bg_elevated: Color32,
    pub bg_console: Color32,
    pub border_subtle: Color32,
    pub border_strong: Color32,
    pub text_primary: Color32,
    pub text_secondary: Color32,
    pub text_dim: Color32,
    pub accent: Color32,
    pub accent_fill: Color32,
    pub accent_fill_hover: Color32,
    pub accent_soft: Color32,
    pub accent_border: Color32,
    pub emerald: Color32,
    pub emerald_fill: Color32,
    pub emerald_fill_hover: Color32,
    pub emerald_soft: Color32,
    pub emerald_border: Color32,
    pub amber: Color32,
    pub amber_soft: Color32,
    pub amber_border: Color32,
    pub rose: Color32,
    pub rose_fill: Color32,
    pub rose_fill_hover: Color32,
    pub rose_soft: Color32,
    pub rose_border: Color32,
    pub purple: Color32,
    pub purple_soft: Color32,
    pub purple_border: Color32,
    /// High-contrast dark obsidian ink for volt-lime primary buttons.
    pub on_accent: Color32,
    /// Crisp white ink for dark semantic filled buttons (emerald / crimson).
    pub on_semantic: Color32,
}

impl Palette {
    pub fn for_mode(dark: bool) -> Self {
        if dark { Self::dark() } else { Self::light() }
    }

    pub fn dark() -> Self {
        Self {
            dark: true,
            bg_canvas: Color32::from_rgb(18, 18, 19),
            bg_surface: Color32::from_rgb(28, 28, 29),
            bg_surface_alt: Color32::from_rgb(38, 38, 40),
            bg_elevated: Color32::from_rgb(48, 48, 50),
            bg_console: Color32::from_rgb(20, 20, 21),
            border_subtle: Color32::from_rgb(46, 46, 47),
            border_strong: Color32::from_rgb(80, 80, 82),
            text_primary: Color32::from_rgb(243, 243, 239),
            text_secondary: Color32::from_rgb(184, 184, 180),
            text_dim: Color32::from_rgb(166, 166, 163),
            accent: Color32::from_rgb(220, 238, 76),
            accent_fill: Color32::from_rgb(220, 238, 76),
            accent_fill_hover: Color32::from_rgb(232, 247, 116),
            accent_soft: Color32::from_rgba_unmultiplied(224, 240, 80, 30),
            accent_border: Color32::from_rgba_unmultiplied(224, 240, 80, 118),
            emerald: Color32::from_rgb(95, 213, 149),
            emerald_fill: Color32::from_rgb(18, 120, 56),
            emerald_fill_hover: Color32::from_rgb(21, 134, 64),
            emerald_soft: Color32::from_rgba_unmultiplied(34, 197, 94, 34),
            emerald_border: Color32::from_rgba_unmultiplied(88, 224, 140, 125),
            amber: Color32::from_rgb(242, 189, 75),
            amber_soft: Color32::from_rgba_unmultiplied(245, 158, 11, 36),
            amber_border: Color32::from_rgba_unmultiplied(246, 196, 69, 125),
            rose: Color32::from_rgb(255, 152, 152),
            rose_fill: Color32::from_rgb(196, 38, 46),
            rose_fill_hover: Color32::from_rgb(212, 48, 56),
            rose_soft: Color32::from_rgba_unmultiplied(239, 68, 68, 36),
            rose_border: Color32::from_rgba_unmultiplied(255, 152, 152, 135),
            purple: Color32::from_rgb(200, 186, 255),
            purple_soft: Color32::from_rgba_unmultiplied(152, 135, 239, 38),
            purple_border: Color32::from_rgba_unmultiplied(200, 186, 255, 135),
            on_accent: Color32::from_rgb(18, 18, 19),
            on_semantic: Color32::from_rgb(255, 255, 255),
        }
    }

    pub fn light() -> Self {
        Self {
            dark: false,
            bg_canvas: Color32::from_rgb(233, 233, 229),
            bg_surface: Color32::from_rgb(251, 251, 249),
            bg_surface_alt: Color32::from_rgb(239, 239, 237),
            bg_elevated: Color32::from_rgb(229, 229, 226),
            bg_console: Color32::from_rgb(239, 239, 235),
            border_subtle: Color32::from_rgb(216, 216, 206),
            border_strong: Color32::from_rgb(180, 180, 166),
            text_primary: Color32::from_rgb(20, 20, 29),
            text_secondary: Color32::from_rgb(66, 66, 63),
            text_dim: Color32::from_rgb(91, 91, 87),
            accent: Color32::from_rgb(62, 78, 0),
            accent_fill: Color32::from_rgb(216, 234, 62),
            accent_fill_hover: Color32::from_rgb(199, 218, 44),
            accent_soft: Color32::from_rgba_unmultiplied(116, 144, 0, 22),
            accent_border: Color32::from_rgba_unmultiplied(62, 78, 0, 108),
            emerald: Color32::from_rgb(8, 98, 46),
            emerald_fill: Color32::from_rgb(15, 120, 58),
            emerald_fill_hover: Color32::from_rgb(12, 102, 50),
            emerald_soft: Color32::from_rgba_unmultiplied(16, 145, 72, 20),
            emerald_border: Color32::from_rgba_unmultiplied(8, 98, 46, 105),
            amber: Color32::from_rgb(128, 64, 0),
            amber_soft: Color32::from_rgba_unmultiplied(217, 134, 14, 22),
            amber_border: Color32::from_rgba_unmultiplied(128, 64, 0, 105),
            rose: Color32::from_rgb(166, 20, 30),
            rose_fill: Color32::from_rgb(188, 30, 40),
            rose_fill_hover: Color32::from_rgb(164, 24, 34),
            rose_soft: Color32::from_rgba_unmultiplied(214, 46, 54, 20),
            rose_border: Color32::from_rgba_unmultiplied(166, 20, 30, 105),
            purple: Color32::from_rgb(78, 46, 190),
            purple_soft: Color32::from_rgba_unmultiplied(106, 76, 226, 20),
            purple_border: Color32::from_rgba_unmultiplied(78, 46, 190, 105),
            on_accent: Color32::from_rgb(18, 18, 19),
            on_semantic: Color32::from_rgb(255, 255, 255),
        }
    }
}

#[derive(Clone, Copy, Debug)]
#[allow(dead_code)]
pub enum Tone {
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
    Purple,
}

impl Tone {
    #[allow(dead_code)]
    pub fn colors(self, p: &Palette) -> (Color32, Color32, Color32) {
        match self {
            Self::Neutral => (p.text_secondary, p.bg_surface_alt, p.border_subtle),
            Self::Accent => (p.accent, p.accent_soft, p.accent_border),
            Self::Success => (p.emerald, p.emerald_soft, p.emerald_border),
            Self::Warning => (p.amber, p.amber_soft, p.amber_border),
            Self::Danger => (p.rose, p.rose_soft, p.rose_border),
            Self::Purple => (p.purple, p.purple_soft, p.purple_border),
        }
    }
}

pub fn font_regular(size: f32) -> FontId {
    FontId::new(size, FontFamily::Proportional)
}

pub fn font_semibold(size: f32) -> FontId {
    FontId::new(size, FAMILY_SEMIBOLD.clone())
}

pub fn font_bold(size: f32) -> FontId {
    FontId::new(size, FAMILY_BOLD.clone())
}

pub fn font_mono(size: f32) -> FontId {
    FontId::new(size, FontFamily::Monospace)
}

/// Loads native Windows system TrueType fonts from `%SystemRoot%\Fonts` so
/// `VIrage-App.exe` embeds zero third-party font files (avoiding
/// `Ubuntu-font-1.0` / `OFL-1.1` licensing conflicts with GPL-3.0-or-later).
pub fn install_system_fonts(ctx: &egui::Context, system_root: &Path) -> Result<(), String> {
    let fonts_dir = system_root.join("Fonts");
    let read_first = |names: &[&str]| -> Option<Vec<u8>> {
        for name in names {
            let path = fonts_dir.join(name);
            if let Ok(bytes) = std::fs::read(&path)
                && !bytes.is_empty()
            {
                return Some(bytes);
            }
        }
        None
    };

    let prop_bytes = read_first(&["segoeui.ttf", "arial.ttf", "tahoma.ttf"]).ok_or_else(|| {
        format!(
            "cannot load Windows system UI font (segoeui.ttf / arial.ttf / tahoma.ttf) from {}",
            fonts_dir.display()
        )
    })?;
    let semibold_bytes = read_first(&["seguisb.ttf", "segoeuib.ttf", "arialbd.ttf"]);
    // Headings and numbers use Bahnschrift, like the mockup.
    let bold_bytes = read_first(&["bahnschrift.ttf", "seguisb.ttf", "segoeuib.ttf", "arialbd.ttf"]);
    let mono_bytes = read_first(&["CascadiaMono.ttf", "consola.ttf", "lucon.ttf", "cour.ttf"]);

    let mut defs = FontDefinitions::empty();
    defs.font_data.insert(
        "win_proportional".to_owned(),
        Arc::new(FontData::from_owned(prop_bytes)),
    );
    defs.families
        .entry(FontFamily::Proportional)
        .or_default()
        .push("win_proportional".to_owned());

    let semibold_key = if let Some(bytes) = semibold_bytes {
        defs.font_data.insert(
            "win_semibold".to_owned(),
            Arc::new(FontData::from_owned(bytes)),
        );
        "win_semibold"
    } else {
        "win_proportional"
    };
    defs.families
        .entry(FontFamily::Name(Arc::from(FONT_SEMIBOLD)))
        .or_default()
        .extend([semibold_key.to_owned(), "win_proportional".to_owned()]);

    let bold_key = if let Some(bytes) = bold_bytes {
        defs.font_data
            .insert("win_bold".to_owned(), Arc::new(FontData::from_owned(bytes).tweak(egui::FontTweak {
                // Bahnschrift sits high in its line box.
                y_offset_factor: 0.13,
                ..Default::default()
            })));
        "win_bold"
    } else {
        semibold_key
    };
    defs.families
        .entry(FontFamily::Name(Arc::from(FONT_BOLD)))
        .or_default()
        .extend([
            bold_key.to_owned(),
            semibold_key.to_owned(),
            "win_proportional".to_owned(),
        ]);

    let mono_key = if let Some(bytes) = mono_bytes {
        defs.font_data.insert(
            "win_monospace".to_owned(),
            Arc::new(FontData::from_owned(bytes)),
        );
        "win_monospace"
    } else {
        "win_proportional"
    };
    defs.families
        .entry(FontFamily::Monospace)
        .or_default()
        .extend([mono_key.to_owned(), "win_proportional".to_owned()]);

    ctx.set_fonts(defs);
    Ok(())
}

/// Applies the full custom Dark or Light precision design system to `egui::Context`
/// and explicitly pins `egui::Theme` so `eframe` system-theme detection never overrides
/// the user's chosen Dark/Light mode.
pub fn apply_theme(ctx: &egui::Context, dark: bool) {
    let target_theme = if dark {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.set_theme(target_theme);
    ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(if dark {
        egui::SystemTheme::Dark
    } else {
        egui::SystemTheme::Light
    }));

    let p = Palette::for_mode(dark);
    let mut style = (*ctx.style_of(target_theme)).clone();

    style.text_styles = [
        (TextStyle::Small, font_regular(11.5)),
        (TextStyle::Body, font_regular(13.75)),
        (TextStyle::Button, font_semibold(13.0)),
        (TextStyle::Monospace, font_mono(12.5)),
        (TextStyle::Heading, font_bold(17.5)),
    ]
    .into();

    style.spacing.item_spacing = Vec2::new(10.0, 8.0);
    style.spacing.button_padding = Vec2::new(12.0, 6.0);
    style.spacing.interact_size = Vec2::new(40.0, 38.0);
    style.spacing.indent = 16.0;
    style.spacing.combo_width = 220.0;
    style.spacing.window_margin = Margin::same(16);
    style.spacing.menu_margin = Margin::same(8);
    style.spacing.scroll.bar_width = 7.0;
    style.spacing.scroll.floating = true;

    let mut v = if dark {
        Visuals::dark()
    } else {
        Visuals::light()
    };

    v.panel_fill = p.bg_canvas;
    v.window_fill = if dark { p.bg_surface_alt } else { Color32::WHITE };
    v.faint_bg_color = if dark {
        Color32::from_rgb(34, 34, 50)
    } else {
        Color32::from_rgb(232, 232, 223)
    };
    v.extreme_bg_color = p.bg_console;
    v.code_bg_color = p.bg_console;
    v.override_text_color = Some(p.text_primary);
    v.weak_text_color = Some(p.text_dim);
    v.hyperlink_color = p.accent;
    v.warn_fg_color = p.amber;
    v.error_fg_color = p.rose;
    v.striped = false;
    v.slider_trailing_fill = true;

    v.window_corner_radius = CornerRadius::same(20);
    v.menu_corner_radius = CornerRadius::same(14);
    v.window_stroke = Stroke::new(1.0_f32, p.border_subtle);
    v.window_shadow = Shadow {
        offset: [0, 8],
        blur: 24,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 140 } else { 36 }),
    };
    v.popup_shadow = Shadow {
        offset: [0, 6],
        blur: 16,
        spread: 0,
        color: Color32::from_black_alpha(if dark { 120 } else { 28 }),
    };

    v.selection.bg_fill = p.accent_soft;
    v.selection.stroke = Stroke::new(1.0_f32, p.accent);

    let r_ctrl = CornerRadius::same(10);

    v.widgets.noninteractive.bg_fill = p.bg_surface;
    v.widgets.noninteractive.weak_bg_fill = p.bg_surface_alt;
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0_f32, p.border_subtle);
    v.widgets.noninteractive.fg_stroke = Stroke::new(1.0_f32, p.text_secondary);
    v.widgets.noninteractive.corner_radius = r_ctrl;

    v.widgets.inactive.bg_fill = p.bg_surface_alt;
    v.widgets.inactive.weak_bg_fill = p.bg_console;
    v.widgets.inactive.bg_stroke = Stroke::NONE;
    v.widgets.inactive.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    v.widgets.inactive.corner_radius = r_ctrl;

    v.widgets.hovered.bg_fill = p.bg_elevated;
    v.widgets.hovered.weak_bg_fill = p.bg_console;
    v.widgets.hovered.bg_stroke = Stroke::new(1.0_f32, p.border_strong);
    v.widgets.hovered.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    v.widgets.hovered.corner_radius = r_ctrl;
    v.widgets.hovered.expansion = 0.0;

    v.widgets.active.bg_fill = p.bg_console;
    v.widgets.active.weak_bg_fill = p.bg_console;
    v.widgets.active.bg_stroke = Stroke::new(1.5_f32, p.accent);
    v.widgets.active.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    v.widgets.active.corner_radius = r_ctrl;
    v.widgets.active.expansion = 0.0;

    v.widgets.open.bg_fill = p.bg_elevated;
    v.widgets.open.weak_bg_fill = p.bg_console;
    v.widgets.open.bg_stroke = Stroke::new(1.0_f32, p.border_strong);
    v.widgets.open.fg_stroke = Stroke::new(1.0_f32, p.text_primary);
    v.widgets.open.corner_radius = r_ctrl;

    style.visuals = v;
    ctx.set_style_of(target_theme, style.clone());
    ctx.set_style(style);
}

/// Generates a crisp 32x32 procedural RGBA window/taskbar icon matching
/// `assets/brand/virage-icon.png` (deep `#101018` obsidian badge with electric
/// `#E0F050` volt-lime road-bend `VI` mark).
pub fn build_app_icon() -> egui::IconData {
    const SIZE: usize = 32;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];
    let half = (SIZE as f32) * 0.5;
    let radius = 6.0f32;
    let inner_box = half - radius;

    for y in 0..SIZE {
        for x in 0..SIZE {
            let px = x as f32 + 0.5;
            let py = y as f32 + 0.5;
            let dx = (px - half).abs() - inner_box;
            let dy = (py - half).abs() - inner_box;
            let dist = dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius;

            let alpha = (0.5 - dist).clamp(0.0, 1.0);
            if alpha <= 0.0 {
                continue;
            }

            // Deep VIrage obsidian `#101018`
            let mut r = 16.0f32;
            let mut g = 16.0f32;
            let mut b = 24.0f32;

            // Subtle crisp hairline border
            if dist > -1.3 {
                let border_t = ((dist + 1.3) / 1.0).clamp(0.0, 1.0);
                r += (54.0 - r) * border_t;
                g += (56.0 - g) * border_t;
                b += (76.0 - b) * border_t;
            }

            // Iconic VIrage road-bend `V` (flat upper-left lead-in -> dip -> climb)
            let d_v = dist_seg(px, py, 6.0, 12.5, 11.2, 12.5)
                .min(dist_seg(px, py, 11.2, 12.5, 15.8, 20.5))
                .min(dist_seg(px, py, 15.8, 20.5, 20.5, 12.5));
            // Bold vertical `I` bar
            let d_i = dist_seg(px, py, 24.8, 12.2, 24.8, 20.6);
            let d_mark = d_v.min(d_i);
            if d_mark < 2.25 {
                let t = ((2.25 - d_mark) / 0.95).clamp(0.0, 1.0);
                r += (224.0 - r) * t;
                g += (240.0 - g) * t;
                b += (80.0 - b) * t;
            }

            let idx = (y * SIZE + x) * 4;
            rgba[idx] = r.round().clamp(0.0, 255.0) as u8;
            rgba[idx + 1] = g.round().clamp(0.0, 255.0) as u8;
            rgba[idx + 2] = b.round().clamp(0.0, 255.0) as u8;
            rgba[idx + 3] = (alpha * 255.0).round().clamp(0.0, 255.0) as u8;
        }
    }

    egui::IconData {
        rgba,
        width: SIZE as u32,
        height: SIZE as u32,
    }
}

fn dist_seg(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let abx = bx - ax;
    let aby = by - ay;
    let len2 = abx * abx + aby * aby;
    if len2 <= f32::EPSILON {
        return (px - ax).hypot(py - ay);
    }
    let t = (((px - ax) * abx + (py - ay) * aby) / len2).clamp(0.0, 1.0);
    let cx = ax + abx * t;
    let cy = ay + aby * t;
    (px - cx).hypot(py - cy)
}

/// Paints a subtle horizontal divider hairline matching the palette.
pub fn hairline(ui: &mut Ui, p: &Palette) {
    ui.add_space(4.0);
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(20.0), 1.0),
        Sense::hover(),
    );
    ui.painter()
        .rect_filled(rect, CornerRadius::ZERO, p.border_subtle);
    ui.add_space(4.0);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn srgb_channel_to_linear(c: u8) -> f64 {
        let v = f64::from(c) / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    }

    fn relative_luminance(c: Color32) -> f64 {
        0.2126 * srgb_channel_to_linear(c.r())
            + 0.7152 * srgb_channel_to_linear(c.g())
            + 0.0722 * srgb_channel_to_linear(c.b())
    }

    /// True premultiplied-alpha Porter-Duff `source over destination` compositing
    /// matching `egui::Color32` storage (where `from_rgba_unmultiplied` premultiplies RGB).
    fn composite_over(fg: Color32, bg: Color32) -> Color32 {
        let a = f64::from(fg.a()) / 255.0;
        let mix = |f: u8, b: u8| -> u8 {
            (f64::from(f) + f64::from(b) * (1.0 - a))
                .round()
                .clamp(0.0, 255.0) as u8
        };
        Color32::from_rgb(
            mix(fg.r(), bg.r()),
            mix(fg.g(), bg.g()),
            mix(fg.b(), bg.b()),
        )
    }

    fn contrast_ratio(fg: Color32, bg: Color32) -> f64 {
        let l1 = relative_luminance(fg);
        let l2 = relative_luminance(bg);
        let (hi, lo) = if l1 >= l2 { (l1, l2) } else { (l2, l1) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn dark_and_light_palettes_meet_wcag_aa_contrast() {
        for (name, p) in [("dark", Palette::dark()), ("light", Palette::light())] {
            let faint_stripe = if p.dark {
                Color32::from_rgb(34, 34, 50)
            } else {
                Color32::from_rgb(232, 232, 223)
            };
            for (surf_name, surf) in [
                ("bg_canvas", p.bg_canvas),
                ("bg_surface", p.bg_surface),
                ("bg_surface_alt", p.bg_surface_alt),
                ("bg_elevated", p.bg_elevated),
                ("bg_console", p.bg_console),
                ("faint_stripe", faint_stripe),
            ] {
                for (txt_name, fg) in [
                    ("text_primary", p.text_primary),
                    ("text_secondary", p.text_secondary),
                    ("text_dim", p.text_dim),
                ] {
                    let cr = contrast_ratio(fg, surf);
                    assert!(
                        cr >= 4.5,
                        "{name}: {txt_name} on {surf_name} contrast {cr:.2} < 4.5"
                    );
                }
            }

            // Every Tone pill/callout foreground over its true premultiplied soft bg
            // AND link_pill hover fill across surface, surface_alt, and elevated containers.
            for (tone_name, tone) in [
                ("Neutral", Tone::Neutral),
                ("Accent", Tone::Accent),
                ("Success", Tone::Success),
                ("Warning", Tone::Warning),
                ("Danger", Tone::Danger),
                ("Purple", Tone::Purple),
            ] {
                let (fg, bg, _) = tone.colors(&p);
                let hover_bg = Color32::from_rgba_unmultiplied(
                    fg.r(),
                    fg.g(),
                    fg.b(),
                    if p.dark { 44 } else { 26 },
                );
                for (base_name, base) in [
                    ("bg_surface", p.bg_surface),
                    ("bg_surface_alt", p.bg_surface_alt),
                    ("bg_elevated", p.bg_elevated),
                ] {
                    let eff_bg = composite_over(bg, base);
                    let cr = contrast_ratio(fg, eff_bg);
                    assert!(
                        cr >= 4.5,
                        "{name}: Tone::{tone_name} on {base_name} contrast {cr:.2} < 4.5"
                    );
                    let eff_hover = composite_over(hover_bg, base);
                    let cr_h = contrast_ratio(fg, eff_hover);
                    assert!(
                        cr_h >= 4.5,
                        "{name}: link_pill hover Tone::{tone_name} on {base_name} contrast {cr_h:.2} < 4.5"
                    );
                }
            }

            // Selection text over accent_soft selection background
            let sel_bg = composite_over(p.accent_soft, p.bg_console);
            let sel_cr = contrast_ratio(p.text_primary, sel_bg);
            assert!(
                sel_cr >= 4.5,
                "{name}: selection contrast {sel_cr:.2} < 4.5"
            );

            // Primary volt-lime CTA buttons must maintain >= 4.5:1 contrast with dark obsidian ink
            for (btn_name, fill) in [
                ("accent_fill", p.accent_fill),
                ("accent_fill_hover", p.accent_fill_hover),
            ] {
                let cr = contrast_ratio(p.on_accent, fill);
                assert!(
                    cr >= 4.5,
                    "{name}: on_accent on {btn_name} contrast {cr:.2} < 4.5"
                );
            }
            // Semantic filled buttons (emerald / crimson) must maintain >= 4.5:1 contrast with white ink
            for (btn_name, fill) in [
                ("emerald_fill", p.emerald_fill),
                ("emerald_fill_hover", p.emerald_fill_hover),
                ("rose_fill", p.rose_fill),
                ("rose_fill_hover", p.rose_fill_hover),
            ] {
                let cr = contrast_ratio(p.on_semantic, fill);
                assert!(
                    cr >= 4.5,
                    "{name}: on_semantic on {btn_name} contrast {cr:.2} < 4.5"
                );
            }
        }
    }
}
