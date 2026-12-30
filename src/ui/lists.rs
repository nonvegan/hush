//! The main area: a header and one long list. Only the rows on screen exist.

use super::bar::{album_page, artist_page};
use super::cards;
use super::edit::{self, Ask, Carry, Held, Mine, Own, Rows};
use super::motion;
use super::widgets::{self, Art, Button};
use super::{Act, App, Do, List, Page};
use crate::api::{Release, Source, Tab};
use crate::engine::Playing;
use crate::icons::{self, Icon};
use crate::model::{Item, Kind, Shelf, Text, Track, link};
use crate::theme::{self, Palette};
use eframe::egui::{
    self, Align2, FontId, Frame, Id, Key, Popup, Rect, Role, ScrollArea, Sense, Stroke, StrokeKind, Ui, UiBuilder,
    WidgetInfo, pos2, vec2,
};
use std::time::{Duration, Instant};

/// A song with its cover, and one inside an album, where the cover is at the top already.
pub(super) const SONG: f32 = 52.0;
const PLAIN: f32 = 42.0;
pub(super) const EDGE: f32 = 28.0;
/// How far the highlight of a row stays from the sides.
pub(super) const INSET: f32 = 20.0;
/// The names of the columns.
const TITLES: f32 = 34.0;
/// What stays of the header once it has scrolled away.
pub(super) const STRIP: f32 = 56.0;
/// The header in a small window, with the buttons beside the name.
const COMPACT: f32 = LEAD + 84.0 + 16.0;
/// Above the first thing on a page.
const LEAD: f32 = 16.0;
/// The row of buttons below the cover in the header.
const BUTTONS: f32 = 76.0;

impl App {
    pub(super) fn main(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        match self.view().page.clone() {
            Page::Home => self.home(ui, acts, p),
            Page::Settings => self.settings(ui, acts, p),
            Page::Playing | Page::Lyrics => self.playing(ui, false, acts, p),
            Page::Search => {
                self.tabs(ui, p);
                match self.source() {
                    Some(Source::Search(query, _)) if self.tab.is_none() => self.everything(ui, &query, acts, p),
                    Some(source) => self.list(ui, &source, None, false, acts, p),
                    None if self.query.trim().is_empty() => {
                        note(ui, "Find songs, albums, artists and playlists.", p);
                    }
                    None => {
                        let source = Source::Search(self.query.trim().into(), self.tab.unwrap_or(Tab::Songs));
                        if let Some(list) = self.lists.get(&source) {
                            waiting(ui, list.since, LOADING, p);
                        }
                    }
                }
            }
            Page::List(Source::Artist(artist), Some(shelf)) => self.artist(ui, &artist, &shelf, acts, p),
            Page::List(source, shelf) => self.list(ui, &source, shelf.as_ref(), true, acts, p),
        }
    }

    fn tabs(&mut self, ui: &mut Ui, p: Palette) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
        let mut x = rect.left() + EDGE + 4.0;
        for tab in std::iter::once(None).chain(Tab::ALL.map(Some)) {
            let label = tab.map_or("All", Tab::label);
            let at = pos2(x, rect.top() + LEAD + 15.0);
            let pill = widgets::pill(ui, Id::unique(("tab", label)), at, label, self.tab == tab, p);
            if pill.clicked() {
                self.choose_tab(tab);
            }
            x = pill.rect.right() + 8.0;
        }
    }

    fn list(
        &mut self,
        ui: &mut Ui,
        source: &Source,
        shelf: Option<&Shelf>,
        with_header: bool,
        acts: &mut Vec<Act>,
        p: Palette,
    ) {
        self.want(source, 0..1);
        let selected = self.view().selected;
        let reveal = std::mem::take(&mut self.reveal);
        let Some(list) = self.lists.get(source) else { return };
        let editable = self.editable(source);
        if editable.is_none() && self.edits.mine.is_some() && matches!(source, Source::Playlist(_)) {
            // It may be the user's own and only be further down in the library.
            acts.push(Act::AllPlaylists);
        }
        let mut art = Art { covers: &mut self.covers, engine: &self.engine, p };
        let head = Header::new(source, shelf, list, &self.now, self.edits.mine.as_deref());
        let width = ui.available_width();
        let head_height = if with_header { head.height(ui.available_size()) } else { 0.0 };

        if list.failed.is_some() || list.total.is_none_or(|n| n == 0) {
            if with_header {
                let (rect, _) = ui.allocate_exact_size(vec2(width, head_height), Sense::hover());
                head.draw(ui, rect, &mut art, acts);
            }
            if let Some(error) = &list.failed {
                if trouble(ui, &error.to_string(), error.pause(0).is_some(), p) {
                    self.lists.remove(source);
                }
            } else if list.total.is_none() {
                waiting(ui, list.since, LOADING, p);
            } else {
                let words = match source {
                    Source::Search(..) => "Nothing found.",
                    _ => "Nothing here yet.",
                };
                note(ui, words, p);
            }
            return;
        }

        if *source == Source::Recent {
            ScrollArea::vertical().id_salt(source).auto_shrink(false).show(ui, |ui| {
                let rect = Rect::from_min_size(ui.max_rect().min, vec2(width, head_height));
                let mut art = Art { covers: &mut self.covers, engine: &self.engine, p };
                head.draw(ui, rect, &mut art, acts);
                if let Some(row) = self.days(ui, head_height, acts, p).filter(|_| reveal) {
                    ui.scroll_to_rect(row.expand2(vec2(0.0, STRIP)), None);
                }
            });
            self.columns = 1;
            return;
        }

        let shelves = matches!(source, Source::Albums | Source::Playlists | Source::Releases(..))
            || matches!(source, Source::TopArtists | Source::Following)
            || matches!(source, Source::Search(_, tab) if *tab != Tab::Songs);
        let show = Show::fitting(width, source);
        let (columns, card, height) = match shelves {
            true => cards::grid(width),
            false => (1, 0.0, if show.cover { SONG } else { PLAIN }),
        };
        let titles = if shelves { 0.0 } else { TITLES };
        let count = list.slots.len();
        let rows = count.div_ceil(columns);
        let current = self.now.track.as_ref().map(|t| &t.uri);
        let mut seen = 0..1;
        let mut held = Held::Still;
        ScrollArea::vertical().id_salt(source).auto_shrink(false).show_viewport(ui, |ui, view| {
            let above = head_height + titles;
            ui.set_height(above + rows as f32 * height + 20.0);
            let area = ui.max_rect();
            let clip = ui.clip_rect();
            // The titles stay in sight, below a strip with the name once the header is gone.
            let gone = with_header && view.min.y > head_height - STRIP;
            let strip = if gone { STRIP } else { 0.0 };
            let line = (area.top() + head_height).max(clip.top() + strip);

            if let (true, Some(selected)) = (reveal, selected) {
                let y = area.top() + above + (selected / columns) as f32 * height;
                // Counts what covers the top of the list.
                let y = y - if selected < columns {
                    above
                } else {
                    strip.max(STRIP * f32::from(u8::from(with_header))) + titles
                };
                let end = area.top() + above + (selected / columns + 1) as f32 * height + 4.0;
                ui.scroll_to_rect(Rect::from_x_y_ranges(area.x_range(), y..=end), None);
            }

            let row_at = |y: f32| ((y - above) / height).max(0.0);
            let first = row_at(view.min.y).floor() as usize;
            let last = (row_at(view.max.y).ceil() as usize).min(rows);
            seen = first * columns..(last * columns).clamp(first * columns, count);

            let mut body = ui.new_child(UiBuilder::new().max_rect(area));
            body.set_clip_rect(clip.with_min_y(clip.top().max(line + titles)));
            for index in seen.clone() {
                let y = area.top() + above + (index / columns) as f32 * height;
                let id = Id::unique(("row", index));
                let chosen = selected == Some(index);
                if shelves {
                    let rect = cards::place(area, index % columns, y + 8.0, card);
                    match &list.slots[index] {
                        Some(Item::Shelf(shelf)) => {
                            if cards::card(
                                &body,
                                rect,
                                id,
                                shelf,
                                chosen,
                                cards::About::of(source),
                                &self.now,
                                Own { pinned: &self.config.pinned, mine: self.edits.mine.as_deref() },
                                &mut art,
                                acts,
                            ) {
                                acts.push(Act::Select(index));
                                acts.push(Act::Play(source.clone(), index));
                            }
                        }
                        _ => {
                            let square = Rect::from_min_size(rect.min, vec2(card, card));
                            body.painter().rect_filled(square, 6.0, p.hover);
                        }
                    }
                    continue;
                }
                let rect =
                    Rect::from_min_size(pos2(area.left(), y), vec2(area.width(), height)).shrink2(vec2(INSET, 0.0));
                match &list.slots[index] {
                    Some(Item::Track(track)) => {
                        let row = Row {
                            source,
                            index,
                            spot: None,
                            chosen,
                            current: current == Some(&track.uri),
                            playing: self.now.playing,
                            saved: self.saved.get(&track.uri).copied(),
                            // On an album by one artist the name is already at the top.
                            solo: matches!(shelf, Some(s) if s.kind == Kind::Album && s.by == track.artists),
                            enter: false,
                            mine: self.edits.mine.as_deref(),
                            list: editable.as_ref(),
                            show,
                        };
                        song(&body, rect, id, track, &row, &mut art, acts);
                    }
                    _ => {
                        // A quiet stand-in while the row is on its way.
                        let at = Columns::of(rect, show);
                        if show.cover {
                            body.painter().rect_filled(at.cover, 4.0, p.hover);
                        }
                        let bar = pos2(at.title, rect.center().y - 4.0);
                        let bar = Rect::from_min_size(bar, vec2(90.0 + (index * 37 % 110) as f32, 8.0));
                        body.painter().rect_filled(bar, 4.0, p.hover);
                    }
                }
            }

            if let Some(carry) = self.edits.carry.as_ref().filter(|carry| carry.source == *source) {
                let clip = clip.with_min_y(clip.top().max(line + titles));
                let rows = Rows { area, clip, top: area.top() + above, height, count };
                held = edit::held(ui, carry, &rows, p);
            }

            if with_header && view.min.y < head_height {
                let rect = Rect::from_min_size(area.min, vec2(area.width(), head_height));
                head.draw(ui, rect, &mut art, acts);
            }
            if gone {
                let rect = Rect::from_min_size(pos2(area.left(), clip.top()), vec2(area.width(), STRIP));
                ui.painter().rect_filled(rect, 0.0, p.back);
                head.strip(ui, rect, acts, p);
            }
            if !shelves {
                let rect = Rect::from_min_size(pos2(area.left(), line), vec2(area.width(), titles));
                ui.painter().rect_filled(rect, 0.0, p.back);
                column_titles(ui, rect.shrink2(vec2(INSET, 0.0)), show, p);
            } else if gone {
                ui.painter().hline(area.x_range(), line, Stroke::new(1.0, p.line));
            }
        });
        self.columns = columns;
        if let (Held::Dropped(to), Some(list), Some(carry)) = (&held, editable, &self.edits.carry) {
            acts.push(Act::Shift(list, carry.from, *to));
        }
        if !matches!(held, Held::Still) {
            self.edits.carry = None;
        }
        // Ask a little ahead of the scroll position.
        self.want(source, seen.start.saturating_sub(10)..seen.end + 25);
    }
}

/// What the top of a list says and offers.
pub(super) struct Header<'a> {
    source: &'a Source,
    shelf: Option<&'a Shelf>,
    name: Text,
    kind: &'static str,
    pub detail: String,
    /// Can be started as a whole.
    starts: bool,
    /// Has songs that can be shuffled.
    songs: bool,
    /// Plays right now, or is paused.
    plays: bool,
    paused: bool,
    /// Belongs to the user, who can rename and delete it.
    own: bool,
    /// The place for new playlists.
    adds: bool,
    /// Whether the user follows this artist, if that is known.
    pub follow: Option<bool>,
}

impl<'a> Header<'a> {
    pub fn new(source: &'a Source, shelf: Option<&'a Shelf>, list: &List, now: &Playing, mine: Option<&Mine>) -> Self {
        let total = list.total.or(shelf.and_then(|s| s.count));
        let unit = match source {
            Source::Albums => "album",
            Source::Playlists => "playlist",
            Source::Releases(_, Release::Singles) => "release",
            Source::Releases(..) => "album",
            Source::TopArtists | Source::Following => "artist",
            _ => "song",
        };
        let mut parts = Vec::new();
        if let Some(shelf) = shelf.filter(|s| s.kind != Kind::Artist && !s.detail.is_empty()) {
            parts.push(shelf.detail.to_string());
        }
        if let Some(total) = total.filter(|_| !matches!(source, Source::Artist(_))) {
            parts.push(count(total, unit));
        }
        match source {
            Source::TopSongs | Source::TopArtists => parts.push("last 4 weeks".into()),
            Source::Recent | Source::Played => parts.clear(),
            _ => {}
        }
        // Known only once every song is here.
        if matches!(source, Source::Album(_) | Source::Playlist(_)) && list.slots.len() <= 500 {
            let ms = list.slots.iter().try_fold(0, |sum, slot| match slot {
                Some(Item::Track(t)) => Some(sum + t.ms),
                _ => None,
            });
            parts.extend(ms.filter(|ms| *ms > 0).map(theme::span));
        }
        let uri = shelf.map(Shelf::uri).or_else(|| source.context());
        let here = uri.is_some_and(|uri| now.context.as_deref() == Some(&*uri));
        Self {
            source,
            shelf,
            name: match (source, shelf) {
                (Source::Liked, _) => "Liked Songs".into(),
                (Source::Albums, _) => "Albums".into(),
                (Source::Playlists, _) => "Playlists".into(),
                (Source::Recent | Source::Played, _) => "Recently played".into(),
                (Source::TopSongs, _) => "Your top songs".into(),
                (Source::TopArtists, _) => "Your top artists".into(),
                (Source::Following, _) => "Artists you follow".into(),
                (_, Some(shelf)) => shelf.name.clone(),
                _ => "".into(),
            },
            kind: match source {
                Source::Album(_) => "Album",
                Source::Artist(_) => "Artist",
                Source::Releases(_, release) => release.label(),
                Source::Playlist(_) | Source::Liked => "Playlist",
                _ => "",
            },
            detail: parts.join(" · "),
            starts: matches!(source, Source::Artist(_) | Source::Releases(..))
                || total != Some(0)
                    && matches!(source, Source::Liked | Source::TopSongs | Source::Playlist(_) | Source::Album(_)),
            songs: matches!(source, Source::Liked | Source::TopSongs | Source::Playlist(_) | Source::Album(_)),
            plays: here && now.playing,
            paused: here && !now.playing,
            own: matches!(source, Source::Playlist(id) if mine.is_some_and(|mine| mine.owns(id))),
            adds: *source == Source::Playlists && mine.is_some(),
            follow: None,
        }
    }

    /// All albums and all playlists are places, not something with a cover of its own.
    fn plain(&self) -> bool {
        self.kind.is_empty()
    }

    pub fn height(&self, room: egui::Vec2) -> f32 {
        match self.plain() {
            true => 74.0,
            // In a small window the songs matter more than the cover.
            false if room.x < 560.0 || room.y < 480.0 => COMPACT,
            false if room.x >= 1100.0 && room.y >= 800.0 => LEAD + 200.0 + BUTTONS,
            false => LEAD + 148.0 + BUTTONS,
        }
    }

    fn play(&self) -> Act {
        if self.plays || self.paused {
            Act::Do(Do::Toggle)
        } else {
            Act::PlayAll(self.source.clone(), self.shelf.cloned())
        }
    }

    fn play_look(&self) -> (Icon, &'static str) {
        if self.plays { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") }
    }

    pub fn draw(&self, ui: &Ui, rect: Rect, art: &mut Art<'_>, acts: &mut Vec<Act>) {
        let p = art.p;
        let left = rect.left() + EDGE + 4.0;
        if self.plain() {
            let y = rect.top() + 36.0;
            let name = widgets::text(ui, pos2(left, y), &self.name, 26.0, 750.0, p.text, rect.width() - 240.0);
            widgets::text(ui, pos2(name.right() + 14.0, y + 4.0), &self.detail, 13.0, 400.0, p.dim, 180.0);
            let mut right = rect.right() - EDGE - 4.0;
            if matches!(self.source, Source::Recent | Source::Played) {
                // The same time, seen as places or as songs.
                for (source, label) in [(Source::Played, "Songs"), (Source::Recent, "All")] {
                    right -= widgets::pill_width(ui, label);
                    let on = *self.source == source;
                    if widgets::pill(ui, Id::unique(("played", label)), pos2(right, y), label, on, p).clicked() && !on {
                        acts.push(Act::Instead(Page::List(source, None)));
                    }
                    right -= 8.0;
                }
            }
            if self.adds {
                right -= widgets::pill_width(ui, "New playlist");
                if widgets::pill(ui, Id::unique("new"), pos2(right, y), "New playlist", false, p).clicked() {
                    acts.push(Act::Ask(Ask::New { name: String::new(), song: None }));
                }
            }
            if self.starts {
                self.buttons(ui, pos2(right - 20.0, y), 40.0, [-44.0, 0.0], acts, p);
            }
            return;
        }
        let compact = rect.height() <= COMPACT;
        let side = if compact { 84.0 } else { rect.height() - LEAD - BUTTONS };
        let square = Rect::from_min_size(pos2(left, rect.top() + LEAD), vec2(side, side));
        if *self.source == Source::Liked {
            ui.painter().rect_filled(square, 6.0, p.chosen);
            icons::draw(ui.painter(), Icon::Heart, square.center(), side * 0.36, p.text, p.chosen);
        } else {
            let cover = self.shelf.and_then(|s| s.cover.as_ref());
            art.draw(ui, square, cover, matches!(self.source, Source::Artist(_) | Source::Releases(..)));
        }
        let x = square.right() + 24.0;
        let room = rect.right()
            - x
            - EDGE
            - match (compact, self.follow) {
                (true, Some(_)) => 230.0,
                (true, None) => 140.0,
                _ => 0.0,
            };
        // Long names get smaller letters before they get cut off.
        let size = [54.0, 40.0, 32.0, 26.0].into_iter().find(|size| {
            let wide = ui.painter().layout_job(theme::line(&self.name, *size, 780.0, p.text, f32::INFINITY));
            *size < side * 0.32 && wide.size().x <= room
        });
        let size = size.unwrap_or(24.0);
        let bottom = square.bottom() - 12.0;
        let name = bottom - 18.0 - size * 0.72;
        widgets::text(ui, pos2(x, name - size * 0.72 - 12.0), self.kind, 12.5, 500.0, p.dim, room);
        widgets::text(ui, pos2(x, name), &self.name, size, 780.0, p.text, room);
        let at = pos2(x, bottom);
        match self.shelf.and_then(|s| s.by.first()) {
            Some(artist) => {
                let id = Id::unique("header-by");
                if widgets::link(ui, id, at, &self.detail, 13.0, 400.0, p.dim, room).clicked() {
                    acts.push(Act::Open(artist_page(artist)));
                }
            }
            None => drop(widgets::text(ui, at, &self.detail, 13.0, 400.0, p.dim, room)),
        }

        // From the left below the cover, or from the right beside it.
        let (y, x, size, steps) = match compact {
            true => (square.center().y, rect.right() - EDGE - 24.0, 40.0, [-44.0, -38.0]),
            false => (square.bottom() + 40.0, left + 23.0, 46.0, [50.0, 42.0]),
        };
        let mut x = self.buttons(ui, pos2(x, y), size, steps, acts, p);
        if let (Some(follow), Some(artist)) = (self.follow, self.shelf) {
            let label = if follow { "Following" } else { "Follow" };
            let wide = widgets::pill_width(ui, label);
            let left = if compact { x + 16.0 - wide } else { x - 16.0 };
            if widgets::pill(ui, Id::unique("follow"), pos2(left, y), label, false, p).clicked() {
                acts.push(Act::Follow(artist.clone(), !follow));
            }
            x = if compact { left - 22.0 } else { left + wide + 24.0 };
        }
        if let Some(url) = self.shelf.and_then(|s| link(&s.uri())) {
            let button = Button { icon: Icon::More, size: 17.0, label: "More", on: false };
            let more = widgets::button(ui, Id::unique("header-more"), pos2(x, y), &button, p, p.back);
            Popup::menu(&more).show(|ui| {
                ui.spacing_mut().button_padding = widgets::MENU_PADDING;
                ui.set_min_width(170.0);
                if ui.button("Copy link").clicked() {
                    acts.push(Act::Copy(url.clone()));
                }
                if ui.button("Open in Spotify").clicked() {
                    acts.push(Act::Link(url));
                }
                if let Some(shelf) = self.shelf.filter(|_| self.own) {
                    ui.separator();
                    edit::own_menu(ui, &shelf.id, &self.name, acts);
                }
            });
        }
    }

    /// Play and shuffle. Returns where the next button belongs.
    fn buttons(&self, ui: &Ui, at: egui::Pos2, size: f32, steps: [f32; 2], acts: &mut Vec<Act>, p: Palette) -> f32 {
        let mut x = at.x;
        if self.starts {
            let (icon, label) = self.play_look();
            if widgets::round(ui, Id::unique("play-all"), at, size, icon, label, p).clicked() {
                acts.push(self.play());
            }
            x += steps[0];
        }
        if self.starts && self.songs {
            let button = Button { icon: Icon::Shuffle, size: 19.0, label: "Shuffle play", on: false };
            if widgets::button(ui, Id::unique("shuffle-all"), pos2(x, at.y), &button, p, p.back).clicked() {
                acts.push(Act::Shuffled(self.source.clone()));
            }
            x += steps[1];
        }
        x
    }

    /// The header in one line.
    pub fn strip(&self, ui: &Ui, rect: Rect, acts: &mut Vec<Act>, p: Palette) {
        let mut x = rect.left() + EDGE + 4.0;
        let y = rect.center().y;
        if self.starts {
            let (icon, label) = self.play_look();
            if widgets::round(ui, Id::unique("play-strip"), pos2(x + 18.0, y), 36.0, icon, label, p).clicked() {
                acts.push(self.play());
            }
            x += 50.0;
        }
        widgets::text(ui, pos2(x, y), &self.name, 18.0, 700.0, p.text, rect.right() - x - EDGE);
    }
}

/// Which columns there is room and reason for.
#[derive(Clone, Copy)]
pub(super) struct Show {
    cover: bool,
    album: bool,
    added: bool,
    /// The last column says when it was played.
    played: bool,
}

impl Show {
    pub(super) fn fitting(width: f32, source: &Source) -> Self {
        let on_album = matches!(source, Source::Album(_));
        let played = *source == Source::Played;
        Self {
            cover: !on_album,
            album: !on_album && width >= if played { 780.0 } else { 600.0 },
            added: matches!(source, Source::Liked | Source::Playlist(_)) && width >= 780.0
                || (played || matches!(source, Source::Heard(_))) && width >= 520.0,
            played,
        }
    }

    /// Whether there is a column for the time.
    pub fn added(self) -> bool {
        self.added
    }
}

pub(super) struct Columns {
    number: f32,
    cover: Rect,
    title: f32,
    album: f32,
    pub added: f32,
    /// Where the text columns end.
    pub end: f32,
    pub save: f32,
    pub time: f32,
}

impl Columns {
    pub fn of(row: Rect, show: Show) -> Self {
        let number = row.left() + 21.0;
        let cover = Rect::from_center_size(pos2(row.left() + 62.0, row.center().y), vec2(38.0, 38.0));
        let title = if show.cover { cover.right() + 13.0 } else { row.left() + 48.0 };
        let time = row.right() - 12.0;
        let save = time - 64.0;
        let end = save - 24.0;
        // In a wide window every column grows, not just the first one.
        let room = end - title;
        let added = end - if show.added { (room * 0.18).max(108.0) } else { 0.0 };
        let share = if room > 900.0 { 0.5 } else { 0.56 };
        let album = if show.album { title + (added - title) * share } else { added };
        Self { number, cover, title, album, added, end, save, time }
    }
}

fn column_titles(ui: &Ui, rect: Rect, show: Show, p: Palette) {
    let at = Columns::of(rect, show);
    let y = rect.center().y - 1.0;
    ui.painter().text(pos2(at.number, y), Align2::CENTER_CENTER, "#", FontId::proportional(12.5), p.dim);
    let name = |x: f32, words: &str| {
        widgets::text(ui, pos2(x, y), words, 12.5, 450.0, p.dim, 120.0);
    };
    name(if show.cover { at.cover.left() } else { at.title }, "Title");
    if show.album {
        name(at.album, "Album");
    }
    if show.added {
        name(at.added, if show.played { "Played" } else { "Date added" });
    }
    icons::draw(ui.painter(), Icon::Clock, pos2(at.time - 6.5, y), 13.0, p.dim, p.back);
    ui.painter().hline(rect.shrink2(vec2(12.0, 0.0)).x_range(), rect.bottom() - 1.0, Stroke::new(1.0, p.line));
}

/// Where a song stands on a page that isn't just one list.
pub(super) struct Spot {
    /// What the keyboard counts.
    pub line: usize,
    pub number: usize,
    pub time: String,
}

pub(super) struct Row<'a> {
    pub source: &'a Source,
    pub index: usize,
    pub spot: Option<Spot>,
    pub chosen: bool,
    pub current: bool,
    pub playing: bool,
    pub saved: Option<bool>,
    pub solo: bool,
    /// Pressing Enter plays this one, although it isn't chosen.
    pub enter: bool,
    /// The playlists that the song can be added to.
    pub mine: Option<&'a Mine>,
    /// The playlist that these rows are, if the user may change it.
    pub list: Option<&'a Text>,
    pub show: Show,
}

impl Row<'_> {
    fn line(&self) -> usize {
        self.spot.as_ref().map_or(self.index, |s| s.line)
    }
}

pub(super) fn song(ui: &Ui, rect: Rect, id: Id, track: &Track, row: &Row<'_>, art: &mut Art<'_>, acts: &mut Vec<Act>) {
    let p = art.p;
    let mut response = widgets::press_song(ui, rect, id, track.playable);
    // A row that can be dragged also answers to clicks.
    if row.list.is_some() && !track.uri.is_empty() {
        response = response.interact(Sense::click_and_drag());
        if response.drag_started_by(egui::PointerButton::Primary) {
            acts.push(Act::Carry(Carry { source: row.source.clone(), from: row.index, name: track.name.clone() }));
        }
    }
    response.widget_info(|| {
        WidgetInfo::selected(Role::Button, track.playable, row.chosen, format!("{}, {}", track.name, track.by))
    });
    let over = response.contains_pointer();
    if row.chosen || over || row.enter {
        ui.painter().rect_filled(rect, 6.0, if row.chosen { p.chosen } else { p.hover });
    }
    widgets::focus(ui, &response, p);

    let at = Columns::of(rect, row.show);
    let y = rect.center().y;
    let mark = pos2(at.number, y);
    if over && track.playable {
        let icon = if row.current && row.playing { Icon::Pause } else { Icon::Play };
        icons::draw(ui.painter(), icon, mark, 13.0, p.text, p.back);
    } else if row.current && row.playing {
        motion::bars(ui, mark, 13.0, p.main);
    } else if row.current {
        icons::draw(ui.painter(), Icon::Pause, mark, 13.0, p.main, p.back);
    } else {
        let words = row.spot.as_ref().map_or(row.index + 1, |s| s.number).to_string();
        ui.painter().text(mark, Align2::CENTER_CENTER, words, FontId::proportional(13.0), p.dim);
    }
    if row.show.cover {
        art.draw(ui, at.cover, track.cover.as_ref(), false);
    }

    let room = at.album - at.title - 18.0;
    let ink = if track.playable { p.text } else { p.faint };
    let weight = if row.current { 720.0 } else { 520.0 };
    let one_line = row.solo || track.by.is_empty();
    let lift = if one_line { 0.0 } else { 9.0 };
    let badge = if track.explicit { 20.0 } else { 0.0 };
    let title_room = if one_line { room - badge } else { room };
    let title = widgets::text(ui, pos2(at.title, y - lift), &track.name, 14.0, weight, ink, title_room);
    let explicit = |x: f32, y: f32| {
        let square = Rect::from_center_size(pos2(x, y), vec2(13.0, 13.0));
        ui.painter().rect_stroke(square, 2.5, Stroke::new(1.0, p.faint), StrokeKind::Inside);
        ui.painter().text(square.center(), Align2::CENTER_CENTER, "E", FontId::proportional(9.0), p.dim);
    };
    if one_line {
        if track.explicit {
            explicit(title.right() + 13.0, y);
        }
    } else {
        if track.explicit {
            explicit(at.title + 7.0, y + 10.0);
        }
        let by = pos2(at.title + badge, y + 10.0);
        match track.artists.first() {
            Some(artist) => {
                if widgets::link(ui, id.with("by"), by, &track.by, 12.5, 400.0, p.dim, room - badge).clicked() {
                    acts.push(Act::Open(artist_page(artist)));
                }
            }
            None => drop(widgets::text(ui, by, &track.by, 12.5, 400.0, p.dim, room - badge)),
        }
    }
    if let (Some(album), true) = (&track.album, row.show.album) {
        let room = at.added - at.album - 18.0;
        if widgets::link(ui, id.with("on"), pos2(at.album, y), &album.name, 13.0, 400.0, p.dim, room).clicked() {
            acts.push(Act::Open(album_page(album, track.cover.clone(), &track.artists)));
        }
    }
    if row.show.added {
        let added = row.spot.as_ref().map_or(&*track.added, |s| &s.time);
        widgets::text(ui, pos2(at.added, y), added, 13.0, 400.0, p.dim, at.end - at.added);
    }
    // Everything in Liked Songs is saved, so there the mark would say nothing.
    let saved = row.saved.unwrap_or(*row.source == Source::Liked);
    let mut on_save = false;
    if row.enter && !over {
        ui.painter().text(pos2(at.save, y), Align2::CENTER_CENTER, "Enter", FontId::proportional(12.0), p.faint);
    } else if track.playable && (over || saved && *row.source != Source::Liked) {
        let save = widgets::save(ui, id.with("save"), pos2(at.save, y), 15.0, saved, p, p.back);
        on_save = save.contains_pointer();
        if save.clicked() {
            acts.push(Act::Save(track.uri.clone(), !saved));
        }
    }
    if track.ms > 0 {
        let at = pos2(at.time, y);
        ui.painter().text(at, Align2::RIGHT_CENTER, theme::clock(track.ms), FontId::proportional(13.0), p.dim);
    }

    if on_save {
        return;
    }
    if response.double_clicked() || response.has_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
        acts.push(Act::Play(row.source.clone(), row.index));
    } else if response.clicked() {
        acts.push(Act::Select(row.line()));
        // The number and the cover start it with one click.
        let start = if row.show.cover { at.cover.right() } else { at.title - 8.0 };
        if response.interact_pointer_pos().is_some_and(|at| at.x < start) {
            acts.push(match row.current {
                true => Act::Do(Do::Toggle),
                false => Act::Play(row.source.clone(), row.index),
            });
        }
    }
    menu(&response, track, row, acts);
}

pub(super) fn menu(response: &egui::Response, track: &Track, row: &Row<'_>, acts: &mut Vec<Act>) {
    if response.container_secondary_clicked() {
        acts.push(Act::Select(row.line()));
    }
    let open = response.container_secondary_clicked().then_some(egui::SetOpenCommand::Bool(true));
    Popup::context_menu(response).open_memory(open).show(|ui| {
        ui.spacing_mut().button_padding = widgets::MENU_PADDING;
        ui.set_min_width(190.0);
        if track.playable {
            if ui.button("Play").clicked() {
                acts.push(Act::Play(row.source.clone(), row.index));
            }
            if ui.button("Add to queue").clicked() {
                acts.push(Act::Enqueue(track.uri.clone()));
            }
            let saved = row.saved.unwrap_or(*row.source == Source::Liked);
            keep(ui, track, saved, row.mine, acts);
        }
        if let Some(list) = row.list.filter(|_| !track.uri.is_empty())
            && ui.button("Remove from this playlist").clicked()
        {
            acts.push(Act::TakeOut(list.clone(), row.index));
        }
        if track.playable || row.list.is_some() {
            ui.separator();
        }
        ways(ui, track, acts);
    });
}

/// The same for the song that plays, which stands in no list.
pub(super) fn menu_now(
    response: &egui::Response,
    track: &Track,
    saved: bool,
    mine: Option<&Mine>,
    acts: &mut Vec<Act>,
) {
    Popup::context_menu(response).show(|ui| {
        ui.spacing_mut().button_padding = widgets::MENU_PADDING;
        ui.set_min_width(190.0);
        if track.playable {
            keep(ui, track, saved, mine, acts);
            ui.separator();
        }
        ways(ui, track, acts);
    });
}

/// Where a song can be kept.
fn keep(ui: &mut Ui, track: &Track, saved: bool, mine: Option<&Mine>, acts: &mut Vec<Act>) {
    let words = if saved { "Remove from Liked Songs" } else { "Save to Liked Songs" };
    if ui.button(words).clicked() {
        acts.push(Act::Save(track.uri.clone(), !saved));
    }
    if let Some(mine) = mine {
        edit::add_menu(ui, &track.uri, mine, acts);
    }
}

/// Where a song leads to.
fn ways(ui: &mut Ui, track: &Track, acts: &mut Vec<Act>) {
    if let Some(album) = &track.album
        && ui.button("Go to album").clicked()
    {
        acts.push(Act::Open(album_page(album, track.cover.clone(), &track.artists)));
    }
    for artist in track.artists.iter().take(6) {
        if ui.button(format!("Go to {}", artist.name)).clicked() {
            acts.push(Act::Open(artist_page(artist)));
        }
    }
    if let Some(url) = link(&track.uri) {
        ui.separator();
        if ui.button("Copy link").clicked() {
            acts.push(Act::Copy(url.clone()));
        }
        if ui.button("Open in Spotify").clicked() {
            acts.push(Act::Link(url));
        }
    }
}

pub(super) fn note(ui: &mut Ui, words: &str, p: Palette) {
    let at = pos2(ui.max_rect().left() + EDGE + 4.0, ui.cursor().top() + 24.0);
    widgets::text(ui, at, words, 13.5, 400.0, p.dim, ui.available_width() - 2.0 * EDGE - 8.0);
}

pub(super) const LOADING: &str = "Loading…";

/// Says that something is still on its way, once it takes long enough to wonder.
pub(super) fn waiting(ui: &mut Ui, since: Instant, words: &str, p: Palette) {
    let later = if words == LOADING { "Still waiting for Spotify…" } else { words };
    let steps = [(400, words), (5000, later)].map(|(ms, w)| (Duration::from_millis(ms), w));
    let waited = since.elapsed();
    if let Some((_, words)) = steps.iter().rev().find(|(at, _)| waited >= *at) {
        note(ui, words, p);
    }
    if let Some((next, _)) = steps.iter().find(|(at, _)| waited < *at) {
        ui.ctx().request_repaint_after(*next - waited);
    }
}

/// Returns true when asked to try again now.
pub(super) fn trouble(ui: &mut Ui, words: &str, again: bool, p: Palette) -> bool {
    Frame::NONE
        .inner_margin(egui::Margin::symmetric(EDGE as i8 + 4, 12))
        .show(ui, |ui| {
            ui.label(egui::RichText::new(words).color(p.dim));
            if again {
                ui.label(egui::RichText::new("Hush tries again by itself.").color(p.faint));
            }
            ui.add_space(12.0);
            ui.button("Try again").clicked()
        })
        .inner
}

/// `1 song`, `1,284 songs`.
pub(super) fn count(n: usize, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{} {one}s", grouped(n)) }
}

pub(super) fn grouped(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    #[test]
    fn counts_are_easy_to_read() {
        for (n, text) in [(0, "0"), (999, "999"), (1000, "1,000"), (1234567, "1,234,567")] {
            assert_eq!(super::grouped(n), text);
        }
    }
}
