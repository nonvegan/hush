//! The page of an artist: a few songs, then everything they made or take part in.

use super::cards::{all_of, grid, heading};
use super::lists::{EDGE, Header, SONG, STRIP, grouped, trouble};
use super::widgets::{self, Art};
use super::{Act, App, Page, TOP_SONGS};
use crate::api::{Release, Source};
use crate::model::{Named, Shelf};
use crate::theme::Palette;
use eframe::egui::{Id, Rect, ScrollArea, Sense, Ui, pos2, vec2};

/// How far below the window a part may begin to be asked for already.
const AHEAD: f32 = 200.0;
/// What the releases of an artist can be narrowed down to.
const KINDS: [Release; 3] = [Release::Albums, Release::Singles, Release::Compilations];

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
            for part in [Release::Own, Release::Guest] {
                let (failed, retry) = self.releases(ui, artist, part, shelf, acts, p);
                again = again.take().or(retry);
                // The other would only say the same.
                if failed {
                    break;
                }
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

    /// A row of releases, asked for when it comes into view. Those of their own can be narrowed down.
    /// Returns whether Spotify refused them, and what to ask for again.
    fn releases(
        &mut self,
        ui: &mut Ui,
        artist: &Named,
        part: Release,
        shelf: &Shelf,
        acts: &mut Vec<Act>,
        p: Palette,
    ) -> (bool, Option<Source>) {
        let made = |release| Source::Releases(artist.id.clone(), release);
        let own = part == Release::Own;
        let chosen = if own { self.view().made } else { part };
        if ui.cursor().top() < ui.clip_rect().bottom() + AHEAD {
            self.want(&made(chosen), 0..1);
            for release in KINDS.into_iter().filter(|_| own) {
                self.want(&made(release), 0..1);
            }
        }
        let total = |app: &Self, release| app.lists.get(&made(release)).and_then(|l| l.total);
        let source = made(chosen);
        let failed = self.lists.get(&source).and_then(|l| l.failed.clone());
        match total(self, chosen).filter(|_| failed.is_none()) {
            Some(0) if chosen == part => return (false, None),
            Some(total) => {
                let more = total > grid(ui.available_width()).0;
                if heading(ui, part.label(), more.then(|| all_of(total)).as_deref(), p) {
                    acts.push(Act::Open(Page::List(source.clone(), Some(shelf.clone()))));
                }
            }
            // Without a name, because it goes away again if there is nothing.
            None if failed.is_none() && chosen == part => drop(heading(ui, "", None, p)),
            None => drop(heading(ui, part.label(), None, p)),
        }
        if own {
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::hover());
            let mut x = rect.left() + EDGE + 4.0;
            for release in std::iter::once(Release::Own).chain(KINDS) {
                if release != chosen && total(self, release).is_none_or(|total| total == 0) {
                    continue;
                }
                let label = if release == Release::Own { "All" } else { release.label() };
                let id = Id::unique(("made", label));
                let pill = widgets::pill(ui, id, pos2(x, rect.top() + 17.0), label, release == chosen, p);
                if pill.clicked() {
                    acts.push(Act::Made(release));
                }
                x = pill.rect.right() + 8.0;
            }
        }
        if let Some(error) = failed {
            return (true, trouble(ui, &error.to_string(), error.pause(0).is_some(), p).then_some(source));
        }
        self.shelf_row(ui, &source, acts, p);
        (false, None)
    }

    fn songs_of(&mut self, ui: &mut Ui, songs: &Source, again: &mut Option<Source>, acts: &mut Vec<Act>, p: Palette) {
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
                self.top_songs(ui, songs, total, false, acts, p);
            }
            // Keeps the room, so that nothing below it jumps.
            None => {
                heading(ui, "Songs", None, p);
                ui.add_space(TOP_SONGS as f32 * SONG);
            }
        }
    }
}
