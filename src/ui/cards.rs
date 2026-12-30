//! Covers to choose from: the home page, and search results of every kind on one page.

use super::edit::{Own, own_menu};
use super::lists::{
    EDGE, INSET, LOADING, Row, SONG, Show, Spot, count as count_of, grouped, menu, note, song, trouble, waiting,
};
use super::motion;
use super::widgets::{self, Art};
use super::{Act, App, Do, Page, TOP_SONGS, shelf_page};
use crate::api::{Release, Source, Tab};
use crate::engine::Playing;
use crate::icons::{self, Icon};
use crate::model::{Item, Kind, Named, Shelf, Text, Track};
use crate::net::Error;
use crate::theme::{self, Palette};
use eframe::egui::epaint::Shadow;
use eframe::egui::{
    self, Color32, CornerRadius, Frame, Id, Margin, Popup, Rect, RichText, Role, ScrollArea, Sense, Ui, WidgetInfo,
    pos2, vec2,
};

const GAP: f32 = 20.0;
/// Below the cover: the name, a line about it, and some air.
const WORDS: f32 = 68.0;
/// What a section of the home page ends with, if not with cards, which bring as much air themselves.
const AIR: f32 = 20.0;
/// From this width on, a few songs stand in two columns. In one the length would be far from the name.
const PAIR: f32 = 1100.0;
/// How many places are one click away at the top of the home page.
pub(super) const TILES: usize = 8;

/// How many cards fit next to each other, how wide each is, and how tall with its words.
pub(super) fn grid(width: f32) -> (usize, f32, f32) {
    let inner = width - 2.0 * EDGE - 8.0;
    // A larger window gets more cards and also larger ones.
    let narrowest = (86.0 + width * 0.053).clamp(128.0, 184.0);
    let columns = ((inner + GAP) / (narrowest + GAP)).floor().max(2.0);
    let card = (inner + GAP) / columns - GAP;
    (columns as usize, card, card + WORDS)
}

pub(super) fn place(area: Rect, column: usize, y: f32, card: f32) -> Rect {
    Rect::from_min_size(pos2(area.left() + EDGE + 4.0 + column as f32 * (card + GAP), y), vec2(card, card + 46.0))
}

/// Whether the song is from there, playing or not.
fn inside(now: &Playing, uri: &str) -> bool {
    // Spotify names Liked Songs after the account.
    let liked = |context: &str| uri == "spotify:collection" && context.ends_with(":collection");
    now.context.as_deref().is_some_and(|context| context == uri || liked(context))
}

/// Whether this is what plays right now.
pub(super) fn sounding(now: &Playing, uri: &str) -> bool {
    now.playing && inside(now, uri)
}

/// What the line below the name of a card says.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum About {
    Usual,
    /// Among mixed kinds each says what it is.
    Kind,
    /// On the page of the artist who made it.
    Year,
}

impl About {
    pub fn of(source: &Source) -> Self {
        match source {
            Source::Recent => Self::Kind,
            Source::Releases(_, Release::Albums | Release::Singles | Release::Compilations) => Self::Year,
            _ => Self::Usual,
        }
    }
}

/// Spotify counts EPs among the singles. This is where it draws the line itself.
const EP: std::ops::RangeInclusive<usize> = 4..=6;

/// `2025`, and for something short in between also what it is.
fn year(shelf: &Shelf) -> String {
    let year = shelf.detail.rsplit(" · ").next().filter(|year| year.len() == 4 && year.parse::<u16>().is_ok());
    let ep = shelf.count.is_some_and(|songs| EP.contains(&songs)).then_some("EP");
    year.into_iter().chain(ep).collect::<Vec<_>>().join(" · ")
}

/// Returns true when it is opened.
#[allow(clippy::too_many_arguments)]
pub(super) fn card(
    ui: &Ui,
    rect: Rect,
    id: Id,
    shelf: &Shelf,
    chosen: bool,
    about: About,
    now: &Playing,
    own: Own<'_>,
    art: &mut Art<'_>,
    acts: &mut Vec<Act>,
) -> bool {
    let p = art.p;
    if shelf.id.is_empty() {
        widgets::text(
            ui,
            rect.left_top() + vec2(0.0, rect.width() + 18.0),
            &shelf.name,
            13.5,
            500.0,
            p.faint,
            rect.width(),
        );
        ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(rect.width(), rect.width())), 6.0, p.hover);
        return false;
    }
    let response = widgets::press(ui, rect, id);
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, chosen, &shelf.name));
    let over = response.contains_pointer();
    if over || chosen {
        ui.painter().rect_filled(rect.expand(9.0), 10.0, if chosen { p.chosen } else { p.hover });
    }
    let square = Rect::from_min_size(rect.min, vec2(rect.width(), rect.width()));
    match shelf.kind {
        Kind::Liked => heart(ui, square, 8.0, p),
        _ => art.draw(ui, square, shelf.cover.as_ref(), shelf.kind == Kind::Artist),
    }
    widgets::focus(ui, &response, p);
    let plays = sounding(now, &shelf.uri());
    let room = rect.width() - if plays { 18.0 } else { 0.0 };
    let y = square.bottom() + 18.0;
    widgets::text(ui, pos2(rect.left(), y), &shelf.name, 13.5, 550.0, p.text, room);
    let mut detail = shelf.detail.to_string();
    if about == About::Kind {
        detail = what(shelf);
    } else if about == About::Year {
        detail = year(shelf);
    } else if let (Kind::Playlist | Kind::Liked, Some(songs)) = (&shelf.kind, shelf.count) {
        let gap = if detail.is_empty() { "" } else { " · " };
        detail = format!("{detail}{gap}{}", count_of(songs, "song"));
    }
    widgets::text(ui, pos2(rect.left(), y + 18.0), &detail, 12.0, 400.0, p.dim, rect.width());
    if plays {
        motion::bars(ui, pos2(rect.right() - 7.0, y), 12.0, p.main);
    }
    let mut on_button = false;
    if over {
        let at = square.right_bottom() - vec2(28.0, 28.0);
        let button = play_button(ui, id.with("play"), at, 40.0, shelf, now, p);
        on_button = button.contains_pointer();
        if button.clicked() {
            acts.push(start(shelf, now));
        }
    }
    shelf_menu(&response, shelf, now, own, acts);
    response.clicked() && !on_button
}

pub(super) fn what(shelf: &Shelf) -> String {
    let by = |kind: &str, who: &str| if who.is_empty() { kind.to_owned() } else { format!("{kind} · {who}") };
    match shelf.kind {
        Kind::Playlist => by("Playlist", &shelf.detail),
        Kind::Album => by("Album", &shelf.by.iter().map(|a| &*a.name).collect::<Vec<_>>().join(", ")),
        Kind::Artist => "Artist".into(),
        Kind::Liked => "Playlist".into(),
    }
}

/// A song looks like the other cards, but a click plays it.
fn song_card(ui: &Ui, rect: Rect, id: Id, track: &Track, row: &Row<'_>, art: &mut Art<'_>, acts: &mut Vec<Act>) {
    let p = art.p;
    let response = widgets::press_song(ui, rect, id, track.playable);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, track.playable, format!("{}, {}", track.name, track.by)));
    let over = response.contains_pointer();
    if over {
        ui.painter().rect_filled(rect.expand(9.0), 10.0, p.hover);
    }
    let square = Rect::from_min_size(rect.min, vec2(rect.width(), rect.width()));
    art.draw(ui, square, track.cover.as_ref(), false);
    widgets::focus(ui, &response, p);
    let plays = row.current && row.playing;
    let room = rect.width() - if plays { 18.0 } else { 0.0 };
    let y = square.bottom() + 18.0;
    let ink = if track.playable { p.text } else { p.faint };
    widgets::text(ui, pos2(rect.left(), y), &track.name, 13.5, 550.0, ink, room);
    if plays {
        motion::bars(ui, pos2(rect.right() - 7.0, y), 12.0, p.main);
    }
    let by = pos2(rect.left(), y + 18.0);
    match track.artists.first() {
        Some(artist) => {
            if widgets::link(ui, id.with("by"), by, &track.by, 12.0, 400.0, p.dim, rect.width()).clicked() {
                acts.push(Act::Open(super::bar::artist_page(artist)));
            }
        }
        None => drop(widgets::text(ui, by, &track.by, 12.0, 400.0, p.dim, rect.width())),
    }
    let mut start = response.clicked();
    if over && track.playable {
        start |= round_play(ui, id.with("play"), square.right_bottom() - vec2(28.0, 28.0), 40.0, plays, p).clicked();
    }
    if start {
        acts.push(match row.current {
            true => Act::Do(Do::Toggle),
            false => Act::Play(row.source.clone(), row.index),
        });
    }
    menu(&response, track, row, acts);
}

/// Stands in for a cover of Liked Songs.
pub(super) fn heart(ui: &Ui, square: Rect, radius: impl Into<CornerRadius>, p: Palette) {
    ui.painter().rect_filled(square, radius, p.chosen);
    icons::draw(ui.painter(), Icon::Heart, square.center(), square.width() * 0.36, p.text, p.chosen);
}

/// What a right-click on an album, artist or playlist offers, wherever it is drawn.
pub(super) fn shelf_menu(response: &egui::Response, shelf: &Shelf, now: &Playing, own: Own<'_>, acts: &mut Vec<Act>) {
    if shelf.id.is_empty() {
        return;
    }
    let open = response.container_secondary_clicked().then_some(egui::SetOpenCommand::Bool(true));
    Popup::context_menu(response).open_memory(open).show(|ui| {
        ui.spacing_mut().button_padding = widgets::MENU_PADDING;
        ui.set_min_width(170.0);
        if ui.button(if sounding(now, &shelf.uri()) { "Pause" } else { "Play" }).clicked() {
            acts.push(start(shelf, now));
        }
        if shelf.kind != Kind::Artist && ui.button("Shuffle play").clicked() {
            acts.push(Act::Shuffled(source_of(shelf)));
        }
        ui.separator();
        if own.pinned.iter().any(|s| s.uri() == shelf.uri()) {
            if ui.button("Unpin").clicked() {
                acts.push(Act::Pin(shelf.clone()));
            }
        } else if ui
            .add_enabled(own.pinned.len() < TILES, egui::Button::new("Pin to top"))
            .on_disabled_hover_text("Eight are pinned already.")
            .clicked()
        {
            acts.push(Act::Pin(shelf.clone()));
        }
        if let (Kind::Album, Some(artist)) = (&shelf.kind, shelf.by.first())
            && ui.button(format!("Go to {}", artist.name)).clicked()
        {
            acts.push(Act::Open(super::bar::artist_page(artist)));
        }
        if let Some(url) = crate::model::link(&shelf.uri())
            && ui.button("Copy link").clicked()
        {
            acts.push(Act::Copy(url));
        }
        if shelf.kind == Kind::Playlist && own.mine.is_some_and(|mine| mine.owns(&shelf.id)) {
            ui.separator();
            own_menu(ui, &shelf.id, &shelf.name, acts);
        }
    });
}

pub(super) fn source_of(shelf: &Shelf) -> Source {
    match shelf.kind {
        Kind::Album => Source::Album(shelf.id.clone()),
        Kind::Artist => Source::Artist(Named { name: shelf.name.clone(), id: shelf.id.clone() }),
        Kind::Playlist => Source::Playlist(shelf.id.clone()),
        Kind::Liked => Source::Liked,
    }
}

fn play_button(
    ui: &Ui,
    id: Id,
    at: eframe::egui::Pos2,
    size: f32,
    shelf: &Shelf,
    now: &Playing,
    p: Palette,
) -> eframe::egui::Response {
    round_play(ui, id, at, size, sounding(now, &shelf.uri()), p)
}

/// The play button on a cover.
fn round_play(ui: &Ui, id: Id, at: egui::Pos2, size: f32, plays: bool, p: Palette) -> egui::Response {
    let shadow = Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(70) };
    ui.painter().add(shadow.as_shape(Rect::from_center_size(at, vec2(size, size)), size / 2.0));
    let (icon, label) = if plays { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
    widgets::round(ui, id, at, size, icon, label, p)
}

pub(super) fn start(shelf: &Shelf, now: &Playing) -> Act {
    if inside(now, &shelf.uri()) {
        return Act::Do(Do::Toggle);
    }
    // Spotify starts Liked Songs only song by song.
    Act::PlayAll(source_of(shelf), (shelf.kind != Kind::Liked).then(|| shelf.clone()))
}

/// A heading, and beside it what opens the rest. Returns true when that is clicked.
pub(super) fn heading(ui: &mut Ui, words: &str, all: Option<&str>, p: Palette) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
    let y = rect.bottom() - 22.0;
    widgets::text(ui, pos2(rect.left() + EDGE + 4.0, y), words, 19.0, 700.0, p.text, rect.width() - 190.0);
    let at = pos2(rect.right() - EDGE - 4.0, y);
    all.is_some_and(|all| widgets::show_all(ui, Id::unique(("all", words)), at, all, p).clicked())
}

pub(super) fn all_of(total: usize) -> String {
    format!("Show all {}", grouped(total))
}

impl App {
    pub(super) fn home(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        let played = [Source::Recent, Source::TopSongs, Source::TopArtists, Source::Following];
        for source in [Source::Playlists, Source::Albums, Source::Liked].iter().chain(&played) {
            self.want(source, 0..1);
        }
        let known = |app: &Self, source: &Source| app.lists.get(source).and_then(|l| l.total);
        let mut again = None;
        ScrollArea::vertical().id_salt("home").auto_shrink(false).show(ui, |ui| {
            ui.add_space(16.0);
            self.tiles(ui, acts, p);
            ui.add_space(AIR);
            let recent = self.lists.get(&Source::Recent).filter(|l| l.total != Some(0));
            if let Some(list) = recent {
                let failed = list.failed.clone();
                // Leads to the songs too, so there is always more.
                let all = list.total.map(|_| "Show all");
                if heading(ui, "Recently played", all, p) {
                    acts.push(Act::Open(Page::List(Source::Recent, None)));
                }
                match failed {
                    Some(Error::Permission) => self.offer(ui, acts, p),
                    Some(error) => {
                        if trouble(ui, &error.to_string(), error.pause(0).is_some(), p) {
                            again = Some(Source::Recent);
                        }
                    }
                    None => self.shelf_row(ui, &Source::Recent, acts, p),
                }
            }
            let list = self.lists.get(&Source::Playlists);
            let failed = list.and_then(|l| l.failed.clone());
            let all = list.and_then(|l| l.total).filter(|total| *total > 0).map(all_of);
            if heading(ui, "Playlists", all.as_deref(), p) {
                acts.push(Act::Open(Page::List(Source::Playlists, None)));
            }
            match failed {
                Some(error) => {
                    if trouble(ui, &error.to_string(), error.pause(0).is_some(), p) {
                        again = Some(Source::Playlists);
                    }
                }
                None => self.shelf_row(ui, &Source::Playlists, acts, p),
            }
            // Missing without a word if Spotify doesn't tell them.
            if let Some(total) = known(self, &Source::TopSongs).filter(|total| *total > 0) {
                if heading(ui, "Your top songs", Some(&all_of(total)), p) {
                    acts.push(Act::Open(Page::List(Source::TopSongs, None)));
                }
                self.shelf_row(ui, &Source::TopSongs, acts, p);
            }
            if let Some(total) = known(self, &Source::TopArtists).filter(|total| *total > 0) {
                let more = total > grid(ui.available_width()).0;
                if heading(ui, "Your top artists", more.then(|| all_of(total)).as_deref(), p) {
                    acts.push(Act::Open(Page::List(Source::TopArtists, None)));
                }
                self.shelf_row(ui, &Source::TopArtists, acts, p);
            }
            if let Some(total) = known(self, &Source::Following).filter(|total| *total > 0) {
                let more = total > grid(ui.available_width()).0;
                if heading(ui, "Artists you follow", more.then(|| all_of(total)).as_deref(), p) {
                    acts.push(Act::Open(Page::List(Source::Following, None)));
                }
                self.shelf_row(ui, &Source::Following, acts, p);
            }
            let list = self.lists.get(&Source::Albums);
            if list.is_some_and(|l| l.total == Some(0)) {
                return;
            }
            let all = list.and_then(|l| l.total).map(all_of);
            if heading(ui, "Recently saved albums", all.as_deref(), p) {
                acts.push(Act::Open(Page::List(Source::Albums, None)));
            }
            match list.and_then(|l| l.failed.as_ref()) {
                Some(error) => {
                    if trouble(ui, &error.to_string(), error.pause(0).is_some(), p) {
                        again = Some(Source::Albums);
                    }
                }
                None => self.shelf_row(ui, &Source::Albums, acts, p),
            }
            ui.add_space(8.0);
        });
        if let Some(source) = again {
            self.lists.remove(&source);
        }
    }

    /// Asks for the right to see what was played, which sessions from earlier versions don't have.
    fn offer(&self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        Frame::NONE.inner_margin(Margin::symmetric(EDGE as i8 + 4, 6)).show(ui, |ui| {
            ui.set_max_width(520.0);
            let words = match self.allowing {
                Some(_) => "Finish in your browser. This page continues by itself.",
                None => {
                    "See what you played last, and the songs and artists you play most. Spotify asks you once, in your browser, whether Hush may read this."
                }
            };
            ui.label(RichText::new(words).color(p.dim));
            ui.add_space(12.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                let Some(link) = &self.allowing else {
                    if ui.add(widgets::primary("Allow", p)).clicked() {
                        acts.push(Act::Allow(true));
                    }
                    return;
                };
                if ui.button("Open the page again").clicked() {
                    acts.push(Act::Link(link.clone()));
                }
                if ui.button("Cancel").clicked() {
                    acts.push(Act::Allow(false));
                }
            });
            ui.add_space(10.0);
        });
    }

    /// What the user pinned, then what is played most. The playlists fill it up
    /// while little is known.
    pub(super) fn favourites(&self) -> Vec<Option<Shelf>> {
        let list = |source| self.lists.get(&source);
        let shelves = |source| {
            list(source).into_iter().flat_map(|l| &l.slots).filter_map(|slot| match slot {
                Some(Item::Shelf(shelf)) if !shelf.id.is_empty() => Some(shelf),
                _ => None,
            })
        };
        let same = |a: &Shelf, b: &Shelf| (&a.kind, &a.id) == (&b.kind, &b.id);
        // The name and the cover may have changed since it was pinned.
        let fresh = |pin| {
            shelves(Source::Playlists).chain(shelves(Source::Often)).find(|s| same(s, pin)).unwrap_or(pin).clone()
        };
        let mut all: Vec<_> = self.config.pinned.iter().take(TILES).map(|pin| Some(fresh(pin))).collect();
        // Before the answers are here the room is kept, so that nothing jumps.
        let open = |source| list(source).is_none_or(|l| l.total.is_none() && l.failed.is_none());
        let waiting = open(Source::Recent);
        let playlists = shelves(Source::Playlists).filter(|_| !waiting);
        for shelf in shelves(Source::Often).chain(playlists) {
            if all.len() < TILES && all.iter().flatten().all(|known| !same(known, shelf)) {
                all.push(Some(shelf.clone()));
            }
        }
        if waiting || open(Source::Playlists) {
            all.resize(TILES, None);
        }
        all
    }

    /// The places to go to with one click.
    fn tiles(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        const GAP: f32 = 10.0;
        let shelves = self.favourites();
        // Two rows leave room for what was played last. Four need to be lower for that.
        let (columns, height) = match ui.available_width() {
            ..780.0 => (2, 48.0),
            ..1200.0 => (4, 56.0),
            _ => (4, 64.0),
        };
        let step = (ui.available_width() - 2.0 * EDGE - 8.0 + GAP) / columns as f32;
        let rows = shelves.len().div_ceil(columns) as f32;
        let size = vec2(ui.available_width(), rows * (height + GAP) - GAP);
        let (area, _) = ui.allocate_exact_size(size, Sense::hover());
        let mut art = Art { covers: &mut self.covers, engine: &self.engine, p };
        for (index, shelf) in shelves.iter().enumerate() {
            let (x, y) = ((index % columns) as f32 * step, (index / columns) as f32 * (height + GAP));
            let rect = Rect::from_min_size(area.min + vec2(EDGE + 4.0 + x, y), vec2(step - GAP, height));
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let Some(shelf) = shelf else {
                ui.painter().rect_filled(rect, 8.0, p.hover);
                continue;
            };
            let id = Id::unique(("tile", index));
            let response = widgets::press(ui, rect, id);
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, &*shelf.name));
            let over = response.contains_pointer();
            ui.painter().rect_filled(rect, 8.0, if over { p.chosen } else { p.hover });
            // Covers fill the end of the tile. Only the round ones of artists need air around them.
            let end = Rect::from_min_size(rect.min, vec2(height, height));
            let (square, corners) = match shelf.kind {
                Kind::Artist => (end.shrink(6.0), CornerRadius::same((height / 2.0) as u8)),
                _ => (end, CornerRadius { nw: 8, sw: 8, ne: 0, se: 0 }),
            };
            match shelf.kind {
                // The play button takes the place of the heart.
                Kind::Liked if over => {}
                Kind::Liked => heart(ui, square, corners, p),
                _ => art.square(ui, square, shelf.cover.as_ref(), corners),
            }
            widgets::focus(ui, &response, p);
            let plays = sounding(&self.now, &shelf.uri());
            let left = end.right() + 12.0;
            let room = rect.right() - left - if plays { 34.0 } else { 8.0 };
            let y = rect.center().y;
            // A narrow tile takes two lines before it cuts a name off.
            let mut name = theme::lines(&shelf.name, 13.5, 600.0, 17.0, room);
            name.wrap.max_rows = 2;
            let name = ui.painter().layout_job(name);
            ui.painter().galley(pos2(left, y - name.size().y / 2.0), name, p.text);
            if plays {
                motion::bars(ui, pos2(rect.right() - 19.0, y), 13.0, p.main);
            }
            // The cover plays, the name opens.
            let mut on_button = false;
            if over {
                let (icon, label) = if plays { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
                let button = widgets::press(ui, square, id.with("play"));
                button.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
                ui.painter().rect_filled(square, corners, widgets::VEIL);
                icons::draw(ui.painter(), icon, square.center(), 16.0, widgets::ON_VEIL, p.side);
                on_button = button.contains_pointer();
                if button.on_hover_text(label).clicked() {
                    acts.push(start(shelf, &self.now));
                }
            }
            let own = Own { pinned: &self.config.pinned, mine: self.edits.mine.as_deref() };
            shelf_menu(&response, shelf, &self.now, own, acts);
            if response.clicked() && !on_button {
                acts.push(Act::Open(shelf_page(shelf)));
            }
        }
    }

    /// The beginning of a list as one row of cards.
    pub(super) fn shelf_row(&mut self, ui: &mut Ui, source: &Source, acts: &mut Vec<Act>, p: Palette) {
        let (columns, width, height) = grid(ui.available_width());
        // Spotify doesn't count Liked Songs among the playlists. Here they come first, unless they are
        // a tile already.
        let liked = (*source == Source::Playlists && self.liked_among_playlists())
            .then(|| Shelf { count: self.lists.get(&Source::Liked).and_then(|l| l.total), ..Shelf::liked() });
        let before = usize::from(liked.is_some());
        let known = self.lists.get(source).and_then(|l| l.total).map(|total| total + before);
        let count = columns.min(known.unwrap_or(usize::MAX));
        let order = self.order(source, count - before.min(count));
        let list = self.lists.get(source);
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let mut art = Art { covers: &mut self.covers, engine: &self.engine, p };
        for (at, index) in liked.iter().map(|_| None).chain(order).enumerate() {
            let rect = place(area, at, area.top() + 6.0, width);
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let shelf = match at.checked_sub(before) {
                Some(_) => match index.and_then(|index| Some((index, list?.slots.get(index)?.as_ref()?))) {
                    Some((_, Item::Shelf(shelf))) => Some(shelf),
                    Some((index, Item::Track(track))) => {
                        let row = Row {
                            source,
                            index,
                            spot: None,
                            chosen: false,
                            current: self.now.track.as_ref().is_some_and(|t| t.uri == track.uri),
                            playing: self.now.playing,
                            saved: self.saved.get(&track.uri).copied(),
                            solo: false,
                            enter: false,
                            mine: self.edits.mine.as_deref(),
                            list: None,
                            show: Show::fitting(width, source),
                        };
                        song_card(ui, rect, Id::unique(("card", source, at)), track, &row, &mut art, acts);
                        continue;
                    }
                    _ => None,
                },
                None => liked.as_ref(),
            };
            match shelf {
                Some(shelf) => {
                    let id = Id::unique(("card", source, at));
                    let own = Own { pinned: &self.config.pinned, mine: self.edits.mine.as_deref() };
                    if card(ui, rect, id, shelf, false, About::of(source), &self.now, own, &mut art, acts) {
                        acts.push(Act::Open(shelf_page(shelf)));
                    }
                }
                None => {
                    let square = Rect::from_min_size(rect.min, vec2(width, width));
                    ui.painter().rect_filled(square, 6.0, p.hover);
                }
            }
        }
    }

    /// Whether the home page shows Liked Songs with the playlists. It shows them only once.
    pub(super) fn liked_among_playlists(&self) -> bool {
        self.favourites().iter().all(|tile| tile.as_ref().is_some_and(|tile| tile.kind != Kind::Liked))
    }

    /// Which `count` items of a list to show. Playlists that are tiles already come last, and none are
    /// chosen before the tiles are known. What was played last is without Liked Songs, which are
    /// somewhere else on the page.
    pub(super) fn order(&self, source: &Source, count: usize) -> Vec<Option<usize>> {
        let list = self.lists.get(source);
        if let (Source::Recent, Some(list)) = (source, list) {
            let liked = |index: &usize| matches!(&list.slots[*index], Some(Item::Shelf(s)) if s.kind == Kind::Liked);
            let others: Vec<_> = (0..list.slots.len()).filter(|index| !liked(index)).map(Some).take(count).collect();
            if !others.is_empty() {
                return others;
            }
        }
        let (Source::Playlists, Some(list)) = (source, list) else { return (0..count).map(Some).collect() };
        let tiles = self.favourites();
        if tiles.contains(&None) {
            return vec![None; count];
        }
        let mut order: Vec<_> = (0..list.slots.len()).collect();
        order.sort_by_key(|index| match &list.slots[*index] {
            Some(Item::Shelf(shelf)) => tiles.iter().flatten().any(|t| (&t.kind, &t.id) == (&shelf.kind, &shelf.id)),
            _ => true,
        });
        order.into_iter().map(Some).take(count).collect()
    }

    /// Songs, artists, albums and playlists together. Spotify sends them in one answer.
    pub(super) fn everything(&mut self, ui: &mut Ui, query: &Text, acts: &mut Vec<Act>, p: Palette) {
        let songs = Source::Search(query.clone(), Tab::Songs);
        self.want(&songs, 0..1);
        let selected = self.view().selected;
        let settled = self.settled();
        let Some(list) = self.lists.get(&songs) else { return };
        if let Some(error) = &list.failed {
            if trouble(ui, &error.to_string(), error.pause(0).is_some(), p) {
                self.lists.remove(&songs);
            }
            return;
        }
        if list.total.is_none() {
            return waiting(ui, list.since, LOADING, p);
        }
        let some =
            |app: &Self, tab| app.lists.get(&Source::Search(query.clone(), tab)).and_then(|l| l.total).unwrap_or(0);
        if Tab::ALL.iter().all(|tab| some(self, *tab) == 0) {
            return note(ui, "Nothing found.", p);
        }
        ScrollArea::vertical().id_salt(("everything", query)).auto_shrink(false).show(ui, |ui| {
            for tab in Tab::ALL {
                let total = some(self, tab);
                if total == 0 {
                    continue;
                }
                if heading(ui, tab.label(), Some("Show all"), p) {
                    acts.push(Act::Tab(Some(tab)));
                }
                if tab != Tab::Songs {
                    self.shelf_row(ui, &Source::Search(query.clone(), tab), acts, p);
                    continue;
                }
                // While the search field has the cursor, Enter plays the first song.
                let enter = selected.is_none() && settled && ui.ctx().text_edit_focused();
                self.tops = self.top_songs(ui, &songs, total, 0, enter, acts, p);
            }
            ui.add_space(8.0);
        });
    }

    /// The first few songs of a list, and how many that are. The keyboard counts them from `first` on.
    /// With `enter`, the first one says that Enter plays it.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn top_songs(
        &mut self,
        ui: &mut Ui,
        songs: &Source,
        total: usize,
        first: usize,
        enter: bool,
        acts: &mut Vec<Act>,
        p: Palette,
    ) -> usize {
        let selected = self.view().selected;
        let current = self.now.track.as_ref().map(|t| &t.uri);
        let all = self.view().all && first == 0;
        let mut art = Art { covers: &mut self.covers, engine: &self.engine, p };
        let columns = if ui.available_width() >= PAIR && total > TOP_SONGS { 2 } else { 1 };
        let tall = if all { total.div_ceil(columns) } else { TOP_SONGS };
        let size = vec2(ui.available_width() / columns as f32, SONG);
        let show = Show::fitting(size.x, songs);
        let tops = total.min(columns * tall);
        let rows = tops.min(tall);
        let (area, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), rows as f32 * SONG + AIR - 8.0), Sense::hover());
        for index in 0..tops {
            // Down the first column, then down the second.
            let (x, y) = ((index / tall) as f32 * size.x, (index % tall) as f32 * SONG);
            let rect = Rect::from_min_size(area.min + vec2(x, y), size);
            let Some(Some(Item::Track(track))) = self.lists.get(songs).and_then(|l| l.slots.get(index)) else {
                continue;
            };
            let line = first + index;
            if selected == Some(line) && std::mem::take(&mut self.reveal) {
                // With room for what covers the top of a page.
                ui.scroll_to_rect(rect.expand2(vec2(0.0, SONG)), None);
            }
            if !ui.is_rect_visible(rect) {
                continue;
            }
            let row = Row {
                source: songs,
                index,
                spot: (first > 0).then(|| Spot { line, number: index + 1, time: track.added.to_string() }),
                chosen: selected == Some(line),
                current: current == Some(&track.uri),
                playing: self.now.playing,
                saved: self.saved.get(&track.uri).copied(),
                solo: false,
                enter: enter && index == 0,
                mine: self.edits.mine.as_deref(),
                list: None,
                show,
            };
            song(ui, rect.shrink2(vec2(INSET, 0.0)), Id::unique(("top-song", line)), track, &row, &mut art, acts);
        }
        tops
    }
}
