//! The page of an artist: a few songs, then everything they made or take part in.

use super::cards::{all_of, grid, heading};
use super::days::Line;
use super::lists::{Header, SONG, STRIP, grouped, trouble};
use super::widgets::Art;
use super::{Act, App, Page, TOP_SONGS};
use crate::api::{Release, Source};
use crate::model::{Named, Shelf, Text};
use crate::theme::Palette;
use eframe::egui::{Id, Rect, ScrollArea, Sense, Ui, vec2};

/// How far below the window a part may begin to be asked for already.
const AHEAD: f32 = 200.0;

impl App {
    /// For pictures.
    #[cfg(feature = "mock")]
    pub fn show_artist(&mut self) {
        let artist = Named { name: "Mara Quill".into(), id: "artist0".into() };
        self.open(super::bar::artist_page(&artist));
    }

    #[cfg(feature = "mock")]
    pub fn show_singles(&mut self) {
        let Page::List(Source::Artist(artist), shelf) = self.view().page.clone() else { return };
        self.open(Page::List(Source::Releases(artist.id, Release::Singles), shelf));
    }

    pub(super) fn artist(&mut self, ui: &mut Ui, artist: &Named, shelf: &Shelf, acts: &mut Vec<Act>, p: Palette) {
        let songs = Source::Artist(artist.clone());
        self.want(&songs, 0..1);
        self.want(&Source::Following, 0..1);
        let follow = self.follows(shelf);
        let total = |app: &Self, source: &Source| app.lists.get(source).and_then(|l| l.total);
        let made = |release| Source::Releases(artist.id.clone(), release);
        let parts = [(Release::Albums, "album", "albums"), (Release::Singles, "single or EP", "singles and EPs")].map(
            |(release, one, many)| {
                let total = total(self, &made(release)).filter(|total| *total > 0)?;
                Some(if total == 1 { format!("1 {one}") } else { format!("{} {many}", grouped(total)) })
            },
        );
        let detail = parts.into_iter().flatten().collect::<Vec<_>>().join(" · ");
        let room = ui.available_size();
        let mut again = None;
        let scrolled = ScrollArea::vertical().id_salt(&songs).auto_shrink(false).show(ui, |ui| {
            let height = match self.lists.get(&songs) {
                Some(list) => {
                    let mut head = Header::new(&songs, Some(shelf), list, &self.now, None);
                    head.detail = detail;
                    head.follow = follow;
                    let height = head.height(room);
                    let (rect, _) = ui.allocate_exact_size(vec2(room.x, height), Sense::hover());
                    head.draw(ui, rect, &mut Art { covers: &mut self.covers, engine: &self.engine, p }, acts);
                    height
                }
                None => 0.0,
            };
            self.songs_of(ui, &songs, &mut again, acts, p);
            self.heard_of(ui, &artist.id, acts, p);
            for release in Release::ALL {
                let source = made(release);
                if ui.cursor().top() < ui.clip_rect().bottom() + AHEAD {
                    self.want(&source, 0..1);
                }
                let list = self.lists.get(&source);
                if let Some(error) = list.and_then(|l| l.failed.clone()) {
                    heading(ui, release.label(), None, p);
                    if trouble(ui, &error.to_string(), error.pause(0).is_some(), p) {
                        again = Some(source);
                    }
                    // The others would only say the same.
                    break;
                }
                match list.and_then(|l| l.total) {
                    Some(0) => continue,
                    Some(total) => {
                        let more = total > grid(room.x).0;
                        if heading(ui, release.label(), more.then(|| all_of(total)).as_deref(), p) {
                            acts.push(Act::Open(Page::List(source.clone(), Some(shelf.clone()))));
                        }
                    }
                    // Without a name, because it goes away again if there is nothing.
                    None => drop(heading(ui, "", None, p)),
                }
                self.shelf_row(ui, &source, acts, p);
            }
            ui.add_space(8.0);
            height
        });
        if scrolled.state.clamped_offset().y > scrolled.inner - STRIP
            && let Some(list) = self.lists.get(&songs)
        {
            let rect = Rect::from_min_size(scrolled.inner_rect.min, vec2(room.x, STRIP));
            // Nothing below it may be clicked through it.
            ui.interact(rect, Id::unique("artist-strip"), Sense::click());
            ui.painter().rect_filled(rect, 0.0, p.back);
            Header::new(&songs, Some(shelf), list, &self.now, None).strip(ui, rect, acts, p);
        }
        if let Some(source) = again {
            self.lists.remove(&source);
        }
    }

    /// What the user played of them, without a word if that is nothing.
    fn heard_of(&mut self, ui: &mut Ui, artist: &Text, acts: &mut Vec<Act>, p: Palette) {
        let source = Source::Heard(artist.clone());
        self.want(&source, 0..1);
        let Some(total) = self.lists.get(&source).and_then(|l| l.total).filter(|total| *total > 0) else { return };
        heading(ui, "You played lately", None, p);
        let first = self.lines.len();
        let count = self.top_songs(ui, &source, total, first, false, acts, p);
        self.lines.extend((0..count).map(|index| Line::Song(source.clone(), index)));
    }

    fn songs_of(&mut self, ui: &mut Ui, songs: &Source, again: &mut Option<Source>, acts: &mut Vec<Act>, p: Palette) {
        self.lines.clear();
        let Some(list) = self.lists.get(songs) else { return };
        if let Some(error) = &list.failed {
            heading(ui, "Songs", None, p);
            if trouble(ui, &error.to_string(), error.pause(0).is_some(), p) {
                *again = Some(songs.clone());
            }
            return;
        }
        match list.total {
            Some(0) => {}
            Some(total) => {
                // How many there were in the last frame depends on the width of the window.
                let all = self.view().all;
                let more = all || (1..total).contains(&self.tops);
                let words = if all { "Show fewer".into() } else { all_of(total) };
                if heading(ui, "Songs", (more && total > TOP_SONGS).then_some(&*words), p) {
                    acts.push(Act::Songs(!all));
                }
                self.tops = self.top_songs(ui, songs, total, 0, false, acts, p);
                self.lines = (0..self.tops).map(|index| Line::Song(songs.clone(), index)).collect();
            }
            // Keeps the room, so that nothing below it jumps.
            None => {
                heading(ui, "Songs", None, p);
                ui.add_space(TOP_SONGS as f32 * SONG);
            }
        }
    }
}
