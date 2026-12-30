//! What belongs to the song that is playing: the songs after it, and its words.

use super::lists::{EDGE, LOADING, Row, Show, menu, note, trouble, waiting};
use super::motion::Step;
use super::player::pad;
use super::widgets::{self, Art, Button};
use super::{Act, App, Page, region};
use crate::api::Source;
use crate::icons::{self, Icon};
use crate::model::Item;
use crate::theme::{self, Palette};
use eframe::egui::{
    Align2, FontId, Id, Key, Pos2, Rect, Response, Role, ScrollArea, Sense, Stroke, Ui, Vec2, WidgetInfo, pos2, vec2,
};

pub(super) const ROW: f32 = 54.0;

impl App {
    /// `beside` the large cover, or on its own in a small window.
    pub(super) fn playing(&mut self, ui: &mut Ui, beside: bool, acts: &mut Vec<Act>, p: Palette) {
        let area = ui.max_rect();
        let behind = if beside { p.side } else { p.back };
        let pad = pad(area.width());
        let (left, right) = (area.left() + pad, area.right() - pad);
        let mut top = area.top() + 10.0;
        if beside {
            top += 62.0;
            let y = area.top() + 36.0;
            let back = Rect::from_min_size(pos2(left - 8.0, y - 18.0), vec2(90.0, 36.0));
            let response = widgets::press(ui, back, Id::unique("leave"));
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Back to the library"));
            if response.hovered() {
                ui.painter().rect_filled(back, 6.0, p.hover);
            }
            icons::draw(ui.painter(), Icon::Back, pos2(left + 6.0, y), 16.0, p.text, behind);
            widgets::text(ui, pos2(left + 22.0, y), "Library", 14.0, 550.0, p.text, 60.0);
            widgets::focus(ui, &response, p);
            if response.on_hover_text("Back to the library (N)").clicked() {
                acts.push(Act::Leave);
            }
            let search = Button { icon: Icon::Search, size: 17.0, label: ctrl!("Search (", "K)"), on: false };
            if widgets::button(ui, Id::unique("find"), pos2(right - 44.0, y), &search, p, behind).clicked() {
                self.focus_search = true;
            }
            let settings = Button { icon: Icon::Settings, size: 17.0, label: ctrl!("Settings (", ",)"), on: false };
            if widgets::button(ui, Id::unique("settings"), pos2(right - 8.0, y), &settings, p, behind).clicked() {
                acts.push(Act::Open(Page::Settings));
            }
        }
        let y = top + 10.0;
        let lyrics = self.view().page == Page::Lyrics;
        let next = tab(ui, pos2(left, y), "Next up", !lyrics, p);
        if next.clicked() && lyrics {
            acts.push(Act::NowPlaying);
        }
        let words = tab(ui, pos2(next.rect.right() + 22.0, y), "Lyrics", lyrics, p);
        if words.clicked() && !lyrics {
            acts.push(Act::Lyrics);
        }
        if let Some((name, page)) = self.origin() {
            let room = right - words.rect.right() - 28.0;
            let wide = ui.painter().layout_job(theme::line(&name, 13.0, 400.0, p.dim, room)).size().x;
            let at = pos2(right - wide, y);
            if widgets::link(ui, Id::unique("origin"), at, &name, 13.0, 400.0, p.dim, room).clicked() {
                acts.push(Act::Open(page));
            }
        }
        // Text on these starts in line with the tabs.
        let shift = pad - EDGE - 4.0;
        let below =
            Rect::from_min_max(pos2(area.left() + shift, top + 38.0), pos2(area.right() - shift, area.bottom()));
        match lyrics {
            true => region(ui, "lyrics", below, behind, |ui| self.lyrics(ui, acts, p)),
            false => region(ui, "queue", area.with_min_y(top + 38.0), behind, |ui| self.queue(ui, acts, p)),
        }
        self.motion.veil(ui, Step::Words, area.with_min_y(top + 38.0), behind);
    }

    /// The songs that come next.
    pub(super) fn queue(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        if self.now.track.is_none() {
            return note(ui, "Nothing is queued.", p);
        }
        self.want(&Source::Queue, 0..1);
        // Beside another page, that page has the selection.
        let own = self.view().page == Page::Playing;
        let selected = self.view().selected.filter(|_| own);
        let reveal = own && std::mem::take(&mut self.reveal);
        let area = ui.max_rect();
        let pad = pad(area.width());
        let Some(list) = self.lists.get(&Source::Queue) else { return };
        if let Some(error) = &list.failed {
            if trouble(ui, &error.to_string(), error.pause(0).is_some(), p) {
                self.lists.remove(&Source::Queue);
            }
            return;
        }
        if list.total.is_none() {
            return waiting(ui, list.since, LOADING, p);
        }
        if list.slots.is_empty() {
            return note(ui, "Nothing is queued.", p);
        }
        let mut art = Art { covers: &mut self.covers, engine: &self.engine, p };
        let mut wanted = Vec::new();
        ScrollArea::vertical().id_salt("queue").auto_shrink(false).show(ui, |ui| {
            for (index, slot) in list.slots.iter().enumerate() {
                let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                let chosen = selected == Some(index);
                if chosen && reveal {
                    ui.scroll_to_rect(rect, None);
                }
                let Some(Item::Track(track)) = slot else { continue };
                if !ui.is_rect_visible(rect) {
                    continue;
                }
                let rect = rect.shrink2(vec2(pad - 10.0, 0.0));
                let id = Id::unique(("next", index));
                let response = widgets::press_song(ui, rect, id, track.playable);
                response.widget_info(|| {
                    let name = format!("{}, {}", track.name, track.by);
                    WidgetInfo::selected(Role::Button, track.playable, chosen, name)
                });
                let over = response.contains_pointer() && track.playable;
                if over || chosen {
                    ui.painter().rect_filled(rect, 6.0, if chosen { p.chosen } else { p.hover });
                }
                let y = rect.center().y;
                let square = Rect::from_center_size(pos2(rect.left() + 30.0, y), Vec2::splat(40.0));
                art.draw(ui, square, track.cover.as_ref(), false);
                if over {
                    ui.painter().rect_filled(square, 4.0, widgets::VEIL);
                    icons::draw(ui.painter(), Icon::Play, square.center(), 14.0, widgets::ON_VEIL, p.side);
                }
                widgets::focus(ui, &response, p);

                let end = rect.right() - 10.0;
                let time = theme::clock(track.ms);
                let time =
                    ui.painter().text(pos2(end, y), Align2::RIGHT_CENTER, time, FontId::proportional(12.5), p.dim);
                let saved = self.saved.get(&track.uri).copied();
                let mut end = time.left() - 12.0;
                let mut on_save = false;
                if over {
                    let is = saved.unwrap_or(false);
                    let save = widgets::save(ui, id.with("save"), pos2(end - 12.0, y), 15.0, is, p, p.hover);
                    on_save = save.contains_pointer();
                    if save.clicked() {
                        wanted.push(Act::Save(track.uri.clone(), !is));
                    }
                    end -= 32.0;
                }
                let x = square.right() + 12.0;
                let ink = if track.playable { p.text } else { p.faint };
                widgets::text(ui, pos2(x, y - 8.5), &track.name, 13.5, 550.0, ink, end - x);
                widgets::text(ui, pos2(x, y + 9.5), &track.by, 12.5, 400.0, p.dim, end - x);

                let on_cover = response.interact_pointer_pos().is_some_and(|at| square.contains(at));
                let enter = response.has_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if !on_save && (response.double_clicked() || response.clicked() && on_cover || enter) {
                    wanted.push(Act::Play(Source::Queue, index));
                } else if !on_save && response.clicked() {
                    wanted.push(Act::Select(index));
                }
                let row = Row {
                    source: &Source::Queue,
                    index,
                    spot: None,
                    chosen,
                    current: false,
                    playing: false,
                    saved,
                    solo: false,
                    enter: false,
                    mine: self.edits.mine.as_deref(),
                    list: None,
                    show: Show::fitting(0.0, &Source::Queue),
                };
                menu(&response, track, &row, &mut wanted);
            }
            ui.add_space(10.0);
        });
        acts.extend(wanted.into_iter().filter(|act| own || !matches!(act, Act::Select(_))));
    }
}

fn tab(ui: &Ui, left: Pos2, label: &str, on: bool, p: Palette) -> Response {
    let color = if on { p.text } else { p.dim };
    let galley = ui.painter().layout_job(theme::line(label, 15.0, 600.0, color, 200.0));
    let rect = Rect::from_min_max(left - vec2(0.0, 14.0), left + vec2(galley.size().x, 18.0));
    let response = widgets::press(ui, rect, Id::unique(("view", label)));
    response.widget_info(|| WidgetInfo::selected(Role::Tab, true, on, label));
    let color = if response.hovered() { p.text } else { color };
    widgets::text(ui, left, label, 15.0, 600.0, color, 200.0);
    if on {
        ui.painter().hline(rect.x_range(), rect.bottom() - 1.0, Stroke::new(2.0, p.main));
    }
    widgets::focus(ui, &response, p);
    response
}
