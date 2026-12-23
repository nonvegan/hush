//! The right column: the song that is playing, large, and what comes next.

use super::bar::{album_page, artist_page};
use super::lists::{Row, Show, menu};
use super::widgets::{self, Art, Button};
use super::{Act, App, Page};
use crate::api::Source;
use crate::icons::{self, Icon};
use crate::model::Item;
use crate::theme;
use eframe::egui::{Frame, Id, Panel, Rect, Role, ScrollArea, Sense, Ui, WidgetInfo, pos2, vec2};

const WIDTH: f32 = 304.0;
const EDGE: f32 = 18.0;
const ROW: f32 = 50.0;

impl App {
    pub(crate) fn now_playing(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        if self.config.hide_now_playing || !self.roomy || self.now.track.is_none() {
            return;
        }
        self.want(&Source::Queue, 0..1);
        let p = theme::palette(ui);
        let Some(track) = &self.now.track else { return };
        let mut art = Art { covers: &mut self.covers, engine: &self.engine, p };
        Panel::right("now")
            .exact_size(WIDTH)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE.fill(p.side))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
                let rect = ui.max_rect();
                let (left, right) = (rect.left() + EDGE, rect.right() - EDGE);
                let y = rect.top() + 18.0;
                let elsewhere = self.now.device.as_ref().filter(|d| ***d != *crate::soloist::DEVICE);
                let words = elsewhere.map_or("Now playing".to_owned(), |d| format!("Playing on {d}"));
                widgets::text(ui, pos2(left, y), &words, 14.0, 600.0, p.text, right - left - 30.0);
                let close = Button { icon: Icon::Close, size: 12.0, label: "Hide (N)", on: false };
                if widgets::button(ui, Id::unique("hide-now"), pos2(right - 6.0, y), &close, p, p.side).clicked() {
                    acts.push(Act::NowPlaying);
                }

                let side = right - left;
                let cover = Rect::from_min_size(pos2(left, rect.top() + 42.0), vec2(side, side));
                art.draw(ui, cover, track.cover.as_ref(), false);
                let y = cover.bottom() + 26.0;
                let room = side - 36.0;
                match &track.album {
                    Some(album) => {
                        let id = Id::unique("panel-title");
                        if widgets::link(ui, id, pos2(left, y), &track.name, 19.0, 700.0, p.text, room).clicked() {
                            acts.push(Act::Open(album_page(album, track.cover.clone(), &track.artists)));
                        }
                    }
                    None => drop(widgets::text(ui, pos2(left, y), &track.name, 19.0, 700.0, p.text, room)),
                }
                let by = pos2(left, y + 24.0);
                match track.artists.first() {
                    Some(artist) => {
                        let id = Id::unique("panel-by");
                        if widgets::link(ui, id, by, &track.by, 13.5, 400.0, p.dim, room).clicked() {
                            acts.push(Act::Open(artist_page(artist)));
                        }
                    }
                    None => drop(widgets::text(ui, by, &track.by, 13.5, 400.0, p.dim, room)),
                }
                if track.playable {
                    let saved = self.saved.get(&track.uri).copied().unwrap_or(false);
                    let at = pos2(right - 10.0, y + 10.0);
                    if widgets::save(ui, Id::unique("panel-save"), at, 18.0, saved, p, p.side).clicked() {
                        acts.push(Act::Save(track.uri.clone(), !saved));
                    }
                }

                let Some(list) = self.lists.get(&Source::Queue).filter(|l| !l.slots.is_empty()) else { return };
                let y = by.y + 42.0;
                widgets::text(ui, pos2(left, y), "Next up", 14.0, 600.0, p.text, 160.0);
                if widgets::show_all(ui, Id::unique("queue-all"), pos2(right, y), p).clicked() {
                    acts.push(Act::Open(Page::List(Source::Queue, None)));
                }
                let area = Rect::from_min_max(pos2(rect.left() + EDGE - 8.0, y + 18.0), rect.max - vec2(8.0, 0.0));
                if area.height() < ROW {
                    return;
                }
                ui.scope_builder(eframe::egui::UiBuilder::new().max_rect(area), |ui| {
                    let count = list.slots.len();
                    ScrollArea::vertical().id_salt("next").auto_shrink(false).show_rows(ui, ROW, count, |ui, rows| {
                        for index in rows {
                            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                            let Some(Item::Track(track)) = &list.slots[index] else { continue };
                            let response = ui.interact(rect, Id::unique(("next", index)), Sense::click());
                            let name = || format!("{}, {}", track.name, track.by);
                            response.widget_info(|| WidgetInfo::labeled(Role::Button, track.playable, name()));
                            let square =
                                Rect::from_center_size(pos2(rect.left() + 27.0, rect.center().y), vec2(38.0, 38.0));
                            let over = response.contains_pointer() && track.playable;
                            if over {
                                ui.painter().rect_filled(rect, 8.0, p.hover);
                            }
                            art.draw(ui, square, track.cover.as_ref(), false);
                            if over {
                                ui.painter().rect_filled(square, 4.0, widgets::VEIL);
                                icons::draw(ui.painter(), Icon::Play, square.center(), 14.0, widgets::ON_VEIL, p.side);
                            }
                            widgets::focus(ui, &response, p);
                            let (x, y) = (square.right() + 11.0, rect.center().y);
                            let room = rect.right() - x - 8.0;
                            widgets::text(ui, pos2(x, y - 8.5), &track.name, 13.0, 500.0, p.text, room);
                            widgets::text(ui, pos2(x, y + 9.0), &track.by, 12.0, 400.0, p.dim, room);
                            let on_cover = response.interact_pointer_pos().is_some_and(|at| square.contains(at));
                            if response.double_clicked() || response.clicked() && on_cover {
                                acts.push(Act::Play(Source::Queue, index));
                            }
                            let row = Row {
                                source: &Source::Queue,
                                index,
                                chosen: false,
                                current: false,
                                playing: false,
                                saved: self.saved.get(&track.uri).copied(),
                                solo: false,
                                enter: false,
                                show: Show::fitting(0.0, &Source::Queue),
                            };
                            menu(&response, track, &row, acts);
                        }
                    });
                });
            });
    }
}
