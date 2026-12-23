//! The top edge: back and forward, home, search and settings.

use super::widgets::{self, Button};
use super::{Act, App, Do, Page};
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use eframe::egui::{self, Frame, Id, Key, Panel, Rect, Ui, pos2, vec2};

const HEIGHT: f32 = 54.0;

impl App {
    pub(crate) fn top(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let p = theme::palette(ui);
        Panel::top("top")
            .exact_size(HEIGHT)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE.fill(p.side))
            .show(ui, |ui| {
                let rect = ui.max_rect();
                let y = rect.center().y;
                for (x, icon, label, there, what) in [
                    (30.0, Icon::Back, "Back (Alt ←)", self.at > 0, Do::Back),
                    (62.0, Icon::Forward, "Forward (Alt →)", self.at + 1 < self.views.len(), Do::Forward),
                ] {
                    let at = pos2(rect.left() + x, y);
                    if !there {
                        icons::draw(ui.painter(), icon, at, 15.0, p.rail, p.side);
                        continue;
                    }
                    let button = Button { icon, size: 15.0, label, on: false };
                    if widgets::button(ui, Id::unique(label), at, &button, p, p.side).clicked() {
                        acts.push(Act::Do(what));
                    }
                }

                let right = 54.0;
                let width = (rect.width() - 2.0 * right - 50.0).clamp(190.0, 420.0);
                let start = (rect.center().x - width / 2.0).min(rect.right() - right - width).max(rect.left() + 142.0);
                let field = Rect::from_min_size(pos2(start, y - 18.0), vec2(width, 36.0));
                let home = pos2(field.left() - 28.0, y);
                let here = self.view().page == Page::Home;
                ui.painter().circle_filled(home, 18.0, if here { p.chosen } else { field_fill(ui, p) });
                let button = Button { icon: Icon::Home, size: 16.0, label: "Home (Alt Home)", on: here };
                if widgets::button(ui, Id::unique("home"), home, &button, p, p.side).clicked() {
                    acts.push(Act::Open(Page::Home));
                }
                self.search_field(ui, field, p);

                let settings = Button {
                    icon: Icon::Settings,
                    size: 16.0,
                    label: "Settings (Ctrl ,)",
                    on: self.view().page == Page::Settings,
                };
                let at = pos2(rect.right() - 28.0, y);
                if widgets::button(ui, Id::unique("settings"), at, &settings, p, p.side).clicked() {
                    acts.push(Act::Open(Page::Settings));
                }
            });
    }

    fn search_field(&mut self, ui: &mut Ui, rect: Rect, p: Palette) {
        let fill = field_fill(ui, p);
        ui.painter().rect_filled(rect, 18.0, fill);
        icons::draw(ui.painter(), Icon::Search, pos2(rect.left() + 20.0, rect.center().y), 14.0, p.dim, fill);
        let clear = !self.query.is_empty();
        let end = if clear { 34.0 } else { 14.0 };
        let field = Rect::from_min_max(pos2(rect.left() + 36.0, rect.top()), rect.max - vec2(end, 0.0));
        let edit = egui::TextEdit::singleline(&mut self.query)
            .id(Id::unique("search"))
            .hint_text(egui::RichText::new("What do you want to play?").color(p.faint))
            .frame(Frame::NONE)
            .char_limit(200)
            .align(egui::Align2::LEFT_CENTER)
            .desired_width(field.width());
        let response = ui.put(field, edit);
        if response.has_focus() {
            ui.painter().rect_stroke(rect, 18.0, egui::Stroke::new(1.5, p.text), egui::StrokeKind::Inside);
        }
        if clear {
            let button = Button { icon: Icon::Close, size: 11.0, label: "Clear", on: false };
            let at = pos2(rect.right() - 18.0, rect.center().y);
            if widgets::button(ui, Id::unique("clear"), at, &button, p, fill).clicked() {
                self.query.clear();
                self.typed(true);
                self.focus_search = true;
            }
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

fn field_fill(ui: &Ui, p: Palette) -> egui::Color32 {
    if ui.visuals().dark_mode { p.hover } else { p.back }
}
