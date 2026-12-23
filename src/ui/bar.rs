//! The bottom bar: what is playing and the controls for it.

use super::widgets::{self, Art, Button};
use super::{Act, App, Do, Page};
use crate::api::{Repeat, Source};
use crate::engine::Cmd;
use crate::icons::{self, Icon};
use crate::model::{Kind, Named, Shelf};
use crate::theme::{self, Palette};
use eframe::egui::{
    self, Align2, FontId, Frame, Id, Panel, Popup, PopupCloseBehavior, Rect, RectAlign, Response, Ui, pos2, vec2,
};

const HEIGHT: f32 = 84.0;

impl App {
    pub(crate) fn bar(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let p = theme::palette(ui);
        Panel::bottom("bar")
            .exact_size(HEIGHT)
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE.fill(p.side))
            .show(ui, |ui| {
                let rect = ui.max_rect();
                let wide = rect.width() >= 900.0;
                let half = if wide { (rect.width() * 0.21).min(320.0) } else { 112.0 };
                let center = rect.center();
                self.song(ui, rect.with_max_x(center.x - half - 20.0), wide, acts, p);
                self.transport(ui, pos2(center.x, rect.top() + 30.0), acts, p);
                let rail = Rect::from_center_size(pos2(center.x, rect.top() + 64.0), vec2(2.0 * half - 84.0, 4.0));
                self.scrubber(ui, rail, acts, p);
                self.extras(ui, pos2(rect.right() - 18.0, center.y), wide, acts, p);
            });
    }

    /// The song's timeline, with where it is and how long it is on either side.
    fn scrubber(&mut self, ui: &Ui, rail: Rect, acts: &mut Vec<Act>, p: Palette) {
        let Some(length) = self.now.track.as_ref().map(|t| t.ms).filter(|ms| *ms > 0) else {
            ui.painter().rect_filled(rail, 2.0, p.rail);
            return;
        };
        let at = self.dragging.map_or_else(|| self.now.position(), |v| (v * length as f32) as u64).min(length);
        let clock = |x: f32, align, ms| {
            ui.painter().text(pos2(x, rail.center().y), align, theme::clock(ms), FontId::proportional(12.0), p.dim);
        };
        clock(rail.left() - 10.0, Align2::RIGHT_CENTER, at);
        clock(rail.right() + 10.0, Align2::LEFT_CENTER, length);
        let hit = rail.expand2(vec2(0.0, 8.0));
        let value = at as f32 / length as f32;
        let (response, slide) =
            widgets::slider(ui, Id::unique("seek"), hit, rail, value, 5000.0 / length as f32, "Position", p);
        if let Some(slide) = slide {
            self.dragging = (!slide.released).then_some(slide.value);
            if slide.released {
                acts.push(Act::Do(Do::Seek((slide.value * length as f32) as u64)));
            }
        }
        if let Some(at) = response.hover_pos().or(response.interact_pointer_pos()) {
            let part = ((at.x - rail.left()) / rail.width()).clamp(0.0, 1.0);
            let x = at.x.clamp(rail.left(), rail.right());
            let label = Rect::from_center_size(pos2(x, rail.top() - 20.0), vec2(46.0, 22.0));
            let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("time")));
            painter.rect_filled(label, 5.0, p.text);
            let words = theme::clock((part * length as f32) as u64);
            painter.text(label.center(), Align2::CENTER_CENTER, words, FontId::proportional(12.0), p.back);
        }
    }

    fn song(&mut self, ui: &Ui, area: Rect, wide: bool, acts: &mut Vec<Act>, p: Palette) {
        let Some(track) = &self.now.track else { return };
        let middle = area.center().y;
        let square = Rect::from_center_size(pos2(area.left() + 14.0 + 28.0, middle), vec2(56.0, 56.0));
        let mut art = Art { covers: &mut self.covers, engine: &self.engine, p };
        art.draw(ui, square, track.cover.as_ref(), false);
        let left = square.right() + 13.0;
        let room = (area.right() - left - if wide { 40.0 } else { 0.0 }).max(20.0);
        let mut title = widgets::text(ui, pos2(left, middle - 9.0), "", 13.5, 550.0, p.text, room);
        match &track.album {
            Some(album) => {
                let id = Id::unique("now-title");
                let link = widgets::link(ui, id, pos2(left, middle - 9.0), &track.name, 13.5, 550.0, p.text, room);
                title = link.rect;
                if link.clicked() {
                    acts.push(Act::Open(album_page(album, track.cover.clone(), &track.artists)));
                }
            }
            None => {
                title = title.union(widgets::text(ui, pos2(left, middle - 9.0), &track.name, 13.5, 550.0, p.text, room))
            }
        }
        let by = pos2(left, middle + 10.0);
        let by_line = match track.artists.first() {
            Some(artist) => {
                let link = widgets::link(ui, Id::unique("now-by"), by, &track.by, 12.5, 400.0, p.dim, room);
                if link.clicked() {
                    acts.push(Act::Open(artist_page(artist)));
                }
                link.rect
            }
            None => widgets::text(ui, by, &track.by, 12.5, 400.0, p.dim, room),
        };
        if track.playable && wide {
            let saved = self.saved.get(&track.uri).copied().unwrap_or(false);
            let at = pos2(title.right().max(by_line.right()) + 24.0, middle);
            if widgets::save(ui, Id::unique("save"), at, 16.0, saved, p, p.side).clicked() {
                acts.push(Act::Save(track.uri.clone(), !saved));
            }
        }
    }

    fn transport(&self, ui: &Ui, center: egui::Pos2, acts: &mut Vec<Act>, p: Palette) {
        let mut tap = |x: f32, icon, size, label: &str, on, what| {
            let button = Button { icon, size, label, on };
            let at = center + vec2(x, 0.0);
            if widgets::button(ui, Id::unique(("transport", x as i32)), at, &button, p, p.side).clicked() {
                acts.push(Act::Do(what));
            }
        };
        tap(
            -88.0,
            Icon::Shuffle,
            14.0,
            if self.now.shuffle { "Shuffle is on (S)" } else { "Shuffle is off (S)" },
            self.now.shuffle,
            Do::Shuffle,
        );
        tap(-46.0, Icon::Previous, 15.0, "Previous (Ctrl ←)", false, Do::Previous);
        tap(46.0, Icon::Next, 15.0, "Next (Ctrl →)", false, Do::Next);
        let (icon, label) = match self.now.repeat {
            Repeat::Off => (Icon::Repeat, "Repeat is off (R)"),
            Repeat::All => (Icon::Repeat, "Repeating all (R)"),
            Repeat::One => (Icon::RepeatOne, "Repeating this song (R)"),
        };
        tap(88.0, icon, 14.0, label, self.now.repeat != Repeat::Off, Do::Repeat);
        for (x, on) in [(-88.0, self.now.shuffle), (88.0, self.now.repeat != Repeat::Off)] {
            if on {
                dot(ui, center + vec2(x, 0.0), p);
            }
        }
        let (icon, label) =
            if self.now.playing { (Icon::Pause, "Pause (Space)") } else { (Icon::Play, "Play (Space)") };
        if widgets::round(ui, Id::unique("toggle"), center, 36.0, icon, label, p).clicked() {
            acts.push(Act::Do(Do::Toggle));
        }
    }

    fn extras(&mut self, ui: &Ui, right: egui::Pos2, wide: bool, acts: &mut Vec<Act>, p: Palette) {
        let mut x = right.x;
        let mut over_volume = false;
        if let Some(volume) = self.now.volume {
            if wide {
                let rail = Rect::from_min_max(pos2(x - 84.0, right.y - 1.5), pos2(x, right.y + 1.5));
                let hit = rail.expand2(vec2(4.0, 10.0));
                let (response, slide) =
                    widgets::slider(ui, Id::unique("volume"), hit, rail, f32::from(volume) / 100.0, 0.05, "Volume", p);
                if let Some(slide) = slide {
                    let new = (slide.value * 100.0).round() as u8;
                    if new != volume {
                        acts.push(Act::Do(Do::Volume(new)));
                    }
                }
                over_volume = response.hovered();
                x -= 84.0 + 16.0;
            }
            let (icon, label) = if volume == 0 { (Icon::Muted, "Unmute (M)") } else { (Icon::Volume, "Mute (M)") };
            let button = Button { icon, size: 15.0, label, on: false };
            let mute = widgets::button(ui, Id::unique("mute"), pos2(x - 6.0, right.y), &button, p, p.side);
            if mute.clicked() {
                acts.push(Act::Do(Do::Mute));
            }
            let wheel = if over_volume || mute.hovered() { ui.input(|i| i.smooth_scroll_delta().y) } else { 0.0 };
            if wheel != 0.0 {
                let new = (f32::from(volume) + wheel.signum() * 2.0).clamp(0.0, 100.0) as u8;
                acts.push(Act::Do(Do::Volume(new)));
            }
            x -= 36.0;
        }
        let device = self.now.device.clone();
        let label = device.as_ref().map_or("Choose a device".to_owned(), |d| format!("Playing on {d}"));
        // Lit only when the music comes from somewhere else.
        let on = device.is_some_and(|d| *d != *crate::soloist::DEVICE);
        let button = Button { icon: Icon::Device, size: 15.0, label: &label, on };
        let response = widgets::button(ui, Id::unique("devices"), pos2(x - 6.0, right.y), &button, p, p.side);
        if on {
            dot(ui, pos2(x - 6.0, right.y), p);
        }
        x -= 36.0;
        self.device_menu(&response, acts, p);
        // Next to the list if there is room, otherwise the queue as a page.
        let queue = Page::List(Source::Queue, None);
        let (label, on, act) = if self.roomy {
            ("Now playing and next up (N)", !self.config.hide_now_playing, Act::NowPlaying)
        } else {
            ("Next up", self.view().page == queue, Act::Open(queue))
        };
        let button = Button { icon: Icon::Panel, size: 15.0, label, on };
        if widgets::button(ui, Id::unique("panel"), pos2(x - 6.0, right.y), &button, p, p.side).clicked() {
            acts.push(act);
        }
        if on {
            dot(ui, pos2(x - 6.0, right.y), p);
        }
        x -= 36.0;
        let at = pos2(x - 6.0, right.y);
        let on = self.view().page == Page::Lyrics;
        if self.now.track.is_none() && !on {
            return icons::draw(ui.painter(), Icon::Lyrics, at, 15.0, p.rail, p.side);
        }
        let button = Button { icon: Icon::Lyrics, size: 15.0, label: "Lyrics (K)", on };
        if widgets::button(ui, Id::unique("lyrics"), at, &button, p, p.side).clicked() {
            acts.push(Act::Lyrics);
        }
        if on {
            dot(ui, at, p);
        }
    }

    fn device_menu(&mut self, anchor: &Response, acts: &mut Vec<Act>, p: Palette) {
        let id = Popup::default_response_id(anchor);
        if anchor.clicked() {
            self.engine.send(Cmd::Devices);
        }
        if std::mem::take(&mut self.pick_device) {
            Popup::open_id(&anchor.ctx, id);
        }
        Popup::menu(anchor)
            .id(id)
            .align(RectAlign::TOP_END)
            .gap(10.0)
            .close_behavior(PopupCloseBehavior::CloseOnClick)
            .show(|ui| {
                ui.set_min_width(230.0);
                ui.spacing_mut().button_padding = super::widgets::MENU_PADDING;
                ui.horizontal(|ui| {
                    ui.add_space(super::widgets::MENU_PADDING.x);
                    ui.label(egui::RichText::new("Play on").size(12.0).color(p.faint));
                });
                let Some(devices) = &self.devices else {
                    ui.label(egui::RichText::new("Looking…").color(p.dim));
                    return;
                };
                for device in devices {
                    let kind = if &*device.name == crate::soloist::DEVICE { "This computer" } else { &device.kind };
                    let button = egui::Button::selectable(device.active, &*device.name).shortcut_text(kind);
                    if ui.add(button).clicked() && !device.active {
                        self.engine.send(Cmd::Transfer(device.id.clone()));
                        self.now.device = Some(device.name.clone());
                    }
                }
                if devices.is_empty() {
                    ui.label("No device found.");
                    ui.label(
                        egui::RichText::new("Open Spotify on any device, then look again.").size(12.0).color(p.dim),
                    );
                }
                if !self.config.local_playback {
                    ui.separator();
                    if ui.button("Set up this computer…").clicked() {
                        acts.push(Act::ThisComputer);
                    }
                }
            });
    }
}

/// Tells "on" from "off" without relying on brightness alone.
fn dot(ui: &Ui, center: egui::Pos2, p: Palette) {
    ui.painter().circle_filled(center + vec2(0.0, 13.0), 1.6, p.text);
}

pub(crate) fn album_page(album: &Named, cover: Option<crate::model::Covers>, by: &[Named]) -> Page {
    let shelf = Shelf {
        kind: Kind::Album,
        id: album.id.clone(),
        name: album.name.clone(),
        detail: by.iter().map(|a| &*a.name).collect::<Vec<_>>().join(", ").into(),
        by: by.to_vec(),
        cover,
        count: None,
    };
    Page::List(Source::Album(album.id.clone()), Some(shelf))
}

pub(crate) fn artist_page(artist: &Named) -> Page {
    let shelf = Shelf {
        kind: Kind::Artist,
        id: artist.id.clone(),
        name: artist.name.clone(),
        detail: "Artist".into(),
        by: Vec::new(),
        cover: None,
        count: None,
    };
    Page::List(Source::Artist(artist.id.clone()), Some(shelf))
}
