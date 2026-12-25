//! Neutral colours, the system's own typeface, and text helpers. Colour only ever comes
//! from cover art.

use eframe::egui::epaint::text::VariationCoords;
use eframe::egui::text::{LayoutJob, TextFormat, TextWrapping};
use eframe::egui::{self, Color32, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Stroke, Visuals};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy)]
pub struct Palette {
    pub back: Color32,
    pub side: Color32,
    pub line: Color32,
    pub hover: Color32,
    pub chosen: Color32,
    pub text: Color32,
    pub dim: Color32,
    pub faint: Color32,
    /// The part of a slider that is still to come, and what can't be used now.
    pub rail: Color32,
}

const fn grey(v: u8) -> Color32 {
    Color32::from_rgb(v, v, v)
}

pub const DARK: Palette = Palette {
    back: grey(0x17),
    side: grey(0x11),
    line: grey(0x28),
    hover: grey(0x24),
    chosen: grey(0x30),
    text: grey(0xee),
    dim: grey(0xa3),
    faint: grey(0x8c),
    rail: grey(0x4a),
};

pub const LIGHT: Palette = Palette {
    back: grey(0xff),
    side: grey(0xf6),
    line: grey(0xe4),
    hover: grey(0xec),
    chosen: grey(0xdf),
    text: grey(0x18),
    dim: grey(0x5a),
    faint: grey(0x6a),
    rail: grey(0xc4),
};

pub fn palette(ui: &egui::Ui) -> Palette {
    if ui.visuals().dark_mode { DARK } else { LIGHT }
}

pub fn install(ctx: &egui::Context) {
    if let Some(bytes) = system_font() {
        let mut fonts = FontDefinitions::default();
        fonts.font_data.insert("system".into(), Arc::new(FontData::from_owned(bytes)));
        fonts.families.entry(FontFamily::Proportional).or_default().insert(0, "system".into());
        if let Some(bold) = bold_font() {
            fonts.font_data.insert("bold".into(), Arc::new(FontData::from_owned(bold)));
            let mut all = fonts.families[&FontFamily::Proportional].clone();
            all.insert(0, "bold".into());
            fonts.families.insert(FontFamily::Name("bold".into()), all);
            BOLD_APART.store(true, Ordering::Relaxed);
        }
        ctx.set_fonts(fonts);
    }
    // `ui::wheel` does that.
    ctx.options_mut(|options| options.input_options.line_scroll_speed = 0.0);
    ctx.all_styles_mut(|style| {
        let p = if style.visuals.dark_mode { DARK } else { LIGHT };
        style.visuals = visuals(p, style.visuals.dark_mode);
        style.spacing.scroll = egui::style::ScrollStyle::floating();
        // It would lie over the strip at the top of a list too.
        style.spacing.scroll.fade.strength = 0.0;
        style.spacing.button_padding = egui::vec2(12.0, 6.0);
        style.spacing.menu_margin = egui::Margin::same(5);
        style.interaction.selectable_labels = false;
        style.interaction.tooltip_delay = 0.4;
        // Things appear at once. Only pages have a short way in, see ui/motion.rs.
        style.animation_time = 0.0;
        for font in style.text_styles.values_mut() {
            font.size = 13.5;
        }
    });
}

fn visuals(p: Palette, dark: bool) -> Visuals {
    let mut v = if dark { Visuals::dark() } else { Visuals::light() };
    v.panel_fill = p.back;
    v.window_fill = if dark { grey(0x1f) } else { p.back };
    v.window_stroke = Stroke::new(1.0, p.line);
    v.extreme_bg_color = p.hover;
    v.text_edit_bg_color = Some(p.hover);
    v.hyperlink_color = p.text;
    // Buttons and menus. Everything else that can be clicked asks for it itself, see `widgets::press`.
    v.interact_cursor = Some(egui::CursorIcon::PointingHand);
    v.selection.bg_fill = if dark { grey(0x45) } else { grey(0xcf) };
    v.selection.stroke = Stroke::new(1.0, p.text);
    v.menu_corner_radius = CornerRadius::same(8);
    v.window_corner_radius = CornerRadius::same(8);
    for w in [
        &mut v.widgets.noninteractive,
        &mut v.widgets.inactive,
        &mut v.widgets.hovered,
        &mut v.widgets.active,
        &mut v.widgets.open,
    ] {
        w.corner_radius = CornerRadius::same(6);
        w.fg_stroke = Stroke::new(1.0, p.text);
        w.bg_stroke = Stroke::NONE;
        w.expansion = 0.0;
        w.weak_bg_fill = p.chosen;
        w.bg_fill = p.chosen;
    }
    v.widgets.noninteractive.bg_stroke = Stroke::new(1.0, p.line);
    let [rest, over, down] = if dark { [0x30, 0x3a, 0x45] } else { [0xe8, 0xdc, 0xcf] }.map(grey);
    v.widgets.inactive.weak_bg_fill = rest;
    v.widgets.hovered.weak_bg_fill = over;
    v.widgets.active.weak_bg_fill = down;
    // Also what a button with the keyboard's focus looks like.
    v.widgets.active.bg_stroke = Stroke::new(1.5, p.text);
    v
}

/// Windows 10 has no typeface with every weight.
fn bold_font() -> Option<Vec<u8>> {
    let fonts = Path::new(&std::env::var_os("WINDIR").filter(|_| cfg!(windows))?).join("Fonts");
    if fonts.join("SegUIVar.ttf").exists() { None } else { std::fs::read(fonts.join("seguisb.ttf")).ok() }
}

/// The typeface the rest of the desktop uses. Scripts it lacks come from other installed fonts.
fn system_font() -> Option<Vec<u8>> {
    let windows = std::env::var("WINDIR").unwrap_or_else(|_| "C:\\Windows".into());
    let places: &[String] = &if cfg!(windows) {
        vec![format!("{windows}\\Fonts\\SegUIVar.ttf"), format!("{windows}\\Fonts\\segoeui.ttf")]
    } else if cfg!(target_os = "macos") {
        vec!["/System/Library/Fonts/SFNS.ttf".into()]
    } else {
        [
            "Adwaita/AdwaitaSans-Regular.ttf",
            "inter/InterVariable.ttf",
            "TTF/InterVariable.ttf",
            "truetype/inter/InterVariable.ttf",
            "cantarell/Cantarell-VF.otf",
            "noto/NotoSans-Regular.ttf",
            "truetype/noto/NotoSans-Regular.ttf",
            "truetype/dejavu/DejaVuSans.ttf",
            "TTF/DejaVuSans.ttf",
        ]
        .map(|f| format!("/usr/share/fonts/{f}"))
        .to_vec()
    };
    places.iter().find_map(|p| std::fs::read(Path::new(p)).ok())
}

/// Set where the typeface has one weight only and bold letters are in a file of their own.
static BOLD_APART: AtomicBool = AtomicBool::new(false);

fn letters(size: f32, weight: f32, color: Color32) -> TextFormat {
    let apart = weight >= 550.0 && BOLD_APART.load(Ordering::Relaxed);
    let family = if apart { FontFamily::Name("bold".into()) } else { FontFamily::Proportional };
    TextFormat {
        font_id: FontId::new(size, family),
        color,
        // Typefaces like Windows' own have finer shapes for large letters.
        coords: VariationCoords::new([("wght", weight), ("opsz", size.clamp(5.0, 36.0))]),
        ..Default::default()
    }
}

/// One line of text that ends in "…" when it doesn't fit.
pub fn line(text: &str, size: f32, weight: f32, color: Color32, width: f32) -> LayoutJob {
    let mut job = LayoutJob::single_section(text.to_owned(), letters(size, weight, color));
    job.wrap = TextWrapping::truncate_at_width(width.max(0.0));
    job
}

/// Text over as many lines as it takes. Gets its colour when it is drawn.
pub fn lines(text: &str, size: f32, weight: f32, height: f32, width: f32) -> LayoutJob {
    let format = TextFormat { line_height: Some(height), ..letters(size, weight, Color32::PLACEHOLDER) };
    let mut job = LayoutJob::single_section(text.to_owned(), format);
    job.wrap = TextWrapping::wrap_at_width(width.max(1.0));
    job
}

/// `25 min`, `3 hr 7 min`.
pub fn span(ms: u64) -> String {
    let minutes = (ms / 60_000).max(1);
    if minutes < 60 { format!("{minutes} min") } else { format!("{} hr {} min", minutes / 60, minutes % 60) }
}

pub fn clock(ms: u64) -> String {
    let s = ms / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}
