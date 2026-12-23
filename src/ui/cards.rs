//! Covers to choose from: the home page, and search results of every kind on one page.

use super::lists::{EDGE, LOADING, Row, SONG, Show, note, song, trouble, waiting};
use super::widgets::{self, Art};
use super::{Act, App, Do, Page, shelf_page};
use crate::api::{Source, Tab};
use crate::engine::Playing;
use crate::icons::{self, Icon};
use crate::model::{Item, Kind, Shelf, Text};
use crate::theme::Palette;
use eframe::egui::epaint::Shadow;
use eframe::egui::{self, Color32, Id, Popup, Rect, Role, ScrollArea, Sense, Ui, WidgetInfo, pos2, vec2};

const GAP: f32 = 20.0;
const NARROWEST: f32 = 148.0;
/// Below the cover: the name, a line about it, and some air.
const WORDS: f32 = 68.0;

/// How many cards fit next to each other, how wide each is, and how tall with its words.
pub(super) fn grid(width: f32) -> (usize, f32, f32) {
    let inner = width - 2.0 * EDGE - 8.0;
    let columns = ((inner + GAP) / (NARROWEST + GAP)).floor().max(2.0);
    let card = (inner + GAP) / columns - GAP;
    (columns as usize, card, card + WORDS)
}

pub(super) fn place(area: Rect, column: usize, y: f32, card: f32) -> Rect {
    Rect::from_min_size(pos2(area.left() + EDGE + 4.0 + column as f32 * (card + GAP), y), vec2(card, card + 46.0))
}

/// Whether this is what plays right now.
pub(super) fn sounding(now: &Playing, uri: &str) -> bool {
    now.playing && now.context.as_deref() == Some(uri)
}

/// Returns true when it is opened.
#[allow(clippy::too_many_arguments)]
pub(super) fn card(
    ui: &Ui,
    rect: Rect,
    id: Id,
    shelf: &Shelf,
    chosen: bool,
    now: &Playing,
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
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, chosen, &shelf.name));
    let over = response.contains_pointer();
    if over || chosen {
        ui.painter().rect_filled(rect.expand(9.0), 10.0, if chosen { p.chosen } else { p.hover });
    }
    let square = Rect::from_min_size(rect.min, vec2(rect.width(), rect.width()));
    art.draw(ui, square, shelf.cover.as_ref(), shelf.kind == Kind::Artist);
    widgets::focus(ui, &response, p);
    let plays = sounding(now, &shelf.uri());
    let room = rect.width() - if plays { 18.0 } else { 0.0 };
    let y = square.bottom() + 18.0;
    widgets::text(ui, pos2(rect.left(), y), &shelf.name, 13.5, 550.0, p.text, room);
    widgets::text(ui, pos2(rect.left(), y + 18.0), &shelf.detail, 12.0, 400.0, p.dim, rect.width());
    if plays {
        icons::draw(ui.painter(), Icon::Bars, pos2(rect.right() - 7.0, y), 12.0, p.text, p.back);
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
    shelf_menu(&response, shelf, now, acts);
    response.clicked() && !on_button
}

/// What a right-click on an album, artist or playlist offers, wherever it is drawn.
pub(super) fn shelf_menu(response: &egui::Response, shelf: &Shelf, now: &Playing, acts: &mut Vec<Act>) {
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
    });
}

pub(super) fn source_of(shelf: &Shelf) -> Source {
    match shelf.kind {
        Kind::Album => Source::Album(shelf.id.clone()),
        Kind::Artist => Source::Artist(shelf.id.clone()),
        Kind::Playlist => Source::Playlist(shelf.id.clone()),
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
    let plays = sounding(now, &shelf.uri());
    let shadow = Shadow { offset: [0, 2], blur: 8, spread: 0, color: Color32::from_black_alpha(70) };
    ui.painter().add(shadow.as_shape(Rect::from_center_size(at, vec2(size, size)), size / 2.0));
    let (icon, label) = if plays { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
    widgets::round(ui, id, at, size, icon, label, p)
}

pub(super) fn start(shelf: &Shelf, now: &Playing) -> Act {
    if now.context.as_deref() == Some(&*shelf.uri()) {
        return Act::Do(Do::Toggle);
    }
    Act::PlayAll(source_of(shelf), Some(shelf.clone()))
}

/// A heading with an optional "Show all". Returns true when that is clicked.
fn heading(ui: &mut Ui, words: &str, all: bool, p: Palette) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
    let y = rect.bottom() - 22.0;
    widgets::text(ui, pos2(rect.left() + EDGE + 4.0, y), words, 19.0, 700.0, p.text, rect.width() - 120.0);
    let at = pos2(rect.right() - EDGE - 4.0, y);
    all && widgets::show_all(ui, Id::unique(("all", words)), at, p).clicked()
}

impl App {
    pub(super) fn home(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        self.want(&Source::Playlists, 0..1);
        self.want(&Source::Albums, 0..1);
        let mut again = false;
        ScrollArea::vertical().id_salt("home").auto_shrink(false).show(ui, |ui| {
            ui.add_space(20.0);
            self.tiles(ui, acts, p);
            ui.add_space(10.0);
            let list = self.lists.get(&Source::Albums);
            if list.is_some_and(|l| l.total == Some(0)) {
                return;
            }
            if heading(ui, "Recently saved albums", list.is_some_and(|l| l.total.is_some()), p) {
                acts.push(Act::Open(Page::List(Source::Albums, None)));
            }
            match list.and_then(|l| l.failed.as_ref()) {
                Some(error) => again = trouble(ui, &error.to_string(), error.pause(0).is_some(), p),
                None => self.shelf_rows(ui, &Source::Albums, 3, acts, p),
            }
            ui.add_space(24.0);
        });
        if again {
            self.lists.remove(&Source::Albums);
        }
    }

    /// Liked Songs and the first playlists, one click away.
    fn tiles(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        const HEIGHT: f32 = 52.0;
        const GAP: f32 = 10.0;
        let width = ui.available_width() - 2.0 * EDGE - 8.0;
        let columns = ((width / 210.0).floor() as usize).clamp(2, 4);
        let list = self.lists.get(&Source::Playlists);
        // Before the answer is here the room is kept, so that nothing jumps.
        let playlists = list.and_then(|l| l.total).unwrap_or(7);
        // Two rows of them. The library beside it has the rest.
        let count = (playlists + 1).min(if columns == 4 { 8 } else { 6 });
        let tile = (width + GAP) / columns as f32 - GAP;
        let rows = count.div_ceil(columns) as f32;
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), rows * (HEIGHT + GAP) - GAP), Sense::hover());
        let mut art = Art { covers: &mut self.covers, engine: &self.engine, p };
        for index in 0..count {
            let (x, y) = ((index % columns) as f32 * (tile + GAP), (index / columns) as f32 * (HEIGHT + GAP));
            let rect = Rect::from_min_size(area.min + vec2(EDGE + 4.0 + x, y), vec2(tile, HEIGHT));
            let shelf = match index.checked_sub(1) {
                None => None,
                Some(i) => match list.and_then(|l| l.slots.get(i)) {
                    Some(Some(Item::Shelf(shelf))) if !shelf.id.is_empty() => Some(shelf),
                    _ => {
                        ui.painter().rect_filled(rect, 6.0, p.hover);
                        continue;
                    }
                },
            };
            let name: &str = shelf.map_or("Liked Songs", |s| &s.name);
            let id = Id::unique(("tile", index));
            let response = ui.interact(rect, id, Sense::click());
            response.widget_info(|| WidgetInfo::labeled(Role::Button, true, name));
            let over = response.contains_pointer();
            ui.painter().rect_filled(rect, 6.0, if over { p.chosen } else { p.hover });
            let square = Rect::from_min_size(rect.min, vec2(HEIGHT, HEIGHT));
            match shelf {
                Some(shelf) => art.draw(ui, square, shelf.cover.as_ref(), false),
                None => {
                    ui.painter().rect_filled(square, 6.0, p.chosen);
                    icons::draw(ui.painter(), Icon::Heart, square.center(), 20.0, p.text, p.chosen);
                }
            }
            widgets::focus(ui, &response, p);
            let plays = shelf.is_some_and(|s| sounding(&self.now, &s.uri()));
            let room = tile - HEIGHT - 24.0 - if plays { 24.0 } else { 0.0 };
            widgets::text(ui, pos2(square.right() + 14.0, rect.center().y), name, 13.5, 600.0, p.text, room);
            if plays {
                icons::draw(
                    ui.painter(),
                    Icon::Bars,
                    pos2(rect.right() - 18.0, rect.center().y),
                    13.0,
                    p.text,
                    p.hover,
                );
            }
            // The cover plays, the name opens.
            let mut on_button = false;
            if over {
                let (icon, label) = if plays { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
                let button = ui.interact(square, id.with("play"), Sense::click());
                button.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
                ui.painter().rect_filled(square, 4.0, widgets::VEIL);
                icons::draw(ui.painter(), icon, square.center(), 16.0, widgets::ON_VEIL, p.side);
                on_button = button.contains_pointer();
                if button.on_hover_text(label).clicked() {
                    acts.push(shelf.map_or(Act::PlayAll(Source::Liked, None), |s| start(s, &self.now)));
                }
            }
            if let Some(shelf) = shelf {
                shelf_menu(&response, shelf, &self.now, acts);
            }
            if response.clicked() && !on_button {
                acts.push(Act::Open(shelf.map_or(Page::List(Source::Liked, None), shelf_page)));
            }
        }
    }

    /// The first few rows of a list as cards.
    fn shelf_rows(&mut self, ui: &mut Ui, source: &Source, most: usize, acts: &mut Vec<Act>, p: Palette) {
        let (columns, width, height) = grid(ui.available_width());
        let list = self.lists.get(source);
        let known = list.and_then(|l| l.total);
        let rows = known.unwrap_or(columns).div_ceil(columns).min(most);
        let (area, _) = ui.allocate_exact_size(vec2(ui.available_width(), rows as f32 * height), Sense::hover());
        let mut art = Art { covers: &mut self.covers, engine: &self.engine, p };
        for index in 0..(rows * columns).min(known.unwrap_or(usize::MAX)) {
            let rect = place(area, index % columns, area.top() + 6.0 + (index / columns) as f32 * height, width);
            if !ui.is_rect_visible(rect) {
                continue;
            }
            match list.and_then(|l| l.slots.get(index)) {
                Some(Some(Item::Shelf(shelf))) => {
                    let id = Id::unique(("card", source, index));
                    if card(ui, rect, id, shelf, false, &self.now, &mut art, acts) {
                        acts.push(Act::Open(shelf_page(shelf)));
                    }
                }
                _ => {
                    let square = Rect::from_min_size(rect.min, vec2(width, width));
                    ui.painter().rect_filled(square, 6.0, p.hover);
                }
            }
        }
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
                if heading(ui, tab.label(), true, p) {
                    acts.push(Act::Tab(Some(tab)));
                }
                if tab != Tab::Songs {
                    self.shelf_rows(ui, &Source::Search(query.clone(), tab), 1, acts, p);
                    continue;
                }
                let current = self.now.track.as_ref().map(|t| &t.uri);
                let mut art = Art { covers: &mut self.covers, engine: &self.engine, p };
                let show = Show::fitting(ui.available_width(), &songs);
                // While the search field has the cursor, Enter plays the first song.
                let enter = selected.is_none() && settled && ui.ctx().text_edit_focused();
                for index in 0..total.min(super::TOP_SONGS) {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), SONG), Sense::hover());
                    let Some(Some(Item::Track(track))) = self.lists.get(&songs).and_then(|l| l.slots.get(index)) else {
                        continue;
                    };
                    let row = Row {
                        source: &songs,
                        index,
                        chosen: selected == Some(index),
                        current: current == Some(&track.uri),
                        playing: self.now.playing,
                        saved: self.saved.get(&track.uri).copied(),
                        solo: false,
                        enter: enter && index == 0,
                        show,
                    };
                    song(
                        ui,
                        rect.shrink2(vec2(8.0, 0.0)),
                        Id::unique(("top-song", index)),
                        track,
                        &row,
                        &mut art,
                        acts,
                    );
                }
            }
            ui.add_space(20.0);
        });
    }
}
