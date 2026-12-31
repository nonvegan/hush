//! State of the window: what is open, what is loaded and what each key does.

/// The name of a shortcut. A Mac has another key for it.
macro_rules! ctrl {
    ($before:literal, $key:literal) => {
        if cfg!(target_os = "macos") { concat!($before, "Cmd ", $key) } else { concat!($before, "Ctrl ", $key) }
    };
}

mod artist;
mod bar;
mod cards;
mod days;
mod design;
mod edit;
mod lists;
mod lyrics;
pub(crate) mod mini;
mod motion;
mod pages;
mod player;
mod playing;
mod pulse;
mod settings;
mod top;
mod wheel;
mod widgets;

use crate::api::{At, Chunk, Release, Repeat, Source, Start, Tab};
use crate::clock::Clock;
use crate::config::{Config, Paths, Theme, fingerprint};
use crate::engine::{Attention, Cmd, Engine, Job, Msg, Playing};
use crate::lyrics::Lyrics;
use crate::model::*;
use crate::net::Error;
use crate::secret::Place;
use crate::soloist::{self, Status};
use crate::startup;
use crate::theme;
use crate::update::{self, Updater};
use eframe::egui::{self, Color32, Key, Modifiers, PointerButton, TextureHandle, Ui};
use motion::Step;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::time::{Duration, Instant};
use zeroize::{Zeroize, Zeroizing};

/// Lists older than this are fetched again when opened. The old rows stay until then.
const FRESH: Duration = Duration::from_secs(300);
const TYPING_PAUSE: Duration = Duration::from_millis(160);
const TOAST: Duration = Duration::from_secs(5);
const MAX_COVERS: usize = 160;
const COVER_PAUSE: Duration = Duration::from_secs(5);
/// How many songs stand below each other among other things.
const TOP_SONGS: usize = 5;
/// Songs whose lyrics are kept in memory.
const MAX_LYRICS: usize = 20;
/// How long Spotify takes to bring the queue up to date after a change.
const SETTLE: Duration = Duration::from_millis(1200);
/// The same for the songs that were played.
const PLAYED: Duration = Duration::from_secs(4);

pub(crate) struct List {
    pub total: Option<usize>,
    pub slots: Vec<Option<Item>>,
    asked: HashSet<usize>,
    /// Pages that came from Spotify since the list was last opened or reloaded.
    fresh: HashSet<usize>,
    pub failed: Option<Error>,
    pub since: Instant,
    /// How many changes are on their way, and until when answers may be from before them.
    busy: usize,
    settling: Option<Instant>,
    /// Nothing is asked for before this moment, after `tries` failures in a row.
    hold: Option<Instant>,
    tries: u32,
}

impl Default for List {
    fn default() -> Self {
        Self {
            total: None,
            slots: Vec::new(),
            asked: HashSet::new(),
            fresh: HashSet::new(),
            failed: None,
            since: Instant::now(),
            busy: 0,
            settling: None,
            hold: None,
            tries: 0,
        }
    }
}

impl List {
    /// Has everything fetched again. The old rows stay until then.
    fn renew(&mut self) {
        self.asked.clear();
        self.fresh.clear();
        self.failed = None;
        self.hold = None;
    }

    fn first_playable(&self) -> usize {
        let playable = |slot: &Option<Item>| !matches!(slot, Some(Item::Track(t)) if !t.playable);
        self.slots.iter().position(playable).unwrap_or(0)
    }
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Page {
    Home,
    List(Source, Option<Shelf>),
    Search,
    Settings,
    /// The song that is playing, with what comes after it.
    Playing,
    /// The same, with its words.
    Lyrics,
}

/// The parts of the settings.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Part {
    General,
    Design,
    Playback,
    Privacy,
    Help,
}

impl Page {
    /// Whether it is the same place, even if more is known about it by now.
    pub fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::List(one, _), Self::List(two, _)) => one == two,
            _ => self == other,
        }
    }

    /// The artist whose picture is still missing.
    fn faceless(&mut self) -> Option<(&Text, &mut Option<crate::model::Covers>)> {
        let Self::List(source, Some(shelf)) = self else { return None };
        let id = match source {
            Source::Artist(artist) => &artist.id,
            Source::Releases(id, _) => id,
            _ => return None,
        };
        shelf.cover.is_none().then_some((id, &mut shelf.cover))
    }
}

#[derive(Clone, Debug)]
pub(crate) struct View {
    pub page: Page,
    /// Nothing is highlighted until the keyboard or a click chooses a row.
    pub selected: Option<usize>,
    /// Shows all the songs it has, not just the first few.
    pub all: bool,
    /// Which releases of an artist it shows.
    pub made: Release,
}

impl View {
    pub fn of(page: Page) -> Self {
        Self { page, selected: None, all: false, made: Release::Own }
    }
}

pub(crate) enum Stage {
    Resuming,
    Welcome { waiting: Option<String>, trouble: Option<String> },
    Open,
}

/// The lyrics of the song that is playing. Never written to disk.
pub(crate) struct Words {
    pub uri: Text,
    /// Nothing until the answer is here.
    pub found: Option<Result<Lyrics, Error>>,
    pub asked: Instant,
}

/// What a click asks for. Collected while drawing, carried out after.
#[derive(Clone)]
pub(crate) enum Act {
    Open(Page),
    Play(Source, usize),
    PlayAll(Source, Option<Shelf>),
    /// Starts anywhere in a list of songs, with shuffle on.
    Shuffled(Source),
    Select(usize),
    /// Shows all songs on the page of an artist, or only the first few.
    Songs(bool),
    /// Shows these releases on the page of an artist.
    Made(Release),
    /// Shows the songs of a group that were played, or hides them again.
    Unfold(days::Name),
    Enqueue(Text),
    Save(Text, bool),
    /// Follows an artist, or no longer.
    Follow(Shelf, bool),
    /// Adds a song to the end of a playlist.
    AddTo(Text, Text),
    /// Takes the song at a place out of a playlist.
    TakeOut(Text, usize),
    /// Gives a song in a playlist another place.
    Shift(Text, usize, usize),
    /// A song is being dragged from here.
    Carry(edit::Carry),
    /// Asks for something before a playlist is changed, or no longer.
    Ask(edit::Ask),
    Dismiss,
    /// Has the whole library of playlists fetched, to choose from.
    AllPlaylists,
    Link(String),
    /// Shows this in place of the open page.
    Instead(Page),
    /// Asks Spotify's page for the right to see what was played, or stops waiting for it.
    Allow(bool),
    /// Opens the folder where Soloist belongs, and creates it first if needed.
    SoloistFolder,
    Copy(String),
    /// Keeps something at the top of the home page, or no longer.
    Pin(Shelf),
    /// Narrows a search to one kind of result, or widens it again.
    Tab(Option<Tab>),
    /// Opens the song that is playing and what comes next, or goes back from there.
    NowPlaying,
    /// Opens the lyrics, or goes back from them.
    Lyrics,
    /// Goes back from either.
    Leave,
    /// Makes the window small and keeps it above others, or brings the large one back.
    Mini(bool),
    /// Shows the lyrics in the small window, or no longer.
    MiniLyrics,
    /// The same for the large cover.
    MiniCover,
    /// Looks the lyrics up again.
    Words,
    /// Opens the settings for playing on this computer.
    ThisComputer,
    Do(Do),
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Do {
    Toggle,
    Next,
    Previous,
    Shuffle,
    Repeat,
    Seek(u64),
    Volume(u8),
    Mute,
    Back,
    Forward,
    /// Likes the song that plays, or no longer.
    Save,
}

enum Cover {
    Asked,
    Failed,
    /// Asked for again after this moment.
    Later(Instant),
    /// With the frame that used it last, and its colours.
    Ready(TextureHandle, u64, theme::Look),
}

#[derive(Default)]
pub(crate) struct Covers {
    known: HashMap<Text, Cover>,
    frame: u64,
}

impl Covers {
    /// Only if it doesn't have to be loaded.
    fn ready(&mut self, url: &Text) -> Option<(egui::TextureId, egui::Vec2)> {
        let Some(Cover::Ready(texture, used, ..)) = self.known.get_mut(url) else { return None };
        *used = self.frame;
        Some((texture.id(), texture.resolution_vec2()))
    }

    /// The colours of a cover of which any size is there.
    fn look(&self, cover: &crate::model::Covers) -> Option<&theme::Look> {
        [&cover.small, &cover.large, &cover.full].into_iter().find_map(|url| match self.known.get(url) {
            Some(Cover::Ready(_, _, look)) => Some(look),
            _ => None,
        })
    }

    fn tone(&self, cover: &crate::model::Covers) -> Option<[u8; 3]> {
        self.look(cover).map(|look| look.tone)
    }

    fn get(&mut self, engine: &Engine, url: &Text) -> Option<(egui::TextureId, egui::Vec2)> {
        match self.known.get(url) {
            Some(Cover::Ready(..)) => self.ready(url),
            Some(Cover::Asked | Cover::Failed) => None,
            Some(Cover::Later(then)) if Instant::now() < *then => None,
            _ => {
                self.known.insert(url.clone(), Cover::Asked);
                if let Some(given_up) = engine.picture(url.clone()) {
                    self.known.remove(&given_up);
                }
                None
            }
        }
    }

    fn trim(&mut self) {
        self.frame += 1;
        let used = |c: &Cover| if let Cover::Ready(_, used, ..) = c { Some(*used) } else { None };
        let mut ages: Vec<u64> = self.known.values().filter_map(used).collect();
        if ages.len() > MAX_COVERS {
            ages.sort_unstable();
            // What was on screen a moment ago is needed again now.
            let limit = ages[ages.len() - MAX_COVERS * 3 / 4].min(self.frame - 1);
            self.known.retain(|_, c| used(c).is_none_or(|used| used >= limit));
        }
        if self.known.len() - ages.len().min(self.known.len()) > MAX_COVERS * 4 {
            self.known.retain(|_, c| !matches!(c, Cover::Failed | Cover::Later(_)));
        }
    }
}

pub struct App {
    pub(crate) engine: Engine,
    paths: Paths,
    pub(crate) config: Config,
    pub(crate) stage: Stage,
    pub(crate) lists: HashMap<Source, List>,
    pub(crate) views: Vec<View>,
    pub(crate) at: usize,
    pub(crate) reveal: bool,
    pub(crate) now: Playing,
    pub(crate) devices: Option<Vec<Device>>,
    pub(crate) pick_device: bool,
    pub(crate) saved: HashMap<Text, bool>,
    pub(crate) edits: edit::Edits,
    pub(crate) words: Option<Words>,
    /// Lyrics of the last songs, only while Hush runs.
    heard: Vec<(Text, Lyrics)>,
    follow: lyrics::Follow,
    motion: motion::Motion,
    wheel: wheel::Wheel,
    pub(crate) mini: mini::Mini,
    pub(crate) pulse: pulse::Pulse,
    pub(crate) part: Part,
    /// The main colour, on its way from one cover to the next.
    tint: Option<[f32; 3]>,
    mixing: design::Mixing,
    /// Signing out was clicked once.
    pub(crate) leaving: bool,
    pub(crate) covers: Covers,
    pub(crate) query: String,
    typed: Option<Instant>,
    /// Enter was pressed before the results were here.
    hasty: bool,
    /// Nobody can see the window.
    hidden: bool,
    /// Whether Hush starts with Windows. Asked when the settings open.
    pub(crate) autostart: bool,
    pub(crate) updater: Updater,
    /// Whether this copy of Hush can put a newer one in its place.
    pub(crate) updates_itself: bool,
    /// The search whose results are on screen. Stays until the next results are here.
    pub(crate) shown: Text,
    /// The kind of results to show. All of them if there is none.
    pub(crate) tab: Option<Tab>,
    /// Cards next to each other on the open page. One in a list of songs.
    pub(crate) columns: usize,
    /// How many songs the page with every kind of result shows.
    pub(crate) tops: usize,
    /// What the keyboard can choose among what was played, as it was drawn last.
    pub(crate) lines: Vec<days::Line>,
    pub(crate) unfolded: HashSet<days::Name>,
    pub(crate) clock: Clock,
    /// The middle of the library, where messages appear.
    middle: f32,
    /// The volume to go back to.
    unmuted: u8,
    /// When the queue has to be asked for again, even if nothing else happens until then.
    due: Option<Instant>,
    /// A list to play as soon as its first songs are here.
    starting: Option<(Source, Instant)>,
    /// The page in the browser that asks for more rights, while Hush waits for it.
    pub(crate) allowing: Option<String>,
    pub(crate) focus_search: bool,
    pub(crate) toast: Option<(String, Instant)>,
    pub(crate) player: Status,
    pub(crate) key: Zeroizing<String>,
    pub(crate) place: Option<Place>,
    pub(crate) dragging: Option<f32>,
    /// Asks for the end of the program.
    pub(crate) quit: bool,
}

impl App {
    pub fn new(engine: Engine, paths: Paths) -> Self {
        let config = paths.load();
        let stage = if config.client_id.is_empty() {
            Stage::Welcome { waiting: None, trouble: None }
        } else {
            engine.resume(&config.client_id, !config.no_cache);
            Stage::Resuming
        };
        let updater = engine.updater();
        updater.clean();
        updater.daily(config.updates);
        Self {
            engine,
            paths,
            config,
            stage,
            lists: HashMap::new(),
            views: vec![View::of(Page::Home)],
            at: 0,
            reveal: false,
            now: Playing::default(),
            devices: None,
            pick_device: false,
            saved: HashMap::new(),
            edits: Default::default(),
            words: None,
            heard: Vec::new(),
            follow: Default::default(),
            motion: Default::default(),
            wheel: Default::default(),
            mini: Default::default(),
            pulse: Default::default(),
            part: Part::General,
            tint: None,
            mixing: Default::default(),
            leaving: false,
            covers: Covers::default(),
            query: String::new(),
            typed: None,
            hasty: false,
            hidden: false,
            autostart: false,
            updates_itself: update::possible(),
            updater,
            shown: "".into(),
            tab: None,
            columns: 1,
            tops: TOP_SONGS,
            lines: Vec::new(),
            unfolded: HashSet::new(),
            clock: Clock::read(),
            middle: 0.0,
            unmuted: 50,
            due: None,
            starting: None,
            allowing: None,
            focus_search: false,
            toast: None,
            player: Status::Off,
            key: Zeroizing::default(),
            place: None,
            dragging: None,
            quit: false,
        }
    }

    pub fn setup(&self, ctx: &egui::Context) {
        theme::install(ctx);
        self.apply_theme(ctx);
    }

    pub(crate) fn apply_theme(&self, ctx: &egui::Context) {
        ctx.set_theme(match self.config.theme {
            Theme::System => egui::ThemePreference::System,
            Theme::Light => egui::ThemePreference::Light,
            Theme::Dark => egui::ThemePreference::Dark,
        });
    }

    pub(crate) fn store(&mut self) {
        if let Err(e) = self.paths.save(&self.config) {
            self.say(format!("Could not save the settings: {}", e.kind()));
        }
    }

    fn pin(&mut self, shelf: Shelf) {
        let pinned = &mut self.config.pinned;
        match pinned.iter().position(|s| s.uri() == shelf.uri()) {
            Some(at) => drop(pinned.remove(at)),
            None if pinned.len() < cards::TILES => pinned.push(shelf),
            None => return,
        }
        self.store();
    }

    pub(crate) fn say(&mut self, text: impl Into<String>) {
        self.toast = Some((text.into(), Instant::now()));
    }

    /// Takes in everything that arrived since the last frame. Also runs while hidden.
    pub fn receive(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.engine.inbox.try_recv() {
            self.take(ctx, msg);
        }
        let attention = ctx.input(|i| match (i.viewport().visible(), i.viewport().focused) {
            (Some(false), _) => Attention::Hidden,
            (_, Some(false)) => Attention::Visible,
            _ => Attention::Focused,
        });
        self.hidden = attention == Attention::Hidden;
        self.mini.watch(ctx);
        self.engine.attention(attention);
    }

    fn take(&mut self, ctx: &egui::Context, msg: Msg) {
        match msg {
            Msg::LoginLink(link) => {
                ctx.open_url(egui::OpenUrl::new_tab(&link));
                if matches!(self.stage, Stage::Open) {
                    self.allowing = Some(link);
                } else {
                    self.stage = Stage::Welcome { waiting: Some(link), trouble: None };
                }
            }
            Msg::LoginFailed(why) if matches!(self.stage, Stage::Open) => {
                self.allowing = None;
                self.say(why);
            }
            Msg::LoginFailed(why) => self.stage = Stage::Welcome { waiting: None, trouble: Some(why) },
            Msg::Another => {
                self.leave();
                self.config.pinned.clear();
                self.config.owner = None;
                self.store();
                // So that the player starts anew, also if it ran until now.
                self.stage = Stage::Resuming;
            }
            Msg::SignedIn(place) => {
                self.place = Some(place);
                self.allowing = None;
                let before = std::mem::replace(&mut self.stage, Stage::Open);
                // Nothing of an earlier account.
                self.lists.clear();
                self.saved.clear();
                self.heard.clear();
                self.edits.account = None;
                self.edits.mine = None;
                self.edits.settle();
                if matches!(self.edits.ask, Some(edit::Ask::Allow | edit::Ask::AllowFollow)) {
                    self.edits.ask = None;
                }
                // For the home page, also if the window isn't open yet.
                self.want(&Source::Playlists, 0..1);
                self.want(&Source::Albums, 0..1);
                self.want(&Source::Recent, 0..1);
                // After allowing more, the player still runs and may be playing.
                if self.config.local_playback && !matches!(before, Stage::Open) {
                    self.engine.start_player(None);
                }
            }
            Msg::SignedOut => {
                let trouble = matches!(self.stage, Stage::Open).then(|| Error::SignedOut.to_string());
                self.leave();
                // Otherwise it goes on playing, and phones still find it.
                self.engine.stop_player();
                self.stage = Stage::Welcome { waiting: None, trouble };
            }
            Msg::Chunk(chunk) => self.fill(chunk),
            Msg::ChunkFailed(source, offset, error) => {
                if let Source::Search(query, _) = &source
                    && **query == *self.query.trim()
                {
                    self.shown = query.clone();
                }
                let page = offset - offset % source.page();
                let list = self.lists.entry(source).or_default();
                // Tried again by itself if that can help, but not at once.
                let pause = error.pause(list.tries);
                if let Some(pause) = pause {
                    list.asked.remove(&offset);
                    // The rest of a page that came back too short.
                    list.asked.remove(&page);
                    list.hold = Some(Instant::now() + pause);
                    ctx.request_repaint_after(pause);
                }
                list.tries += 1;
                if list.slots.is_empty() {
                    list.failed = Some(error);
                } else if list.tries == 1 || pause.is_none() {
                    self.say(error.to_string());
                }
            }
            Msg::Playing(now) => self.hear(now),
            Msg::Devices(list) => self.devices = Some(list),
            Msg::PickDevice => {
                self.now.set_playing(false);
                self.pick_device = true;
            }
            Msg::Saved(uri, saved) => {
                self.saved.insert(uri.clone(), saved);
                self.followed(&uri);
            }
            Msg::SaveFailed(uri, before, error) => {
                // A playlist that couldn't be deleted is still there.
                if uri.starts_with("spotify:playlist:") {
                    self.lists.remove(&Source::Playlists);
                }
                self.saved.insert(uri.clone(), before);
                if uri.starts_with("spotify:artist:") {
                    self.lists.remove(&Source::Following);
                    if error == Error::Permission {
                        return self.question(edit::Ask::AllowFollow);
                    }
                }
                self.say(error.to_string());
            }
            Msg::Owner(owner) => self.belongs(owner),
            Msg::Account(account) => {
                self.belongs(fingerprint(&account.id));
                self.known(ctx, account);
            }
            Msg::Changed(change, result) => self.changed(change, result),
            Msg::Queued => self.requeue(),
            Msg::Lyrics(uri, found) => {
                if let Ok(lyrics) = &found {
                    self.heard.retain(|(known, _)| *known != uri);
                    self.heard.push((uri.clone(), lyrics.clone()));
                    if self.heard.len() > MAX_LYRICS {
                        self.heard.remove(0);
                    }
                }
                if self.words.as_ref().is_some_and(|w| w.uri == uri) {
                    self.words = Some(Words { uri, found: Some(found), asked: Instant::now() });
                }
            }
            Msg::Portrait(id, portrait) => {
                for (artist, cover) in self.views.iter_mut().filter_map(|view| view.page.faceless()) {
                    if *artist == id {
                        *cover = Some(portrait.clone());
                    }
                }
            }
            Msg::Picture(picture) => {
                let image = egui::ColorImage::from_rgb(picture.size, &picture.rgb);
                // Mipmaps keep covers clean when they are drawn much smaller than they are.
                let options = egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
                let texture = ctx.load_texture("cover", image, options);
                let look = theme::Look::of(&picture.rgb, picture.size);
                self.covers.known.insert(picture.url, Cover::Ready(texture, self.covers.frame, look));
            }
            Msg::PictureFailed(url, again) => {
                let next = if again { Cover::Later(Instant::now() + COVER_PAUSE) } else { Cover::Failed };
                self.covers.known.insert(url, next);
                ctx.request_repaint_after(COVER_PAUSE);
            }
            Msg::Player(status) => {
                if status == Status::Expired {
                    self.say("Soloist has expired. Settings shows how to update it.");
                }
                self.player = status;
            }
            Msg::Problem(why) => self.say(why),
        }
    }

    /// Forgets everything that belongs to the account.
    fn leave(&mut self) {
        self.allowing = None;
        self.lists.clear();
        self.saved.clear();
        self.edits = Default::default();
        self.words = None;
        self.heard.clear();
        self.lines.clear();
        self.unfolded.clear();
        self.leaving = false;
        self.covers = Covers::default();
        self.now = Playing::default();
        self.devices = None;
        self.query.clear();
        self.typed = None;
        self.hasty = false;
        self.pick_device = false;
        self.shown = "".into();
        self.place = None;
        self.key.zeroize();
        self.player = Status::Off;
        self.views = vec![View::of(Page::Home)];
        self.at = 0;
    }

    /// Notes whose settings these are.
    fn belongs(&mut self, owner: String) {
        if self.config.owner.as_ref() == Some(&owner) {
            return;
        }
        // Hush may have ended in the middle of the last sign-in, with things of the account before.
        if self.config.owner.replace(owner).is_some() {
            self.config.pinned.clear();
            self.engine.erase_player();
            if self.config.local_playback {
                self.engine.start_player(None);
            }
        }
        self.store();
    }

    pub(crate) fn sign_out(&mut self) {
        self.engine.sign_out();
        // They say what this account listens to.
        let pinned = std::mem::take(&mut self.config.pinned);
        if self.config.owner.take().is_some() || !pinned.is_empty() {
            self.store();
        }
        self.leave();
        self.stage = Stage::Welcome { waiting: None, trouble: None };
    }

    fn hear(&mut self, now: Playing) {
        let before = self.now.track.as_ref().map(|t| t.uri.clone());
        self.now = now;
        let Some(track) = &self.now.track else { return };
        if before.as_ref() != Some(&track.uri) {
            // While only the icon is there, `back` asks once instead.
            if !self.hidden {
                self.want_heart();
            }
            let Some(track) = &self.now.track else { return };
            // The song that started leaves the queue at once. The rest is checked after.
            if let Some(list) = self.lists.get_mut(&Source::Queue)
                && matches!(list.slots.first(), Some(Some(Item::Track(next))) if next.uri == track.uri)
            {
                list.slots.remove(0);
                list.total = Some(list.slots.len());
            }
            self.requeue();
            if before.is_some() {
                self.replay();
            }
        }
    }

    /// The song before is among those that were played now.
    fn replay(&mut self) {
        for source in [Source::Recent, Source::Played] {
            if let Some(list) = self.lists.get_mut(&source).filter(|l| l.failed != Some(Error::Permission)) {
                list.renew();
                list.hold = Some(Instant::now() + PLAYED);
            }
        }
    }

    /// Asks whether the current song is saved, if that isn't known.
    fn want_heart(&self) {
        let track = self.now.track.as_ref().filter(|t| t.playable && !self.saved.contains_key(&t.uri));
        if let Some(track) = track {
            self.engine.load(Job::Saved(track.uri.clone()));
        }
    }

    /// Fetches the queue again, a moment later: Spotify needs that long to know about a change.
    fn requeue(&mut self) {
        if let Some(list) = self.lists.get_mut(&Source::Queue) {
            list.renew();
            list.hold = Some(Instant::now() + SETTLE);
            self.due = list.hold;
        }
    }

    fn fill(&mut self, chunk: Chunk) {
        // An answer from before the last change. A newer one is about to be asked for.
        if chunk.source == Source::Queue
            && self.lists.get(&Source::Queue).and_then(|l| l.hold).is_some_and(|until| Instant::now() < until)
        {
            return;
        }
        if self.lists.get(&chunk.source).is_some_and(List::settling) {
            return;
        }
        if let Source::Search(query, _) = &chunk.source
            && **query == *self.query.trim()
        {
            self.shown = query.clone();
        }
        if chunk.old {
            let list = self.lists.entry(chunk.source).or_default();
            // Rows from this run are newer.
            if list.slots.iter().skip(chunk.offset).take(chunk.items.len()).any(Option::is_some) {
                return;
            }
            let total = *list.total.get_or_insert(chunk.total);
            list.slots.resize(total, None);
            for (slot, item) in list.slots.iter_mut().skip(chunk.offset).zip(chunk.items) {
                *slot = Some(item);
            }
            return;
        }
        // Fewer rows than asked for, although there are more. The rest would stay empty.
        let end = chunk.offset + chunk.items.len();
        let page_end = (chunk.offset / chunk.source.page() + 1) * chunk.source.page();
        if !chunk.items.is_empty() && end < page_end.min(chunk.total) {
            self.engine.load(Job::Chunk(chunk.source.clone(), end));
        }
        let library = chunk.source == Source::Playlists;
        let list = self.lists.entry(chunk.source).or_default();
        list.failed = None;
        list.hold = None;
        list.tries = 0;
        list.asked.insert(chunk.offset);
        list.fresh.insert(chunk.offset);
        list.total = Some(chunk.total);
        list.slots.resize(chunk.total, None);
        for (slot, item) in list.slots.iter_mut().skip(chunk.offset).zip(chunk.items) {
            *slot = Some(item);
        }
        if library {
            // Whose playlists these are.
            if self.edits.account.is_none() {
                self.engine.load(Job::Account);
            }
            self.count_mine();
        }
    }

    /// Makes sure these rows are loaded or on their way.
    pub(crate) fn want(&mut self, source: &Source, rows: Range<usize>) {
        let page = source.page();
        let list = self.lists.entry(source.clone()).or_default();
        let hopeless = list.failed.as_ref().is_some_and(|e| e.pause(0).is_none());
        if hopeless || list.settling() || list.hold.is_some_and(|until| Instant::now() < until) {
            return;
        }
        let end = rows.end.min(list.total.unwrap_or(1)).max(1);
        for number in rows.start / page..end.div_ceil(page) {
            if list.asked.insert(number * page) {
                self.engine.load(Job::Chunk(source.clone(), number * page));
            }
        }
    }

    /// Asks for the lyrics of the current song, if that was allowed and hasn't been done.
    pub(crate) fn want_words(&mut self) {
        let Some(track) = self.now.track.as_ref().filter(|_| self.config.lyrics) else { return };
        if self.words.as_ref().is_some_and(|w| w.uri == track.uri) {
            return;
        }
        let found = self.heard.iter().find(|(uri, _)| *uri == track.uri).map(|(_, lyrics)| Ok(lyrics.clone()));
        if found.is_none() {
            self.engine.load(Job::Lyrics(Box::new(track.clone())));
        }
        self.words = Some(Words { uri: track.uri.clone(), found, asked: Instant::now() });
    }

    pub(crate) fn view(&self) -> &View {
        &self.views[self.at]
    }

    pub(crate) fn source(&self) -> Option<Source> {
        match &self.view().page {
            Page::List(source, _) => Some(source.clone()),
            Page::Playing => Some(Source::Queue),
            Page::Search if !self.shown.is_empty() => Some(Source::Search(self.shown.clone(), self.kind())),
            _ => None,
        }
    }

    fn kind(&self) -> Tab {
        self.tab.unwrap_or(Tab::Songs)
    }

    pub(crate) fn choose_tab(&mut self, tab: Option<Tab>) {
        self.tab = tab;
        let at = self.at;
        self.views[at].selected = None;
    }

    pub(crate) fn open(&mut self, mut page: Page) {
        if let Some((id, cover)) = page.faceless() {
            *cover = self.portrait(id);
        }
        if self.view().page == page {
            return;
        }
        if let Some((id, _)) = page.faceless() {
            self.engine.load(Job::Portrait(id.clone()));
        }
        self.leaving = false;
        if page == Page::Settings {
            self.autostart = startup::on();
        }
        if let Page::List(source, _) = &page {
            self.freshen(&source.clone());
        }
        if page == Page::Home {
            self.freshen(&Source::Recent);
        }
        self.views.truncate(self.at + 1);
        self.views.push(View::of(page));
        if self.views.len() > 60 {
            self.views.remove(0);
        }
        self.at = self.views.len() - 1;
    }

    /// The picture of an artist whose page was open before.
    fn portrait(&self, id: &Text) -> Option<crate::model::Covers> {
        self.views.iter().find_map(|view| match &view.page {
            Page::List(Source::Artist(artist), Some(shelf)) if artist.id == *id => shelf.cover.clone(),
            _ => None,
        })
    }

    /// Opens one of the two views of the song that is playing, or goes back if it is open.
    fn show(&mut self, page: Page) {
        if self.view().page == page {
            return self.leave_song();
        }
        if page == Page::Playing {
            self.freshen(&Source::Queue);
        }
        if self.large() {
            // From one to the other. Going back leads to where both were opened.
            let at = self.at;
            self.views[at] = View::of(page);
        } else {
            self.open(page);
        }
    }

    fn leave_song(&mut self) {
        if self.at == 0 { self.open(Page::Home) } else { self.act(Do::Back) }
    }

    fn freshen(&mut self, source: &Source) {
        if let Source::Artist(artist) = source {
            for release in Release::ALL {
                self.freshen(&Source::Releases(artist.id.clone(), release));
            }
        }
        if let Some(list) = self.lists.get_mut(source)
            && (list.since.elapsed() > FRESH || list.failed.is_some() || *source == Source::Queue)
        {
            list.renew();
            list.since = Instant::now();
        }
    }

    /// The window is about to be seen again, maybe after days.
    pub(crate) fn back(&mut self) {
        self.follow = Default::default();
        self.motion = Default::default();
        self.clock = Clock::read();
        self.autostart = startup::on();
        self.want_heart();
        let library = [Source::Playlists, Source::Albums, Source::Recent, Source::Following].map(Some);
        [self.source()].iter().chain(&library).flatten().for_each(|source| self.freshen(source));
    }

    /// Nothing to play on, and only the window can ask where.
    pub(crate) fn asks_for_device(&self) -> bool {
        self.pick_device && matches!(self.stage, Stage::Open)
    }

    /// What the taskbar and the window switcher show.
    pub(crate) fn window_title(&self) -> String {
        let parts = self.now.track.iter().flat_map(|track| [&*track.by, &*track.name]);
        let title = parts.filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" - ");
        if title.is_empty() { "Hush".into() } else { title.replace(char::is_control, "") }
    }

    pub(crate) fn glance(&self) {
        self.engine.send(Cmd::Refresh);
    }

    fn reload(&mut self) {
        let home = [
            Source::Playlists,
            Source::Recent,
            Source::TopSongs,
            Source::TopArtists,
            Source::Albums,
            Source::Following,
        ];
        let sources = [self.source()].into_iter().chain(home.map(Some)).collect::<Vec<_>>();
        for source in sources.iter().flatten() {
            if let Some(list) = self.lists.get_mut(source) {
                list.renew();
            }
            if let Source::Artist(artist) = source {
                for release in Release::ALL {
                    if let Some(list) = self.lists.get_mut(&Source::Releases(artist.id.clone(), release)) {
                        list.renew();
                    }
                }
            }
        }
        self.engine.send(Cmd::Refresh);
    }

    pub(crate) fn run(&mut self, ctx: &egui::Context, acts: Vec<Act>) {
        for act in acts {
            match act {
                Act::Open(page) => self.open(page),
                Act::Play(source, index) => self.play(&source, index),
                Act::PlayAll(source, shelf) => self.play_all(&source, shelf),
                Act::Shuffled(source) => self.play_shuffled(&source),
                Act::Tab(tab) => self.choose_tab(tab),
                Act::NowPlaying => self.show(Page::Playing),
                Act::Lyrics => self.show(Page::Lyrics),
                Act::Leave => self.leave_song(),
                Act::Mini(small) => self.resize(ctx, small),
                Act::MiniLyrics => self.mini_lyrics(ctx),
                Act::MiniCover => self.mini_cover(ctx),
                Act::Words => self.words = None,
                Act::ThisComputer => {
                    self.part = Part::Playback;
                    self.open(Page::Settings);
                }
                Act::Select(index) => {
                    let at = self.at;
                    self.views[at].selected = Some(index);
                }
                Act::Songs(all) => {
                    let at = self.at;
                    self.views[at].all = all;
                    self.views[at].selected = None;
                }
                Act::Made(release) => {
                    let at = self.at;
                    self.views[at].made = release;
                }
                Act::Unfold(name) => {
                    if !self.unfolded.remove(&name) {
                        self.unfolded.insert(name);
                    }
                }
                Act::Enqueue(uri) => {
                    self.engine.send(Cmd::Enqueue(uri));
                    self.say("Added to the queue");
                }
                Act::Save(uri, saved) => self.save(uri, saved),
                Act::Follow(artist, follow) => self.follow(artist, follow),
                Act::AddTo(..) | Act::TakeOut(..) | Act::Shift(..) | Act::Ask(_) if !self.may_change(&act) => {}
                Act::AddTo(list, song) => self.add_to(list, song),
                Act::TakeOut(list, at) => self.take_out(list, at),
                Act::Shift(list, from, to) => self.shift(list, from, to),
                Act::Ask(ask) => self.question(ask),
                Act::Dismiss => self.dismiss(),
                Act::Carry(carry) => self.edits.carry = Some(carry),
                Act::AllPlaylists => self.want(&Source::Playlists, 0..usize::MAX),
                Act::Instead(page) => {
                    if let Page::List(source, _) = &page {
                        self.freshen(source);
                    }
                    let at = self.at;
                    self.views[at] = View::of(page);
                }
                Act::Allow(true) => {
                    let id = self.config.client_id.clone();
                    self.engine.sign_in(&id, !self.config.no_cache);
                }
                Act::Allow(false) => {
                    self.engine.cancel_sign_in();
                    self.allowing = None;
                }
                Act::Link(url) => ctx.open_url(egui::OpenUrl::new_tab(url)),
                Act::SoloistFolder => {
                    if let Err(e) = soloist::open_folder() {
                        self.say(format!("Could not open the folder: {}", e.kind()));
                    }
                }
                Act::Pin(shelf) => self.pin(shelf),
                Act::Copy(text) => {
                    ctx.copy_text(text);
                    self.say("Copied");
                }
                Act::Do(what) => self.act(what),
            }
        }
    }

    /// Shows the result right away and tells Spotify at the same time.
    fn save(&mut self, uri: Text, saved: bool) {
        self.saved.insert(uri.clone(), saved);
        self.engine.load(Job::Save(uri, saved));
        if self.source() != Some(Source::Liked) {
            self.lists.remove(&Source::Liked);
        }
    }

    /// Whether the song that plays is one of the liked ones.
    pub(crate) fn liked(&self) -> bool {
        self.now.track.as_ref().is_some_and(|t| self.saved.get(&t.uri) == Some(&true))
    }

    pub(crate) fn act(&mut self, what: Do) {
        let cmd = match what {
            Do::Volume(_) | Do::Mute if self.now.fixed => return,
            Do::Save => {
                if let Some(track) = self.now.track.as_ref().filter(|t| t.playable) {
                    self.save(track.uri.clone(), !self.liked());
                }
                return;
            }
            Do::Toggle => {
                let playing = !self.now.playing;
                self.now.set_playing(playing);
                if playing { Cmd::Resume } else { Cmd::Pause }
            }
            Do::Next => {
                self.mini.skipped(false);
                Cmd::Next
            }
            Do::Previous => {
                self.mini.skipped(true);
                self.now.move_to(0);
                Cmd::Previous
            }
            Do::Shuffle => {
                self.now.shuffle = !self.now.shuffle;
                self.requeue();
                Cmd::Shuffle(self.now.shuffle)
            }
            Do::Repeat => {
                self.now.repeat = Repeat::next(self.now.repeat);
                Cmd::Repeat(self.now.repeat)
            }
            Do::Seek(ms) => {
                self.now.move_to(ms);
                Cmd::Seek(ms)
            }
            Do::Volume(volume) => {
                self.now.volume = Some(volume);
                Cmd::Volume(volume)
            }
            Do::Mute => {
                let Some(volume) = self.now.volume else { return };
                if volume > 0 {
                    self.unmuted = volume;
                }
                let volume = if volume > 0 { 0 } else { self.unmuted };
                self.now.volume = Some(volume);
                Cmd::Volume(volume)
            }
            Do::Back => {
                self.at = self.at.saturating_sub(1);
                return;
            }
            Do::Forward => {
                self.at = (self.at + 1).min(self.views.len() - 1);
                return;
            }
        };
        self.engine.send(cmd);
    }

    fn play_all(&mut self, source: &Source, shelf: Option<Shelf>) {
        match shelf.map(|s| s.uri()).or_else(|| source.context()) {
            Some(uri) => {
                self.now.context = Some(uri.as_str().into());
                self.engine.send(Cmd::Start { start: Start::Context { uri, at: None }, album: None, more: None });
            }
            None => {
                // Started from the home page, its songs may not be here yet.
                self.want(source, 0..1);
                match self.lists.get(source).filter(|l| l.total.is_some()).map(List::first_playable) {
                    Some(first) => self.play(source, first),
                    None => self.starting = Some((source.clone(), Instant::now())),
                }
            }
        }
    }

    fn play_shuffled(&mut self, source: &Source) {
        let slots = self.lists.get(source).map_or(&[][..], |l| &l.slots);
        let songs: Vec<usize> =
            (0..slots.len()).filter(|i| matches!(&slots[*i], Some(Item::Track(t)) if t.playable)).collect();
        if songs.is_empty() {
            // From a menu, before the list was ever opened.
            let Some(uri) = source.context() else { return };
            self.now.context = Some(uri.as_str().into());
            self.engine.send(Cmd::Start { start: Start::Context { uri, at: None }, album: None, more: None });
        } else if source.context().is_some() {
            self.play(source, songs[below(songs.len())]);
        } else {
            self.play_mixed(source, songs);
        }
        // After the start: without a song playing there is nothing to shuffle.
        if !self.now.shuffle {
            self.act(Do::Shuffle);
        }
    }

    /// For a list that Spotify can't play by itself: hands over songs from all over it.
    fn play_mixed(&mut self, source: &Source, mut rows: Vec<usize>) {
        let Some(list) = self.lists.get(source) else { return };
        for i in (1..rows.len()).rev() {
            rows.swap(i, below(i + 1));
        }
        // Half from what is here, the rest from a page that isn't.
        let page = source.page();
        let missing: Vec<usize> =
            (0..list.slots.len()).step_by(page).filter(|start| list.slots[*start].is_none()).collect();
        rows.truncate(if missing.is_empty() { 100 } else { 50 });
        let more = (!missing.is_empty()).then(|| (source.clone(), missing[below(missing.len())]));
        let tracks: Vec<Track> = rows
            .iter()
            .filter_map(|i| if let Some(Item::Track(t)) = &list.slots[*i] { Some(t.clone()) } else { None })
            .collect();
        let songs = tracks.iter().map(|t| t.uri.clone()).collect();
        let Some(first) = tracks.into_iter().next() else { return };
        let album = first.album.as_ref().map(|a| a.id.clone());
        let mut now = self.now.clone();
        now.track = Some(first);
        now.context = None;
        now.move_to(0);
        now.playing = true;
        self.hear(now);
        self.engine.send(Cmd::Start { start: Start::Songs(songs), album, more });
    }

    pub(crate) fn play(&mut self, source: &Source, index: usize) {
        let Some(list) = self.lists.get(source) else { return };
        let track = match list.slots.get(index) {
            Some(Some(Item::Track(track))) => track.clone(),
            Some(Some(Item::Shelf(shelf))) if !shelf.id.is_empty() => {
                return self.open(shelf_page(shelf));
            }
            _ => return,
        };
        if !track.playable {
            return self.say("Spotify can't play this one here.");
        }
        if *source == Source::Queue {
            // Skipping to it keeps the list that plays, and everything after it.
            if let Some(list) = self.lists.get_mut(source) {
                list.slots.drain(..index);
                list.total = Some(list.slots.len());
            }
            let mut now = self.now.clone();
            now.track = Some(track);
            now.move_to(0);
            now.playing = true;
            self.hear(now);
            self.engine.send(Cmd::Skip(index + 1));
            return;
        }
        let (start, more) = match source.context() {
            Some(uri) => {
                // The place tells two copies of a song apart, but only while the list is up to date.
                let page = index - index % source.page();
                let at = if list.fresh.contains(&page) { At::Row(index) } else { At::Song(track.uri.clone()) };
                (Start::Context { uri, at: Some(at) }, None)
            }
            None => {
                let loaded = list.slots[index..].iter().take(100).take_while(|s| s.is_some());
                let count = loaded.clone().count();
                let mut seen = HashSet::new();
                let songs = loaded
                    .filter_map(|s| match s {
                        // What was played may have the same song many times.
                        Some(Item::Track(t)) if *source == Source::Played && !seen.insert(&t.uri) => None,
                        Some(Item::Track(t)) if t.playable => Some(t.uri.clone()),
                        _ => None,
                    })
                    .collect();
                let next = index + count;
                let more = (*source == Source::Liked && next < list.slots.len()).then(|| (source.clone(), next));
                (Start::Songs(songs), more)
            }
        };
        let album = track.album.as_ref().map(|a| a.id.clone());
        let mut now = self.now.clone();
        now.track = Some(track);
        now.context = source.context().map(Into::into);
        now.move_to(0);
        now.playing = true;
        self.hear(now);
        self.engine.send(Cmd::Start { start, album, more });
    }

    fn keys(&mut self, ctx: &egui::Context) {
        let command = Modifiers::COMMAND;
        let hit = |modifiers, key| ctx.input_mut(|i| i.consume_key(modifiers, key));
        if hit(command, Key::K) || hit(command, Key::F) || hit(command, Key::L) {
            self.focus_search = true;
        }
        self.volume_keys(ctx);
        if hit(command, Key::R) {
            self.reload();
        }
        if hit(command, Key::Comma) {
            self.open(Page::Settings);
        }
        if hit(Modifiers::ALT, Key::Home) {
            self.open(Page::Home);
        }
        // The buttons on the side of a mouse.
        for (button, what) in [(PointerButton::Extra1, Do::Back), (PointerButton::Extra2, Do::Forward)] {
            if ctx.input(|i| i.pointer.button_pressed(button)) {
                // Or typing would go on in the search field of a page that is gone.
                ctx.memory_mut(|m| m.stop_text_input());
                self.act(what);
            }
        }
        // In a text field these move the cursor by words.
        let typing = ctx.text_edit_focused();
        if !typing {
            self.skip_keys(ctx);
            for (modifiers, key, what) in
                [(Modifiers::ALT, Key::ArrowLeft, Do::Back), (Modifiers::ALT, Key::ArrowRight, Do::Forward)]
            {
                if hit(modifiers, key) {
                    self.act(what);
                }
            }
        }

        if !typing && hit(command, Key::Z) {
            self.undo();
        }
        // The list answers to the arrows even while the search field has the cursor.
        let searching = typing && self.view().page == Page::Search;
        let focused = ctx.memory(|m| m.focused()).is_some();
        if let Some(source) = self.source().filter(|_| searching || !focused) {
            let mut last = self.lists.get(&source).map_or(0, |l| l.slots.len()).saturating_sub(1);
            // Pages with a few songs among other things.
            if match &self.view().page {
                Page::Search => self.tab.is_none(),
                page => matches!(page, Page::List(Source::Artist(_), _)),
            } {
                last = last.min(self.tops.max(1) - 1);
            }
            // There the songs are part of groups.
            let days = source == Source::Recent;
            if days {
                last = self.lines.len().saturating_sub(1);
            }
            let columns = self.columns;
            let selected = self.view().selected;
            let mut target = None;
            let row = selected.unwrap_or(0);
            // Before the arrows on their own, which don't care about Alt.
            if let Some(list) = self.editable(&source).filter(|_| !typing && !focused && selected.is_some()) {
                for (key, to) in [(Key::ArrowUp, row.checked_sub(1)), (Key::ArrowDown, Some(row + 1))] {
                    if hit(Modifiers::ALT, key)
                        && let Some(to) = to.filter(|to| *to <= last)
                    {
                        self.run(ctx, vec![Act::Shift(list.clone(), row, to)]);
                        self.reveal = true;
                    }
                }
                if hit(Modifiers::NONE, Key::Delete) {
                    self.run(ctx, vec![Act::TakeOut(list, row)]);
                }
            }
            for (key, to) in [
                (Key::ArrowDown, selected.map_or(0, |s| s + columns)),
                (Key::ArrowUp, if row >= columns { row - columns } else { row }),
                (Key::PageDown, row + 10.max(columns * 3)),
                (Key::PageUp, row.saturating_sub(10.max(columns * 3))),
            ] {
                if hit(Modifiers::NONE, key) {
                    target = Some(to);
                }
            }
            // Among cards these move sideways. In a list of songs they seek.
            if !typing && columns > 1 && selected.is_some() {
                for (key, to) in [(Key::ArrowRight, row + 1), (Key::ArrowLeft, row.saturating_sub(1))] {
                    if hit(Modifiers::NONE, key) {
                        target = Some(to);
                    }
                }
            }
            if !typing && hit(Modifiers::NONE, Key::Home) {
                target = Some(0);
            }
            if !typing && hit(Modifiers::NONE, Key::End) {
                target = Some(last);
            }
            if let Some(target) = target {
                let at = self.at;
                self.views[at].selected = Some(target.min(last));
                self.reveal = true;
            }
            // Enter in the search field takes the first result.
            if (searching || selected.is_some()) && hit(Modifiers::NONE, Key::Enter) {
                if searching && !self.settled() {
                    self.hasty = true;
                } else if days {
                    match self.lines.get(row).cloned() {
                        Some(days::Line::Group(name)) => self.run(ctx, vec![Act::Unfold(name)]),
                        Some(days::Line::Song(source, index)) => self.play(&source, index),
                        None => {}
                    }
                } else {
                    self.play(&source, row);
                }
            }
            if !typing && !focused {
                let (source, at) = match selected.and_then(|row| self.lines.get(row)).filter(|_| days) {
                    Some(days::Line::Song(source, index)) => (source, Some(*index)),
                    _ => (&source, selected.filter(|_| !days)),
                };
                let chosen = match self.lists.get(source).and_then(|l| l.slots.get(at?)) {
                    Some(Some(Item::Track(t))) if t.playable => Some(t.uri.clone()),
                    _ => None,
                };
                if hit(Modifiers::NONE, Key::Q)
                    && let Some(uri) = chosen
                {
                    self.run(ctx, vec![Act::Enqueue(uri)]);
                }
            }
        }
        if typing {
            return;
        }
        if !focused && self.view().page == Page::Lyrics {
            self.lyric_keys(ctx);
        }
        if hit(Modifiers::NONE, Key::Slash) {
            self.focus_search = true;
        }
        if hit(Modifiers::NONE, Key::K) && (self.now.track.is_some() || self.view().page == Page::Lyrics) {
            self.run(ctx, vec![Act::Lyrics]);
        }
        if hit(Modifiers::NONE, Key::N) {
            self.run(ctx, vec![Act::NowPlaying]);
        }
        if hit(Modifiers::NONE, Key::P) {
            self.run(ctx, vec![Act::Mini(true)]);
        }
        if hit(Modifiers::NONE, Key::Backspace) {
            self.act(Do::Back);
        }
        self.song_keys(ctx);
    }

    fn volume_keys(&mut self, ctx: &egui::Context) {
        for (key, step) in [(Key::ArrowUp, 5i16), (Key::ArrowDown, -5)] {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, key))
                && let Some(volume) = self.now.volume
            {
                self.act(Do::Volume((i16::from(volume) + step).clamp(0, 100) as u8));
            }
        }
    }

    fn skip_keys(&mut self, ctx: &egui::Context) {
        for (key, what) in [(Key::ArrowRight, Do::Next), (Key::ArrowLeft, Do::Previous)] {
            if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, key)) {
                self.act(what);
            }
        }
    }

    /// A control with the focus keeps the space bar and the arrows. Letters mean the same everywhere.
    fn song_keys(&mut self, ctx: &egui::Context) {
        let hit = |modifiers, key| ctx.input_mut(|i| i.consume_key(modifiers, key));
        let focused = ctx.memory(|m| m.focused()).is_some();
        if !focused && hit(Modifiers::NONE, Key::Space) {
            self.act(Do::Toggle);
        }
        for (key, what) in [(Key::S, Do::Shuffle), (Key::R, Do::Repeat), (Key::M, Do::Mute)] {
            if hit(Modifiers::NONE, key) {
                self.act(what);
            }
        }
        if let Some(track) = self.now.track.clone() {
            let position = self.now.position();
            if !focused && hit(Modifiers::NONE, Key::ArrowRight) {
                self.act(Do::Seek((position + 5000).min(track.ms.saturating_sub(500))));
            }
            if !focused && hit(Modifiers::NONE, Key::ArrowLeft) {
                self.act(Do::Seek(position.saturating_sub(5000)));
            }
            if hit(Modifiers::NONE, Key::L) {
                self.act(Do::Save);
            }
        }
    }

    /// Whether the results on screen belong to what is in the search field.
    pub(crate) fn settled(&self) -> bool {
        *self.shown == *self.query.trim()
    }

    /// Searches once typing pauses, so that a word is one request and not five.
    fn search(&mut self, ctx: &egui::Context) {
        let Some(typed) = self.typed else { return };
        let left = TYPING_PAUSE.saturating_sub(typed.elapsed());
        if !left.is_zero() {
            return ctx.request_repaint_after(left);
        }
        self.typed = None;
        // Every search brings four lists.
        let shown = self.shown.clone();
        self.lists.retain(|source, _| !matches!(source, Source::Search(query, _) if *query != shown));
        let query: Text = self.query.trim().into();
        if query.is_empty() {
            self.shown = query;
            return;
        }
        let source = Source::Search(query.clone(), self.kind());
        if self.lists.get(&source).is_some_and(|l| l.total.is_some()) {
            self.shown = query;
        } else {
            self.lists.remove(&source);
            self.want(&source, 0..1);
        }
    }

    pub(crate) fn typed(&mut self, now: bool) {
        let at = self.at;
        self.views[at].selected = None;
        self.hasty = false;
        self.typed = Some(if now { Instant::now() - TYPING_PAUSE } else { Instant::now() });
    }

    pub fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.covers.trim();
        self.wheel.turn(&ctx);
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Q)) {
            self.quit = true;
        }
        if self.hidden || !matches!(self.stage, Stage::Open) {
            // The first page that is seen afterwards just stands there.
            self.motion = Default::default();
        }
        if self.outgrown() {
            self.resize(&ctx, false);
        }
        self.tint(ui);
        match self.stage {
            Stage::Resuming => self.blank(ui),
            Stage::Welcome { .. } => self.welcome(ui),
            Stage::Open if self.mini.on => {
                self.search(&ctx);
                self.start_waiting();
                if !self.mini.lines() {
                    self.follow = Default::default();
                }
                let mut acts = Vec::new();
                self.mini_keys(&ctx, &mut acts);
                self.small(ui, &mut acts);
                self.run(&ctx, acts);
            }
            Stage::Open => {
                // A question takes the keys.
                if self.edits.ask.is_none() {
                    self.keys(&ctx);
                }
                self.search(&ctx);
                self.start_waiting();
                self.catch_up();
                if self.focus_search && self.large() {
                    self.open(Page::Search);
                }
                if self.view().page != Page::Lyrics {
                    // Lyrics always open at the line that is being sung.
                    self.follow = Default::default();
                }
                let mut acts = Vec::new();
                self.columns = 1;
                self.divide(ui, &mut acts);
                self.run(&ctx, acts);
                self.dialog(ui);
            }
        }
        self.show_toast(&ctx);
        if let Some(due) = self.due {
            match due.checked_duration_since(Instant::now()) {
                Some(left) => ctx.request_repaint_after(left + Duration::from_millis(5)),
                None => self.due = None,
            }
        }
        // The clock moves once a second. In between only the bars beside what plays move.
        if self.now.playing && self.dragging.is_none() {
            ctx.request_repaint_after(Duration::from_millis(1000 - self.now.position() % 1000 + 5));
        }
    }

    /// Draws every part of the window, in the order in which the Tab key goes through them.
    fn divide(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let p = theme::palette(ui);
        let q = theme::on(p, p.side);
        let window = ui.max_rect();
        let column = player::column(window.size());
        let (library, player) = match column {
            Some(width) => window.split_left_right_at_x(window.right() - width),
            None => window.split_top_bottom_at_y(window.bottom() - bar::HEIGHT),
        };
        self.middle = library.center().x;
        if column.is_some() && self.large() {
            self.motion.follow(ui, self.at, &self.views[self.at].page, true);
            region(ui, "player", player, q.side, |ui| self.player(ui, acts, q));
            region(ui, "cover", library, q.side, |ui| self.large_cover(ui, acts, q));
            return self.motion.veil(ui, Step::Cover, library, q.side);
        }
        let (top, main) = library.split_top_bottom_at_y(library.top() + if column.is_some() { 72.0 } else { 56.0 });
        region(ui, "top", top, p.back, |ui| self.top(ui, acts, p));
        // Not before, as the search field opens its page while it is drawn.
        self.motion.follow(ui, self.at, &self.views[self.at].page, column.is_some());
        match column {
            Some(_) => region(ui, "player", player, q.side, |ui| self.player(ui, acts, q)),
            None => region(ui, "bar", player, q.side, |ui| self.bar(ui, acts, q)),
        }
        region(ui, "main", main, p.back, |ui| {
            let coming = egui::UiBuilder::new().max_rect(main.translate(self.motion.shift(ui)));
            ui.scope_builder(coming, |ui| self.main(ui, acts, p));
        });
        self.motion.veil(ui, Step::Page, main, p.back);
        self.motion.veil(ui, Step::Cover, library, p.back);
    }

    fn start_waiting(&mut self) {
        let Some((source, since)) = self.starting.clone() else { return };
        let here = self.lists.get(&source).is_some_and(|l| l.total.is_some());
        if here || since.elapsed() > TOAST {
            self.starting = None;
        }
        if here {
            let first = self.lists.get(&source).map_or(0, List::first_playable);
            self.play(&source, first);
        }
    }

    /// Enter was pressed while the results were still on their way.
    fn catch_up(&mut self) {
        if self.view().page != Page::Search {
            self.hasty = false;
        }
        if self.hasty
            && self.settled()
            && let Some(source) = self.source()
        {
            self.hasty = false;
            self.play(&source, 0);
        }
    }

    fn blank(&self, ui: &mut Ui) {
        egui::CentralPanel::default().show(ui, |_| {});
    }

    fn show_toast(&mut self, ctx: &egui::Context) {
        let Some((text, since)) = &self.toast else { return };
        let left = TOAST.saturating_sub(since.elapsed());
        if left.is_zero() {
            self.toast = None;
            return;
        }
        let dark = ctx.global_style().visuals.dark_mode;
        let (fill, ink) =
            if dark { (theme::LIGHT.chosen, theme::LIGHT.text) } else { (theme::DARK.back, theme::DARK.text) };
        egui::Area::new(egui::Id::unique("toast"))
            .pivot(egui::Align2::CENTER_BOTTOM)
            .fixed_pos(egui::pos2(self.middle, ctx.content_rect().bottom() - if self.mini.on { 12.0 } else { 104.0 }))
            .order(egui::Order::Tooltip)
            .interactable(false)
            .show(ctx, |ui| {
                ui.set_max_width(460f32.min(ctx.content_rect().width() - 24.0));
                egui::Frame::NONE.fill(fill).corner_radius(8).inner_margin(egui::Margin::symmetric(14, 9)).show(
                    ui,
                    |ui| {
                        ui.colored_label(ink, text);
                    },
                );
            });
        ctx.request_repaint_after(left);
    }
}

/// A part of the window with a colour of its own. Nothing in it is drawn or clicked outside of it.
fn region(ui: &mut Ui, name: &str, rect: egui::Rect, fill: Color32, add: impl FnOnce(&mut Ui)) {
    ui.painter().rect_filled(rect, 0.0, fill);
    ui.scope_builder(egui::UiBuilder::new().id_salt(name).max_rect(rect), |ui| {
        ui.set_clip_rect(rect.intersect(ui.clip_rect()));
        ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
        add(ui);
    });
}

/// A random number below `end`.
fn below(end: usize) -> usize {
    let mut bytes = [0; 8];
    let _ = getrandom::fill(&mut bytes);
    (u64::from_le_bytes(bytes) % end.max(1) as u64) as usize
}

/// The page of an album, artist or playlist.
pub(crate) fn shelf_page(shelf: &Shelf) -> Page {
    Page::List(cards::source_of(shelf), (shelf.kind != Kind::Liked).then(|| shelf.clone()))
}

/// The colour behind cover art that hasn't arrived.
pub(crate) fn hollow(p: theme::Palette) -> Color32 {
    p.chosen
}

#[cfg(test)]
mod tests;
