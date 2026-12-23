//! What the window does when Spotify is slow, refuses, or answers with less than expected.

use super::{Act, App, Cover, Page, Part, SETTLE, Stage, TOP_SONGS};
use crate::api::{Chunk, Source, Tab};
use crate::config::{Config, Paths};
use crate::engine::{Engine, Msg};
use crate::mock::{Mock, Request};
use crate::model::{Item, Track};
use crate::net::Net;
use crate::secret::{Secret, Vault};
use crate::soloist::Status;
use crate::theme;
use eframe::egui::{self, Event, Key, Modifiers, MouseWheelUnit, Pos2, RawInput, Rect, pos2, vec2};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::{Duration, Instant};

type Answer = Option<(u16, Vec<(String, String)>, Vec<u8>)>;

struct Window {
    app: App,
    ctx: egui::Context,
    mock: Mock,
    root: PathBuf,
    started: Instant,
}

impl Window {
    fn open(name: &str, script: impl FnMut(&Request) -> Answer + Send + 'static) -> Self {
        let root = std::env::temp_dir().join(format!("hush-ui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let paths = Paths::under(&root);
        let vault = Vault::file_only(paths.config.clone());
        paths.save(&Config { client_id: "0".repeat(32), ..Config::default() }).unwrap();
        vault.save(&Secret::new("refresh-1".into())).unwrap();
        let mock = Mock::start(vec![], Duration::ZERO);
        mock.script(script);
        let ctx = egui::Context::default();
        let mut app = App::new(Engine::new(Net::mock(mock.port), vault, paths.clone(), || {}), paths);
        app.setup(&ctx);
        app.open(Page::List(Source::Liked, None));
        Self { app, ctx, mock, root, started: Instant::now() }
    }

    fn frame(&mut self, events: Vec<Event>) {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1080.0, 720.0))),
            time: Some(self.started.elapsed().as_secs_f64()),
            events,
            ..Default::default()
        };
        self.app.receive(&self.ctx);
        let app = &mut self.app;
        self.ctx.run_ui(input, |ui| app.ui(ui)).textures_delta.clear();
    }

    /// Draws at about 200 frames a second.
    fn run(&mut self, time: Duration) {
        let end = Instant::now() + time;
        while Instant::now() < end {
            self.frame(vec![]);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn until(&mut self, what: &str, done: impl Fn(&App) -> bool) {
        let end = Instant::now() + Duration::from_secs(30);
        while !done(&self.app) {
            assert!(Instant::now() < end, "never happened: {what}");
            self.frame(vec![]);
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn scroll(&mut self, by: f32) {
        self.frame(vec![Event::PointerMoved(pos2(700.0, 400.0))]);
        self.frame(vec![Event::MouseWheel {
            unit: MouseWheelUnit::Point,
            delta: vec2(0.0, -by),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
            source: egui::MouseWheelSource::Wheel,
        }]);
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
    }

    fn click(&mut self, x: f32, y: f32) {
        let pos = pos2(x, y);
        self.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
            let button = egui::PointerButton::Primary;
            self.frame(vec![Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE }]);
        }
    }

    fn selected(&self) -> Option<usize> {
        self.app.view().selected
    }

    fn asked(&self, part: &str) -> usize {
        self.mock.seen().iter().filter(|r| r.path.contains(part)).count()
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn ok(body: Value) -> Answer {
    Some((200, vec![], body.to_string().into_bytes()))
}

fn number(path: &str, name: &str) -> usize {
    let (_, rest) = path.split_once(name).unwrap();
    rest.split('&').next().unwrap().parse().unwrap()
}

fn loaded(app: &App, source: &Source, rows: std::ops::Range<usize>) -> bool {
    app.lists.get(source).is_some_and(|l| l.slots.len() >= rows.end && l.slots[rows].iter().all(Option::is_some))
}

#[test]
fn playlists_come_back_by_themselves_after_an_error() {
    let mut left = 2;
    let mut window = Window::open("back", move |r| {
        let fail = r.path.contains("me/playlists") && left > 0;
        left -= usize::from(fail);
        fail.then(|| (503, vec![], b"{}".to_vec()))
    });
    window.until("the playlists load", |a| loaded(a, &Source::Playlists, 0..5));
}

#[test]
fn a_page_that_fails_is_not_asked_for_over_and_over() {
    let mut window = Window::open("storm", |r| {
        (r.path.contains("me/tracks") && !r.path.contains("offset=0"))
            .then(|| (400, vec![], br#"{"error":{"status":400,"message":"no"}}"#.to_vec()))
    });
    window.until("the first songs", |a| loaded(a, &Source::Liked, 0..50));
    window.scroll(2600.0);
    window.run(Duration::from_millis(900));
    let tries = window.asked("me/tracks") - 1;
    assert!((1..=3).contains(&tries), "{tries} requests in under a second");
}

#[test]
fn holes_in_a_list_do_not_look_like_loading_forever() {
    let mut window = Window::open("holes", |r| {
        let item = |i: usize| json!({ "id": format!("p{i}"), "name": format!("List {i}"), "owner": {}, "items": {} });
        r.path
            .contains("me/playlists")
            .then(|| ok(json!({ "total": 4, "items": [item(0), null, item(2), item(3)] })))
            .flatten()
    });
    window.until("all four rows", |a| loaded(a, &Source::Playlists, 0..4));
}

#[test]
fn shorter_pages_than_asked_for_still_fill_the_list() {
    let mut window = Window::open("short", |r| {
        if !r.path.contains("me/tracks") {
            return None;
        }
        let offset = number(&r.path, "offset=");
        let song = |i: usize| json!({ "track": { "id": format!("t{i}"), "uri": format!("spotify:track:t{i}"), "name": "Song" } });
        ok(json!({ "total": 200, "items": (offset..(offset + 20).min(200)).map(song).collect::<Vec<_>>() }))
    });
    window.until("the rows on screen", |a| loaded(a, &Source::Liked, 0..50));
}

#[test]
fn a_search_that_fails_says_so() {
    let mut window = Window::open("search", |r| {
        r.path.contains("/search").then(|| (400, vec![], br#"{"error":{"status":400,"message":"no"}}"#.to_vec()))
    });
    window.until("the library", |a| loaded(a, &Source::Liked, 0..20));
    window.app.open(Page::Search);
    window.app.query = "harbour".into();
    window.app.typed(true);
    window.until("the search is on screen with its error", |a| {
        a.source() == Some(Source::Search("harbour".into(), Tab::Songs))
            && a.lists.get(&a.source().unwrap()).is_some_and(|l| l.failed.is_some())
    });
}

#[test]
fn a_fast_scroll_loads_where_it_stops_and_skips_what_flew_by() {
    let mut window = Window::open("skip", |r| {
        if r.path.contains("me/tracks") {
            std::thread::sleep(Duration::from_millis(120));
        }
        None
    });
    window.until("the first songs", |a| loaded(a, &Source::Liked, 0..50));
    for _ in 0..60 {
        window.scroll(600.0);
    }
    window.run(Duration::from_millis(1200));
    let asked = window.asked("me/tracks");
    assert!(asked <= 14, "{asked} pages for one screen of songs");
}

#[test]
fn a_cover_that_fails_once_is_fetched_again() {
    let picture = crate::mock::covers().swap_remove(0);
    let mut broken = true;
    let mut window = Window::open("cover", move |r| {
        r.path.contains("i.scdn.co").then(|| match std::mem::take(&mut broken) {
            true => (503, vec![], vec![]),
            false => (200, vec![], picture.clone()),
        })
    });
    window.until("the library", |a| loaded(a, &Source::Albums, 0..1) || a.lists.contains_key(&Source::Liked));
    window.app.open(Page::List(Source::Albums, None));
    window.until("the first cover fails", |a| a.covers.known.values().any(|c| matches!(c, Cover::Later(_))));
    window.until("every cover is there", |a| {
        a.covers.known.len() > 5 && a.covers.known.values().all(|c| matches!(c, Cover::Ready(..)))
    });
}

#[test]
fn the_soloist_folder_can_be_clicked() {
    let mut window = Window::open("folder", |_| None);
    window.app.config.local_playback = true;
    window.app.player = Status::NotFound;
    window.app.part = Part::Computer;
    let mut found = 0;
    for y in (120..400).step_by(6) {
        let at = pos2(330.0, y as f32);
        let button = |pressed| Event::PointerButton {
            pos: at,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        for event in [Event::PointerMoved(at), button(true), button(false)] {
            let input = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1080.0, 720.0))),
                events: vec![event],
                ..Default::default()
            };
            let (app, mut acts) = (&mut window.app, vec![]);
            window
                .ctx
                .run_ui(input, |ui| {
                    let p = theme::palette(ui);
                    app.settings(ui, &mut acts, p);
                })
                .textures_delta
                .clear();
            found += acts.iter().filter(|a| matches!(a, Act::SoloistFolder)).count();
        }
    }
    assert!((1..=5).contains(&found), "{found} clicks opened the folder");
}

#[test]
fn the_home_page_needs_only_the_library() {
    let mut window = Window::open("home", |_| None);
    window.app.open(Page::Home);
    window.until("albums and playlists", |a| loaded(a, &Source::Albums, 0..20) && loaded(a, &Source::Playlists, 0..18));
    window.run(Duration::from_millis(100));
    let known = ["me/playlists", "me/albums", "me/tracks", "me/player", "me/library/contains", "api/token", "/image/"];
    for request in window.mock.seen() {
        assert!(known.iter().any(|part| request.path.contains(part)), "asked for {}", request.path);
    }
}

#[test]
fn arrows_move_between_cards_in_both_directions() {
    let mut window = Window::open("cards", |_| None);
    window.app.open(Page::List(Source::Albums, None));
    window.until("the albums", |a| loaded(a, &Source::Albums, 0..20) && a.columns > 1);
    let columns = window.app.columns;
    window.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(window.selected(), Some(0));
    window.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(window.selected(), Some(columns));
    window.press(Key::ArrowRight, Modifiers::NONE);
    assert_eq!(window.selected(), Some(columns + 1));
    window.press(Key::ArrowUp, Modifiers::NONE);
    window.press(Key::ArrowLeft, Modifiers::NONE);
    window.press(Key::ArrowUp, Modifiers::NONE);
    assert_eq!(window.selected(), Some(0));
    assert_eq!(window.asked("player/seek"), 0, "the arrows moved the song instead");
    window.press(Key::Enter, Modifiers::NONE);
    assert!(matches!(&window.app.view().page, Page::List(Source::Album(_), Some(_))));
}

#[test]
fn the_queue_follows_the_song_and_is_checked_afterwards() {
    let mut window = Window::open("queue", |_| None);
    window.app.roomy = true;
    window.app.open(Page::List(Source::Queue, None));
    window.until("the queue", |a| loaded(a, &Source::Queue, 0..20) && a.now.track.is_some());
    window.run(SETTLE + Duration::from_millis(100));
    let asked = window.asked("player/queue");
    let first = |a: &App| match a.lists[&Source::Queue].slots.first() {
        Some(Some(Item::Track(track))) => track.clone(),
        _ => panic!("no queue"),
    };
    let next = first(&window.app);
    let mut now = window.app.now.clone();
    now.track = Some(next.clone());
    window.app.hear(now);
    assert_ne!(first(&window.app).uri, next.uri, "the song that plays is still next");
    window.run(Duration::from_millis(200));
    assert_eq!(window.asked("player/queue"), asked, "asked before Spotify knows");
    window.run(SETTLE);
    assert!(window.asked("player/queue") > asked, "never checked");
}

#[test]
fn covers_that_were_given_up_are_asked_for_again() {
    let picture = crate::mock::covers().swap_remove(0);
    let mut window = Window::open("many", move |r| {
        r.path.contains("/image/").then(|| {
            std::thread::sleep(Duration::from_millis(3));
            (200, vec![], picture.clone())
        })
    });
    let urls: Vec<crate::model::Text> =
        (0..200).map(|i| format!("https://i.scdn.co/image/{i}x64").as_str().into()).collect();
    for url in &urls {
        window.app.covers.get(&window.app.engine, url);
    }
    let known = urls.iter().filter(|u| window.app.covers.known.contains_key(*u)).count();
    assert!(known < 100, "{known} covers are waiting");
    let end = Instant::now() + Duration::from_secs(10);
    while !matches!(window.app.covers.known.get(&urls[0]), Some(Cover::Ready(..))) {
        assert!(Instant::now() < end, "the first cover never came");
        window.app.covers.get(&window.app.engine, &urls[0]);
        window.run(Duration::from_millis(10));
    }
}

#[test]
fn a_search_shows_every_kind_and_enter_plays_the_best_song() {
    let mut window = Window::open("all", |_| None);
    window.until("the library", |a| loaded(a, &Source::Liked, 0..20));
    window.app.open(Page::Search);
    window.app.query = "harbour".into();
    window.app.typed(true);
    window.until("results", |a| loaded(a, &Source::Search("harbour".into(), Tab::Artists), 0..3));
    window.run(Duration::from_millis(50));
    assert_eq!(window.asked("/search"), 1);
    for _ in 0..TOP_SONGS + 3 {
        window.press(Key::ArrowDown, Modifiers::NONE);
    }
    assert_eq!(window.selected(), Some(TOP_SONGS - 1), "chose a song that isn't on screen");
    window.press(Key::Enter, Modifiers::NONE);
    window.until("the song starts", |a| a.now.track.is_some());
    window.run(Duration::from_millis(100));
    assert_eq!(window.asked("me/player/play"), 1);
}

#[test]
fn the_big_button_starts_a_list_and_then_pauses_it() {
    let mut window = Window::open("button", |_| None);
    window.until("the playlists", |a| loaded(a, &Source::Playlists, 0..5) && a.now.track.is_some());
    let Some(Item::Shelf(shelf)) = window.app.lists[&Source::Playlists].slots[0].clone() else { panic!() };
    window.app.open(super::shelf_page(&shelf));
    let source = Source::Playlist(shelf.id.clone());
    window.until("its songs", |a| loaded(a, &source, 0..20));
    let mut acts = 0;
    // Somewhere below the cover, at the left edge.
    for y in (200..330).step_by(10) {
        window.click(252.0 + 47.0, y as f32);
        window.run(Duration::from_millis(30));
        if window.asked("me/player/play") > 0 {
            acts = y;
            break;
        }
    }
    assert!(acts > 0, "no button");
    assert_eq!(window.app.now.context.as_deref(), Some(&*shelf.uri()));
    assert!(window.app.now.playing);
    window.click(252.0 + 47.0, acts as f32);
    window.run(Duration::from_millis(50));
    assert_eq!((window.asked("me/player/play"), window.asked("me/player/pause")), (1, 1));
}

#[test]
fn mute_remembers_how_loud_it_was() {
    let mut window = Window::open("mute", |_| None);
    window.until("the player", |a| a.now.volume.is_some());
    let before = window.app.now.volume;
    window.press(Key::M, Modifiers::NONE);
    assert_eq!(window.app.now.volume, Some(0));
    window.press(Key::M, Modifiers::NONE);
    assert_eq!(window.app.now.volume, before);
}

#[test]
fn a_blocked_connection_is_not_blamed_on_the_key() {
    let words = |code, key| super::pages::refusal(code, key).0;
    assert!(words("session_http_transport_error", Some(false)).contains("couldn't reach Spotify"));
    assert!(words("session_access_denied", Some(true)).contains("refused"));
    assert!(words("session_access_denied", Some(false)).contains("isn't a Soloist key"));
    assert!(words("", None).contains("refused"));
}

#[test]
fn rows_from_last_time_never_replace_newer_ones() {
    let mut window = Window::open("old", |_| None);
    window.until("songs", |app| loaded(app, &Source::Liked, 0..20));
    let new = window.app.lists[&Source::Liked].slots[0].clone();
    let old = |source: Source| Chunk {
        source,
        offset: 0,
        total: 2,
        items: vec![Item::Track(Track::missing()); 2],
        old: true,
    };
    window.app.fill(old(Source::Liked));
    let list = &window.app.lists[&Source::Liked];
    assert!(list.slots[0] == new && list.total == Some(1284));

    // Where nothing is yet they are shown, and the list is still asked for.
    let album = Source::Album("later".into());
    window.app.fill(old(album.clone()));
    assert!(loaded(&window.app, &album, 0..2));
    window.app.want(&album, 0..1);
    window.until("the album", |app| app.lists[&album].total != Some(2));
}

#[test]
fn coming_back_after_a_while_looks_for_changes() {
    let mut window = Window::open("back", |_| None);
    window.until("playlists", |app| loaded(app, &Source::Playlists, 0..1));
    let asked = |w: &Window| w.mock.seen().iter().filter(|r| r.path.contains("me/playlists")).count();
    let before = asked(&window);
    window.app.back();
    window.run(Duration::from_millis(100));
    assert_eq!(asked(&window), before, "just loaded");
    window.app.lists.get_mut(&Source::Playlists).unwrap().since -= Duration::from_secs(3600);
    window.app.back();
    assert!(loaded(&window.app, &Source::Playlists, 0..1), "the old rows stay until then");
    window.run(Duration::from_millis(200));
    assert!(asked(&window) > before);
}

/// With lyrics on the screen, of a song that is at 83 seconds.
fn singing(name: &str) -> Window {
    let mut window = Window::open(name, |_| None);
    window.until("a song", |a| a.now.track.is_some());
    window.press(Key::K, Modifiers::NONE);
    window.app.allow_lyrics();
    window.until("its lyrics", |a| a.words.as_ref().is_some_and(|w| w.found.is_some()));
    window.run(Duration::from_millis(30));
    window
}

#[test]
fn no_song_is_looked_up_before_it_was_allowed_or_while_lyrics_are_closed() {
    let mut window = Window::open("consent", |_| None);
    window.until("a song", |a| a.now.track.is_some());
    window.press(Key::K, Modifiers::NONE);
    assert_eq!(window.app.view().page, Page::Lyrics);
    window.run(Duration::from_millis(100));
    assert_eq!(window.asked("lrclib"), 0);
    window.press(Key::K, Modifiers::NONE);
    assert_eq!(window.app.view().page, Page::List(Source::Liked, None));
    window.app.allow_lyrics();
    window.run(Duration::from_millis(100));
    assert_eq!(window.asked("lrclib"), 0);
    // Looked up once, and remembered when the page is opened again.
    window.press(Key::K, Modifiers::NONE);
    window.until("its lyrics", |a| a.words.as_ref().is_some_and(|w| w.found.is_some()));
    window.app.words = None;
    window.run(Duration::from_millis(100));
    assert!(window.app.words.as_ref().is_some_and(|w| w.found.is_some()));
    assert_eq!(window.asked("lrclib"), 1);
}

#[test]
fn lyrics_follow_the_song_until_they_are_scrolled() {
    let mut window = singing("follow");
    window.run(Duration::from_millis(400));
    assert!(window.app.follow.on);
    let before = window.app.follow.offset;
    assert!(before > 0.0);
    window.app.now.move_to(120_000);
    window.run(Duration::from_millis(400));
    let there = window.app.follow.offset;
    assert!(there > before + 100.0, "{before} {there}");
    window.scroll(-300.0);
    window.run(Duration::from_millis(400));
    assert!(!window.app.follow.on);
    let left = window.app.follow.offset;
    assert!((there - left - 300.0).abs() < 2.0, "{there} {left}");
    // The song goes on, and the page stays.
    window.app.now.move_to(140_000);
    window.run(Duration::from_millis(300));
    assert_eq!(window.app.follow.offset, left);
}

#[test]
fn a_line_of_the_lyrics_starts_the_song_there() {
    let mut window = singing("line");
    let before = window.app.now.position();
    window.press(Key::ArrowDown, Modifiers::NONE);
    let after = window.app.now.position();
    assert!(after > before && after - before <= 8000, "{before} {after}");
    window.press(Key::ArrowUp, Modifiers::NONE);
    assert!(window.app.now.position() < after);
    window.run(Duration::from_millis(400));
    window.scroll(-200.0);
    window.run(Duration::from_millis(300));
    let before = window.app.now.position();
    window.click(400.0, 300.0);
    window.run(Duration::from_millis(30));
    assert!(window.app.now.position() < before && window.app.follow.on);
}

#[test]
fn lyrics_that_fail_wait_for_a_click() {
    let mut window = Window::open("nolyrics", |r| r.path.contains("lrclib").then(|| (500, vec![], vec![])));
    window.until("a song", |a| a.now.track.is_some());
    window.app.allow_lyrics();
    window.press(Key::K, Modifiers::NONE);
    window.until("the failure", |a| a.words.as_ref().is_some_and(|w| matches!(w.found, Some(Err(_)))));
    let asked = window.asked("lrclib");
    window.run(Duration::from_millis(300));
    assert_eq!(window.asked("lrclib"), asked);
    window.app.run(&window.ctx.clone(), vec![Act::Words]);
    window.run(Duration::from_millis(100));
    assert!(window.asked("lrclib") > asked);
}

#[test]
fn a_focused_slider_takes_the_arrows_and_letters_still_work() {
    let mut window = Window::open("slider", |_| None);
    window.until("the player", |a| a.now.volume.is_some() && a.now.track.is_some());
    let volume = window.app.now.volume.unwrap();
    window.ctx.memory_mut(|m| m.request_focus(egui::Id::unique("volume")));
    window.run(Duration::from_millis(30));
    let position = window.app.now.position();
    window.press(Key::ArrowLeft, Modifiers::NONE);
    window.press(Key::ArrowLeft, Modifiers::NONE);
    assert_eq!(window.app.now.volume, Some(volume - 10));
    assert!(window.app.now.position() >= position);
    window.press(Key::M, Modifiers::NONE);
    assert_eq!(window.app.now.volume, Some(0));
}

#[test]
fn signing_out_asks_first() {
    let mut window = Window::open("leave", |_| None);
    window.until("a song", |a| a.now.track.is_some());
    window.app.open(Page::Settings);
    window.app.part = Part::Privacy;
    let mut y = 170;
    while !window.app.leaving {
        assert!(y < 500, "no button");
        window.click(252.0 + 40.0, y as f32);
        y += 10;
    }
    assert!(matches!(window.app.stage, Stage::Open));
    // Going elsewhere takes the question back.
    window.app.open(Page::Home);
    window.app.open(Page::Settings);
    assert!(!window.app.leaving);
}

#[test]
fn lyrics_open_at_the_line_that_is_sung() {
    let mut window = singing("reopen");
    window.run(Duration::from_millis(400));
    window.scroll(-300.0);
    window.run(Duration::from_millis(300));
    assert!(!window.app.follow.on);
    // Closed after scrolling away, and opened again much later in the song.
    window.press(Key::K, Modifiers::NONE);
    window.app.now.move_to(150_000);
    window.scroll(200.0);
    window.press(Key::K, Modifiers::NONE);
    let there = window.app.follow.offset;
    window.run(Duration::from_millis(300));
    assert!(window.app.follow.on);
    assert!((window.app.follow.offset - there).abs() < 60.0, "{there} {}", window.app.follow.offset);
    window.app.now.move_to(83_000);
    window.run(Duration::from_millis(400));
    assert!(there > window.app.follow.offset + 300.0);
}

#[test]
fn covers_that_failed_do_not_push_out_the_good_ones() {
    let picture = crate::mock::covers().swap_remove(0);
    let mut window = Window::open("push", move |r| r.path.contains("/image/").then(|| (200, vec![], picture.clone())));
    let ctx = window.ctx.clone();
    for i in 0..200 {
        let url = format!("https://i.scdn.co/image/gone{i}").as_str().into();
        window.app.take(&ctx, Msg::PictureFailed(url, true));
    }
    window.app.open(Page::List(Source::Albums, None));
    window.until("albums", |a| loaded(a, &Source::Albums, 0..20));
    window.run(Duration::from_millis(600));
    let asked = window.asked("/image/");
    window.run(Duration::from_millis(400));
    assert_eq!(window.asked("/image/"), asked);
    assert!(window.app.covers.known.values().any(|c| matches!(c, Cover::Ready(..))));
}

#[test]
fn an_early_enter_waits_for_the_new_results() {
    let mut window = Window::open("early", |r| {
        let word = ["first", "second"].into_iter().find(|w| r.path.contains(&format!("q={w}")))?;
        if word == "second" {
            std::thread::sleep(Duration::from_millis(400));
        }
        let song = json!({ "uri": format!("spotify:track:{word}"), "name": word, "duration_ms": 1000 });
        ok(json!({ "tracks": { "total": 1, "items": [song] } }))
    });
    window.until("the library", |a| loaded(a, &Source::Liked, 0..20));
    window.press(Key::K, Modifiers::COMMAND);
    window.frame(vec![]);
    window.app.query = "first".into();
    window.app.typed(true);
    window.until("first", |a| loaded(a, &Source::Search("first".into(), Tab::Songs), 0..1));
    window.app.query = "second".into();
    window.app.typed(false);
    window.run(Duration::from_millis(250));
    window.press(Key::Enter, Modifiers::NONE);
    window.run(Duration::from_millis(700));
    let sent: Vec<_> = window.mock.seen().into_iter().filter(|r| r.path.contains("me/player/play")).collect();
    assert_eq!(sent.len(), 1);
    assert!(sent[0].body.contains("spotify:track:second"), "{}", sent[0].body);
}

#[test]
fn the_end_of_a_session_is_explained() {
    let refuse = |r: &Request| r.path.contains("api/token").then(|| (400, vec![], b"{}".to_vec()));
    let mut window = Window::open("ended", refuse);
    window.app.open(Page::Home);
    window.until("signed out", |a| matches!(a.stage, Stage::Welcome { .. }));
    window.run(Duration::from_millis(300));
    assert!(matches!(&window.app.stage, Stage::Welcome { trouble: Some(_), .. }));
}

#[test]
fn the_next_account_never_sees_lists_of_the_last_one() {
    let mut second = false;
    let mut window = Window::open("account", move |r| {
        second |= r.path.contains("api/token") && r.body.contains("refresh-B");
        if !r.path.contains("me/playlists") {
            return None;
        }
        if !second {
            std::thread::sleep(Duration::from_millis(300));
        }
        let name = if second { "list of B" } else { "list of A" };
        ok(json!({ "total": 1, "items": [{ "id": "one", "name": name }] }))
    });
    let end = Instant::now() + Duration::from_secs(5);
    while window.asked("me/playlists") == 0 {
        assert!(Instant::now() < end);
        window.frame(vec![]);
        std::thread::sleep(Duration::from_millis(5));
    }
    window.app.sign_out();
    window.run(Duration::from_millis(500));
    let vault = Vault::file_only(window.root.join("config"));
    vault.save(&Secret::new("refresh-B".into())).unwrap();
    window.app.engine.resume(&"0".repeat(32), false);
    window.until("the list", |a| loaded(a, &Source::Playlists, 0..1));
    let Some(Some(Item::Shelf(shelf))) = window.app.lists[&Source::Playlists].slots.first() else { panic!() };
    assert_eq!(&*shelf.name, "list of B");
}

/// Answers with as many liked songs. The first can be one that Spotify doesn't play.
fn liked(count: usize, first: bool) -> impl FnMut(&Request) -> Answer + Send + 'static {
    move |r| {
        let song = |i| json!({ "uri": format!("spotify:track:t{i}"), "name": "S", "is_playable": i > 0 || first });
        let items: Vec<_> = (0..count).map(|i| json!({ "track": song(i) })).collect();
        r.path.contains("me/tracks").then(|| ok(json!({ "total": count, "items": items }))).flatten()
    }
}

fn started(window: &Window) -> Vec<Value> {
    let sent = window.mock.seen().into_iter().filter(|r| r.path.contains("me/player/play"));
    sent.map(|r| serde_json::from_str(&r.body).unwrap()).collect()
}

#[test]
fn a_list_starts_with_the_first_song_that_can_play() {
    let mut window = Window::open("first", liked(30, false));
    window.until("songs", |a| loaded(a, &Source::Liked, 0..30));
    window.app.play_all(&Source::Liked, None);
    window.run(Duration::from_millis(300));
    assert_eq!(started(&window)[0]["uris"][0], "spotify:track:t1");
}

#[test]
fn shuffling_liked_songs_hands_over_all_of_them() {
    let mut window = Window::open("mixed", liked(30, true));
    window.until("songs", |a| loaded(a, &Source::Liked, 0..30));
    for _ in 0..3 {
        window.app.play_shuffled(&Source::Liked);
        window.run(Duration::from_millis(60));
    }
    window.run(Duration::from_millis(400));
    let sent = started(&window);
    assert_eq!(sent.len(), 3);
    for body in &sent {
        let mut songs: Vec<_> = body["uris"].as_array().unwrap().iter().map(|u| u.as_str().unwrap()).collect();
        songs.sort_unstable();
        songs.dedup();
        assert_eq!(songs.len(), 30);
    }
    assert!(sent[0] != sent[1] || sent[1] != sent[2]);
}

#[test]
fn shuffling_a_long_list_also_plays_songs_that_were_not_loaded() {
    let mut window = Window::open("long", |_| None);
    window.until("songs", |a| loaded(a, &Source::Liked, 0..50));
    let here = window.app.lists[&Source::Liked].slots.iter().flatten().count();
    assert!(here < 1284);
    window.app.play_shuffled(&Source::Liked);
    window.run(Duration::from_millis(500));
    // The page at the end is a short one.
    assert!((84..=100).contains(&started(&window)[0]["uris"].as_array().unwrap().len()));
}

#[test]
fn an_old_row_is_started_by_its_name_and_a_new_one_by_its_place() {
    let mut window = Window::open("place", |r| (r.path.contains("items")).then(|| (503, vec![], b"{}".to_vec())));
    window.until("a song", |a| a.now.track.is_some());
    let source = Source::Playlist("p".into());
    let song = |i: usize| {
        let track = window.app.now.track.clone().unwrap();
        Item::Track(Track { uri: format!("spotify:track:x{i}").as_str().into(), ..track })
    };
    let items: Vec<_> = (0..3).map(song).collect();
    for old in [true, false] {
        window.app.fill(Chunk { source: source.clone(), offset: 0, total: 3, items: items.clone(), old });
        window.app.play(&source, 2);
        window.run(Duration::from_millis(200));
    }
    let sent = started(&window);
    assert_eq!(sent[0]["offset"], json!({ "uri": "spotify:track:x2" }));
    assert_eq!(sent[1]["offset"], json!({ "position": 2 }));
}

#[test]
fn a_song_in_the_queue_is_skipped_to() {
    let mut window = Window::open("skip", |_| None);
    window.app.open(Page::List(Source::Queue, None));
    window.until("the queue", |a| loaded(a, &Source::Queue, 0..5));
    let Some(Item::Track(track)) = window.app.lists[&Source::Queue].slots[2].clone() else { panic!() };
    window.app.play(&Source::Queue, 2);
    assert_eq!(window.app.now.track.as_ref().map(|t| &t.uri), Some(&track.uri));
    window.run(Duration::from_millis(300));
    assert_eq!((window.asked("me/player/next"), window.asked("me/player/play")), (3, 0));
}

#[test]
fn the_last_of_quick_changes_to_a_heart_wins() {
    let mut window = Window::open("heart", |r| {
        if r.path.contains("me/library") && r.method != "GET" {
            std::thread::sleep(Duration::from_millis(60));
        }
        None
    });
    window.until("a song", |a| a.now.track.is_some());
    window.run(Duration::from_millis(100));
    let uri = window.app.now.track.clone().unwrap().uri;
    let ctx = window.ctx.clone();
    for saved in [true, false, true, false] {
        window.app.run(&ctx, vec![Act::Save(uri.clone(), saved)]);
        window.run(Duration::from_millis(10));
    }
    window.run(Duration::from_millis(400));
    assert_eq!(window.app.saved.get(&uri), Some(&false));
    let last = window.mock.seen().into_iter().rfind(|r| r.method != "GET" && !r.path.contains("api/token"));
    assert_eq!(last.unwrap().method, "DELETE");
}
