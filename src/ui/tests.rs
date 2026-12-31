//! What the window does when Spotify is slow, refuses, or answers with less than expected.

use super::{Act, App, Cover, Do, PLAYED, Page, Part, SETTLE, Stage, Step, TOP_SONGS};
use crate::api::{Chunk, Release, Source, Tab};
use crate::config::{Config, Paths};
use crate::engine::{Engine, Msg};
use crate::mock::{Mock, Request};
use crate::model::{Item, Kind, Track};
use crate::net::{Error, Net};
use crate::secret::{Secret, Vault};
use crate::soloist::Status;
use crate::theme;
use eframe::egui::{self, Event, Key, Modifiers, MouseWheelUnit, Pos2, RawInput, Rect, pos2, vec2};
use serde_json::{Value, json};
use std::io::Write;
use std::path::PathBuf;
use std::time::{Duration, Instant};

type Answer = Option<(u16, Vec<(String, String)>, Vec<u8>)>;

struct Window {
    app: App,
    ctx: egui::Context,
    mock: Mock,
    root: PathBuf,
    started: Instant,
    size: egui::Vec2,
    /// The time that the next frame gets, while a test sets it.
    clock: Option<f64>,
    /// What the pointer looks like after the last frame.
    cursor: egui::CursorIcon,
    /// What the last frame asked of the window.
    orders: Vec<egui::ViewportCommand>,
    /// What the system says about the window.
    info: egui::ViewportInfo,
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
        Self {
            app,
            ctx,
            mock,
            root,
            started: Instant::now(),
            size: vec2(1080.0, 720.0),
            clock: None,
            cursor: Default::default(),
            orders: vec![],
            info: Default::default(),
        }
    }

    /// Tells how long the window then rests if nothing happens.
    fn frame(&mut self, events: Vec<Event>) -> Duration {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.clock.unwrap_or_else(|| self.started.elapsed().as_secs_f64())),
            events,
            ..Default::default()
        };
        input.viewports.insert(egui::ViewportId::ROOT, self.info.clone());
        self.app.receive(&self.ctx);
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| app.ui(ui));
        self.orders.append(&mut output.viewport_output.get_mut(&egui::ViewportId::ROOT).unwrap().commands);
        output.textures_delta.clear();
        self.cursor = output.platform_output.cursor_icon;
        output.viewport_output[&egui::ViewportId::ROOT].repaint_delay
    }

    /// Stops the clock, some seconds later than it was.
    fn after(&mut self, seconds: f64) {
        self.clock = Some(self.clock.unwrap_or_else(|| self.started.elapsed().as_secs_f64()) + seconds);
    }

    /// Where something is on screen.
    fn place(&mut self, id: impl std::hash::Hash + std::fmt::Debug) -> Rect {
        // egui may still answer with the frame before the last one.
        self.frame(vec![]);
        self.ctx.read_response(egui::Id::unique(id)).expect("not on screen").rect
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
        // The lyrics are above the controls, everything else is on the left.
        let at = if self.app.view().page == Page::Lyrics { pos2(900.0, 250.0) } else { pos2(400.0, 400.0) };
        self.frame(vec![Event::PointerMoved(at)]);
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
        self.click_with(egui::PointerButton::Primary, x, y);
    }

    fn click_with(&mut self, button: egui::PointerButton, x: f32, y: f32) {
        let pos = pos2(x, y);
        self.frame(vec![Event::PointerMoved(pos)]);
        for pressed in [true, false] {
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
    window.app.open(Page::Home);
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
fn what_can_be_clicked_has_the_hand() {
    use egui::CursorIcon::{Default, PointingHand, Text};
    let mut window = Window::open("hand", |_| None);
    let over = |window: &mut Window, at: Pos2| {
        window.frame(vec![Event::PointerMoved(at)]);
        window.frame(vec![]);
        window.cursor
    };
    window.until("the first songs", |a| loaded(a, &Source::Liked, 0..50));
    assert_eq!(over(&mut window, pos2(400.0, 400.0)), PointingHand, "a song");
    window.app.open(Page::Home);
    window.until("the tiles", |a| loaded(a, &Source::Playlists, 0..5) && a.lists.contains_key(&Source::Recent));
    window.run(Duration::from_millis(300));
    let home = window.place("home");
    let settings = window.place("settings");
    let tile = window.place(("tile", 0));
    assert_eq!(over(&mut window, home.center()), PointingHand, "the mark");
    assert_eq!(over(&mut window, settings.center()), PointingHand, "an icon");
    assert_eq!(over(&mut window, tile.center()), PointingHand, "a tile");
    assert_eq!(over(&mut window, pos2(tile.left() - 12.0, tile.center().y)), Default, "nothing");
    assert_eq!(over(&mut window, pos2(300.0, home.center().y)), Text, "the search field");
    window.click_with(egui::PointerButton::Secondary, tile.center().x, tile.center().y);
    window.run(Duration::from_millis(100));
    assert_eq!(over(&mut window, tile.center() + vec2(30.0, 18.0)), PointingHand, "a menu");
}

/// Does to the pretend window what was asked for, as the system would.
fn obey(window: &mut Window) {
    use egui::ViewportCommand::{InnerSize, Maximized, OuterPosition};
    window.frame(vec![]);
    let mut at = window.info.outer_rect.unwrap().min;
    for order in std::mem::take(&mut window.orders) {
        match order {
            InnerSize(size) => window.size = size,
            OuterPosition(to) => at = to,
            Maximized(on) => window.info.maximized = Some(on),
            _ => {}
        }
    }
    let rect = Rect::from_min_size(at, window.size);
    (window.info.outer_rect, window.info.inner_rect) = (Some(rect), Some(rect));
    window.frame(vec![]);
}

/// Waits until the lyrics or the cover are gone, and then for the window.
fn folded(window: &mut Window) {
    assert!(window.app.mini.closing);
    assert!(!window.orders.iter().any(|o| matches!(o, egui::ViewportCommand::InnerSize(_))), "too early");
    window.until("it folds up", |a| !a.mini.closing);
    obey(window);
}

#[test]
fn the_cover_of_the_small_window_grows_out_of_the_little_one_and_back() {
    let mut window = Window::open("mini-cover", |_| None);
    let large = Rect::from_min_size(pos2(100.0, 60.0), vec2(1080.0, 720.0));
    (window.info.outer_rect, window.info.inner_rect) = (Some(large), Some(large));
    window.until("something plays", |a| a.now.track.is_some());
    window.press(Key::P, Modifiers::NONE);
    obey(&mut window);
    let little = window.place("poster");
    assert_eq!(little.size(), vec2(68.0, 68.0));
    let width = |window: &mut Window| window.place("poster").width();
    let click = |window: &mut Window| {
        let pos = window.place("poster").center();
        for pressed in [true, false] {
            let button = egui::PointerButton::Primary;
            let press = Event::PointerButton { pos, button, pressed, modifiers: Modifiers::NONE };
            window.frame(vec![Event::PointerMoved(pos), press]);
        }
    };
    let resized = |window: &Window| window.orders.iter().any(|o| matches!(o, egui::ViewportCommand::InnerSize(_)));
    click(&mut window);
    obey(&mut window);
    assert_eq!(window.size, vec2(380.0, 484.0));
    let (mut last, mut between) = (68.0, 0);
    while last < 380.0 {
        let now = width(&mut window);
        assert!(now >= last, "from {last} to {now}");
        between += usize::from(now > 68.0 && now < 380.0);
        last = now;
    }
    assert!(between > 3, "{between}");

    // The window keeps its size until the cover is back.
    window.orders.clear();
    click(&mut window);
    while window.app.mini.closing {
        assert!(!resized(&window));
        let now = width(&mut window);
        assert!(now <= last, "from {last} to {now}");
        last = now;
    }
    obey(&mut window);
    assert_eq!((window.size, window.place("poster")), (vec2(380.0, 104.0), little));

    // A second click on the way back turns it around, without a jump.
    click(&mut window);
    obey(&mut window);
    window.run(Duration::from_millis(500));
    click(&mut window);
    window.frame(vec![]);
    let then = width(&mut window);
    assert!(window.app.mini.closing && then > 68.0 && then < 380.0, "{then}");
    click(&mut window);
    assert!(!window.app.mini.closing && width(&mut window) > 100.0);
    window.run(Duration::from_millis(500));
    assert_eq!(width(&mut window), 380.0);
}

#[test]
fn the_controls_of_the_small_window_are_there_while_the_pointer_is() {
    let mut window = Window::open("mini-idle", |_| None);
    let large = Rect::from_min_size(pos2(100.0, 60.0), vec2(1080.0, 720.0));
    (window.info.outer_rect, window.info.inner_rect) = (Some(large), Some(large));
    window.until("something plays", |a| a.now.track.is_some());
    window.press(Key::P, Modifiers::NONE);
    obey(&mut window);
    window.frame(vec![Event::PointerGone]);
    assert_eq!(window.app.mini.show.awake, 1.0, "at first they can be seen");
    window.until("they go", |a| a.mini.show.awake == 0.0);
    window.frame(vec![Event::PointerMoved(pos2(300.0, 30.0))]);
    window.until("they come back", |a| a.mini.show.awake == 1.0);
    window.run(Duration::from_millis(600));
    assert_eq!(window.app.mini.show.awake, 1.0, "they stay under a pointer that rests");

    // A click works right away, also before they can be seen.
    window.frame(vec![Event::PointerGone]);
    window.until("they go again", |a| a.mini.show.awake == 0.0);
    let next = window.place(("mini", "Next")).center();
    window.click(next.x, next.y);
    window.until("the next song", |a| a.now.track.as_ref().is_some_and(|t| t.uri.ends_with("track5")));

    // And the keyboard finds them.
    window.frame(vec![Event::PointerGone]);
    window.until("they go once more", |a| a.mini.show.awake == 0.0);
    window.press(Key::Tab, Modifiers::NONE);
    window.until("they come for the keyboard", |a| a.mini.show.awake == 1.0);
}

#[test]
fn a_new_cover_pushes_the_old_one_out_of_the_small_window() {
    let pictures = crate::mock::covers();
    let mut turn = 0;
    let mut window = Window::open("mini-slide", move |r| {
        r.path.contains("i.scdn.co").then(|| {
            turn += 1;
            (200, vec![], pictures[turn % pictures.len()].clone())
        })
    });
    let large = Rect::from_min_size(pos2(100.0, 60.0), vec2(1080.0, 720.0));
    (window.info.outer_rect, window.info.inner_rect) = (Some(large), Some(large));
    window.until("something plays", |a| a.now.track.is_some());
    window.press(Key::P, Modifiers::NONE);
    obey(&mut window);
    window.run(Duration::from_millis(500));
    let side = window.app.mini.show.side;
    assert!(window.app.mini.show.before.is_none(), "the first cover just stands there");
    // The next song has the same cover, the one after that another one.
    window.press(Key::ArrowRight, Modifiers::COMMAND);
    window.until("the next song", |a| a.now.track.as_ref().is_some_and(|t| t.uri.ends_with("track5")));
    window.run(Duration::from_millis(100));
    assert!(window.app.mini.show.before.is_none(), "the same cover stays");
    window.press(Key::ArrowRight, Modifiers::COMMAND);
    window.until("the old one goes", |a| a.mini.show.before.is_some());
    assert!(!window.app.mini.show.back);
    window.until("it is gone", |a| a.mini.show.before.is_none());
    window.run(Duration::from_millis(300));
    assert_ne!(window.app.mini.show.side, side, "the background follows");
    window.press(Key::ArrowLeft, Modifiers::COMMAND);
    window.until("it comes back", |a| a.mini.show.before.is_some());
    assert!(window.app.mini.show.back, "from the other side");

    // And then nothing is drawn all the time.
    window.frame(vec![Event::PointerGone]);
    window.run(Duration::from_millis(2500));
    let rest = window.frame(vec![]);
    assert!(rest >= Duration::from_millis(100), "{rest:?}");
}

#[test]
fn the_small_window_comes_and_goes_and_shows_lyrics() {
    use egui::viewport::WindowLevel::{AlwaysOnTop, Normal};
    let mut window = Window::open("mini", |_| None);
    let large = Rect::from_min_size(pos2(100.0, 60.0), vec2(1080.0, 720.0));
    (window.info.outer_rect, window.info.inner_rect) = (Some(large), Some(large));
    window.info.monitor_size = Some(vec2(1920.0, 1080.0));
    window.until("something plays", |a| a.now.track.is_some());
    window.app.allow_lyrics();

    window.press(Key::P, Modifiers::NONE);
    assert!(window.orders.contains(&egui::ViewportCommand::WindowLevel(AlwaysOnTop)));
    assert!(window.orders.contains(&egui::ViewportCommand::Decorations(false)));
    obey(&mut window);
    assert_eq!(window.size, vec2(380.0, 104.0));
    let corner = window.info.outer_rect.unwrap().max;
    assert_eq!(corner, large.max - vec2(20.0, 20.0));

    // The arrows and Enter don't reach the list that nobody sees.
    let chosen = window.selected();
    window.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(window.selected(), chosen);

    // Too low on the screen for lyrics below the song, so they go above it. The button that shows
    // them stays under the pointer.
    let play = |window: &mut Window| {
        let at = window.place("toggle").center();
        window.info.outer_rect.unwrap().min + at.to_vec2()
    };
    let before = play(&mut window);
    window.press(Key::K, Modifiers::NONE);
    obey(&mut window);
    assert_eq!((window.size, window.info.outer_rect.unwrap().max), (vec2(380.0, 380.0), corner));
    assert_eq!(play(&mut window), before);
    window.until("the lyrics", |a| a.words.as_ref().is_some_and(|w| w.found.is_some()));
    window.run(Duration::from_millis(100));
    let line = |i: usize| window.ctx.read_response(egui::Id::unique(("lyric", i))).is_some();
    assert!((0..100).any(line), "no line on screen");
    window.until("all of it is out", |a| a.mini.out == 1.0);
    window.press(Key::K, Modifiers::NONE);
    folded(&mut window);
    assert_eq!((window.size.y, window.info.outer_rect.unwrap().max), (104.0, corner));

    // Moved to the top of the screen, it grows down, and still the song stays where it was.
    let moved = Rect::from_min_size(pos2(700.0, 10.0), window.size);
    (window.info.outer_rect, window.info.inner_rect) = (Some(moved), Some(moved));
    window.frame(vec![]);
    let before = play(&mut window);
    window.press(Key::K, Modifiers::NONE);
    obey(&mut window);
    assert_eq!(window.info.outer_rect.unwrap(), Rect::from_min_size(moved.min, vec2(380.0, 380.0)));
    assert_eq!(play(&mut window), before);
    window.until("all of it is out", |a| a.mini.out == 1.0);
    window.press(Key::K, Modifiers::NONE);
    folded(&mut window);
    assert_eq!((window.info.outer_rect.unwrap(), play(&mut window)), (moved, before));
    // On a second screen above the first one there is no room below, wherever that one ends.
    window.app.mini.screen = Some(Rect::from_min_size(pos2(0.0, -1000.0), vec2(1920.0, 1160.0)));
    window.press(Key::K, Modifiers::NONE);
    obey(&mut window);
    assert_eq!((window.info.outer_rect.unwrap().max, play(&mut window)), (moved.max, before));
    window.until("all of it is out", |a| a.mini.out == 1.0);
    window.press(Key::K, Modifiers::NONE);
    folded(&mut window);
    window.app.mini.screen = None;
    window.press(Key::K, Modifiers::NONE);
    obey(&mut window);

    // Its background moves it, its edge resizes it.
    window.orders.clear();
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let ground = pos2(300.0, 290.0);
    window.frame(vec![Event::PointerMoved(ground)]);
    window.frame(vec![button(ground, true)]);
    window.frame(vec![Event::PointerMoved(ground + vec2(20.0, 0.0))]);
    window.frame(vec![button(ground, false)]);
    assert!(window.orders.contains(&egui::ViewportCommand::StartDrag), "{:?}", window.orders);
    window.orders.clear();
    let side = pos2(379.0, 200.0);
    window.frame(vec![Event::PointerMoved(side)]);
    window.frame(vec![button(side, true)]);
    window.frame(vec![Event::PointerMoved(side + vec2(20.0, 0.0))]);
    window.frame(vec![button(side, false)]);
    assert!(window.orders.contains(&egui::ViewportCommand::BeginResize(egui::viewport::ResizeDirection::East)));
    assert!(!window.orders.contains(&egui::ViewportCommand::StartDrag));

    window.orders.clear();
    window.press(Key::Escape, Modifiers::NONE);
    assert!(window.orders.contains(&egui::ViewportCommand::WindowLevel(Normal)));
    obey(&mut window);
    assert_eq!(window.info.outer_rect.unwrap(), large);
}

#[test]
fn a_full_screen_window_comes_back_full() {
    let mut window = Window::open("mini-full", |_| None);
    let full = Rect::from_min_size(pos2(-8.0, -8.0), vec2(1936.0, 1056.0));
    (window.info.outer_rect, window.info.inner_rect) = (Some(full), Some(full));
    window.info.maximized = Some(true);
    window.size = full.size();
    window.until("something plays", |a| a.now.track.is_some());
    window.press(Key::P, Modifiers::NONE);
    obey(&mut window);
    assert_eq!((window.size.x, window.info.maximized), (380.0, Some(false)));
    // Only the large window has room to choose a device.
    window.app.pick_device = true;
    window.frame(vec![]);
    obey(&mut window);
    assert_eq!((window.size, window.info.maximized), (vec2(1280.0, 800.0), Some(true)));
}

#[test]
fn an_update_is_looked_for_only_when_asked_and_then_offered() {
    let mut window = Window::open("update", |r| {
        let to = "https://github.com/nonvegan/hush/releases/tag/v9.1.0";
        r.path.starts_with("github.com").then(|| (302, vec![("Location".into(), to.into())], vec![]))
    });
    window.size.y = 1400.0;
    window.app.open(Page::Settings);
    window.run(Duration::from_millis(100));
    assert!(!window.app.config.updates, "off until somebody turns it on");
    assert_eq!(window.app.updater.state(), crate::update::State::Unasked);
    let button = window.place("update").center();
    for pressed in [true, false] {
        let press = Event::PointerButton {
            pos: button,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        window.frame(vec![Event::PointerMoved(button), press]);
    }
    let found = |a: &App| matches!(a.updater.state(), crate::update::State::Found(new) if new.to_string() == "9.1.0");
    window.until("the new version", found);
    window.place("update");
}

#[test]
fn a_step_of_the_wheel_moves_a_list_or_the_volume() {
    let mut window = Window::open("wheel", |_| None);
    window.app.open(Page::List(Source::Liked, None));
    window.until("the songs", |a| loaded(a, &Source::Liked, 0..20));
    window.until("something plays", |a| a.now.volume.is_some());
    let turn = |window: &mut Window, at: Pos2, by: f32| {
        window.frame(vec![Event::PointerMoved(at)]);
        window.frame(vec![Event::MouseWheel {
            unit: MouseWheelUnit::Line,
            delta: vec2(0.0, by),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
            source: egui::MouseWheelSource::Unknown,
        }]);
        window.run(Duration::from_millis(500));
    };
    let song = |window: &mut Window| window.place(("row", 5usize)).top();
    let before = song(&mut window);
    turn(&mut window, pos2(400.0, 500.0), -1.0);
    assert!((before - song(&mut window) - 100.0).abs() < 1.0, "{before} {}", song(&mut window));
    turn(&mut window, pos2(400.0, 500.0), 1.0);
    assert!((before - song(&mut window)).abs() < 1.0);

    let slider = window.place("volume").center();
    let volume = window.app.now.volume.unwrap();
    turn(&mut window, slider, -1.0);
    assert_eq!(window.app.now.volume, Some(volume - 5));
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
    window.until("a song", |a| a.now.track.is_some());
    window.app.config.local_playback = true;
    window.app.player = Status::NotFound;
    window.app.part = Part::Playback;
    // Only draws the page, because carrying it out would open the folder.
    let draw = |window: &mut Window, event: Event| {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1080.0, 1400.0))),
            events: vec![event],
            ..Default::default()
        };
        let (app, mut acts) = (&mut window.app, vec![]);
        let page = |ui: &mut egui::Ui| {
            let p = theme::palette(ui);
            app.settings(ui, &mut acts, p);
        };
        window.ctx.run_ui(input, page).textures_delta.clear();
        acts.iter().filter(|a| matches!(a, Act::SoloistFolder)).count()
    };
    for _ in 0..2 {
        draw(&mut window, Event::PointerGone);
    }
    // Well below the switch, which also reacts right beside it and would turn all of this off.
    let switch = egui::Id::unique(("switch", "Play on this computer"));
    let below = window.ctx.read_response(switch).unwrap().rect.bottom() as i32;
    let mut found = 0;
    for y in (below + 12..below + 130).step_by(6) {
        let pos = pos2(360.0, y as f32);
        let button = |pressed| Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        for event in [Event::PointerMoved(pos), button(true), button(false)] {
            found += draw(&mut window, event);
        }
    }
    assert!((1..=5).contains(&found), "{found} clicks opened the folder");
}

#[test]
fn the_home_page_needs_only_the_library_and_what_was_played() {
    let mut window = Window::open("home", |_| None);
    window.app.open(Page::Home);
    window.until("albums and playlists", |a| loaded(a, &Source::Albums, 0..20) && loaded(a, &Source::Playlists, 0..18));
    window.run(Duration::from_millis(100));
    let known =
        ["me/following", "me/playlists", "me/albums", "me/tracks", "me/player", "me/top", "/playlists/", "/artists/"];
    let known =
        [&known[..], &["me/library/contains", "api/token", "/image/", "/oembed?url=spotify%3Aplaylist"]].concat();
    // Whose playlists these are, for the menus.
    let who = |r: &&Request| r.path.ends_with("v1/me");
    assert_eq!(window.mock.seen().iter().filter(who).count(), 1);
    for request in window.mock.seen().iter().filter(|r| !who(r)) {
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
    // Keys mean nothing before that.
    window.until("the session", |a| matches!(a.stage, Stage::Open));
    window.press(Key::N, Modifiers::NONE);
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
fn a_wide_window_shows_twice_as_many_songs_and_the_arrows_reach_them() {
    let mut window = Window::open("wide", |_| None);
    window.size = vec2(2200.0, 1240.0);
    window.app.open(Page::Search);
    window.app.query = "harbour".into();
    window.app.typed(true);
    window.until("results", |a| loaded(a, &Source::Search("harbour".into(), Tab::Artists), 0..3));
    window.run(Duration::from_millis(50));
    for _ in 0..2 * TOP_SONGS + 3 {
        window.press(Key::ArrowDown, Modifiers::NONE);
    }
    assert_eq!(window.selected(), Some(2 * TOP_SONGS - 1));
}

#[test]
fn the_playlists_on_the_home_page_begin_with_those_that_are_not_tiles() {
    let mut window = Window::open("order", |_| None);
    window.app.open(Page::Home);
    window.until("the tiles", |a| a.favourites().iter().all(Option::is_some));
    window.until("the playlists", |a| loaded(a, &Source::Playlists, 0..18));
    let tiles = window.app.favourites();
    let slots = &window.app.lists[&Source::Playlists].slots;
    let is_tile = |index: usize| match &slots[index] {
        Some(Item::Shelf(shelf)) => tiles.iter().flatten().any(|t| t.uri() == shelf.uri()),
        _ => panic!("no playlist"),
    };
    let all: Vec<_> = window.app.order(&Source::Playlists, slots.len()).into_iter().flatten().collect();
    assert_eq!(all.len(), slots.len(), "a playlist is missing");
    let first = all.iter().position(|i| is_tile(*i)).expect("some playlists are tiles");
    assert!(first > 0 && all[first..].iter().all(|i| is_tile(*i)));
}

#[test]
fn liked_songs_are_on_the_home_page_only_once() {
    let mut window = Window::open("one-heart", |_| None);
    window.app.open(Page::Home);
    window.until("the tiles", |a| a.favourites().iter().all(Option::is_some));
    window.until("what was played", |a| loaded(a, &Source::Recent, 0..8));
    window.until("the playlists", |a| loaded(a, &Source::Playlists, 0..18));
    let is_liked = |shelf: &crate::model::Shelf| shelf.kind == Kind::Liked;
    let slots = window.app.lists[&Source::Recent].slots.clone();
    let liked = slots.iter().position(|slot| matches!(slot, Some(Item::Shelf(s)) if is_liked(s))).unwrap();
    let row = window.app.order(&Source::Recent, 5);
    assert!(row.len() == 5 && !row.contains(&Some(liked)), "{row:?}");
    assert!(window.app.favourites().iter().flatten().any(is_liked), "they are a tile");
    assert!(!window.app.liked_among_playlists());

    // With eight others pinned they are no tile, and come first among the playlists.
    let others = window.app.lists[&Source::Playlists].slots.iter().flatten();
    let shelf = |item: &Item| if let Item::Shelf(shelf) = item { shelf.clone() } else { panic!("no playlist") };
    window.app.config.pinned = others.map(shelf).take(8).collect();
    assert!(window.app.liked_among_playlists());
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
        window.click(55.0, y as f32);
        window.run(Duration::from_millis(30));
        if window.asked("me/player/play") > 0 {
            acts = y;
            break;
        }
    }
    assert!(acts > 0, "no button");
    assert_eq!(window.app.now.context.as_deref(), Some(&*shelf.uri()));
    assert!(window.app.now.playing);
    window.click(55.0, acts as f32);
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
fn a_volume_that_only_the_device_can_change_stays_as_it_is() {
    let mut window = Window::open("fixed", |r| {
        (r.method == "GET" && r.path.ends_with("me/player")).then(|| {
            ok(json!({
                "device": { "id": "dev2", "name": "Phone", "type": "Smartphone", "is_active": true,
                    "volume_percent": 40, "supports_volume": false },
                "is_playing": true, "progress_ms": 1000,
            }))
        })?
    });
    window.until("the player", |a| a.now.volume == Some(40));
    let (slider, mute) = (window.place("volume"), window.place("mute").center());
    window.click(slider.right() - 8.0, slider.center().y);
    assert_eq!(window.app.now.volume, Some(40));
    window.click(mute.x, mute.y);
    window.press(Key::M, Modifiers::NONE);
    window.press(Key::ArrowUp, Modifiers::COMMAND);
    window.run(Duration::from_millis(100));
    assert_eq!(window.app.now.volume, Some(40));
    assert_eq!(window.asked("me/player/volume"), 0);
}

#[test]
fn a_blocked_connection_is_not_blamed_on_the_key() {
    let words = |code, key| super::settings::refusal(code, key).0;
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
    let mut window = Window::open("again", |_| None);
    window.app.open(Page::Home);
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
    window.click(850.0, 200.0);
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
    window.frame(vec![]);
    let button = window.place("sign out").center();
    window.click(button.x, button.y);
    assert!(window.app.leaving);
    // A second click at the same place takes it back.
    assert!(window.place("stay").contains(button));
    window.click(button.x, button.y);
    assert!(!window.app.leaving);
    window.frame(vec![]);
    window.click(button.x, button.y);
    assert!(window.app.leaving);
    assert!(matches!(window.app.stage, Stage::Open));
    // Going elsewhere takes the question back.
    window.app.open(Page::Home);
    window.app.open(Page::Settings);
    assert!(!window.app.leaving);
}

#[test]
fn the_settings_fit_and_their_switches_turn() {
    let mut window = Window::open("switches", |_| None);
    window.until("a song", |a| a.now.track.is_some());
    window.app.open(Page::Settings);
    window.app.config.local_playback = true;
    // Narrow, but with room for everything below each other.
    window.size = vec2(640.0, 2600.0);
    window.frame(vec![]);
    for (part, id) in [(Part::General, "sign out"), (Part::General, "update"), (Part::Help, "copy")] {
        window.app.part = part;
        window.frame(vec![]);
        assert!(window.place(id).right() < 620.0, "{id} is cut off");
    }
    window.app.part = Part::Playback;
    window.frame(vec![]);
    let lyrics = window.place(("switch", "Look up lyrics on LRCLIB"));
    for on in [true, false] {
        // Anywhere in its row.
        window.click(lyrics.left() + 30.0, lyrics.center().y);
        assert_eq!(window.app.config.lyrics, on);
        assert_eq!(window.app.paths.load().lyrics, on, "for the next start");
    }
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

#[test]
fn what_is_pinned_stays_with_the_account() {
    let who = std::sync::Arc::new(std::sync::Mutex::new("you"));
    let said = who.clone();
    let mut window = Window::open("pins-of", move |r| {
        r.path.ends_with("v1/me").then(|| ok(json!({ "id": *said.lock().unwrap() }))).flatten()
    });
    let mark = |id: &str| Some(crate::config::fingerprint(id));
    window.until("the playlists", |a| loaded(a, &Source::Playlists, 0..5) && a.edits.account.is_some());
    assert_eq!(window.app.paths.load().owner, mark("you"));
    let shelf = window.app.library_shelf("playlist0").unwrap();
    window.app.pin(shelf);
    window.app.query = "of the first one".into();
    let ctx = window.ctx.clone();
    let again = |window: &mut Window| {
        window.app.run(&ctx, vec![Act::Allow(true)]);
        window.until("the browser", |a| a.allowing.is_some());
        allow_in_browser(&window.app.allowing.clone().unwrap());
        window.until("the sign-in", |a| a.allowing.is_none() && a.edits.account.is_some());
    };
    again(&mut window);
    assert_eq!((window.app.config.pinned.len(), window.app.query.as_str()), (1, "of the first one"));

    *who.lock().unwrap() = "somebody";
    again(&mut window);
    assert!(window.app.config.pinned.is_empty() && window.app.query.is_empty());
    let stored = window.app.paths.load();
    assert!(stored.pinned.is_empty() && stored.owner == mark("somebody"));

    // Spotify doesn't say who it is, so it could be anybody.
    window.app.pin(crate::model::Shelf::missing());
    *who.lock().unwrap() = "";
    window.app.run(&window.ctx.clone(), vec![Act::Allow(true)]);
    window.until("the browser", |a| a.allowing.is_some());
    allow_in_browser(&window.app.allowing.clone().unwrap());
    window.until("the sign-in", |a| a.allowing.is_none());
    let stored = window.app.paths.load();
    assert!(window.app.config.pinned.is_empty() && stored.owner.is_none());
    *who.lock().unwrap() = "you";
    again(&mut window);

    window.app.sign_out();
    assert_eq!(window.app.paths.load().owner, None);
}

/// If Hush ended after the token was stored, but before the settings were.
#[test]
fn an_unexpected_account_does_not_keep_the_pins() {
    let mut window = Window::open("pins-late", |_| None);
    window.app.config.owner = Some(crate::config::fingerprint("somebody"));
    window.app.config.pinned = vec![crate::model::Shelf::missing()];
    let player = window.root.join("data/soloist");
    std::fs::create_dir_all(&player).unwrap();
    window.until("the account", |a| a.edits.account.is_some());
    assert!(window.app.paths.load().pinned.is_empty());
    assert_eq!(window.app.paths.load().owner, Some(crate::config::fingerprint("you")));
    window.until("the player is unpaired", |_| !player.exists());
}

#[test]
fn a_key_that_was_only_typed_goes_with_the_account() {
    let mut window = Window::open("typed-key", |_| None);
    window.app.key.push_str("spak_secret");
    window.app.sign_out();
    assert!(window.app.key.is_empty());
}

#[test]
fn the_settings_say_where_the_session_is() {
    use crate::secret::Place;
    let answer = |place| super::settings::whereabouts(place).1;
    assert_eq!(answer(Some(Place::Keychain)), "In the system keychain");
    assert_eq!(answer(Some(Place::PrivateFile)), "In a file only your user can read");
    assert_eq!(answer(None), "Not stored");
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

#[test]
fn the_song_opens_large_and_leads_back_to_where_it_was_opened() {
    let mut window = Window::open("large", |_| None);
    window.until("a song", |a| a.now.track.is_some());
    let library = Page::List(Source::Liked, None);
    // On the cover, at the top right.
    window.click(900.0, 200.0);
    window.frame(vec![]);
    assert_eq!(window.app.view().page, Page::Playing);
    window.press(Key::K, Modifiers::NONE);
    assert_eq!(window.app.view().page, Page::Lyrics);
    window.press(Key::N, Modifiers::NONE);
    assert_eq!(window.app.view().page, Page::Playing);
    // Now it is on the left.
    window.click(300.0, 300.0);
    window.frame(vec![]);
    assert_eq!(window.app.view().page, library);
    window.press(Key::N, Modifiers::NONE);
    window.press(Key::K, Modifiers::COMMAND);
    window.frame(vec![]);
    assert_eq!(window.app.view().page, Page::Search);
    window.press(Key::Escape, Modifiers::NONE);
    window.press(Key::ArrowLeft, Modifiers::ALT);
    window.press(Key::ArrowLeft, Modifiers::ALT);
    assert_eq!(window.app.view().page, library);
}

#[test]
fn the_keys_choose_a_song_that_comes_next() {
    let mut window = Window::open("next", |_| None);
    window.until("a song", |a| a.now.track.is_some());
    window.press(Key::N, Modifiers::NONE);
    window.until("the queue", |a| loaded(a, &Source::Queue, 0..5));
    let Some(Item::Track(third)) = window.app.lists[&Source::Queue].slots[2].clone() else { panic!() };
    for _ in 0..3 {
        window.press(Key::ArrowDown, Modifiers::NONE);
    }
    assert_eq!(window.selected(), Some(2));
    window.press(Key::Enter, Modifiers::NONE);
    assert_eq!(window.app.now.track.as_ref().map(|t| &t.uri), Some(&third.uri));
}

fn no_permission(r: &Request) -> Answer {
    let no = br#"{"error":{"status":401,"message":"Permissions missing"}}"#.to_vec();
    (r.path.contains("recently-played") || r.path.contains("me/top")).then_some((401, vec![], no))
}

#[test]
fn a_session_without_the_right_to_see_what_was_played_still_works_and_can_ask_for_it() {
    let mut window = Window::open("allow", no_permission);
    window.app.open(Page::Home);
    let missing = |a: &App| a.lists.get(&Source::Recent).and_then(|l| l.failed.clone()) == Some(Error::Permission);
    window.until("the refusal", missing);
    window.until("the library", |a| loaded(a, &Source::Playlists, 0..18));
    window.run(Duration::from_millis(200));
    // Not an end of the session, and nothing to ask for again and again.
    assert!(matches!(window.app.stage, Stage::Open));
    assert_eq!(window.asked("recently-played"), 1);
    assert!(window.app.toast.is_none());

    // The library stays open while the browser asks, and also when the answer is no.
    window.app.run(&window.ctx.clone(), vec![Act::Allow(true)]);
    window.until("the browser", |a| a.allowing.is_some());
    assert!(matches!(window.app.stage, Stage::Open));
    let link = window.app.allowing.clone().unwrap();
    assert!(link.contains("user-read-recently-played") && link.contains("user-top-read"));
    window.app.run(&window.ctx.clone(), vec![Act::Allow(false)]);
    window.run(Duration::from_millis(100));
    assert!(window.app.allowing.is_none() && matches!(window.app.stage, Stage::Open));

    // Allowed in the browser.
    window.mock.script(|_| None);
    window.app.run(&window.ctx.clone(), vec![Act::Allow(true)]);
    window.until("the browser", |a| a.allowing.is_some());
    let link = window.app.allowing.clone().unwrap();
    allow_in_browser(&link);
    window.until("what was played", |a| loaded(a, &Source::Recent, 0..5) && loaded(a, &Source::TopSongs, 0..5));
    assert!(window.app.allowing.is_none());
}

#[test]
fn a_new_song_brings_the_last_one_to_what_was_played() {
    let mut window = Window::open("replay", |_| None);
    window.app.open(Page::Home);
    window.until("what was played", |a| loaded(a, &Source::Recent, 0..5) && a.now.track.is_some());
    window.run(Duration::from_millis(300));
    let asked = window.asked("recently-played");
    assert_eq!(asked, 1);
    // One playlist can't be read. It isn't asked for each time.
    assert_eq!(window.asked("playlists/secret"), 1);
    let mut now = window.app.now.clone();
    now.track = Some(Track { uri: "spotify:track:other".into(), ..now.track.unwrap() });
    window.app.hear(now);
    window.run(Duration::from_millis(500));
    assert_eq!(window.asked("recently-played"), asked, "asked before Spotify knows");
    // The stand-in server still plays the song before, which starts the wait again.
    window.run(2 * PLAYED);
    assert!(window.asked("recently-played") > asked, "never asked again");
    assert_eq!(window.asked("playlists/secret"), 1);
}

#[test]
fn liked_songs_open_from_what_was_played() {
    let mut window = Window::open("liked-card", |_| None);
    window.app.open(Page::List(Source::Recent, None));
    window.until("what was played", |a| loaded(a, &Source::Recent, 0..5));
    let slots = &window.app.lists[&Source::Recent].slots;
    let at = slots.iter().position(|s| matches!(s, Some(Item::Shelf(s)) if s.kind == Kind::Liked)).unwrap();
    window.app.play(&Source::Recent, at);
    assert_eq!(window.app.view().page, Page::List(Source::Liked, None));
}

#[test]
fn what_was_played_opens_group_by_group() {
    let mut window = Window::open("days", |_| None);
    window.app.open(Page::List(Source::Recent, None));
    window.until("what was played", |a| loaded(a, &Source::Played, 0..50) && !a.lines.is_empty());
    window.until("the saved songs", |a| loaded(a, &Source::Liked, 0..50));
    window.frame(vec![]);
    let groups = window.app.lines.len();
    assert!(window.app.lines.iter().any(|l| matches!(l, super::days::Line::Group(_))));
    window.press(Key::ArrowDown, Modifiers::NONE);
    assert_eq!(window.selected(), Some(0));
    window.press(Key::Enter, Modifiers::NONE);
    window.frame(vec![]);
    let songs = window.app.lines.len() - groups;
    assert!(songs > 1 && window.app.lines[1..=songs].iter().all(|l| matches!(l, super::days::Line::Song(..))));
    // The songs below it are chosen and played like in any list.
    window.press(Key::ArrowDown, Modifiers::NONE);
    window.press(Key::ArrowDown, Modifiers::NONE);
    let super::days::Line::Song(source, index) = window.app.lines[2].clone() else { panic!() };
    let Some(Item::Track(song)) = window.app.lists[&source].slots[index].clone() else { panic!() };
    window.press(Key::Enter, Modifiers::NONE);
    assert_eq!(window.app.now.track.as_ref().map(|t| &t.uri), Some(&song.uri));
    // It stays open while newer songs arrive, and closes with a click.
    window.app.back();
    window.frame(vec![]);
    assert_eq!(window.app.lines.len(), groups + songs);
    window.click(500.0, 230.0);
    window.frame(vec![]);
    assert_eq!(window.app.lines.len(), groups);
    window.app.sign_out();
    assert!(window.app.lines.is_empty() && window.app.unfolded.is_empty());
}

#[test]
fn a_top_song_on_the_home_page_plays_with_one_click() {
    let mut window = Window::open("song-card", |_| None);
    window.size = vec2(1280.0, 800.0);
    window.app.open(Page::Home);
    window.until("the home page", |a| {
        loaded(a, &Source::TopSongs, 0..5) && loaded(a, &Source::Recent, 0..5) && loaded(a, &Source::Playlists, 0..18)
    });
    let song = |a: &App, at: usize| match &a.lists[&Source::TopSongs].slots[at] {
        Some(Item::Track(t)) => t.uri.clone(),
        _ => panic!("no song"),
    };
    // Far enough down that the second card is under the pointer.
    window.scroll(422.0);
    window.run(Duration::from_millis(400));
    window.click(260.0, 430.0);
    assert_eq!(window.app.now.track.as_ref().map(|t| t.uri.clone()), Some(song(&window.app, 1)));
    assert_eq!(window.app.view().page, Page::Home);
}

#[test]
fn the_tiles_are_what_is_played_most_and_playlists_until_that_is_known() {
    let names = |a: &App| a.favourites().iter().map(|s| s.as_ref().map(|s| s.name.to_string())).collect::<Vec<_>>();
    let mut window = Window::open("tiles-old", no_permission);
    window.app.open(Page::Home);
    assert_eq!(names(&window.app), vec![None; 8]);
    window.until("the tiles", |a| names(a).iter().all(Option::is_some));
    let tiles = names(&window.app);
    assert_eq!(tiles.len(), 8);
    assert_eq!(tiles[..2], ["Morning, slowly", "Deep work"].map(|s| Some(s.to_owned())));

    let mut window = Window::open("tiles", |_| None);
    window.app.open(Page::Home);
    window.until("the tiles", |a| names(a).iter().all(Option::is_some));
    let tiles = names(&window.app);
    assert_eq!(tiles.len(), 8);
    // Most of the last fifty songs are from there.
    assert_eq!(tiles[0].as_deref(), Some("Summer in Porto"));
    // An album that was played more than once is among them too.
    assert!(tiles.contains(&Some("Paper Orchard".into())), "{tiles:?}");
    // Each once.
    assert!(tiles.iter().all(|t| tiles.iter().filter(|other| *other == t).count() == 1));

    // What is pinned comes first, in that order, and stays for the next start.
    let pick = |a: &App, at: usize| a.favourites()[at].clone().unwrap();
    let (last, third) = (pick(&window.app, 7), pick(&window.app, 2));
    window.app.pin(last.clone());
    window.app.pin(third.clone());
    let now = names(&window.app);
    assert_eq!(now[..3], [&last, &third, &pick(&window.app, 2)].map(|s| Some(s.name.to_string())));
    assert_eq!((now.len(), now[2].as_deref()), (8, Some("Summer in Porto")));
    assert_eq!(window.app.paths.load().pinned, [last.clone(), third]);
    window.app.pin(last);
    assert_eq!(window.app.config.pinned.len(), 1);
    // The second tile, on its name.
    window.run(Duration::from_millis(50));
    window.click(500.0, 116.0);
    assert!(matches!(&window.app.view().page, Page::List(Source::Playlist(id), Some(_)) if &**id == "playlist16"));
    window.app.sign_out();
    assert!(window.app.paths.load().pinned.is_empty());
}

#[test]
fn a_pasted_link_finds_what_searching_cannot() {
    let mut window = Window::open("link", |_| None);
    for (link, tab, name) in [
        ("https://open.spotify.com/intl-de/playlist/secret?si=abc", Tab::Playlists, "Rainy Day Mix"),
        ("spotify:playlist:playlist16", Tab::Playlists, "Summer in Porto"),
        ("https://open.spotify.com/artist/artist7", Tab::Artists, "Saltworks"),
        ("https://open.spotify.com/album/album20", Tab::Albums, "Hollow Hours"),
    ] {
        window.app.query = link.into();
        window.app.open(Page::Search);
        window.app.typed(true);
        let source = Source::Search(link.into(), tab);
        window.until("the link", |a| loaded(a, &source, 0..1));
        let slots = &window.app.lists[&source].slots;
        assert!(matches!(&slots[..], [Some(Item::Shelf(shelf))] if &*shelf.name == name), "{link}: {slots:?}");
    }
    assert_eq!(window.asked("v1/search"), 0);
}

#[test]
fn an_artist_opened_from_a_song_gets_a_picture() {
    // Unlike the made-up library, Spotify gives songs only the names of their artists.
    let mut window = Window::open("portrait", |_| None);
    let song = Source::Liked;
    window.until("the songs", |a| loaded(a, &song, 0..1));
    let Some(Some(Item::Track(track))) = window.app.lists[&song].slots.first() else { panic!() };
    let page = super::bar::artist_page(&track.artists[0]);
    let id = track.artists[0].id.clone();
    let asked = format!("v1/artists/{id}");
    let pictured = |a: &App| matches!(&a.view().page, Page::List(_, Some(shelf)) if shelf.cover.is_some());

    window.app.open(page.clone());
    assert!(!pictured(&window.app));
    window.until("the picture", pictured);
    let alone = |w: &Window| w.mock.seen().iter().filter(|r| r.path.ends_with(&asked)).count();
    assert_eq!(alone(&window), 1);

    // The same page again is no new one, and what is known isn't asked for again.
    let views = window.app.views.len();
    window.app.open(page.clone());
    assert_eq!(window.app.views.len(), views);
    window.app.act(Do::Back);
    window.app.open(page);
    assert!(pictured(&window.app));
    window.run(Duration::from_millis(100));
    assert_eq!(alone(&window), 1);
}

fn mara() -> (crate::model::Named, Page) {
    let artist = crate::model::Named { name: "Mara Quill".into(), id: "artist0".into() };
    (artist.clone(), super::bar::artist_page(&artist))
}

#[test]
fn the_page_of_an_artist_has_their_songs_and_what_they_released() {
    let mut window = Window::open("artist", |_| None);
    window.size = vec2(1080.0, 1500.0);
    let (artist, page) = mara();
    window.app.open(page);
    let songs = Source::Artist(artist.clone());
    let made = |release| Source::Releases("artist0".into(), release);
    window.until("everything", |a| {
        a.lists.get(&songs).is_some_and(|l| l.total.is_some())
            && Release::ALL.iter().all(|r| a.lists.get(&made(*r)).is_some_and(|l| l.total.is_some()))
    });
    // The search also finds a song by somebody else.
    let list = &window.app.lists[&songs];
    assert_eq!(list.slots.len(), 9);
    let theirs = |t: &Track| t.artists.iter().any(|by| by.id == artist.id);
    assert!(list.slots.iter().all(|slot| matches!(slot, Some(Item::Track(t)) if theirs(t))));
    let total = |release| window.app.lists[&made(release)].total;
    assert_eq!(Release::ALL.map(total), [Some(30), Some(3), Some(27), Some(0), Some(14)]);

    // The keys stay among the songs that are shown.
    window.press(Key::End, Modifiers::NONE);
    assert_eq!(window.selected(), Some(TOP_SONGS - 1));
    let all = window.place(("all", "Songs")).center();
    window.click(all.x, all.y);
    window.frame(vec![]);
    window.press(Key::End, Modifiers::NONE);
    assert_eq!(window.selected(), Some(8));
    window.press(Key::Enter, Modifiers::NONE);
    window.until("the song", |a| a.now.track.as_ref().is_some_and(theirs));

    // Everything of their own is one part, which can be narrowed down.
    let forms: Vec<_> = window.app.lists[&made(Release::Own)].slots.iter().take(5).flatten().collect();
    let forms = forms
        .iter()
        .map(|i| if let Item::Shelf(s) = i { s.form.unwrap().label() } else { panic!() })
        .collect::<Vec<_>>();
    assert_eq!(forms, ["Album", "Album", "Album", "Single", "EP"]);
    let singles = window.place(("made", "Singles and EPs")).center();
    window.click(singles.x, singles.y);
    window.frame(vec![]);
    assert_eq!(window.app.view().made, Release::Singles);
    let all = window.place(("all", "Discography")).center();
    window.click(all.x, all.y);
    window.frame(vec![]);
    assert!(matches!(&window.app.view().page, Page::List(source, Some(_)) if *source == made(Release::Singles)));
    window.until("more singles", |a| loaded(a, &made(Release::Singles), 0..20));
    // The way back leads to the page as it was.
    window.app.act(Do::Back);
    assert!(window.app.view().all && window.app.view().made == Release::Singles);
}

/// The names of the artists that the user follows.
fn followed(app: &App) -> Vec<String> {
    let slots = app.lists.get(&Source::Following).map_or(&[][..], |l| &l.slots);
    slots.iter().flatten().map(|i| if let Item::Shelf(s) = i { s.name.to_string() } else { panic!() }).collect()
}

fn wishes(window: &Window) -> Vec<(String, String)> {
    let seen = window.mock.seen().into_iter().filter(|r| r.path.contains("me/library?"));
    seen.map(|r| (r.method, r.path.rsplit("%3A").next().unwrap().to_owned())).collect()
}

#[test]
fn an_artist_is_followed_and_no_longer() {
    let mut window = Window::open("follow", |_| None);
    let (artist, page) = mara();
    window.app.open(page);
    window.until("who is followed", |a| a.lists.get(&Source::Following).is_some_and(|l| l.total.is_some()));
    let before = ["Kestrel Avenue", "Nadia Brandt", "Saltworks", "The Low Rooms"];
    assert_eq!(followed(&window.app), before);
    let click = |window: &mut Window| {
        let at = window.place("follow").center();
        window.click(at.x, at.y);
        window.frame(vec![]);
    };
    click(&mut window);
    assert_eq!(followed(&window.app), [before[0], "Mara Quill", before[1], before[2], before[3]]);
    window.until("the answer", |_| true);
    click(&mut window);
    assert_eq!(followed(&window.app), before);
    let end = Instant::now() + Duration::from_secs(5);
    while wishes(&window).last().is_none_or(|(method, _)| method != "DELETE") {
        assert!(Instant::now() < end);
        window.run(Duration::from_millis(20));
    }
    assert!(wishes(&window).iter().all(|(_, id)| *id == *artist.id));

    // Refused: it is as it was, and that is said.
    window.mock.script(|r| (r.method == "PUT" && r.path.contains("me/library")).then(|| (400, vec![], b"{}".to_vec())));
    click(&mut window);
    window.until("the refusal", |a| a.toast.is_some());
    window.until("the list again", |a| followed(a) == before);
    assert_eq!(window.app.saved.get("spotify:artist:artist0"), Some(&false));
}

#[test]
fn following_asks_for_the_permission_first_and_then_goes_on() {
    let token =
        |scopes: &str| ok(json!({ "access_token": "a", "refresh_token": "r", "expires_in": 3600, "scope": scopes }));
    let old = crate::auth::SCOPES.split(' ').filter(|s| !s.starts_with("user-follow")).collect::<Vec<_>>().join(" ");
    let mut window = Window::open("may-follow", move |r| r.path.ends_with("api/token").then(|| token(&old)).flatten());
    let (_, page) = mara();
    window.app.open(page);
    let refused = |a: &App| a.lists.get(&Source::Following).is_some_and(|l| l.failed == Some(Error::Permission));
    window.until("the refusal", refused);
    let at = window.place("follow").center();
    window.click(at.x, at.y);
    window.run(Duration::from_millis(100));
    assert_eq!(window.app.edits.ask, Some(super::edit::Ask::AllowFollow));
    assert!(wishes(&window).is_empty() && window.asked("me/following") == 0);
    // Hears only now who is signed in. That is no reason to forget what was asked for.
    let ctx = window.ctx.clone();
    window.app.known(&ctx, crate::api::Account { id: "you".into(), changes: true, follows: false });

    window.mock.script(move |r| r.path.ends_with("api/token").then(|| token(crate::auth::SCOPES)).flatten());
    window.app.run(&ctx, vec![Act::Allow(true)]);
    window.until("the browser", |a| a.allowing.is_some());
    allow_in_browser(&window.app.allowing.clone().unwrap());
    window.until("the artist", |a| a.saved.get("spotify:artist:artist0") == Some(&true));
    let end = Instant::now() + Duration::from_secs(5);
    while wishes(&window).is_empty() {
        assert!(Instant::now() < end);
        window.run(Duration::from_millis(20));
    }
    assert_eq!(wishes(&window), [("PUT".to_owned(), "artist0".to_owned())]);
    assert!(window.app.edits.ask.is_none());
}

#[test]
fn what_is_far_down_on_the_page_of_an_artist_is_not_asked_for() {
    let mut window = Window::open("artist-low", |_| None);
    window.size = vec2(640.0, 520.0);
    window.app.open(mara().1);
    window.run(Duration::from_millis(600));
    assert_eq!(window.asked("include_groups=appears_on"), 0);
    // A step at a time, as each part makes the page longer.
    for _ in 0..12 {
        window.scroll(400.0);
        window.run(Duration::from_millis(100));
    }
    assert_eq!(window.asked("include_groups=appears_on"), 1);
}

#[test]
fn an_artist_without_songs_or_a_search_still_has_the_rest() {
    let mut window = Window::open("artist-refused", |r| {
        r.path.contains("v1/search").then(|| (400, vec![], br#"{"error":{"status":400,"message":"no"}}"#.to_vec()))
    });
    let (artist, page) = mara();
    window.app.open(page);
    window.until("the albums", |a| loaded(a, &Source::Releases(artist.id.clone(), Release::Albums), 0..3));
    window.run(Duration::from_millis(300));
    assert!(window.app.lists[&Source::Artist(artist)].failed.is_some());
    assert_eq!(window.asked("v1/search"), 1);
}

#[test]
fn a_picture_that_arrives_does_not_move_the_page() {
    let mut window = Window::open("portrait-still", |r| {
        // Late, when the page stands still.
        if r.path.ends_with("v1/artists/artist3") {
            std::thread::sleep(Duration::from_millis(600));
        }
        None
    });
    window.run(Duration::from_millis(50));
    let artist = crate::model::Named { name: "Kestrel Avenue".into(), id: "artist3".into() };
    window.app.open(super::bar::artist_page(&artist));
    window.run(Duration::from_millis(400));
    let pictured = |a: &App| matches!(&a.view().page, Page::List(_, Some(shelf)) if shelf.cover.is_some());
    assert!(!pictured(&window.app) && window.app.motion.now().is_none());
    window.until("the picture", |a| {
        assert_eq!(a.motion.now(), None);
        pictured(a)
    });
    window.frame(vec![]);
    assert_eq!(window.app.motion.now(), None);
}

#[test]
fn the_side_buttons_of_a_mouse_go_back_and_forward() {
    use egui::PointerButton::{Extra1, Extra2};
    let mut window = Window::open("side-buttons", |_| None);
    window.app.open(Page::Home);
    window.app.open(Page::List(Source::Albums, None));
    window.app.focus_search = true;
    window.run(Duration::from_millis(50));
    assert!(window.app.view().page == Page::Search && window.ctx.text_edit_focused());
    // Wherever the pointer is, here on the cover of the player.
    let mut after = |button| {
        window.click_with(button, 1000.0, 200.0);
        assert!(!window.ctx.text_edit_focused());
        window.app.view().page.clone()
    };
    let albums = Page::List(Source::Albums, None);
    assert_eq!(after(Extra1), albums);
    assert_eq!(after(Extra1), Page::Home);
    assert_eq!(after(Extra2), albums);
    assert_eq!(after(Extra2), Page::Search);
    assert_eq!(after(Extra2), Page::Search);
}

#[test]
fn a_page_takes_clicks_where_it_is_drawn_while_it_comes_in() {
    let mut window = Window::open("coming", |_| None);
    window.app.open(Page::List(Source::Albums, None));
    window.until("the albums", |a| loaded(a, &Source::Albums, 0..20) && a.columns > 1);
    window.app.act(Do::Back);
    window.run(Duration::from_millis(400));

    window.after(0.0);
    window.app.act(Do::Forward);
    window.frame(vec![]);
    let first = window.place(("row", 0));
    // Only just on it, and beside it once the page stands still.
    let at = first.right_center() - vec2(3.0, 0.0);
    window.click(at.x, at.y);
    assert!(matches!(&window.app.view().page, Page::List(Source::Album(_), Some(_))));

    window.app.act(Do::Back);
    window.frame(vec![]);
    window.after(1.0);
    window.frame(vec![]);
    let rest = window.place(("row", 0));
    assert_eq!(first.translate(vec2(-12.0, 0.0)), rest);
    assert!(!rest.contains(at));
}

#[test]
fn keys_count_at_once_while_a_page_comes_in() {
    let mut window = Window::open("coming-keys", |_| None);
    window.until("songs", |a| loaded(a, &Source::Liked, 0..50));
    window.app.open(Page::Home);
    window.run(Duration::from_millis(400));
    window.after(0.0);
    window.press(Key::ArrowLeft, Modifiers::ALT);
    window.press(Key::ArrowDown, Modifiers::NONE);
    window.press(Key::ArrowDown, Modifiers::NONE);
    assert!(window.app.motion.now().is_some());
    assert_eq!((&window.app.view().page, window.selected()), (&Page::List(Source::Liked, None), Some(1)));
}

#[test]
fn nothing_is_drawn_any_more_once_the_page_stands_still() {
    let mut window = Window::open("rest", |_| None);
    window.until("songs", |a| loaded(a, &Source::Liked, 0..50) && a.now.track.is_some());
    window.run(Duration::from_millis(400));
    let steps = [
        (Act::Open(Page::Settings), Step::Page, false),
        (Act::Do(Do::Back), Step::Page, true),
        (Act::NowPlaying, Step::Cover, false),
        (Act::Lyrics, Step::Words, false),
        (Act::Leave, Step::Cover, true),
    ];
    window.after(0.0);
    for (act, step, back) in steps {
        window.app.run(&window.ctx.clone(), vec![act]);
        assert_eq!(window.frame(vec![]), Duration::ZERO);
        assert_eq!(window.app.motion.now(), Some((step, back, 1.0)));
        window.after(0.08);
        assert_eq!(window.frame(vec![]), Duration::ZERO);
        assert_eq!(window.app.motion.now().map(|now| now.2 < 0.2), Some(true));
        window.after(0.09);
        window.frame(vec![]);
        assert_eq!(window.app.motion.now(), None);
        window.after(0.01);
        assert!(window.frame(vec![]) > Duration::ZERO, "still drawing after {step:?}");
    }
}

#[test]
fn quick_steps_back_end_on_the_right_page_and_never_take_longer() {
    let mut window = Window::open("quick", |_| None);
    window.until("songs", |a| loaded(a, &Source::Liked, 0..50));
    for page in [Page::Settings, Page::Home, Page::List(Source::Albums, None), Page::Search] {
        window.app.open(page);
    }
    window.run(Duration::from_millis(400));
    window.after(0.0);
    let mut last = 1.0;
    for page in [Page::List(Source::Albums, None), Page::Home, Page::Settings] {
        window.press(Key::ArrowLeft, Modifiers::ALT);
        assert_eq!(window.app.view().page, page);
        let (step, back, left) = window.app.motion.now().unwrap();
        assert!(step == Step::Page && back && left <= last, "{left} after {last}");
        last = left;
        window.after(0.04);
    }
    // The other way, before the last step was over.
    window.press(Key::ArrowRight, Modifiers::ALT);
    assert_eq!(window.app.view().page, Page::Home);
    assert!(window.app.motion.now().is_some_and(|(_, back, left)| !back && left <= last));
    // Holding the key.
    for _ in 0..12 {
        window.after(0.033);
        window.press(Key::ArrowLeft, Modifiers::ALT);
        window.after(0.033);
        window.press(Key::ArrowRight, Modifiers::ALT);
    }
    assert_eq!(window.app.view().page, Page::Home);
    assert_eq!(window.app.motion.now(), None);
}

#[test]
fn typing_a_search_moves_nothing_after_its_page_is_open() {
    let mut window = Window::open("typing", |_| None);
    window.until("songs", |a| loaded(a, &Source::Liked, 0..50));
    window.run(Duration::from_millis(400));
    window.after(0.0);
    window.press(Key::K, Modifiers::COMMAND);
    assert_eq!(window.app.view().page, Page::Search);
    // From its very first frame, or the page would show, vanish and come in.
    assert_eq!(window.app.motion.now(), Some((Step::Page, false, 1.0)));
    window.after(0.2);
    window.frame(vec![]);
    for letter in "harbour".chars() {
        window.after(0.05);
        window.frame(vec![Event::Text(letter.into())]);
        assert_eq!(window.app.motion.now(), None);
    }
    window.clock = None;
    window.until("the results", |a| {
        assert_eq!(a.motion.now(), None);
        &*a.shown == "harbour"
    });
}

#[test]
fn nothing_moves_at_the_start_or_when_the_window_comes_back() {
    let mut window = Window::open("still", |_| None);
    window.until("songs", |a| {
        assert_eq!(a.motion.now(), None);
        loaded(a, &Source::Liked, 0..50)
    });
    window.run(Duration::from_millis(400));
    window.after(0.0);
    window.app.open(Page::Home);
    window.app.back();
    window.frame(vec![]);
    assert_eq!(window.app.motion.now(), None);
}

#[test]
fn the_window_is_named_after_the_song() {
    let mut window = Window::open("title", |_| None);
    assert_eq!(window.app.window_title(), "Hush");
    window.until("a song", |a| a.now.track.is_some());
    let track = window.app.now.track.as_mut().unwrap();
    (track.by, track.name) = ("Two, Three".into(), "One\nFour".into());
    assert_eq!(window.app.window_title(), "Two, Three - OneFour");
    window.app.now.track.as_mut().unwrap().by = "".into();
    assert_eq!(window.app.window_title(), "OneFour");
}

#[test]
fn the_main_colour_is_chosen_in_the_settings_and_kept() {
    use crate::config::Main;
    let pictures = crate::mock::covers();
    let mut window =
        Window::open("main", move |r| r.path.contains("i.scdn.co").then(|| (200, vec![], pictures[1].clone())));
    window.until("something plays", |a| a.now.track.is_some());
    window.app.part = Part::Design;
    window.app.open(Page::Settings);
    window.run(Duration::from_millis(300));
    let choose = |window: &mut Window, name: &str| {
        let at = window.place(("swatch", name)).center();
        window.click(at.x, at.y);
        window.frame(vec![]);
        window.app.config.main
    };
    assert_eq!(window.app.tint, None);
    let Main::Own(rust) = choose(&mut window, "Rust") else { panic!("not a colour") };
    assert_eq!(window.app.tint, Some(rust.map(f32::from)));
    assert_eq!(window.app.paths.load().main, Main::Own(rust), "for the next start");

    assert_eq!(choose(&mut window, "From the cover"), Main::Cover);
    window.until("the colour of the cover", |a| a.tint.is_some_and(|tint| tint != rust.map(f32::from)));

    // One of the user's own begins where that was, and the strip changes it.
    assert!(matches!(choose(&mut window, "Your own"), Main::Own(_)));
    let strip = window.place("hue");
    window.click(strip.left() + strip.width() / 3.0, strip.center().y);
    window.frame(vec![]);
    let Main::Own([r, g, b]) = window.app.config.main else { panic!("not a colour") };
    assert!(g > r + 50 && g > b + 50, "{r} {g} {b}");
    assert_eq!(window.app.paths.load().main, Main::Own([r, g, b]));

    assert_eq!(choose(&mut window, "Black and white"), Main::Plain);
    assert_eq!(window.app.tint, None);
}

/// Opens a playlist of 40 songs that the user may change, and waits until it is all there.
fn own_playlist(name: &str, script: impl FnMut(&Request) -> Answer + Send + 'static) -> (Window, Source) {
    let mut window = Window::open(name, script);
    window.until("whose playlists they are", |a| a.edits.mine.is_some());
    let source = Source::Playlist("playlist0".into());
    window.app.open(Page::List(source.clone(), window.app.library_shelf("playlist0")));
    window.until("the songs", |a| loaded(a, &source, 0..40));
    (window, source)
}

impl App {
    fn library_shelf(&self, id: &str) -> Option<crate::model::Shelf> {
        self.lists[&Source::Playlists].slots.iter().flatten().find_map(|item| match item {
            Item::Shelf(shelf) if *shelf.id == *id => Some(shelf.clone()),
            _ => None,
        })
    }

    /// The numbers of the songs on screen.
    fn songs(&self, source: &Source) -> Vec<usize> {
        let number = |slot: &Option<Item>| match slot {
            Some(Item::Track(t)) => t.uri.rsplit("track").next().unwrap().parse().unwrap(),
            _ => usize::MAX,
        };
        self.lists[source].slots.iter().map(number).collect()
    }

    /// Spotify has confirmed everything, and the list came from there again.
    fn at_rest(&self, source: &Source) -> bool {
        self.lists.get(source).is_some_and(|l| l.busy == 0 && !l.settling() && l.fresh.contains(&0))
    }
}

#[test]
fn songs_are_removed_and_put_back() {
    let (mut window, source) = own_playlist("remove", |_| None);
    let before = window.app.songs(&source);
    window.app.views[window.app.at].selected = Some(3);
    window.press(Key::Delete, Modifiers::NONE);
    // At once, before Spotify knows.
    let mut after = before.clone();
    after.remove(3);
    assert_eq!(window.app.songs(&source), after);
    assert_eq!((window.app.lists[&source].total, window.selected()), (Some(39), Some(3)));
    window.until("Spotify's list", |a| a.at_rest(&source));
    assert_eq!(window.app.songs(&source), after, "Spotify removed something else");
    let sent = window.mock.seen().into_iter().find(|r| r.method == "DELETE").unwrap();
    let sent: Value = serde_json::from_str(&sent.body).unwrap();
    assert_eq!(sent, json!({ "items": [{ "uri": "spotify:track:track3", "positions": [3] }] }));
    assert_eq!(window.app.library_shelf("playlist0").unwrap().count, Some(39));

    window.press(Key::Z, Modifiers::COMMAND);
    assert_eq!(window.app.songs(&source), before);
    window.until("Spotify's list", |a| a.at_rest(&source));
    assert_eq!(window.app.songs(&source), before);
    // Only once.
    window.press(Key::Z, Modifiers::COMMAND);
    window.run(Duration::from_millis(100));
    assert_eq!(window.app.songs(&source), before);
}

#[test]
fn songs_move_with_the_keyboard_and_quick_steps_add_up() {
    let (mut window, source) = own_playlist("move", |_| None);
    window.app.views[window.app.at].selected = Some(5);
    for _ in 0..3 {
        window.press(Key::ArrowUp, Modifiers::ALT);
    }
    let mut wanted: Vec<usize> = (0..40).collect();
    wanted.remove(5);
    wanted.insert(2, 5);
    assert_eq!((window.app.songs(&source), window.selected()), (wanted.clone(), Some(2)));
    window.until("Spotify's list", |a| a.at_rest(&source));
    assert_eq!(window.app.songs(&source), wanted);
    window.press(Key::Z, Modifiers::COMMAND);
    window.until("Spotify's list", |a| a.at_rest(&source));
    // The last step only.
    assert_eq!(window.app.songs(&source)[..6], [0, 1, 2, 5, 3, 4]);
    // The first one can't go further up, nor the last one down.
    window.app.views[window.app.at].selected = Some(0);
    window.press(Key::ArrowUp, Modifiers::ALT);
    window.app.views[window.app.at].selected = Some(39);
    window.press(Key::ArrowDown, Modifiers::ALT);
    assert_eq!(window.app.songs(&source)[..6], [0, 1, 2, 5, 3, 4]);
    assert_eq!(window.selected(), Some(39));
}

#[test]
fn songs_are_dragged_down_up_and_past_the_end() {
    let (mut window, source) = own_playlist("drag", |_| None);
    let button = |pos, pressed| Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let drag = |window: &mut Window, from: usize, to: Pos2| {
        let at = window.place(("row", from)).center();
        window.frame(vec![Event::PointerMoved(at)]);
        window.frame(vec![button(at, true)]);
        for step in 1..=8 {
            window.frame(vec![Event::PointerMoved(at + (to - at) * (step as f32 / 8.0))]);
        }
        window.frame(vec![Event::PointerMoved(to)]);
    };
    // Below the middle of a row means after it.
    let below = window.place(("row", 3)).center() + vec2(0.0, 12.0);
    drag(&mut window, 1, below);
    assert_eq!(window.cursor, egui::CursorIcon::Grabbing);
    window.frame(vec![button(below, false)]);
    assert_eq!(window.app.songs(&source)[..5], [0, 2, 3, 1, 4]);
    assert!(window.app.edits.carry.is_none());
    let above = window.place(("row", 0)).center() - vec2(0.0, 12.0);
    drag(&mut window, 3, above);
    window.frame(vec![button(above, false)]);
    assert_eq!(window.app.songs(&source)[..5], [1, 0, 2, 3, 4]);

    // Escape lets go of it.
    drag(&mut window, 0, below);
    window.press(Key::Escape, Modifiers::NONE);
    window.frame(vec![button(below, false)]);
    assert_eq!(window.app.songs(&source)[..5], [1, 0, 2, 3, 4]);

    // Held at the lower end, the list moves on until its end.
    let end = pos2(400.0, 716.0);
    drag(&mut window, 0, end);
    window.run(Duration::from_millis(3500));
    window.frame(vec![button(end, false)]);
    assert_eq!(window.app.songs(&source).last(), Some(&1), "{:?}", window.app.songs(&source));
    window.until("Spotify's list", |a| a.at_rest(&source));
    assert_eq!(window.app.songs(&source).last(), Some(&1));

    // A click still chooses, and a double click plays.
    let at = window.place(("row", 38)).center();
    window.click(at.x, at.y);
    assert_eq!(window.selected(), Some(38));
}

#[test]
fn playlists_are_made_renamed_and_deleted() {
    let mut window = Window::open("make", |_| None);
    window.until("whose playlists they are", |a| a.edits.mine.is_some());
    let ctx = window.ctx.clone();
    let mine = |a: &App| a.edits.mine.clone().unwrap();
    assert!(mine(&window.app).owns("playlist3") && !mine(&window.app).edits("playlist17"));

    // From the menu of a song.
    window.app.run(
        &ctx,
        vec![Act::Ask(super::edit::Ask::New { name: String::new(), song: Some("spotify:track:track7".into()) })],
    );
    window.frame(vec![]);
    // The letters go into the name and do nothing else.
    window.frame(vec![Event::Text("Knit".into())]);
    window.press(Key::Enter, Modifiers::NONE);
    assert!(window.app.edits.ask.is_none());
    let made = Source::Playlist("made0".into());
    window.until("the song in it", |a| a.toast.as_ref().is_some_and(|(words, _)| words == "Added to Knit"));
    let created = window.mock.seen().into_iter().find(|r| r.method == "POST" && r.path.ends_with("me/playlists"));
    assert_eq!(
        serde_json::from_str::<Value>(&created.unwrap().body).unwrap(),
        json!({ "name": "Knit", "public": false })
    );
    // It doesn't open by itself then.
    assert_eq!(window.app.view().page, Page::List(Source::Liked, None));
    let shelf = window.app.library_shelf("made0").unwrap();
    assert_eq!(shelf.count, Some(1));

    window.app.config.pinned = vec![shelf.clone()];
    window.app.open(super::shelf_page(&shelf));
    window.until("the song", |a| loaded(a, &made, 0..1));
    assert_eq!(window.app.songs(&made), [7]);
    window.app.run(&ctx, vec![Act::Ask(super::edit::Ask::Rename { list: "made0".into(), name: "Knit".into() })]);
    window.frame(vec![]);
    window.frame(vec![Event::Text("Wool".into())]);
    window.press(Key::Enter, Modifiers::NONE);
    window.until("the new name", |a| &*a.library_shelf("made0").unwrap().name == "Wool");
    assert_eq!(&*window.app.paths.load().pinned[0].name, "Wool");
    assert!(matches!(&window.app.view().page, Page::List(_, Some(shelf)) if &*shelf.name == "Wool"));

    // Deleted, no way leads back to it.
    window.app.run(&ctx, vec![Act::Ask(super::edit::Ask::Delete { list: "made0".into(), name: "Wool".into() })]);
    window.frame(vec![]);
    window.press(Key::Escape, Modifiers::NONE);
    window.frame(vec![]);
    assert!(window.app.edits.ask.is_none() && window.app.library_shelf("made0").is_some());
    window.app.delete(&"made0".into());
    window.frame(vec![]);
    assert_eq!(window.app.view().page, Page::List(Source::Liked, None));
    assert!(window.app.config.pinned.is_empty() && window.app.library_shelf("made0").is_none());
    window.until("Spotify's library", |a| {
        a.at_rest(&Source::Playlists) || a.view().page != Page::Home && { !a.lists[&Source::Playlists].settling() }
    });
    window.app.open(Page::Home);
    window.until("the library again", |a| a.at_rest(&Source::Playlists));
    assert_eq!(window.app.lists[&Source::Playlists].total, Some(18));
}

#[test]
fn a_playlist_that_changed_elsewhere_loses_nothing_and_a_refusal_is_shown() {
    let (mut window, source) = own_playlist("elsewhere", |_| None);
    // On the phone, the first song went.
    window.mock.edit("playlist0", (1..40).collect());
    window.app.views[window.app.at].selected = Some(4);
    window.press(Key::Delete, Modifiers::NONE);
    window.until("the refusal", |a| a.toast.as_ref().is_some_and(|(words, _)| words.contains("somewhere else")));
    window.until("Spotify's list", |a| a.at_rest(&source));
    assert_eq!(window.app.songs(&source), (1..40).collect::<Vec<_>>());
    assert!(!window.mock.seen().iter().any(|r| r.method == "DELETE"));

    window.mock.script(|r| (r.method == "PUT").then(|| (403, vec![], br#"{"error":{"message":"No"}}"#.to_vec())));
    window.app.views[window.app.at].selected = Some(0);
    window.press(Key::ArrowDown, Modifiers::ALT);
    assert_eq!(window.app.songs(&source)[..2], [2, 1]);
    window.until("the refusal", |a| a.lists.get(&source).is_some_and(|l| l.busy == 0 && l.total.is_some()));
    window.until("Spotify's list", |a| a.at_rest(&source));
    assert_eq!(window.app.songs(&source)[..2], [1, 2]);
}

#[test]
fn undoing_a_move_never_moves_another_song() {
    let (mut window, source) = own_playlist("undo", |_| None);
    window.app.views[window.app.at].selected = Some(5);
    window.press(Key::ArrowUp, Modifiers::ALT);
    window.until("Spotify's list", |a| a.at_rest(&source));
    // On the phone, the first ones went.
    let left: Vec<usize> = (10..40).collect();
    window.mock.edit("playlist0", left.clone());
    window.app.lists.get_mut(&source).unwrap().renew();
    window.until("the change", |a| a.songs(&source) == left);
    let moves = |window: &Window| window.mock.seen().iter().filter(|r| r.method == "PUT").count();
    let before = moves(&window);
    window.press(Key::Z, Modifiers::COMMAND);
    window.run(Duration::from_millis(100));
    assert_eq!((window.app.songs(&source), moves(&window)), (left, before));
    assert!(window.app.toast.as_ref().is_some_and(|(words, _)| words.contains("somewhere else")));
}

#[test]
fn without_the_permission_hush_asks_for_it_and_then_goes_on() {
    let token =
        |scopes: &str| ok(json!({ "access_token": "a", "refresh_token": "r", "expires_in": 3600, "scope": scopes }));
    let old =
        crate::auth::SCOPES.split(' ').filter(|s| !s.starts_with("playlist-modify")).collect::<Vec<_>>().join(" ");
    let mut window = Window::open("may", move |r| r.path.ends_with("api/token").then(|| token(&old)).flatten());
    window.until("whose playlists they are", |a| a.edits.mine.is_some());
    let ctx = window.ctx.clone();
    window.app.run(&ctx, vec![Act::AddTo("playlist2".into(), "spotify:track:track7".into())]);
    assert_eq!(window.app.edits.ask, Some(super::edit::Ask::Allow));
    window.run(Duration::from_millis(100));
    assert!(!window.mock.seen().iter().any(|r| r.method == "POST" && r.path.contains("playlists")));

    window.mock.script(move |r| r.path.ends_with("api/token").then(|| token(crate::auth::SCOPES)).flatten());
    window.app.run(&ctx, vec![Act::Allow(true)]);
    window.until("the browser", |a| a.allowing.is_some());
    allow_in_browser(&window.app.allowing.clone().unwrap());
    window.until("the song", |a| a.toast.as_ref().is_some_and(|(words, _)| words == "Added to Late train home"));
    assert!(window.app.edits.ask.is_none());
}

fn allow_in_browser(link: &str) {
    let part =
        |name: &str| crate::net::decode(link.split_once(&format!("{name}=")).unwrap().1.split('&').next().unwrap());
    let (state, back) = (part("state").unwrap(), part("redirect_uri").unwrap());
    let host = back.trim_start_matches("http://").trim_end_matches("/callback").to_owned();
    let mut browser = std::net::TcpStream::connect(&host).unwrap();
    write!(browser, "GET /callback?code=yes&state={state} HTTP/1.1\r\nHost: {host}\r\n\r\n").unwrap();
}

/// Plays music that is made up, with the bars on the cover.
fn pulsing(name: &str) -> Window {
    let mut window = Window::open(name, |_| None);
    window.app.make_up_music();
    window.until("a song plays", |a| a.now.playing && a.now.track.is_some());
    window.app.config.cover_bars = true;
    window.after(0.0);
    window
}

/// Draws a second. Tells whether bars were there at its end, and how long the window then rests.
fn second(window: &mut Window) -> (bool, Duration) {
    let mut rest = Duration::ZERO;
    for _ in 0..60 {
        window.after(1.0 / 60.0);
        rest = window.frame(vec![]);
    }
    (window.app.pulse.feel.bands.iter().any(|loud| *loud > 0.1), rest)
}

#[test]
fn bars_on_the_cover_move_only_while_music_plays_and_only_if_wanted() {
    let mut window = pulsing("pulse");
    assert!(second(&mut window).0);
    window.app.now.playing = false;
    second(&mut window);
    let (moving, rest) = second(&mut window);
    assert!(!moving && window.app.pulse.feel.bands.iter().all(|loud| *loud == 0.0));
    assert!(rest > Duration::from_millis(100), "it goes on drawing in silence: {rest:?}");

    let mut window = pulsing("pulse-off");
    window.app.config.cover_bars = false;
    assert!(!second(&mut window).0);
}

#[test]
fn bars_are_on_the_large_covers_and_not_on_the_small_ones() {
    let mut window = pulsing("pulse-places");
    window.press(Key::N, Modifiers::NONE);
    assert!(second(&mut window).0, "the large cover");
    // Without room for the column there is only a small picture.
    window.app.pulse.feel = Default::default();
    window.size = vec2(640.0, 460.0);
    assert!(!second(&mut window).0);
    window.press(Key::P, Modifiers::NONE);
    window.size = vec2(380.0, 104.0);
    assert!(!second(&mut window).0);
    window.size = vec2(300.0, 404.0);
    assert!(second(&mut window).0, "the cover of the small window");
}

#[test]
fn the_bars_have_a_colour_of_the_cover() {
    let pictures = crate::mock::covers();
    let mut window =
        Window::open("pulse-colour", move |r| r.path.contains("i.scdn.co").then(|| (200, vec![], pictures[1].clone())));
    window.app.make_up_music();
    window.app.config.cover_bars = true;
    window.press(Key::N, Modifiers::NONE);
    window.until("a colour", |a| a.pulse.colour.is_some());
    // The ground of that cover is blue, and what the bars stand on is not.
    let [r, _, b] = window.app.pulse.colour.unwrap();
    assert!(b > r + 50.0, "{r} {b}");
}

#[test]
fn music_on_another_device_is_not_listened_to() {
    let mut window = pulsing("pulse-away");
    window.app.pulse.ear.made_up = false;
    window.app.now.local = false;
    assert!(!second(&mut window).0);
    assert!(!window.app.pulse.ear.asked(), "nobody may listen");
}

#[test]
fn the_bars_are_a_switch_in_the_settings() {
    let mut window = Window::open("pulse-switch", |_| None);
    window.until("a song plays", |a| a.now.track.is_some());
    assert!(!window.app.config.cover_bars);
    if !cfg!(any(windows, feature = "mock")) {
        return;
    }
    window.app.open(Page::Settings);
    window.app.part = Part::Design;
    for on in [true, false] {
        let at = window.place(("switch", "Bars that move with the music")).center();
        window.click(at.x, at.y);
        window.frame(vec![]);
        assert_eq!(window.app.config.cover_bars, on);
        assert_eq!(window.app.paths.load().cover_bars, on);
    }
}
