//! The controls for what is playing, and the bar they are in when the window is small.

use super::widgets::{self, Art, Button};
use super::{Act, App, Do, Page};
use crate::api::{Repeat, Source};
use crate::engine::Cmd;
use crate::icons::{self, Icon};
use crate::model::{Kind, Named, Shelf};
use crate::theme::{self, Palette};
use eframe::egui::{
    self, Align2, FontId, Id, Popup, PopupCloseBehavior, Pos2, Rect, RectAlign, Response, Role, Sense, Ui, WidgetInfo,
    pos2, vec2,
};

pub(super) const HEIGHT: f32 = 84.0;

/// How large the buttons for playback are, and how far from the middle.
pub(super) struct Sizes {
    pub round: f32,
    pub near: f32,
    pub far: f32,
    pub icon: f32,
}

impl App {
    /// Below everything, in a window without room for the column.
    pub(super) fn bar(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        let rect = ui.max_rect();
        let wide = rect.width() >= 900.0;
        let half = if wide { (rect.width() * 0.21).min(320.0) } else { 112.0 };
        let center = rect.center();
        self.song(ui, rect.with_max_x(center.x - half - 20.0), wide, acts, p);
        let sizes = Sizes { round: 36.0, near: 46.0, far: 88.0, icon: 15.0 };
        self.transport(ui, pos2(center.x, rect.top() + 30.0), &sizes, acts, p);
        let rail = Rect::from_center_size(pos2(center.x, rect.top() + 64.0), vec2(2.0 * half - 84.0, 4.0));
        self.scrubber(ui, rail, false, acts, p);

        let mut x = rect.right() - 18.0;
        let mut over = false;
        if self.now.volume.is_some() {
            if wide {
                let rail = Rect::from_min_max(pos2(x - 84.0, center.y - 1.5), pos2(x, center.y + 1.5));
                over = self.volume(ui, rail, acts, p);
                x -= 84.0 + 16.0;
            }
            self.mute(ui, pos2(x - 6.0, center.y), over, acts, p);
            x -= 36.0;
        }
        self.device(ui, pos2(x - 6.0, center.y), None, acts, p);
        self.toggles(ui, pos2(x - 42.0, center.y), 36.0, acts, p);
    }

    /// The song's timeline, with where it is and how long it is `below` it or on either side.
    pub(super) fn scrubber(&mut self, ui: &Ui, rail: Rect, below: bool, acts: &mut Vec<Act>, p: Palette) {
        let Some(length) = self.now.track.as_ref().map(|t| t.ms).filter(|ms| *ms > 0) else {
            ui.painter().rect_filled(rail, 2.0, p.rail);
            return;
        };
        let at = self.dragging.map_or_else(|| self.now.position(), |v| (v * length as f32) as u64).min(length);
        let clock = |x: f32, y: f32, align, ms| {
            ui.painter().text(pos2(x, y), align, theme::clock(ms), FontId::proportional(12.0), p.dim);
        };
        if below {
            clock(rail.left(), rail.center().y + 19.0, Align2::LEFT_CENTER, at);
            clock(rail.right(), rail.center().y + 19.0, Align2::RIGHT_CENTER, length);
        } else {
            clock(rail.left() - 10.0, rail.center().y, Align2::RIGHT_CENTER, at);
            clock(rail.right() + 10.0, rail.center().y, Align2::LEFT_CENTER, length);
        }
        self.seek(ui, rail, 8.0, acts, p);
    }

    /// The timeline itself. It reacts to clicks as far as `reach` above and below it.
    pub(super) fn seek(&mut self, ui: &Ui, rail: Rect, reach: f32, acts: &mut Vec<Act>, p: Palette) {
        let Some(length) = self.now.track.as_ref().map(|t| t.ms).filter(|ms| *ms > 0) else {
            ui.painter().rect_filled(rail, 2.0, p.rail);
            return;
        };
        let at = self.dragging.map_or_else(|| self.now.position(), |v| (v * length as f32) as u64).min(length);
        let hit = rail.expand2(vec2(0.0, reach));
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
        let middle = area.center().y;
        let Some(track) = &self.now.track else {
            let at = pos2(area.left() + 14.0, middle);
            widgets::text(ui, at, "Nothing is playing", 13.5, 550.0, p.dim, area.right() - at.x);
            return;
        };
        let square = Rect::from_center_size(pos2(area.left() + 14.0 + 28.0, middle), vec2(56.0, 56.0));
        let mut art = Art { covers: &mut self.covers, engine: &self.engine, p };
        art.draw(ui, square, track.cover.as_ref(), false);
        let cover = widgets::press(ui, square, Id::unique("poster"));
        cover.widget_info(|| WidgetInfo::labeled(Role::Button, true, "Next up and lyrics"));
        widgets::focus(ui, &cover, p);
        if cover.clicked() {
            acts.push(if self.large() { Act::Leave } else { Act::NowPlaying });
        }
        super::lists::menu_now(&cover, track, self.liked(), self.edits.mine.as_deref(), acts);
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

    pub(super) fn transport(&self, ui: &Ui, center: Pos2, sizes: &Sizes, acts: &mut Vec<Act>, p: Palette) {
        let Sizes { near, far, .. } = *sizes;
        let mut tap = |x: f32, icon, label: &str, on, what| {
            // The outer two are a little smaller.
            let size = if x.abs() == far { sizes.icon - 1.0 } else { sizes.icon };
            let button = Button { icon, size, label, on };
            let at = center + vec2(x, 0.0);
            let idle = if x.abs() == far { p.dim } else { p.text };
            if widgets::tinted(ui, Id::unique(("transport", x as i32)), at, &button, idle, p, p.side).clicked() {
                acts.push(Act::Do(what));
            }
            if on {
                dot(ui, at, p);
            }
        };
        let shuffle = if self.now.shuffle { "Shuffle is on (S)" } else { "Shuffle is off (S)" };
        tap(-far, Icon::Shuffle, shuffle, self.now.shuffle, Do::Shuffle);
        tap(-near, Icon::Previous, ctrl!("Previous (", "←)"), false, Do::Previous);
        tap(near, Icon::Next, ctrl!("Next (", "→)"), false, Do::Next);
        let (icon, label) = match self.now.repeat {
            Repeat::Off => (Icon::Repeat, "Repeat is off (R)"),
            Repeat::All => (Icon::Repeat, "Repeating all (R)"),
            Repeat::One => (Icon::RepeatOne, "Repeating this song (R)"),
        };
        tap(far, icon, label, self.now.repeat != Repeat::Off, Do::Repeat);
        let (icon, label) =
            if self.now.playing { (Icon::Pause, "Pause (Space)") } else { (Icon::Play, "Play (Space)") };
        if widgets::round(ui, Id::unique("toggle"), center, sizes.round, icon, label, p).clicked() {
            acts.push(Act::Do(Do::Toggle));
        }
    }

    /// Returns whether the pointer is over it, for the wheel.
    pub(super) fn volume(&self, ui: &Ui, rail: Rect, acts: &mut Vec<Act>, p: Palette) -> bool {
        let Some(volume) = self.now.volume else { return false };
        let hit = rail.expand2(vec2(4.0, 10.0));
        if self.now.fixed {
            let response = ui.interact(hit, Id::unique("volume"), Sense::hover());
            response.widget_info(|| WidgetInfo::slider(false, f64::from(volume), "Volume"));
            let round = rail.height() / 2.0;
            let loud = rail.with_max_x(rail.left() + rail.width() * f32::from(volume) / 100.0);
            ui.painter().rect_filled(rail, round, p.rail);
            ui.painter().rect_filled(loud, round, p.faint);
            response.on_hover_text(self.elsewhere());
            return false;
        }
        let (response, slide) =
            widgets::slider(ui, Id::unique("volume"), hit, rail, f32::from(volume) / 100.0, 0.05, "Volume", p);
        if let Some(slide) = slide {
            let new = (slide.value * 100.0).round() as u8;
            if new != volume {
                acts.push(Act::Do(Do::Volume(new)));
            }
        }
        response.hovered()
    }

    /// Where to change a volume that can't be changed from here.
    fn elsewhere(&self) -> String {
        format!("Change the volume on {}", self.now.device.as_deref().unwrap_or("the device itself"))
    }

    pub(super) fn mute(&self, ui: &Ui, at: Pos2, over_slider: bool, acts: &mut Vec<Act>, p: Palette) {
        let Some(volume) = self.now.volume else { return };
        let (icon, label) = if volume == 0 { (Icon::Muted, "Unmute (M)") } else { (Icon::Volume, "Mute (M)") };
        if self.now.fixed {
            let response =
                ui.interact(Rect::from_center_size(at, vec2(32.0, 32.0)), Id::unique("mute"), Sense::hover());
            response.widget_info(|| WidgetInfo::labeled(Role::Button, false, "Mute"));
            icons::draw(ui.painter(), icon, at, 16.0, p.faint, p.side);
            response.on_hover_text(self.elsewhere());
            return;
        }
        let button = Button { icon, size: 16.0, label, on: false };
        let mute = widgets::button(ui, Id::unique("mute"), at, &button, p, p.side);
        if mute.clicked() {
            acts.push(Act::Do(Do::Mute));
        }
        let steps = if over_slider || mute.hovered() { self.wheel.steps } else { 0.0 };
        if steps != 0.0 {
            let by = steps.signum() * (steps.abs() * 5.0).round().max(1.0);
            let new = (f32::from(volume) + by).clamp(0.0, 100.0) as u8;
            acts.push(Act::Do(Do::Volume(new)));
        }
    }

    /// Lyrics, what comes next, and the small window at `right`.
    pub(super) fn toggles(&self, ui: &Ui, right: Pos2, step: f32, acts: &mut Vec<Act>, p: Palette) {
        let (lyrics, next) = (right - vec2(2.0 * step, 0.0), right - vec2(step, 0.0));
        let button = Button { icon: Icon::Mini, size: 15.0, label: "Small window on top of others (P)", on: false };
        if widgets::button(ui, Id::unique("mini"), right, &button, p, p.side).clicked() {
            acts.push(Act::Mini(true));
        }
        let on = self.view().page == Page::Lyrics;
        if self.now.track.is_none() && !on {
            super::player::off(ui, Icon::Lyrics, lyrics, 15.0, p, p.side);
        } else {
            let button = Button { icon: Icon::Lyrics, size: 15.0, label: "Lyrics (K)", on };
            if widgets::button(ui, Id::unique("lyrics"), lyrics, &button, p, p.side).clicked() {
                acts.push(Act::Lyrics);
            }
        }
        if on {
            dot(ui, lyrics, p);
        }
        let on = self.view().page == Page::Playing;
        let button = Button { icon: Icon::Queue, size: 15.0, label: "Next up (N)", on };
        if widgets::button(ui, Id::unique("next-up"), next, &button, p, p.side).clicked() {
            acts.push(Act::NowPlaying);
        }
        if on {
            dot(ui, next, p);
        }
    }

    /// Where the music comes out, with the name of it if there is `room`.
    pub(super) fn device(&mut self, ui: &Ui, at: Pos2, room: Option<f32>, acts: &mut Vec<Act>, p: Palette) {
        let device = self.now.device.clone();
        let label = device.as_ref().map_or("Choose a device".to_owned(), |d| format!("Playing on {d}"));
        // Lit only when the music comes from somewhere else.
        let on = device.as_ref().is_some_and(|d| **d != *crate::soloist::device());
        let icon = if on { Icon::Speaker } else { Icon::Device };
        let id = Id::unique("devices");
        let Some(room) = room else {
            let button = Button { icon, size: 15.0, label: &label, on };
            let response = widgets::button(ui, id, at, &button, p, p.side);
            if on {
                dot(ui, at, p);
            }
            return self.device_menu(&response, RectAlign::TOP_END, acts, p);
        };
        let name = device.as_deref().unwrap_or("Choose a device");
        let left = at.x + 16.0;
        let wide = ui.painter().layout_job(theme::line(name, 13.0, 500.0, p.text, room)).size().x;
        let area = Rect::from_min_max(pos2(at.x - 16.0, at.y - 16.0), pos2(left + wide + 10.0, at.y + 16.0));
        let response = widgets::press(ui, area, id);
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &*label));
        if response.hovered() {
            ui.painter().rect_filled(area, 6.0, p.hover);
        }
        let ink = if on || response.hovered() || response.has_focus() { p.text } else { p.dim };
        icons::draw(ui.painter(), icon, at, 15.0, if on { p.main } else { ink }, p.side);
        widgets::text(ui, pos2(left, at.y), name, 13.0, 500.0, ink, room);
        widgets::focus(ui, &response, p);
        self.device_menu(&response, RectAlign::TOP_START, acts, p);
    }

    fn device_menu(&mut self, anchor: &Response, align: RectAlign, acts: &mut Vec<Act>, p: Palette) {
        let id = Popup::default_response_id(anchor);
        if anchor.clicked() {
            self.engine.send(Cmd::Devices);
        }
        if std::mem::take(&mut self.pick_device) {
            Popup::open_id(&anchor.ctx, id);
        }
        Popup::menu(anchor).id(id).align(align).gap(10.0).close_behavior(PopupCloseBehavior::CloseOnClick).show(|ui| {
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
                let kind = if &*device.name == crate::soloist::device() { "This computer" } else { &device.kind };
                let button = egui::Button::selectable(device.active, &*device.name).shortcut_text(kind);
                if ui.add(button).clicked() && !device.active {
                    self.engine.send(Cmd::Transfer(device.id.clone()));
                    self.now.device = Some(device.name.clone());
                }
            }
            if devices.is_empty() {
                ui.label("No device found.");
                ui.label(egui::RichText::new("Open Spotify on any device, then look again.").size(12.0).color(p.dim));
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
fn dot(ui: &Ui, center: Pos2, p: Palette) {
    ui.painter().circle_filled(center + vec2(0.0, 13.0), 1.6, p.main);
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
        owner: None,
        shared: false,
        form: None,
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
        owner: None,
        shared: false,
        form: None,
    };
    Page::List(Source::Artist(artist.clone()), Some(shelf))
}
