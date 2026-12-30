//! Changing playlists: which ones the user may change, the questions that need an answer first,
//! and songs on their way to another place.

use super::widgets;
use super::{Act, App, Item, List, Page, SETTLE, Source, shelf_page};
use crate::api::{Account, Change};
use crate::model::{Kind, Shelf, Text};
use crate::net::Error;
use crate::theme::{self, Palette};
use eframe::egui::{
    self, Align, Button, Color32, CursorIcon, Frame, Id, Key, Layout, Margin, Modal, Pos2, Rect, RichText, ScrollArea,
    Stroke, Ui, pos2, vec2,
};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Spotify cuts off what is longer.
const LONGEST: usize = 100;
/// How long nothing is asked for while a change is on its way.
const PATIENCE: Duration = Duration::from_secs(60);
/// How close to the end of the list a song has to be held for the list to move, and how fast it
/// moves then, in points a second.
const REACH: f32 = 44.0;
const SPEED: f32 = 1100.0;

/// The playlists that this account may change, in Spotify's order.
#[derive(Default)]
pub(crate) struct Mine {
    who: Option<Text>,
    lists: Vec<Shelf>,
}

impl Mine {
    pub fn edits(&self, id: &str) -> bool {
        self.lists.iter().any(|shelf| *shelf.id == *id)
    }

    /// Only the owner can rename or delete it.
    pub fn owns(&self, id: &str) -> bool {
        self.lists.iter().any(|shelf| *shelf.id == *id && shelf.owner == self.who)
    }
}

/// What the menu of a place has to know about the account.
#[derive(Clone, Copy)]
pub(super) struct Own<'a> {
    pub pinned: &'a [Shelf],
    pub mine: Option<&'a Mine>,
}

/// A question above the window.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Ask {
    /// The name of a new playlist, and the first song in it.
    New {
        name: String,
        song: Option<Text>,
    },
    Rename {
        list: Text,
        name: String,
    },
    Delete {
        list: Text,
        name: Text,
    },
    /// The right to change playlists, which sessions from earlier versions don't have.
    Allow,
    /// The right to follow artists, which came later still.
    AllowFollow,
}

/// A song that is being dragged.
#[derive(Clone)]
pub(crate) struct Carry {
    pub source: Source,
    pub from: usize,
    pub name: Text,
}

/// How to take back the last change, with the row that was removed.
type Undo = (Change, Option<Item>);

#[derive(Default)]
pub(crate) struct Edits {
    pub account: Option<Account>,
    pub mine: Option<Arc<Mine>>,
    pub ask: Option<Ask>,
    /// The question is new, so its field gets the cursor.
    fresh: bool,
    pub carry: Option<Carry>,
    undo: Option<Undo>,
    /// What to do once Spotify allows it.
    wanted: Option<Act>,
    /// The song for the playlist that is being made.
    first: Option<Text>,
}

impl Edits {
    /// What was changed belongs to a session that is over, and its lists are gone.
    pub fn settle(&mut self) {
        (self.undo, self.carry) = (None, None);
    }
}

impl List {
    /// Shows a change before Spotify has answered. What is asked for meanwhile may be from before it.
    fn change(&mut self) {
        self.renew();
        self.busy += 1;
        self.settling = Some(Instant::now() + PATIENCE);
    }

    /// Whether rows that arrive now may be older than what is on screen.
    pub(super) fn settling(&self) -> bool {
        self.settling.is_some_and(|until| Instant::now() < until)
    }
}

impl App {
    /// Finds the playlists that can be changed, after the library or the account came in.
    pub(super) fn count_mine(&mut self) {
        let Some(account) = &self.edits.account else {
            self.edits.mine = None;
            return;
        };
        let slots = self.lists.get(&Source::Playlists).map_or(&[][..], |l| &l.slots);
        let lists = slots.iter().filter_map(|slot| match slot {
            Some(Item::Shelf(s)) if s.owner.as_ref() == Some(&account.id) || s.shared => Some(s.clone()),
            _ => None,
        });
        self.edits.mine = Some(Arc::new(Mine { who: Some(account.id.clone()), lists: lists.collect() }));
    }

    pub(super) fn known(&mut self, ctx: &egui::Context, account: Account) {
        let (changes, follows) = (account.changes, account.follows);
        self.edits.account = Some(account);
        self.count_mine();
        let may = |act: &Act| if matches!(act, Act::Follow(..)) { follows } else { changes };
        // It stays wanted if this answer is from before the permission.
        if let Some(act) = self.edits.wanted.take_if(|act| may(act)) {
            self.run(ctx, vec![act]);
        }
    }

    /// The playlist behind this list, if the user may change it.
    pub(super) fn editable(&self, source: &Source) -> Option<Text> {
        let (Source::Playlist(id), Some(mine)) = (source, &self.edits.mine) else { return None };
        mine.edits(id).then(|| id.clone())
    }

    /// Says yes, or asks for the permission and remembers what it was for.
    pub(super) fn may_change(&mut self, act: &Act) -> bool {
        let may = self.edits.account.as_ref().is_some_and(|account| account.changes);
        if !may {
            // A place in a list may be another one by then.
            self.edits.wanted = match act {
                Act::AddTo(..) | Act::Ask(_) => Some(act.clone()),
                _ => None,
            };
            self.question(Ask::Allow);
        }
        may
    }

    /// Whether the user follows this artist. Nothing if that isn't known.
    pub(super) fn follows(&self, artist: &Shelf) -> Option<bool> {
        if let Some(saved) = self.saved.get(&*artist.uri()) {
            return Some(*saved);
        }
        let list = self.lists.get(&Source::Following)?;
        // Then the button asks for the permission.
        if list.failed == Some(Error::Permission) {
            return Some(false);
        }
        list.total.map(|_| self.followed_at(&artist.id).is_some())
    }

    fn followed_at(&self, id: &str) -> Option<usize> {
        let slots = &self.lists.get(&Source::Following)?.slots;
        slots.iter().position(|slot| matches!(slot, Some(Item::Shelf(s)) if *s.id == *id))
    }

    pub(super) fn follow(&mut self, artist: Shelf, follow: bool) {
        let list = self.lists.get(&Source::Following);
        let refused = list.is_some_and(|l| l.failed == Some(Error::Permission));
        if refused || self.edits.account.as_ref().is_some_and(|account| !account.follows) {
            self.edits.wanted = Some(Act::Follow(artist, follow));
            return self.question(Ask::AllowFollow);
        }
        // On screen at once, where it will be when the list is fetched again.
        let at = self.followed_at(&artist.id);
        let uri = Text::from(artist.uri());
        if let Some(list) = self.lists.get_mut(&Source::Following).filter(|l| l.total.is_some()) {
            match at {
                Some(at) if !follow => drop(list.slots.remove(at)),
                None if follow => {
                    let name = artist.name.to_lowercase();
                    let before =
                        |slot: &Option<Item>| matches!(slot, Some(Item::Shelf(s)) if s.name.to_lowercase() < name);
                    let place = list.slots.partition_point(before);
                    list.slots.insert(place, Some(Item::Shelf(artist)));
                }
                _ => {}
            }
            list.total = Some(list.slots.len());
        }
        self.saved.insert(uri.clone(), follow);
        self.engine.load(crate::engine::Job::Save(uri, follow));
    }

    /// Spotify knows of it now. A list that was fetched meanwhile may not.
    pub(super) fn followed(&mut self, uri: &str) {
        let Some(id) = uri.strip_prefix("spotify:artist:") else { return };
        let follows = self.saved.get(uri) == Some(&true);
        if self.followed_at(id).is_some() != follows
            && let Some(list) = self.lists.get_mut(&Source::Following)
        {
            list.renew();
        }
    }

    pub(super) fn question(&mut self, ask: Ask) {
        self.edits.ask = Some(ask);
        self.edits.fresh = true;
    }

    fn name_of(&self, id: &str) -> Text {
        let lists = self.edits.mine.iter().flat_map(|mine| &mine.lists);
        lists.into_iter().find(|shelf| *shelf.id == *id).map_or_else(|| "the playlist".into(), |s| s.name.clone())
    }

    fn change(&mut self, change: Change) {
        if let Some(list) = change.list().and_then(|id| self.lists.get_mut(&Source::Playlist(id.clone()))) {
            list.change();
        }
        self.engine.load(crate::engine::Job::Change(change));
    }

    pub(super) fn add_to(&mut self, to: Text, song: Text) {
        self.change(Change::Add { to, song, at: None });
    }

    /// Takes a song out of a playlist, at once on screen.
    pub(super) fn take_out(&mut self, from: Text, at: usize) {
        let Some(list) = self.lists.get_mut(&Source::Playlist(from.clone())) else { return };
        let Some(Some(Item::Track(track))) = list.slots.get(at) else { return };
        let song = track.uri.clone();
        let item = list.slots.remove(at);
        list.total = Some(list.slots.len());
        self.edits.undo = Some((Change::Add { to: from.clone(), song: song.clone(), at: Some(at) }, item));
        self.say(format!("Removed from {}. {} puts it back.", self.name_of(&from), ctrl!("", "Z")));
        self.change(Change::Remove { from, song, at });
        let last = self.lists.get(&Source::Playlist(self.shown_list().unwrap_or_else(|| "".into())));
        let last = last.map_or(0, |l| l.slots.len());
        let here = self.at;
        self.views[here].selected = self.views[here].selected.filter(|_| last > 0).map(|row| row.min(last - 1));
    }

    fn shown_list(&self) -> Option<Text> {
        match &self.view().page {
            Page::List(Source::Playlist(id), _) => Some(id.clone()),
            _ => None,
        }
    }

    /// Gives a song another place, at once on screen.
    pub(super) fn shift(&mut self, id: Text, from: usize, to: usize) {
        let Some(list) = self.lists.get_mut(&Source::Playlist(id.clone())) else { return };
        let Some(Some(Item::Track(track))) = list.slots.get(from) else { return };
        if from == to || to >= list.slots.len() || track.uri.is_empty() {
            return;
        }
        let song = track.uri.clone();
        let item = list.slots.remove(from);
        list.slots.insert(to, item);
        self.edits.undo = Some((Change::Move { list: id.clone(), song: song.clone(), from: to, to: from }, None));
        if self.shown_list().as_ref() == Some(&id) {
            let here = self.at;
            self.views[here].selected = Some(to);
        }
        self.change(Change::Move { list: id, song, from, to });
    }

    pub(super) fn undo(&mut self) {
        match self.edits.undo.take() {
            Some((Change::Move { list, song, from, to }, _)) => {
                let slots = self.lists.get(&Source::Playlist(list.clone())).map(|l| &l.slots);
                // Changed elsewhere meanwhile, so that another song is there now.
                if !matches!(slots.and_then(|s| s.get(from)), Some(Some(Item::Track(track))) if track.uri == song) {
                    return self.say(Error::Changed.to_string());
                }
                self.reveal = true;
                self.shift(list, from, to);
            }
            Some((change, item)) => {
                if let Change::Add { to, at: Some(at), .. } = &change
                    && let Some(list) = self.lists.get_mut(&Source::Playlist(to.clone()))
                {
                    list.slots.insert((*at).min(list.slots.len()), item);
                    list.total = Some(list.slots.len());
                    self.say("Put back");
                }
                self.change(change);
            }
            None => {}
        }
    }

    /// Spotify has answered.
    pub(super) fn changed(&mut self, change: Change, result: Result<Option<Shelf>, Error>) {
        let source = change.list().map(|id| Source::Playlist(id.clone()));
        if let Some(source) = &source
            && let Some(list) = self.lists.get_mut(source)
        {
            list.busy = list.busy.saturating_sub(1);
            list.renew();
            if list.busy == 0 {
                list.settling = Some(Instant::now() + SETTLE);
                self.due = list.settling;
            }
        }
        let new = match result {
            Ok(new) => new,
            Err(error) => {
                self.edits.undo = None;
                self.edits.first = None;
                // What is on screen may be wrong, and without Spotify nothing would correct it.
                if let Some(source) = source.filter(|_| error != Error::Changed) {
                    self.lists.remove(&source);
                }
                return match error {
                    Error::Permission => self.question(Ask::Allow),
                    error => self.say(error.to_string()),
                };
            }
        };
        match change {
            Change::Add { to, at, .. } => {
                self.recount(&to, 1);
                if at.is_none() {
                    self.say(format!("Added to {}", self.name_of(&to)));
                }
            }
            Change::Remove { from, .. } => self.recount(&from, -1),
            Change::Move { .. } => {}
            Change::Rename { list, name } => self.renamed(&list, &name),
            Change::Create { .. } => {
                let Some(shelf) = new else { return };
                if let Some(list) = self.lists.get_mut(&Source::Playlists).filter(|l| l.total.is_some()) {
                    list.slots.insert(0, Some(Item::Shelf(shelf.clone())));
                    list.total = Some(list.slots.len());
                }
                self.count_mine();
                match self.edits.first.take() {
                    Some(song) => self.add_to(shelf.id, song),
                    None => self.open(shelf_page(&shelf)),
                }
            }
        }
    }

    fn library(&mut self, id: &str) -> impl Iterator<Item = &mut Shelf> {
        let slots = self.lists.get_mut(&Source::Playlists).into_iter().flat_map(|l| &mut l.slots);
        slots.filter_map(move |slot| match slot {
            Some(Item::Shelf(shelf)) if *shelf.id == *id => Some(shelf),
            _ => None,
        })
    }

    fn recount(&mut self, id: &str, by: isize) {
        self.library(id).for_each(|shelf| shelf.count = shelf.count.map(|n| n.saturating_add_signed(by)));
    }

    /// Wherever the old name still stands.
    fn renamed(&mut self, id: &str, name: &Text) {
        self.library(id).for_each(|shelf| shelf.name = name.clone());
        for view in &mut self.views {
            if let Page::List(_, Some(shelf)) = &mut view.page
                && (&shelf.kind, &*shelf.id) == (&Kind::Playlist, id)
            {
                shelf.name = name.clone();
            }
        }
        let mut pinned = false;
        for shelf in self.config.pinned.iter_mut().filter(|s| (&s.kind, &*s.id) == (&Kind::Playlist, id)) {
            shelf.name = name.clone();
            pinned = true;
        }
        if pinned {
            self.store();
        }
        self.count_mine();
    }

    /// Spotify has no other way to delete one than to take it out of the library.
    pub(super) fn delete(&mut self, id: &Text) {
        let gone = |shelf: &Shelf| shelf.kind == Kind::Playlist && shelf.id == *id;
        if let Some(list) = self.lists.get_mut(&Source::Playlists) {
            list.slots.retain(|slot| !matches!(slot, Some(Item::Shelf(shelf)) if gone(shelf)));
            list.total = Some(list.slots.len());
            list.renew();
            list.settling = Some(Instant::now() + SETTLE);
            self.due = list.settling;
        }
        self.lists.remove(&Source::Playlist(id.clone()));
        let pins = self.config.pinned.len();
        self.config.pinned.retain(|shelf| !gone(shelf));
        if self.config.pinned.len() != pins {
            self.store();
        }
        // No way leads back to it.
        let source = Source::Playlist(id.clone());
        let there = |view: &super::View| matches!(&view.page, Page::List(s, _) if *s == source);
        let before = self.views[..=self.at].iter().filter(|view| there(view)).count();
        self.views.retain(|view| !there(view));
        if self.views.is_empty() {
            self.views.push(super::View::of(Page::Home));
        }
        self.at = self.at.saturating_sub(before).min(self.views.len() - 1);
        self.count_mine();
        self.engine.load(crate::engine::Job::Save(format!("spotify:playlist:{id}").into(), false));
    }

    /// Draws the open question. Returns what to do.
    pub(super) fn dialog(&mut self, ui: &mut Ui) {
        let Some(mut ask) = self.edits.ask.take() else { return };
        let p = theme::palette(ui);
        let fresh = std::mem::take(&mut self.edits.fresh);
        let frame = Frame::NONE.fill(p.back).stroke(Stroke::new(1.0, p.line)).corner_radius(12).inner_margin(20);
        let mut done = false;
        let mut acts = Vec::new();
        let modal = Modal::new(Id::unique("question")).frame(frame).backdrop_color(Color32::from_black_alpha(140));
        let closed = modal.show(ui.ctx(), |ui| {
            ui.set_width(340f32.min(ui.ctx().content_rect().width() - 80.0));
            ui.spacing_mut().item_spacing = vec2(8.0, 0.0);
            let heading = |ui: &mut Ui, words: &str| {
                ui.add(egui::Label::new(theme::lines(words, 17.0, 650.0, 22.0, ui.available_width())));
                ui.add_space(10.0);
            };
            let says = |ui: &mut Ui, words: &str| {
                ui.label(RichText::new(words).color(p.dim));
            };
            match &mut ask {
                Ask::New { name, .. } => {
                    heading(ui, "New playlist");
                    done = field(ui, name, "Name", fresh, p);
                    ui.add_space(8.0);
                    says(ui, "Only you can see it. You can change that in Spotify.");
                    done |= buttons(ui, "Create", !name.trim().is_empty(), &mut acts, p);
                }
                Ask::Rename { name, .. } => {
                    heading(ui, "Rename playlist");
                    done = field(ui, name, "Name", fresh, p);
                    done |= buttons(ui, "Rename", !name.trim().is_empty(), &mut acts, p);
                }
                Ask::Delete { name, .. } => {
                    heading(ui, &format!("Delete {name}?"));
                    says(
                        ui,
                        "It goes from all your devices. Spotify can bring it back for a while, on your account page.",
                    );
                    done = buttons(ui, "Delete", true, &mut acts, p);
                }
                Ask::Allow | Ask::AllowFollow => {
                    heading(
                        ui,
                        match ask {
                            Ask::Allow => "Let Hush change your playlists?",
                            _ => "Let Hush see and change which artists you follow?",
                        },
                    );
                    if let Some(link) = &self.allowing {
                        says(ui, "Finish in your browser. Hush continues by itself.");
                        ui.add_space(18.0);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui.button("Open the page again").clicked() {
                                acts.push(Act::Link(link.clone()));
                            }
                            if ui.button("Cancel").clicked() {
                                acts.push(Act::Allow(false));
                                acts.push(Act::Dismiss);
                            }
                        });
                    } else {
                        says(ui, "Spotify asks you once, in your browser.");
                        if buttons(ui, "Allow", true, &mut acts, p) {
                            acts.push(Act::Allow(true));
                        }
                    }
                }
            }
        });
        let away = closed.should_close();
        let named = |name: &str| Text::from(name.trim());
        match ask {
            Ask::New { name, song } if done && !name.trim().is_empty() => {
                self.edits.first = song;
                self.change(Change::Create { name: named(&name) });
            }
            Ask::Rename { list, name } if done && !name.trim().is_empty() => {
                if self.name_of(&list) != named(&name) {
                    self.change(Change::Rename { list, name: named(&name) });
                }
            }
            Ask::Delete { list, .. } if done => self.delete(&list),
            ask if !away => self.edits.ask = Some(ask),
            _ => {
                self.edits.wanted = None;
                if self.allowing.is_some() {
                    acts.push(Act::Allow(false));
                }
            }
        }
        self.run(&ui.ctx().clone(), acts);
    }

    pub(super) fn dismiss(&mut self) {
        self.edits.ask = None;
        self.edits.wanted = None;
    }
}

/// Room for a name. Returns true on Enter.
fn field(ui: &mut Ui, name: &mut String, hint: &str, fresh: bool, p: Palette) -> bool {
    let id = Id::unique("name");
    let edit = egui::TextEdit::singleline(name)
        .id(id)
        .hint_text(RichText::new(hint).color(p.faint))
        .char_limit(LONGEST)
        .margin(Margin::symmetric(10, 8))
        .desired_width(f32::INFINITY);
    let response = ui.add(edit);
    if fresh {
        response.request_focus();
        // So that typing replaces the old name.
        let mut state = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        let end = egui::text::CCursor::new(name.chars().count());
        state.cursor.set_char_range(Some(egui::text::CCursorRange::two(egui::text::CCursor::default(), end)));
        egui::TextEdit::store_state(ui.ctx(), id, state);
    }
    response.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))
}

/// The answer on the right, and the way out beside it. Returns true for the answer.
fn buttons(ui: &mut Ui, yes: &str, ready: bool, acts: &mut Vec<Act>, p: Palette) -> bool {
    ui.add_space(18.0);
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        let done = ui.add_enabled(ready, widgets::primary(yes, p)).clicked();
        if ui.button("Cancel").clicked() {
            acts.push(Act::Dismiss);
        }
        done
    })
    .inner
}

/// The playlists that a song can be added to, as a part of its menu.
pub(super) fn add_menu(ui: &mut Ui, song: &Text, mine: &Mine, acts: &mut Vec<Act>) {
    ui.menu_button("Add to playlist", |ui| {
        // Until now only the first ones may be here.
        acts.push(Act::AllPlaylists);
        ui.spacing_mut().button_padding = widgets::MENU_PADDING;
        ui.set_width(220.0);
        if ui.button("New playlist…").clicked() {
            acts.push(Act::Ask(Ask::New { name: String::new(), song: Some(song.clone()) }));
        }
        if mine.lists.is_empty() {
            return;
        }
        ui.separator();
        ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for shelf in &mine.lists {
                if ui.add(Button::new(&*shelf.name).truncate()).clicked() {
                    acts.push(Act::AddTo(shelf.id.clone(), song.clone()));
                }
            }
        });
    });
}

/// Rename and delete, for a playlist of one's own.
pub(super) fn own_menu(ui: &mut Ui, id: &Text, name: &Text, acts: &mut Vec<Act>) {
    if ui.button("Rename…").clicked() {
        acts.push(Act::Ask(Ask::Rename { list: id.clone(), name: name.to_string() }));
    }
    if ui.button("Delete…").clicked() {
        acts.push(Act::Ask(Ask::Delete { list: id.clone(), name: name.clone() }));
    }
}

/// Where the rows of a list are on screen.
pub(super) struct Rows {
    /// All of them, also those out of sight.
    pub area: Rect,
    /// What can be seen of them.
    pub clip: Rect,
    pub top: f32,
    pub height: f32,
    pub count: usize,
}

/// What became of a song that is being dragged.
pub(super) enum Held {
    Still,
    Dropped(usize),
    Nowhere,
}

/// Shows where the song would go, and follows the pointer to the ends of the list.
pub(super) fn held(ui: &mut Ui, carry: &Carry, rows: &Rows, p: Palette) -> Held {
    let (at, down, cancel) =
        ui.input(|i| (i.pointer.latest_pos(), i.pointer.primary_down(), i.key_pressed(Key::Escape)));
    let Some(at) = at.filter(|_| !cancel && carry.from < rows.count) else { return Held::Nowhere };
    let gap = ((at.y - rows.top) / rows.height).round().clamp(0.0, rows.count as f32) as usize;
    let to = if gap > carry.from { gap - 1 } else { gap };
    if !down {
        return if to == carry.from { Held::Nowhere } else { Held::Dropped(to) };
    }
    ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
    let painter = ui.painter().with_clip_rect(rows.clip);
    let from = Rect::from_min_size(
        pos2(rows.area.left(), rows.top + carry.from as f32 * rows.height),
        vec2(rows.area.width(), rows.height),
    );
    painter.rect_filled(from, 0.0, p.back.gamma_multiply(0.6));
    if to != carry.from {
        let y = (rows.top + gap as f32 * rows.height).clamp(rows.clip.top() + 1.0, rows.clip.bottom() - 1.0);
        painter.hline(rows.area.shrink2(vec2(32.0, 0.0)).x_range(), y, Stroke::new(2.0, p.main));
    }
    name_tag(ui, &carry.name, at, p);

    let pull = if at.y < rows.clip.top() + REACH {
        (rows.clip.top() + REACH - at.y) / REACH
    } else if at.y > rows.clip.bottom() - REACH {
        -(at.y - rows.clip.bottom() + REACH) / REACH
    } else {
        0.0
    };
    if pull != 0.0 {
        let step = pull.clamp(-1.0, 1.0) * SPEED * ui.input(|i| i.stable_dt).min(0.1);
        ui.scroll_with_delta_animation(vec2(0.0, step), egui::style::ScrollAnimation::none());
        ui.ctx().request_repaint();
    }
    Held::Still
}

fn name_tag(ui: &Ui, name: &str, at: Pos2, p: Palette) {
    let painter = ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, Id::unique("held")));
    let galley = painter.layout_job(theme::line(name, 13.0, 550.0, p.back, 260.0));
    let rect = Rect::from_min_size(at + vec2(14.0, 10.0), galley.size() + vec2(20.0, 12.0));
    painter.rect_filled(rect, 6.0, p.text);
    painter.galley(rect.min + vec2(10.0, 6.0), galley, p.back);
}
