//! Small controls that egui doesn't have, drawn by hand but still named for screen readers.

use super::{Covers, hollow};
use crate::engine::Engine;
use crate::icons::{self, Icon};
use crate::model;
use crate::theme::{self, Palette};
use eframe::egui::{
    self, Color32, CornerRadius, CursorIcon, Id, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, WidgetInfo,
    pos2, vec2,
};

/// Over a cover, to make a symbol on it readable whatever the picture.
pub const VEIL: Color32 = Color32::from_black_alpha(130);
pub const ON_VEIL: Color32 = Color32::WHITE;

/// Around the words in a menu.
pub const MENU_PADDING: egui::Vec2 = egui::vec2(8.0, 3.0);

pub fn text(ui: &Ui, at: Pos2, words: &str, size: f32, weight: f32, color: Color32, width: f32) -> Rect {
    let galley = ui.painter().layout_job(theme::line(words, size, weight, color, width));
    let rect = Rect::from_min_size(pos2(at.x, at.y - galley.size().y / 2.0), galley.size());
    ui.painter().galley(rect.min, galley, color);
    rect
}

/// Text that opens something. Underlined under the pointer, otherwise plain.
#[allow(clippy::too_many_arguments)]
pub fn link(ui: &Ui, id: Id, at: Pos2, words: &str, size: f32, weight: f32, color: Color32, width: f32) -> Response {
    let galley = ui.painter().layout_job(theme::line(words, size, weight, color, width));
    let rect = Rect::from_min_size(pos2(at.x, at.y - galley.size().y / 2.0), galley.size());
    let response = press(ui, rect, id);
    response.widget_info(|| WidgetInfo::labeled(Role::Link, true, words));
    ui.painter().galley(rect.min, galley, color);
    if response.hovered() || response.has_focus() {
        ui.painter().hline(rect.x_range(), rect.bottom() - 1.0, Stroke::new(1.0, color));
    }
    response
}

/// Ends at `right`, in line with what is below it.
pub fn show_all(ui: &Ui, id: Id, right: Pos2, words: &str, p: Palette) -> Response {
    let width = ui.painter().layout_job(theme::line(words, 13.0, 500.0, p.dim, 200.0)).size().x;
    link(ui, id, right - vec2(width, 0.0), words, 13.0, 500.0, p.dim, 200.0)
}

pub struct Button<'a> {
    pub icon: Icon,
    pub size: f32,
    pub label: &'a str,
    pub on: bool,
}

pub fn button(ui: &Ui, id: Id, center: Pos2, button: &Button<'_>, p: Palette, behind: Color32) -> Response {
    tinted(ui, id, center, button, p.dim, p, behind)
}

/// A button with a colour of its own while nothing points at it.
pub fn tinted(
    ui: &Ui,
    id: Id,
    center: Pos2,
    button: &Button<'_>,
    idle: Color32,
    p: Palette,
    behind: Color32,
) -> Response {
    let rect = Rect::from_center_size(center, vec2(32.0, 32.0));
    let response = press(ui, rect, id);
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, button.on, button.label));
    let color = match button.on {
        true => p.main,
        _ if response.hovered() || response.has_focus() => p.text,
        _ => idle,
    };
    let size = button.size * if response.is_pointer_button_down_on() { 0.92 } else { 1.0 };
    icons::draw(ui.painter(), button.icon, center, size, color, behind);
    focus(ui, &response, p);
    response.on_hover_text(button.label)
}

/// Everything that does something when it is clicked shows it with the hand.
pub fn press(ui: &Ui, rect: Rect, id: Id) -> Response {
    ui.interact(rect, id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand)
}

/// The same for a song, but not for one that Spotify can't play.
pub fn press_song(ui: &Ui, rect: Rect, id: Id, playable: bool) -> Response {
    let response = ui.interact(rect, id, Sense::click());
    if playable { response.on_hover_cursor(CursorIcon::PointingHand) } else { response }
}

/// The one solid button: play and pause.
pub fn round(ui: &Ui, id: Id, center: Pos2, size: f32, icon: Icon, label: &str, p: Palette) -> Response {
    let rect = Rect::from_center_size(center, vec2(size, size));
    let response = press(ui, rect, id);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
    // Solid, because it also lies on covers.
    let fill = match (response.hovered(), ui.visuals().dark_mode) {
        (over, _) if p.main != p.text => p.main.lerp_to_gamma(p.text, if over { 0.15 } else { 0.0 }),
        (true, _) => p.text,
        (_, true) => Color32::from_gray(0xdc),
        _ => Color32::from_gray(0x2a),
    };
    let size = size * if response.is_pointer_button_down_on() { 0.96 } else { 1.0 };
    ui.painter().circle_filled(center, size / 2.0, fill);
    let nudge = if icon == Icon::Play { vec2(size * 0.01, 0.0) } else { vec2(0.0, 0.0) };
    icons::draw(ui.painter(), icon, center + nudge, size * 0.42, p.ink, fill);
    focus(ui, &response, p);
    response.on_hover_text(label)
}

pub fn save(ui: &Ui, id: Id, center: Pos2, size: f32, saved: bool, p: Palette, behind: Color32) -> Response {
    let button = Button {
        icon: if saved { Icon::Saved } else { Icon::Save },
        size,
        label: if saved { "Remove from Liked Songs" } else { "Save to Liked Songs" },
        on: saved,
    };
    self::button(ui, id, center, &button, p, behind)
}

pub fn focus(ui: &Ui, response: &Response, p: Palette) {
    if response.has_focus() {
        ui.painter().rect_stroke(response.rect, 6.0, Stroke::new(1.5, p.text), StrokeKind::Inside);
    }
}

/// Two or more of these are a choice, of which one is on.
pub fn pill(ui: &Ui, id: Id, left: Pos2, label: &str, on: bool, p: Palette) -> Response {
    let color = if on { p.ink } else { p.text };
    let galley = ui.painter().layout_job(theme::line(label, 13.0, 500.0, color, 200.0));
    let area = Rect::from_min_size(left - vec2(0.0, 15.0), vec2(galley.size().x + 26.0, 30.0));
    let response = press(ui, area, id);
    response.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, label));
    let fill = match (on, response.hovered()) {
        (true, _) => p.main,
        (_, true) => p.chosen,
        _ => p.hover,
    };
    ui.painter().rect_filled(area, 15.0, fill);
    focus(ui, &response, p);
    ui.painter().galley(area.center() - galley.size() / 2.0, galley, color);
    response
}

/// How long words get in the usual weight.
pub fn width(ui: &Ui, words: &str, size: f32) -> f32 {
    ui.painter().layout_job(theme::line(words, size, 400.0, Color32::PLACEHOLDER, f32::INFINITY)).size().x
}

pub fn pill_width(ui: &Ui, label: &str) -> f32 {
    ui.painter().layout_job(theme::line(label, 13.0, 500.0, Color32::PLACEHOLDER, 200.0)).size().x + 26.0
}

/// A box with a tick, for a row that reacts as a whole.
pub fn check(ui: &Ui, center: Pos2, on: bool, over: bool, p: Palette) {
    let square = Rect::from_center_size(center, vec2(16.0, 16.0));
    if !on {
        let pen = Stroke::new(1.25, if over { p.text } else { p.faint });
        ui.painter().rect_stroke(square, 4.0, pen, StrokeKind::Inside);
        return;
    }
    ui.painter().rect_filled(square, 4.0, p.main);
    let tick = [(-3.6, 0.2), (-1.0, 2.9), (3.8, -2.7)].map(|(x, y)| center + vec2(x, y));
    ui.painter().add(egui::Shape::line(tick.to_vec(), Stroke::new(1.75, p.ink)));
}

/// The one thing to do on a page.
pub fn primary(words: &str, p: Palette) -> egui::Button<'_> {
    egui::Button::new(egui::RichText::new(words).color(p.ink)).fill(p.main)
}

pub struct Slide {
    pub value: f32,
    pub released: bool,
}

/// A thin line to drag. `hit` is where it reacts, `rail` is where it is drawn, and `step` is how
/// far an arrow key moves it.
#[allow(clippy::too_many_arguments)]
pub fn slider(
    ui: &Ui,
    id: Id,
    hit: Rect,
    rail: Rect,
    value: f32,
    step: f32,
    name: &str,
    p: Palette,
) -> (Response, Option<Slide>) {
    let response = ui.interact(hit, id, Sense::click_and_drag()).on_hover_cursor(CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::slider(true, f64::from(value) * 100.0, name));
    let lit = response.hovered() || response.dragged() || response.has_focus();
    let thick = if lit { rail.height() + 2.0 } else { rail.height() };
    let line = Rect::from_center_size(rail.center(), vec2(rail.width(), thick));
    let x = egui::lerp(line.x_range(), value.clamp(0.0, 1.0));
    let round = thick / 2.0;
    ui.painter().rect_filled(line, round, p.rail);
    ui.painter().rect_filled(line.with_max_x(x), round, p.main);
    if lit {
        ui.painter().circle_filled(pos2(x, line.center().y), 5.5, p.main);
    }
    let pointed = response.interact_pointer_pos().map(|at| ((at.x - line.left()) / line.width()).clamp(0.0, 1.0));
    let slide = pointed
        .filter(|_| response.dragged() || response.clicked() || response.drag_stopped())
        .map(|value| Slide { value, released: response.clicked() || response.drag_stopped() });
    let mut keyed = None;
    if response.has_focus() {
        // Otherwise the arrows would move on to the next control.
        let filter = egui::EventFilter { horizontal_arrows: true, ..Default::default() };
        ui.memory_mut(|m| m.set_focus_lock_filter(id, filter));
        let steps =
            ui.input(|i| i.num_presses(egui::Key::ArrowRight) as f32 - i.num_presses(egui::Key::ArrowLeft) as f32);
        keyed = (steps != 0.0).then(|| Slide { value: (value + steps * step).clamp(0.0, 1.0), released: true });
    }
    let slide = slide.or(keyed);
    (response, slide)
}

/// What it takes to draw cover art.
pub struct Art<'a> {
    pub covers: &'a mut Covers,
    pub engine: &'a Engine,
    pub p: Palette,
}

/// The smallest picture that is still sharp at this width.
fn sharp<'c>(ui: &Ui, cover: &'c model::Covers, width: f32) -> &'c model::Text {
    match width * ui.pixels_per_point() {
        ..=72.0 => &cover.small,
        ..=360.0 => &cover.large,
        _ => &cover.full,
    }
}

impl Art<'_> {
    /// Loads a cover for a width of `last`. True once there is something of it to see.
    pub fn load(&mut self, ui: &Ui, last: f32, cover: &model::Covers) -> bool {
        self.covers.get(self.engine, sharp(ui, cover, last)).is_some()
    }

    /// Artists are round, everything else is square.
    pub fn draw(&mut self, ui: &Ui, rect: Rect, cover: Option<&model::Covers>, round: bool) {
        let radius = if round { rect.width() / 2.0 } else { (rect.width() / 14.0).clamp(4.0, 8.0) };
        self.square(ui, rect, cover, radius);
    }

    pub fn square(&mut self, ui: &Ui, rect: Rect, cover: Option<&model::Covers>, radius: impl Into<CornerRadius>) {
        self.growing(ui, rect, rect.width(), cover, radius);
    }

    /// A cover that is on its way to another size, sharp enough for a width of `last`.
    pub fn growing(
        &mut self,
        ui: &Ui,
        rect: Rect,
        last: f32,
        cover: Option<&model::Covers>,
        radius: impl Into<CornerRadius>,
    ) {
        let radius = radius.into();
        let Some(cover) = cover else {
            ui.painter().rect_filled(rect, radius, hollow(self.p));
            let size = (rect.width() * 0.34).min(48.0);
            return icons::draw(ui.painter(), Icon::Album, rect.center(), size, self.p.faint, hollow(self.p));
        };
        let url = sharp(ui, cover, last);
        // Until it is there, a smaller one that is already.
        let ready = self.covers.get(self.engine, url);
        match ready.or_else(|| self.covers.ready(&cover.large)).or_else(|| self.covers.ready(&cover.small)) {
            Some((texture, size)) => {
                // The middle of it, if it isn't square.
                let share = vec2(size.y, size.x) / size.max_elem();
                let uv = Rect::from_center_size(pos2(0.5, 0.5), share);
                let shape = egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture, uv);
                ui.painter().add(shape);
            }
            None => drop(ui.painter().rect_filled(rect, radius, hollow(self.p))),
        }
    }
}
