//! The column on the right: the song that is playing, as large as the window allows, and the
//! controls for it. They stay where they are when the cover grows into the rest of the window.

use super::bar::{Sizes, album_page, artist_page};
use super::motion::Step;
use super::playing::ROW;
use super::widgets::{self, Art};
use super::{Act, App, region};
use crate::icons::{self, Icon};
use crate::theme::{self, Palette};
use eframe::egui::{Id, Pos2, Rect, Role, Stroke, Ui, Vec2, WidgetInfo, emath::GuiRounding, pos2, vec2};

/// The least height for the title and the controls, and what they get if there is plenty.
const TIGHT: f32 = 290.0;
const DECK: f32 = 320.0;
/// The heading of the next songs, which go between the cover and the controls if two or more fit.
const NEXT: f32 = 48.0;

/// How wide the column is. Nothing if the window is too small for one.
pub(super) fn column(window: Vec2) -> Option<f32> {
    if window.x < 900.0 || window.y < 600.0 {
        return None;
    }
    // With this width the large cover fills the rest of the window exactly.
    let exact = window.x - window.y;
    let fills = (0.33..=0.42).contains(&(exact / window.x));
    let width = if fills { exact } else { window.x * 0.375 };
    let width = width.min(window.y - TIGHT).clamp(330.0, 640.0);
    // A slightly smaller cover is worth it if that makes room for the next songs.
    let lower = window.y - DECK - NEXT - 2.0 * ROW;
    let width = if !fills && ((width * 0.85).max(330.0)..width).contains(&lower) { lower } else { width };
    Some(width.round())
}

/// The distance from the sides of the column to what is in it.
pub(super) fn pad(width: f32) -> f32 {
    if width < 420.0 { 24.0 } else { 32.0 }
}

impl App {
    pub(super) fn player(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        let area = ui.max_rect();
        let cover = Rect::from_min_size(area.min, Vec2::splat(area.width()));
        // Whole rows only. The controls get the rest.
        let rows = ((area.bottom() - cover.bottom() - DECK - NEXT) / ROW).floor();
        let roomy = rows >= 2.0;
        let line = cover.bottom() + if roomy { NEXT + rows * ROW } else { 0.0 };
        let (above, deck) = area.split_top_bottom_at_y(line);
        if self.large() {
            region(ui, "playing", above, p.side, |ui| self.playing(ui, true, acts, p));
            ui.painter().hline(area.x_range(), line, Stroke::new(1.0, p.line));
        } else {
            self.poster(ui, cover, 0.0, "Make the cover large", acts, p);
            if roomy {
                let next = above.with_min_y(cover.bottom());
                region(ui, "next", next, p.side, |ui| {
                    let at = pos2(next.left() + pad(next.width()), next.top() + 28.0);
                    widgets::text(ui, at, "Next up", 15.0, 600.0, p.text, 200.0);
                    let rows = next.with_min_y(next.top() + NEXT);
                    region(ui, "next-rows", rows, p.side, |ui| self.queue(ui, acts, p));
                });
                ui.painter().hline(area.x_range(), line, Stroke::new(1.0, p.line));
            }
        }
        self.motion.veil(ui, Step::Cover, above, p.side);
        self.deck(ui, deck, acts, p);
    }

    /// The cover on its own, beside the column.
    pub(super) fn large_cover(&mut self, ui: &Ui, acts: &mut Vec<Act>, p: Palette) {
        let area = ui.max_rect();
        let fills = (area.width() - area.height()).abs() < 4.0;
        let side = if fills { area.height() } else { (area.size().min_elem() * 0.86).min(800.0) };
        let rect = if fills { area } else { Rect::from_center_size(area.center(), Vec2::splat(side)) };
        let rect = rect.round_to_pixels(ui.pixels_per_point());
        self.poster(ui, rect, if fills { 0.0 } else { 8.0 }, "Make the cover small", acts, p);
    }

    /// A cover that switches between large and small.
    fn poster(&mut self, ui: &Ui, rect: Rect, radius: f32, label: &str, acts: &mut Vec<Act>, p: Palette) {
        let Some(track) = &self.now.track else {
            ui.painter().rect_filled(rect, radius, p.hover);
            return icons::mark(ui.painter(), rect.center(), rect.width() * 0.2, p.rail);
        };
        let mut art = Art { covers: &mut self.covers, engine: &self.engine, p };
        art.square(ui, rect, track.cover.as_ref(), radius);
        self.pulse(ui, rect, radius);
        let Some(track) = &self.now.track else { return };
        let response = widgets::press(ui, rect, Id::unique("poster"));
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
        widgets::focus(ui, &response, p);
        if response.clicked() {
            acts.push(if self.large() { Act::Leave } else { Act::NowPlaying });
        }
        super::lists::menu_now(&response, track, self.liked(), self.edits.mine.as_deref(), acts);
    }

    fn deck(&mut self, ui: &mut Ui, area: Rect, acts: &mut Vec<Act>, p: Palette) {
        let pad = pad(area.width());
        let narrow = pad < 32.0;
        // Of the height that is left over, the title gets some too.
        let top = area.top() + ((area.height() - DECK) / 4.0).max(0.0);
        let (left, right) = (area.left() + pad, area.right() - pad);
        self.title(ui, pos2(left, top), right, acts, p);

        let rail = Rect::from_min_max(pos2(left, top + 106.0), pos2(right, top + 110.0));
        self.scrubber(ui, rail, true, acts, p);

        let foot = area.bottom() - 36.0;
        let center = pos2(area.center().x, (top + 136.0 + foot - 18.0) / 2.0);
        let sizes = match narrow {
            true => Sizes { round: 52.0, near: 62.0, far: 112.0, icon: 18.0 },
            false if area.width() < 560.0 => Sizes { round: 60.0, near: 72.0, far: 130.0, icon: 20.0 },
            false => Sizes { round: 64.0, near: 84.0, far: 154.0, icon: 21.0 },
        };
        self.transport(ui, center, &sizes, acts, p);

        let slide = if narrow { 64.0 } else { 84.0 };
        let mut over = false;
        if self.now.volume.is_some() {
            let rail = Rect::from_min_max(pos2(right - slide, foot - 2.0), pos2(right, foot + 2.0));
            over = self.volume(ui, rail, acts, p);
        }
        // Some devices don't let their volume be changed.
        let x = if self.now.volume.is_some() { right - slide - 20.0 } else { right + 32.0 };
        self.mute(ui, pos2(x, foot), over, acts, p);
        let step = if narrow { 30.0 } else { 32.0 };
        self.toggles(ui, pos2(x - 8.0 - step, foot), step, acts, p);
        let room = x - 8.0 - 3.0 * step - 28.0 - (left + 24.0);
        // A name of three letters helps nobody.
        self.device(ui, pos2(left + 8.0, foot), Some(room).filter(|room| *room >= 56.0), acts, p);
    }

    fn title(&mut self, ui: &Ui, at: Pos2, right: f32, acts: &mut Vec<Act>, p: Palette) {
        let (name, by) = (at + vec2(0.0, 42.0), at + vec2(0.0, 72.0));
        let Some(track) = &self.now.track else {
            widgets::text(ui, name, "Nothing is playing", 24.0, 700.0, p.dim, right - at.x);
            widgets::text(ui, by, "Choose something to play.", 14.5, 400.0, p.dim, right - at.x);
            return;
        };
        let room = right - at.x - if track.playable { 40.0 } else { 0.0 };
        // Long names get smaller letters before they get cut off.
        let fits = |size: &f32| {
            ui.painter().layout_job(theme::line(&track.name, *size, 700.0, p.text, f32::INFINITY)).size().x <= room
        };
        let size = [28.0, 24.0].into_iter().find(fits).unwrap_or(21.0);
        match &track.album {
            Some(album) => {
                let id = Id::unique("deck-title");
                if widgets::link(ui, id, name, &track.name, size, 700.0, p.text, room).clicked() {
                    acts.push(Act::Open(album_page(album, track.cover.clone(), &track.artists)));
                }
            }
            None => drop(widgets::text(ui, name, &track.name, size, 700.0, p.text, room)),
        }
        // Both get a fair part of the line.
        let album = track.album.as_ref().filter(|a| a.name != track.name);
        let share = if album.is_some() { room * 0.6 } else { room };
        let mut end = match track.artists.first() {
            Some(artist) => {
                let link = widgets::link(ui, Id::unique("deck-by"), by, &track.by, 14.5, 500.0, p.dim, share);
                if link.clicked() {
                    acts.push(Act::Open(artist_page(artist)));
                }
                link.rect.right()
            }
            None => widgets::text(ui, by, &track.by, 14.5, 500.0, p.dim, share).right(),
        };
        if let Some(album) = album {
            if end > at.x {
                end = widgets::text(ui, pos2(end + 7.0, by.y), "·", 14.5, 400.0, p.dim, 20.0).right() + 7.0;
            }
            let id = Id::unique("deck-album");
            let room = at.x + room - end;
            if widgets::link(ui, id, pos2(end, by.y), &album.name, 14.5, 400.0, p.dim, room).clicked() {
                acts.push(Act::Open(album_page(album, track.cover.clone(), &track.artists)));
            }
        }
        if track.playable {
            let saved = self.saved.get(&track.uri).copied().unwrap_or(false);
            let at = pos2(right - 11.0, at.y + 54.0);
            if widgets::save(ui, Id::unique("save"), at, 20.0, saved, p, p.side).clicked() {
                acts.push(Act::Save(track.uri.clone(), !saved));
            }
        }
    }

    /// Whether the open page is about the song that is playing.
    pub(super) fn large(&self) -> bool {
        matches!(self.view().page, super::Page::Playing | super::Page::Lyrics)
    }

    /// What the song was started from, if that has a name, and the page of it.
    pub(super) fn origin(&self) -> Option<(crate::model::Text, super::Page)> {
        use crate::api::Source;
        use crate::model::Item;
        let context = self.now.context.as_deref()?;
        let lists = [Source::Playlists, Source::Albums];
        let shelves = lists.iter().filter_map(|s| self.lists.get(s)).flat_map(|l| &l.slots);
        let id = context.rsplit(':').next()?;
        let shelf = shelves.flatten().find_map(|item| match item {
            Item::Shelf(shelf) if *shelf.id == *id => Some(shelf),
            _ => None,
        });
        if let Some(shelf) = shelf {
            return Some((shelf.name.clone(), super::shelf_page(shelf)));
        }
        let track = self.now.track.as_ref()?;
        let album = track.album.as_ref().filter(|a| *a.id == *id)?;
        Some((album.name.clone(), album_page(album, track.cover.clone(), &track.artists)))
    }
}

/// For a control that can't be used now.
pub(super) fn off(ui: &Ui, icon: Icon, at: Pos2, size: f32, p: Palette, behind: eframe::egui::Color32) {
    icons::draw(ui.painter(), icon, at, size, p.rail, behind);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_large_cover_fills_common_windows_and_the_controls_always_fit() {
        for (w, h, wide) in
            [(1280.0, 800.0, 480.0), (1440.0, 900.0, 540.0), (1080.0, 720.0, 360.0), (1920.0, 1080.0, 604.0)]
        {
            assert_eq!(column(vec2(w, h)), Some(wide));
        }
        assert_eq!(column(vec2(899.0, 800.0)), None);
        assert_eq!(column(vec2(1280.0, 599.0)), None);
        for w in (900..3840).step_by(20) {
            for h in (600..2160).step_by(20) {
                let (w, h) = (w as f32, h as f32);
                let wide = column(vec2(w, h)).unwrap();
                assert!(wide >= 330.0 && w - wide >= 560.0, "{w} {h}: {wide}");
                assert!(h - wide >= 270.0, "{w} {h}: {wide}");
            }
        }
    }
}
