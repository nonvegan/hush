//! Above the library: home, back and forward, search and settings.

use super::player::off;
use super::widgets::{self, Button};
use super::{Act, App, Do, Page};
use crate::icons::{self, Icon};
use crate::theme::Palette;
use crate::update::State;
use eframe::egui::{self, Align2, FontId, Frame, Id, Key, Rect, Ui, pos2, vec2};

/// How wide the search field gets. Beyond that it would only be a long empty bar.
const WIDEST: f32 = 640.0;

impl App {
    pub(super) fn top(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        let rect = ui.max_rect();
        let y = rect.center().y;
        let on = self.view().page == Page::Home;
        let home = Button { icon: Icon::Home, size: 18.0, label: "Home (Alt Home)", on };
        // In line with what is below it.
        if widgets::button(ui, Id::unique("home"), pos2(rect.left() + 39.0, y), &home, p, p.back).clicked() {
            acts.push(Act::Open(Page::Home));
        }
        for (x, icon, label, there, what) in [
            (92.0, Icon::Back, "Back (Alt ←)", self.at > 0, Do::Back),
            (126.0, Icon::Forward, "Forward (Alt →)", self.at + 1 < self.views.len(), Do::Forward),
        ] {
            let at = pos2(rect.left() + x, y);
            if !there {
                off(ui, icon, at, 16.0, p, p.back);
                continue;
            }
            let button = Button { icon, size: 16.0, label, on: false };
            if widgets::button(ui, Id::unique(label), at, &button, p, p.back).clicked() {
                acts.push(Act::Do(what));
            }
        }
        let (left, right) = (rect.left() + 156.0, rect.right() - 73.0);
        let field = Rect::from_min_max(pos2(left, y - 20.0), pos2(right.min(left + WIDEST), y + 20.0));
        self.search_field(ui, field, p);
        let newer = matches!(self.updater.state(), State::Found(_));
        let settings = Button {
            icon: Icon::Settings,
            size: 17.0,
            label: if newer { "Settings: a new Hush is out" } else { ctrl!("Settings (", ",)") },
            on: self.view().page == Page::Settings,
        };
        let at = pos2(rect.right() - 41.0, y);
        if widgets::button(ui, Id::unique("settings"), at, &settings, p, p.back).clicked() {
            acts.push(Act::Open(Page::Settings));
        }
        if newer {
            ui.painter().circle_filled(at + vec2(9.0, -9.0), 3.0, p.text);
        }
    }

    fn search_field(&mut self, ui: &mut Ui, rect: Rect, p: Palette) {
        ui.painter().rect_filled(rect, 8.0, p.hover);
        icons::draw(ui.painter(), Icon::Search, pos2(rect.left() + 22.0, rect.center().y), 15.0, p.dim, p.hover);
        let clear = !self.query.is_empty();
        let end = if clear { 38.0 } else { 62.0 };
        let field = Rect::from_min_max(pos2(rect.left() + 41.0, rect.top()), rect.max - vec2(end, 0.0));
        let edit = egui::TextEdit::singleline(&mut self.query)
            .id(Id::unique("search"))
            .hint_text(egui::RichText::new("Search").color(p.dim))
            .frame(Frame::NONE)
            .char_limit(200)
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(field.width());
        let response = ui.put(field, edit);
        if response.has_focus() {
            ui.painter().rect_stroke(rect, 8.0, egui::Stroke::new(1.5, p.text), egui::StrokeKind::Inside);
        }
        if clear {
            let button = Button { icon: Icon::Close, size: 11.0, label: "Clear", on: false };
            let at = pos2(rect.right() - 20.0, rect.center().y);
            if widgets::button(ui, Id::unique("clear"), at, &button, p, p.hover).clicked() {
                self.query.clear();
                self.typed(true);
                self.focus_search = true;
            }
        } else {
            let at = pos2(rect.right() - 14.0, rect.center().y);
            ui.painter().text(at, Align2::RIGHT_CENTER, ctrl!("", "K"), FontId::proportional(12.0), p.faint);
        }
        if std::mem::take(&mut self.focus_search) {
            response.request_focus();
            // Select the old search, so that typing replaces it.
            let mut state = egui::TextEdit::load_state(ui.ctx(), response.id).unwrap_or_default();
            let all = egui::text::CCursorRange::two(
                egui::text::CCursor::default(),
                egui::text::CCursor::new(self.query.chars().count()),
            );
            state.cursor.set_char_range(Some(all));
            egui::TextEdit::store_state(ui.ctx(), response.id, state);
            self.open(Page::Search);
        } else if response.gained_focus() {
            self.open(Page::Search);
        }
        if response.changed() {
            self.open(Page::Search);
            self.typed(false);
            ui.ctx().request_repaint();
        }
        if response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
            self.typed(true);
            response.request_focus();
            ui.ctx().request_repaint();
        }
    }
}
