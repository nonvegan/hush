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
    /// The library, and beside or below it the player, far enough apart to tell them from each other.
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
    /// For what plays and what is on. The user can choose it.
    pub main: Color32,
    /// For what is drawn on that.
    pub ink: Color32,
}

const fn grey(v: u8) -> Color32 {
    Color32::from_rgb(v, v, v)
}

pub const DARK: Palette = Palette {
    back: grey(0x1a),
    side: grey(0x08),
    line: grey(0x2b),
    hover: grey(0x27),
    chosen: grey(0x33),
    text: grey(0xee),
    dim: grey(0xa3),
    faint: grey(0x8c),
    rail: grey(0x4a),
    main: grey(0xee),
    ink: grey(0x1a),
};

pub const LIGHT: Palette = Palette {
    back: grey(0xff),
    side: grey(0xe9),
    line: grey(0xe4),
    hover: grey(0xec),
    chosen: grey(0xdf),
    text: grey(0x18),
    dim: grey(0x5a),
    faint: grey(0x6a),
    rail: grey(0xc4),
    main: grey(0x18),
    ink: grey(0xff),
};

/// How bright a coloured background is, for each theme. Every grey of the palette can be read on it.
const DEEP: f32 = 0.019;
const PALE: f32 = 0.87;

/// How bright the main colour has to be at least on dark, and may be at most on light. Then it is
/// three times as bright as every background that it lies on, or the other way round.
const LIT: f32 = 0.17;
const SHADED: f32 = 0.22;

/// For `accent`: how much of a picture a colour has to be, how far on the rainbow from the one behind it, how much
/// grey is mixed in, and how bright it is at least.
const SPECK: f32 = 0.05;
const APART: f32 = 0.1;
const SOFT: f32 = 0.08;
const GLOW: f32 = 0.45;

fn linear(colour: [u8; 3]) -> [f32; 3] {
    colour.map(|part| (f32::from(part) / 255.0).powf(2.2))
}

fn display(linear: [f32; 3]) -> [u8; 3] {
    linear.map(|part| (part.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u8)
}

/// The colour as it is used in this theme: the same, unless it couldn't be seen.
pub fn seen(colour: [u8; 3], dark: bool) -> Color32 {
    let parts = linear(colour);
    let now = light(parts);
    let [r, g, b] = if dark && now < LIT {
        let white = (LIT - now) / (1.0 - now);
        display(parts.map(|part| part + (1.0 - part) * white))
    } else if !dark && now > SHADED {
        display(parts.map(|part| part * SHADED / now))
    } else {
        colour
    };
    Color32::from_rgb(r, g, b)
}

fn with_main(p: Palette, dark: bool, colour: [u8; 3]) -> Palette {
    let main = seen(colour, dark);
    // White looks better on a strong colour, and in the light theme it can always be read.
    let bright = light(linear([main.r(), main.g(), main.b()])) > if dark { 0.18 } else { SHADED + 0.01 };
    Palette { main, ink: if bright { grey(0x0c) } else { Color32::WHITE }, ..p }
}

/// Where a colour is on the rainbow, from 0 to 1. Grey is at 0.
pub fn hue(colour: [u8; 3]) -> f32 {
    let [r, g, b] = colour.map(f32::from);
    let most = r.max(g).max(b);
    let range = most - r.min(g).min(b);
    if range == 0.0 {
        return 0.0;
    }
    let sixth = if most == r {
        (g - b) / range
    } else if most == g {
        2.0 + (b - r) / range
    } else {
        4.0 + (r - g) / range
    };
    sixth.rem_euclid(6.0) / 6.0
}

/// The colour there, as strong as the ones that Hush suggests.
pub fn rainbow(hue: f32) -> [u8; 3] {
    [5.0, 3.0, 1.0].map(|shift| {
        let at = (shift + hue * 6.0).rem_euclid(6.0);
        let part = 0.86 * (1.0 - 0.64 * at.min(4.0 - at).clamp(0.0, 1.0));
        (part * 255.0).round() as u8
    })
}

/// Where the user's own main colour is kept, for `palette`.
fn chosen() -> egui::Id {
    egui::Id::unique("main colour")
}

/// The main colour from now on, or none for white and black.
pub fn choose(ctx: &egui::Context, main: Option<[u8; 3]>) {
    let before = ctx.data(|data| data.get_temp::<[u8; 3]>(chosen()));
    if before != main {
        ctx.data_mut(|data| match main {
            Some(main) => drop(data.insert_temp(chosen(), main)),
            None => data.remove::<[u8; 3]>(chosen()),
        });
        ctx.request_repaint();
    }
}

/// How bright a colour looks, from 0 to 1.
fn light([r, g, b]: [f32; 3]) -> f32 {
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Twelve kinds of colour in a picture, and grey: how much there is of each, and the sum of it. Colours that are
/// far apart aren't mixed, as that makes brown of everything.
fn kinds(rgb: &[u8]) -> [(f32, [f32; 3]); 13] {
    let pixels = rgb.as_chunks::<3>().0;
    let mut kinds = [(0.0_f32, [0.0_f32; 3]); 13];
    for pixel in pixels.iter().step_by((pixels.len() / 4096).max(1)) {
        let [r, g, b] = pixel.map(f32::from);
        let most = r.max(g).max(b);
        let range = most - r.min(g).min(b);
        let (kind, weight) = if range < 24.0 {
            // Grey only wins when there is hardly anything else.
            (12, 1.0)
        } else {
            ((hue(*pixel) * 12.0) as usize % 12, range.sqrt())
        };
        kinds[kind].0 += weight;
        for (sum, part) in kinds[kind].1.iter_mut().zip([r, g, b]) {
            *sum += part * weight;
        }
    }
    kinds
}

fn mean((all, sum): (f32, [f32; 3])) -> [u8; 3] {
    sum.map(|part| (part / all.max(1.0)).round() as u8)
}

/// The main colour of a picture.
pub fn tone(rgb: &[u8]) -> [u8; 3] {
    mean(kinds(rgb).into_iter().max_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or_default())
}

/// A bright colour for what is drawn on the foot of a picture: another one of the picture that stands out there.
/// If it has only one, a light version of that, and white if it has none.
pub fn accent(rgb: &[u8]) -> [u8; 3] {
    let foot = kinds(&rgb[rgb.len() / 12 * 9..]);
    let all = kinds(rgb);
    let total: f32 = all.iter().map(|kind| kind.0).sum();
    let most = |kinds: &[(f32, [f32; 3])]| kinds.iter().copied().max_by(|a, b| a.0.total_cmp(&b.0)).unwrap_or_default();
    let below = most(&foot);
    // Nothing on the rainbow is near grey.
    let grey = below == foot[12];
    let ground = hue(mean(below));
    let apart = |kind: &(f32, [f32; 3])| {
        let way = (hue(mean(*kind)) - ground).abs();
        if grey { 0.5 } else { way.min(1.0 - way) }
    };
    // Specks don't count.
    let there: Vec<_> = all[..12].iter().filter(|kind| kind.0 > total * SPECK).copied().collect();
    let others: Vec<_> = there.iter().filter(|kind| apart(kind) >= APART).copied().collect();
    let found = most(if others.is_empty() { &there } else { &others });
    if found.0 == 0.0 {
        return [255; 3];
    }
    let parts = linear(mean(found));
    let strong = parts[0].max(parts[1]).max(parts[2]);
    // As bright as it gets, but not quite as strong, and then as much of white as it takes.
    let soft = parts.map(|part| (part / strong + SOFT) / (1.0 + SOFT));
    let white = ((GLOW - light(soft)) / (1.0 - light(soft)).max(0.01)).clamp(0.0, 1.0);
    display(soft.map(|part| part + (1.0 - part) * white))
}

/// How many colours a blurred picture has across, and as many down.
const HAZE: usize = 64;
/// How far the blur reaches, in those: the sigma of a Gaussian one.
const SIGMA: f32 = 1.6;

/// The middle of a picture with so few colours, row by row.
fn small(rgb: &[u8], size: [usize; 2]) -> Vec<[f32; 3]> {
    let pixels = rgb.as_chunks::<3>().0;
    let side = size[0].min(size[1]);
    let [left, top] = size.map(|whole| (whole - side) / 2);
    let part = |i: usize| (i * side / HAZE)..((i + 1) * side / HAZE).max(i * side / HAZE + 1);
    // Some pixels of a large picture are enough.
    let step = (side / HAZE / 8).max(1);
    let mean = |row: usize, column: usize| {
        let (mut sum, mut all) = ([0_u32; 3], 0);
        for y in part(row).step_by(step) {
            for x in part(column).step_by(step) {
                let pixel = pixels[(top + y) * size[0] + left + x];
                sum = std::array::from_fn(|i| sum[i] + u32::from(pixel[i]));
                all += 1;
            }
        }
        sum.map(|sum| sum as f32 / all as f32)
    };
    (0..HAZE * HAZE).map(|i| mean(i / HAZE, i % HAZE)).collect()
}

/// That picture as it looks through frosted glass.
fn haze(small: &[[f32; 3]]) -> Vec<[u8; 3]> {
    // First across and then down, which is the same as both at once.
    let across = blur(small, |i, by| i - i % HAZE + (i % HAZE).saturating_add_signed(by).min(HAZE - 1));
    let both = blur(&across, |i, by| (i / HAZE).saturating_add_signed(by).min(HAZE - 1) * HAZE + i % HAZE);
    both.into_iter().map(|colour| colour.map(|part| part.round() as u8)).collect()
}

/// A Gaussian blur in one direction. `beside` finds the colour that is so many steps from another one.
fn blur(colours: &[[f32; 3]], beside: impl Fn(usize, isize) -> usize) -> Vec<[f32; 3]> {
    let reach = (3.0 * SIGMA).ceil() as isize;
    let weights: Vec<_> = (-reach..=reach).map(|by| (by, (-0.5 * (by as f32 / SIGMA).powi(2)).exp())).collect();
    let all: f32 = weights.iter().map(|(_, weight)| weight).sum();
    let mix = |i: usize| {
        weights.iter().fold([0.0; 3], |sum: [f32; 3], (by, weight)| {
            let colour = colours[beside(i, *by)];
            std::array::from_fn(|part| sum[part] + colour[part] * weight / all)
        })
    };
    (0..colours.len()).map(mix).collect()
}

/// What is known about the colours of a picture.
pub struct Look {
    /// The one that it leaves an impression of.
    pub tone: [u8; 3],
    /// For what is drawn on it.
    pub accent: [u8; 3],
    haze: Vec<[u8; 3]>,
}

impl Look {
    pub fn of(rgb: &[u8], size: [usize; 2]) -> Self {
        Self { tone: tone(rgb), accent: accent(rgb), haze: haze(&small(rgb, size)) }
    }

    /// The blurred picture at a place in it, from 0 to 1 across and down.
    pub fn blurred(&self, x: f32, y: f32) -> [f32; 3] {
        let place = |part: f32| (part * HAZE as f32 - 0.5).clamp(0.0, (HAZE - 1) as f32);
        let (x, y) = (place(x), place(y));
        let (column, row) = (x as usize, y as usize);
        let at = |row: usize, column: usize| self.haze[row.min(HAZE - 1) * HAZE + column.min(HAZE - 1)].map(f32::from);
        let mix = |a: [f32; 3], b: [f32; 3], by: f32| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * by);
        let line = |row: usize| mix(at(row, column), at(row, column + 1), x.fract());
        mix(line(row), line(row + 1), y.fract())
    }
}

/// The palette with its side in a quiet version of `tone`.
pub fn toned(p: Palette, dark: bool, tone: [u8; 3]) -> Palette {
    let linear = linear(tone);
    // Never quite as strong as the cover itself.
    let most = linear[0].max(linear[1]).max(linear[2]) + 0.002;
    let grey = if dark { 0.12 } else { 0.5 };
    let soft = linear.map(|part| (part + grey * most) / (most * (1.0 + grey)));
    let side = if dark {
        let by = DEEP / light(soft);
        soft.map(|part| part * by)
    } else {
        // As much of white as it takes.
        let white = (PALE - light(soft)) / (1.0 - light(soft)).max(0.01);
        soft.map(|part| part + (1.0 - part) * white.clamp(0.0, 1.0))
    };
    let [r, g, b] = display(side);
    on(p, Color32::from_rgb(r, g, b))
}

/// The palette on another background than its own.
pub fn on(p: Palette, side: Color32) -> Palette {
    let mix = |share: f32| side.lerp_to_gamma(p.text, share);
    Palette { side, line: mix(0.1), hover: mix(0.09), chosen: mix(0.14), rail: mix(0.26), ..p }
}

pub fn palette(ui: &egui::Ui) -> Palette {
    let dark = ui.visuals().dark_mode;
    let p = if dark { DARK } else { LIGHT };
    match ui.data(|data| data.get_temp(chosen())) {
        Some(main) => with_main(p, dark, main),
        None => p,
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    /// How far apart two colours are, as the accessibility rules for web pages count it.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let of = |c: Color32| light([c.r(), c.g(), c.b()].map(|v| (f32::from(v) / 255.0).powf(2.2))) + 0.05;
        of(a).max(of(b)) / of(a).min(of(b))
    }

    #[test]
    fn words_can_be_read_on_the_colour_of_any_cover() {
        for step in 0..9_u32.pow(3) {
            let tone = [step % 9, step / 9 % 9, step / 81].map(|part| (part * 31) as u8);
            for (p, dark) in [(DARK, true), (LIGHT, false)] {
                let p = toned(p, dark, tone);
                for (words, least) in [(p.text, 9.0), (p.dim, 5.0), (p.faint, 4.3)] {
                    let found = contrast(words, p.side);
                    assert!(found >= least, "{found} on {:?} for {tone:?}", p.side);
                }
            }
        }
    }

    #[test]
    fn any_main_colour_can_be_seen_and_read_on() {
        for step in 0..9_u32.pow(3) {
            let colour = [step % 9, step / 9 % 9, step / 81].map(|part| (part * 31) as u8);
            for (p, dark) in [(DARK, true), (LIGHT, false)] {
                let q = with_main(p, dark, colour);
                // The small window has backgrounds of its own.
                for behind in [q.back, q.side, toned(q, dark, colour).side] {
                    let found = contrast(q.main, behind);
                    assert!(found >= 2.9, "{found} for {colour:?} on {behind:?}");
                }
                let found = contrast(q.ink, q.main);
                assert!(found >= 3.8, "{found} on {colour:?}, dark {dark}");
            }
        }
    }

    #[test]
    fn the_rainbow_goes_all_the_way_around() {
        for step in 0..60 {
            let at = step as f32 / 60.0;
            assert!((hue(rainbow(at)) - at).abs() < 0.01, "{at}");
        }
    }

    #[test]
    fn the_main_colour_is_one_of_the_picture() {
        let mut rgb = [120, 120, 120].repeat(900);
        rgb.extend([20, 20, 220].repeat(60));
        rgb.extend([220, 20, 20].repeat(100));
        assert_eq!(tone(&rgb), [220, 20, 20]);
        assert_eq!(tone(&[90, 90, 90].repeat(50)), [90, 90, 90]);
        assert_eq!(tone(&[]), [0, 0, 0]);
    }

    #[test]
    fn a_blurred_picture_has_its_colours_where_they_were() {
        // Red on the left and blue on the right, with green at both ends that isn't shown.
        for (wide, high) in [(100, 60), (9, 5), (1200, 640)] {
            let edge = (wide - high) / 2;
            let row = (0..wide).flat_map(|x| match x {
                x if x < edge || x >= wide - edge => [0, 200, 0],
                x if x < wide / 2 => [200, 0, 0],
                _ => [0, 0, 200],
            });
            let look = Look::of(&row.collect::<Vec<u8>>().repeat(high), [wide, high]);
            for y in [0.0, 0.5, 1.0] {
                assert_eq!(look.blurred(0.0, y), [200.0, 0.0, 0.0]);
                assert_eq!(look.blurred(1.0, y), [0.0, 0.0, 200.0]);
            }
        }
        let look = Look::of(&[[200, 0, 0].repeat(48), [0, 0, 200].repeat(48)].concat().repeat(96), [96, 96]);
        let [r, _, b] = look.blurred(0.5, 0.5);
        assert!((r - 100.0).abs() < 1.0 && (b - 100.0).abs() < 1.0, "{r} {b}");
    }

    #[test]
    fn the_accent_is_a_bright_colour_of_the_picture_that_is_not_behind_it() {
        let near = |a: f32, b: f32| (a - b).abs().min(1.0 - (a - b).abs()) < 0.03;
        let (blue, gold) = ([44, 84, 110], [196, 150, 70]);
        let picture = |top: [u8; 3], foot: [u8; 3]| [top.repeat(700), foot.repeat(300)].concat();
        for (top, foot) in [(blue, gold), (gold, blue), (blue, [20, 20, 20])] {
            let found = accent(&picture(top, foot));
            assert!(near(hue(found), hue(top)), "{found:?} on {foot:?}");
        }
        // With one colour only, it is that one.
        assert!(near(hue(accent(&picture(blue, blue))), hue(blue)));
        // Nothing to choose from, or next to nothing.
        assert_eq!(accent(&picture([90; 3], [20; 3])), [255; 3]);
        assert_eq!(accent(&[]), [255; 3]);
        for step in 0..9_u32.pow(3) {
            let colour = [step % 9, step / 9 % 9, step / 81].map(|part| (part * 31) as u8);
            let bright = light(linear(accent(&picture(colour, [20; 3]))));
            assert!(bright >= GLOW - 0.01, "{bright} for {colour:?}");
        }
    }
}
