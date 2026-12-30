//! Settings, "Design": light or dark, the main colour, and the bars on the cover.

use super::settings::{self, PAD, ROW};
use super::widgets::{self, Art};
use super::{App, motion};
use crate::config::{Main, Theme};
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use eframe::egui::{
    self, Color32, Id, Mesh, Pos2, Rect, RichText, Role, Shape, Stroke, StrokeKind, Ui, WidgetInfo, pos2, vec2,
};

/// None of them is the green of Spotify, which Hush isn't.
const SUGGESTED: [(&str, [u8; 3]); 7] = [
    ("Rust", [0xd2, 0x5b, 0x26]),
    ("Amber", [0xe0, 0xa1, 0x3a]),
    ("Moss", [0x7f, 0xa6, 0x5a]),
    ("Teal", [0x3f, 0xa3, 0xa0]),
    ("Blue", [0x5b, 0x8d, 0xdc]),
    ("Violet", [0x95, 0x7c, 0xdc]),
    ("Rose", [0xd9, 0x6c, 0x8c]),
];
/// Across a swatch, and from one to the next.
const SWATCH: f32 = 20.0;
const APART: f32 = 34.0;
/// Room for a colour as text.
const FIELD: f32 = 92.0;

/// What the user does with a colour of their own.
#[derive(Default)]
pub(crate) struct Mixing {
    on: bool,
    /// As it was typed, also while it isn't a colour yet.
    text: String,
    /// The colour that the text was made from.
    of: Option<[u8; 3]>,
}

/// Reads `#d25b26`, also without the `#`.
fn read(text: &str) -> Option<[u8; 3]> {
    let digits = text.trim().trim_start_matches('#');
    if digits.len() != 6 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let all = u32::from_str_radix(digits, 16).ok()?;
    Some([(all >> 16) as u8, (all >> 8) as u8, all as u8])
}

fn suggested(colour: [u8; 3]) -> Option<&'static str> {
    SUGGESTED.iter().find(|(_, one)| *one == colour).map(|(name, _)| *name)
}

impl App {
    /// Sets the main colour for this frame. One that comes from the cover goes over into the next.
    pub(super) fn tint(&mut self, ui: &Ui) {
        self.tint = match self.config.main {
            Main::Plain => None,
            Main::Own(colour) => Some(colour.map(f32::from)),
            Main::Cover => {
                let cover = self.now.track.as_ref().and_then(|track| track.cover.as_ref());
                let goal = cover.and_then(|cover| self.covers.tone(cover)).map(|tone| tone.map(f32::from));
                match (self.tint, goal) {
                    (Some(now), Some(goal)) => Some(motion::fade(ui, now, goal)),
                    // While the next one loads, the last one stays.
                    (now, goal) => goal.or(now),
                }
            }
        };
        theme::choose(ui.ctx(), self.tint.map(|tint| tint.map(|part| part.round() as u8)));
    }

    pub(super) fn design(&mut self, ui: &mut Ui, p: Palette) {
        settings::card(ui, "Appearance", p, |ui| {
            self.themes(ui, p);
            self.main_colour(ui, p);
        });
        if cfg!(any(windows, feature = "mock")) {
            settings::card(ui, "Large cover", p, |ui| {
                let words = if self.config.cover_bars && self.pulse.ear.deaf() {
                    "Windows doesn't let Hush hear the music."
                } else {
                    "They follow the sound while the music plays on this computer."
                };
                if settings::switch(ui, "Bars that move with the music", words, self.config.cover_bars, p) {
                    self.config.cover_bars = !self.config.cover_bars;
                    self.store();
                }
            });
        }
    }

    fn themes(&mut self, ui: &mut Ui, p: Palette) {
        let rect = settings::room(ui, ROW, p).shrink2(vec2(PAD, 0.0));
        widgets::text(ui, rect.left_center(), "Theme", 13.5, 500.0, p.text, 200.0);
        // One of three, so they share a background.
        let names = [(Theme::Dark, "Dark"), (Theme::Light, "Light"), (Theme::System, "System")];
        let wide: f32 = names.iter().map(|(_, name)| widgets::pill_width(ui, name)).sum();
        let track = Rect::from_min_max(rect.right_center() - vec2(wide, 15.0), rect.right_center() + vec2(0.0, 15.0));
        ui.painter().rect_filled(track, 15.0, p.chosen);
        let mut x = rect.right();
        for (theme, name) in names {
            x -= widgets::pill_width(ui, name);
            let at = pos2(x, rect.center().y);
            if widgets::segment(ui, Id::unique(("theme", name)), at, name, self.config.theme == theme, p).clicked() {
                self.config.theme = theme;
                self.apply_theme(ui.ctx());
                self.store();
            }
        }
    }

    fn main_colour(&mut self, ui: &mut Ui, p: Palette) {
        let own = match self.config.main {
            Main::Own(colour) => Some(colour),
            _ => None,
        };
        let mixing = own.is_some_and(|colour| self.mixing.on || suggested(colour).is_none());
        let rect = settings::room(ui, if mixing { 150.0 } else { 108.0 }, p).shrink2(vec2(PAD, 0.0));
        let name = match self.config.main {
            Main::Plain => "Black and white",
            Main::Cover => "From the cover",
            Main::Own(_) if mixing => "Your own",
            Main::Own(colour) => suggested(colour).unwrap_or_default(),
        };
        let first = rect.top() + 22.0;
        widgets::text(ui, pos2(rect.left(), first), "Main colour", 13.5, 500.0, p.text, 200.0);
        let wide = widgets::width(ui, name, 12.5);
        widgets::text(ui, pos2(rect.right() - wide, first), name, 12.5, 400.0, p.dim, 200.0);
        let words = "For the play button, the progress, and everything that is on.";
        widgets::text(ui, pos2(rect.left(), first + 19.0), words, 12.5, 400.0, p.dim, rect.width());

        let dark = ui.visuals().dark_mode;
        // The first one is in line with the words above.
        let mut at = pos2(rect.left() + SWATCH / 2.0, first + 53.0);
        let mut chosen = None;
        let plain = if dark { theme::DARK } else { theme::LIGHT }.main;
        if swatch(ui, at, "Black and white", self.config.main == Main::Plain, p, |ui, circle| {
            ui.painter().circle_filled(circle.center(), SWATCH / 2.0, plain);
        }) {
            chosen = Some(Main::Plain);
        }
        for (name, colour) in SUGGESTED {
            at.x += APART;
            if swatch(ui, at, name, own == Some(colour) && !mixing, p, |ui, circle| {
                ui.painter().circle_filled(circle.center(), SWATCH / 2.0, theme::seen(colour, dark));
            }) {
                chosen = Some(Main::Own(colour));
            }
        }
        at.x += APART;
        let cover = self.now.track.as_ref().and_then(|track| track.cover.clone());
        let mut art = Art { covers: &mut self.covers, engine: &self.engine, p };
        if swatch(ui, at, "From the cover", self.config.main == Main::Cover, p, |ui, circle| match &cover {
            Some(cover) => art.draw(ui, circle, Some(cover), true),
            None => {
                ui.painter().circle_filled(circle.center(), SWATCH / 2.0, p.chosen);
                icons::draw(ui.painter(), Icon::Album, circle.center(), 12.0, p.dim, p.chosen);
            }
        }) {
            chosen = Some(Main::Cover);
        }
        at.x += APART;
        if swatch(ui, at, "Your own", mixing, p, wheel) && !mixing {
            // Begins with the colour that is there.
            let now = self.tint.map(|tint| tint.map(|part| part.round() as u8));
            self.config.main = Main::Own(now.unwrap_or(theme::rainbow(0.6)));
            self.mixing.on = true;
            self.store();
        }
        if let Some(main) = chosen {
            self.config.main = main;
            self.mixing.on = false;
            self.store();
        }
        if let Some(colour) = own.filter(|_| mixing) {
            self.mix(ui, Rect::from_min_max(pos2(rect.left(), at.y + 22.0), rect.max), colour, p);
        }
    }

    /// A strip with every colour, and the exact one as text.
    fn mix(&mut self, ui: &mut Ui, area: Rect, colour: [u8; 3], p: Palette) {
        let y = area.top() + 17.0;
        let dark = ui.visuals().dark_mode;
        let rail = Rect::from_min_max(
            pos2(area.left(), y - 5.0),
            pos2((area.right() - FIELD - 20.0).min(area.left() + 360.0), y + 5.0),
        );
        // Red is at both ends. The right one belongs to the last colour before it.
        let last = 0.985;
        let value = theme::hue(colour).min(last) / last;
        let hit = rail.expand2(vec2(0.0, 9.0));
        let id = Id::unique("hue");
        let (response, slide) = widgets::slider(ui, id, hit, rail, value, 1.0 / 60.0, "Main colour", p);
        ui.painter().rect_filled(rail.expand(2.0), 0.0, p.hover);
        let steps = 48;
        let shade = |along: f32| theme::seen(theme::rainbow(along * last), dark);
        let mut strip = Mesh::default();
        for step in 0..=steps {
            let along = step as f32 / steps as f32;
            let x = egui::lerp(rail.left() + 5.0..=rail.right() - 5.0, along);
            strip.colored_vertex(pos2(x, rail.top()), shade(along));
            strip.colored_vertex(pos2(x, rail.bottom()), shade(along));
            if step < steps {
                let at = step * 2;
                strip.add_triangle(at, at + 1, at + 2);
                strip.add_triangle(at + 1, at + 2, at + 3);
            }
        }
        ui.painter().circle_filled(pos2(rail.left() + 5.0, y), 5.0, shade(0.0));
        ui.painter().circle_filled(pos2(rail.right() - 5.0, y), 5.0, shade(1.0));
        ui.painter().add(Shape::mesh(strip));
        let knob = pos2(egui::lerp(rail.left() + 5.0..=rail.right() - 5.0, value), y);
        ui.painter().circle_filled(knob, 9.0, p.hover);
        ui.painter().circle_filled(knob, 7.0, theme::seen(colour, dark));
        if response.has_focus() {
            ui.painter().circle_stroke(knob, 10.0, Stroke::new(1.5, p.text));
        }
        if let Some(slide) = slide {
            self.config.main = Main::Own(theme::rainbow(slide.value * last));
            // Also when it passes one of the suggestions.
            self.mixing.on = true;
            if slide.released {
                self.store();
            }
        }

        if self.mixing.of != Some(colour) {
            self.mixing.of = Some(colour);
            let [r, g, b] = colour;
            self.mixing.text = format!("#{r:02x}{g:02x}{b:02x}");
        }
        let field = Rect::from_min_max(pos2(area.right() - FIELD, y - 15.0), pos2(area.right(), y + 15.0));
        let edit = egui::TextEdit::singleline(&mut self.mixing.text)
            .hint_text(RichText::new("#d25b26").color(p.faint))
            .margin(egui::Margin::symmetric(10, 0))
            .align(egui::Align2::LEFT_CENTER)
            .char_limit(9);
        let response = ui.put(field, edit);
        response.widget_info(|| WidgetInfo::labeled(Role::TextInput, true, "Main colour as #rrggbb"));
        if response.changed()
            && let Some(typed) = read(&self.mixing.text)
        {
            self.config.main = Main::Own(typed);
            self.mixing.on = true;
            // The text stays as it was typed.
            self.mixing.of = Some(typed);
            self.store();
        } else if response.lost_focus() {
            self.mixing.of = None;
        }
    }
}

/// A round sample of a colour, with a ring around the one that is chosen.
fn swatch(ui: &Ui, at: Pos2, name: &str, on: bool, p: Palette, paint: impl FnOnce(&Ui, Rect)) -> bool {
    let response = widgets::press(ui, Rect::from_center_size(at, vec2(APART, APART)), Id::unique(("swatch", name)));
    response.widget_info(|| WidgetInfo::selected(Role::RadioButton, true, on, name));
    paint(ui, Rect::from_center_size(at, vec2(SWATCH, SWATCH)));
    if on || response.hovered() {
        let ring = if on { p.text } else { p.rail };
        ui.painter().circle_stroke(at, SWATCH / 2.0 + 3.5, Stroke::new(1.75, ring));
    }
    if response.has_focus() {
        ui.painter().rect_stroke(response.rect, 6.0, Stroke::new(1.5, p.text), StrokeKind::Inside);
    }
    response.on_hover_text(name).clicked()
}

/// Every colour in a circle.
fn wheel(ui: &Ui, circle: Rect) {
    let dark = ui.visuals().dark_mode;
    let steps = 36;
    let mut mesh = Mesh::default();
    // A little smaller, because its edge is hard.
    let round = SWATCH / 2.0 - 0.25;
    for step in 0..=steps {
        let along = step as f32 / steps as f32;
        let colour: Color32 = theme::seen(theme::rainbow(along), dark);
        let way = egui::Vec2::angled(along * std::f32::consts::TAU);
        mesh.colored_vertex(circle.center() + way * round * 0.5, colour);
        mesh.colored_vertex(circle.center() + way * round, colour);
        if step < steps {
            let at = step * 2;
            mesh.add_triangle(at, at + 1, at + 2);
            mesh.add_triangle(at + 1, at + 2, at + 3);
        }
    }
    ui.painter().add(Shape::mesh(mesh));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_colour_is_read() {
        assert_eq!(read(" #D25b26 "), Some([0xd2, 0x5b, 0x26]));
        assert_eq!(read("000000"), Some([0; 3]));
        for wrong in ["", "#fff", "#12345", "#1234567", "+12345", "#12é45"] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }
}
