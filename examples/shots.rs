//! Draws every screen without a window or a graphics card, against the stand-in server.
//!
//!     cargo run --release --features mock --example shots -- out-folder
//!
//! Also prints how long the interface needs per frame.
//!
//! With `HUSH_SHOTS=editing` it draws only how playlists are changed, with `HUSH_SHOTS=bars` only the bars on the cover,
//! and with `HUSH_SHOTS=artist` only the page of an artist.
//!
//! With a second folder it draws only the home page, with the music in there: `answers.json` holds
//! what Spotify would say to each path, and `covers` the pictures.

use eframe::egui::{self, Color32, Event, Key, Modifiers, PointerButton, Pos2, RawInput, Rect, TextureId, pos2, vec2};
use egui::epaint::{ImageData, Primitive, Vertex};
use hush::config::{Config, Paths, Theme};
use hush::engine::Engine;
use hush::mock::{Mock, covers};
use hush::net::Net;
use hush::secret::{Secret, Vault};
use hush::ui::App;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

struct Texture {
    size: [usize; 2],
    pixels: Vec<Color32>,
}

struct Stage {
    ctx: egui::Context,
    app: App,
    size: egui::Vec2,
    scale: f32,
    start: Instant,
    /// Stops the time while something moves.
    clock: Option<f64>,
    textures: HashMap<TextureId, Texture>,
    last: Vec<egui::ClippedPrimitive>,
    times: Vec<Duration>,
}

impl Stage {
    fn new(root: &Path, mock: &Mock, theme: Theme, signed_in: bool, size: egui::Vec2) -> Self {
        let _ = std::fs::remove_dir_all(root);
        let paths = Paths::under(root);
        let vault = Vault::file_only(paths.config.clone());
        let client_id = if signed_in { "0123456789abcdef0123456789abcdef".into() } else { String::new() };
        paths.save(&Config { client_id, theme, ..Config::default() }).unwrap();
        if signed_in {
            vault.save(&Secret::new("refresh-1".into())).unwrap();
        }
        let ctx = egui::Context::default();
        let app = App::new(Engine::new(Net::mock(mock.port), vault, paths.clone(), || {}), paths);
        app.setup(&ctx);
        let mut stage = Self {
            ctx,
            app,
            size,
            scale: 2.0,
            start: Instant::now(),
            clock: None,
            textures: HashMap::new(),
            last: vec![],
            times: vec![],
        };
        stage.settle();
        stage
    }

    fn frame(&mut self, events: Vec<Event>) {
        let mut input = RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, self.size)),
            time: Some(self.clock.unwrap_or_else(|| self.start.elapsed().as_secs_f64())),
            focused: true,
            events,
            max_texture_side: Some(8192),
            ..Default::default()
        };
        input.viewports.entry(egui::ViewportId::ROOT).or_default().native_pixels_per_point = Some(self.scale);
        let began = Instant::now();
        self.app.receive(&self.ctx);
        let app = &mut self.app;
        let mut output = self.ctx.run_ui(input, |ui| app.ui(ui));
        self.last = self.ctx.tessellate(output.shapes, output.pixels_per_point);
        self.times.push(began.elapsed());
        for (id, deltas) in std::mem::take(&mut output.textures_delta.set) {
            for delta in deltas {
                let ImageData::Color(image) = &delta.image;
                match delta.pos {
                    None => {
                        let new = Texture { size: image.resolution(), pixels: image.pixels().to_vec() };
                        self.textures.insert(id, new);
                    }
                    Some([x, y]) => {
                        let texture = self.textures.get_mut(&id).unwrap();
                        for row in 0..image.resolution()[1] {
                            let to = (y + row) * texture.size[0] + x;
                            let from = row * image.resolution()[0];
                            texture.pixels[to..to + image.resolution()[0]]
                                .copy_from_slice(&image.pixels()[from..from + image.resolution()[0]]);
                        }
                    }
                }
            }
        }
        output.textures_delta.clear();
    }

    /// Runs until answers and pictures have arrived.
    fn settle(&mut self) {
        for _ in 0..30 {
            self.frame(vec![]);
            std::thread::sleep(Duration::from_millis(12));
        }
    }

    fn press(&mut self, key: Key, modifiers: Modifiers) {
        for pressed in [true, false] {
            self.frame(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
        }
    }

    fn wheel(&mut self, by: f32) {
        self.frame(vec![Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, by),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
            source: egui::MouseWheelSource::Wheel,
        }]);
    }

    fn point(&mut self, x: f32, y: f32) {
        self.frame(vec![Event::PointerMoved(pos2(x, y))]);
        self.frame(vec![]);
    }

    fn click(&mut self, x: f32, y: f32, button: PointerButton) {
        self.point(x, y);
        for pressed in [true, false] {
            self.frame(vec![Event::PointerButton { pos: pos2(x, y), button, pressed, modifiers: Modifiers::NONE }]);
        }
    }

    fn save(&mut self, path: PathBuf) {
        self.settle();
        self.paint(path);
    }

    /// The first frame of what a key does, and one a little later.
    fn moving(&mut self, key: Key, modifiers: Modifiers, out: &Path, name: &str) {
        self.settle();
        let now = self.start.elapsed().as_secs_f64();
        self.clock = Some(now);
        self.press(key, modifiers);
        // Acts are carried out after a frame.
        self.frame(vec![]);
        self.paint(out.join(format!("moving-{name}-1.png")));
        self.clock = Some(now + 0.035);
        self.frame(vec![]);
        self.paint(out.join(format!("moving-{name}-2.png")));
        self.clock = None;
    }

    fn paint(&mut self, path: PathBuf) {
        let (w, h) = ((self.size.x * self.scale) as usize, (self.size.y * self.scale) as usize);
        let mut canvas = vec![[0f32; 3]; w * h];
        for clipped in &self.last {
            let Primitive::Mesh(mesh) = &clipped.primitive else { continue };
            let Some(texture) = self.textures.get(&mesh.texture_id) else { continue };
            let clip = clipped.clip_rect;
            let bounds =
                [clip.min.x, clip.min.y, clip.max.x, clip.max.y].map(|v| (v * self.scale).round().max(0.0) as usize);
            for corner in mesh.indices.chunks(3) {
                let v = [0, 1, 2].map(|i| mesh.vertices[corner[i] as usize]);
                triangle(&mut canvas, w, h, v, texture, bounds, self.scale);
            }
        }
        let bytes: Vec<u8> = canvas.iter().flatten().map(|c| c.round().clamp(0.0, 255.0) as u8).collect();
        let file = std::io::BufWriter::new(std::fs::File::create(&path).unwrap());
        let mut encoder = png::Encoder::new(file, w as u32, h as u32);
        encoder.set_color(png::ColorType::Rgb);
        encoder.write_header().unwrap().write_image_data(&bytes).unwrap();
        println!("{}", path.display());
    }
}

fn triangle(
    canvas: &mut [[f32; 3]],
    w: usize,
    h: usize,
    v: [Vertex; 3],
    texture: &Texture,
    clip: [usize; 4],
    scale: f32,
) {
    let p = v.map(|v| (v.pos.x * scale, v.pos.y * scale));
    let area = (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[2].0 - p[0].0) * (p[1].1 - p[0].1);
    if area == 0.0 {
        return;
    }
    let low = |f: fn(&(f32, f32)) -> f32| p.iter().map(f).fold(f32::MAX, f32::min).floor().max(0.0) as usize;
    let high = |f: fn(&(f32, f32)) -> f32| p.iter().map(f).fold(f32::MIN, f32::max).ceil().max(0.0) as usize;
    let edge = |a: (f32, f32), b: (f32, f32), x: f32, y: f32| (b.0 - a.0) * (y - a.1) - (b.1 - a.1) * (x - a.0);
    // Pixels exactly on a shared edge belong to one triangle only, or they would blend twice.
    let owns = |a: (f32, f32), b: (f32, f32)| {
        let (dx, dy) = ((b.0 - a.0) * area.signum(), (b.1 - a.1) * area.signum());
        dy < 0.0 || dy == 0.0 && dx > 0.0
    };
    let own = [owns(p[1], p[2]), owns(p[2], p[0]), owns(p[0], p[1])];
    for y in low(|p| p.1).max(clip[1])..high(|p| p.1).min(clip[3]).min(h) {
        for x in low(|p| p.0).max(clip[0])..high(|p| p.0).min(clip[2]).min(w) {
            let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
            let k = [edge(p[1], p[2], cx, cy) / area, edge(p[2], p[0], cx, cy) / area, edge(p[0], p[1], cx, cy) / area];
            if (0..3).any(|i| k[i] < 0.0 || k[i] == 0.0 && !own[i]) {
                continue;
            }
            let mix = |f: &dyn Fn(&Vertex) -> f32| k[0] * f(&v[0]) + k[1] * f(&v[1]) + k[2] * f(&v[2]);
            let sample = look(texture, mix(&|v| v.uv.x), mix(&|v| v.uv.y));
            let color = [0, 1, 2, 3].map(|c| mix(&|v| f32::from(v.color.to_array()[c])) * sample[c] / 255.0);
            let under = &mut canvas[y * w + x];
            for c in 0..3 {
                under[c] = color[c] + under[c] * (1.0 - color[3] / 255.0);
            }
        }
    }
}

fn look(texture: &Texture, u: f32, v: f32) -> [f32; 4] {
    let [w, h] = texture.size;
    let (x, y) = ((u * w as f32 - 0.5).max(0.0), (v * h as f32 - 0.5).max(0.0));
    let (fx, fy) = (x.fract(), y.fract());
    let at = |dx: usize, dy: usize| {
        texture.pixels[(y as usize + dy).min(h - 1) * w + (x as usize + dx).min(w - 1)].to_array().map(f32::from)
    };
    let (a, b, c, d) = (at(0, 0), at(1, 0), at(0, 1), at(1, 1));
    [0, 1, 2, 3].map(|i| (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy)
}

fn home_with(music: &Path, root: &Path, picture: PathBuf) {
    let text = std::fs::read(music.join("answers.json")).expect("no answers.json");
    let answers: HashMap<String, serde_json::Value> = serde_json::from_slice(&text).unwrap();
    let mock = Mock::start(vec![], Duration::from_millis(1));
    let covers = music.join("covers");
    mock.script(move |r| {
        let path = r.path.split('?').next()?;
        let body = match path.strip_prefix("i.scdn.co/image/") {
            Some(name) => std::fs::read(covers.join(format!("{}.jpg", name.split('x').next()?))).ok()?,
            None => answers.get(path.strip_prefix("api.spotify.com/v1/")?)?.to_string().into_bytes(),
        };
        (r.method == "GET").then_some((200, vec![], body))
    });
    let mut s = Stage::new(root, &mock, Theme::Dark, true, vec2(1280.0, 800.0));
    s.settle();
    s.save(picture);
}

/// What it looks like to change a playlist.
fn editing(out: &Path, root: &Path) {
    let mock = Mock::start(covers(), Duration::from_millis(1));
    for (theme, name) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        let mut s = Stage::new(&root.join(format!("editing-{name}")), &mock, theme, true, vec2(1280.0, 800.0));
        s.click(200.0, 116.0, PointerButton::Primary);
        s.settle();
        s.click(500.0, 480.0, PointerButton::Secondary);
        s.settle();
        // "Add to playlist" is the fourth line.
        s.point(560.0, 480.0 + 98.0);
        s.save(out.join(format!("add-{name}.png")));
        s.press(Key::Escape, Modifiers::NONE);
        s.press(Key::Escape, Modifiers::NONE);
        s.settle();
        s.point(400.0, 430.0);
        let button = |pos, pressed| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        s.frame(vec![button(pos2(400.0, 430.0), true)]);
        for y in [440.0, 500.0, 570.0] {
            s.point(420.0, y);
        }
        s.save(out.join(format!("drag-{name}.png")));
        s.press(Key::Escape, Modifiers::NONE);
        s.frame(vec![button(pos2(420.0, 570.0), false)]);
        s.click(420.0, 570.0, PointerButton::Primary);
        s.press(Key::Delete, Modifiers::NONE);
        s.save(out.join(format!("removed-{name}.png")));
        let more = s.ctx.read_response(egui::Id::unique("header-more")).unwrap().rect.center();
        s.click(more.x, more.y, PointerButton::Primary);
        s.settle();
        s.save(out.join(format!("own-{name}.png")));
        // "Rename…" is the third line of it.
        s.click(more.x + 20.0, more.y + 98.0, PointerButton::Primary);
        s.save(out.join(format!("rename-{name}.png")));
    }
    let old = Mock::start(covers(), Duration::from_millis(1));
    old.script(|r| {
        let body = br#"{"access_token":"a","refresh_token":"r","expires_in":3600,"scope":"playlist-read-private"}"#;
        r.path.ends_with("api/token").then(|| (200, vec![], body.to_vec()))
    });
    let mut s = Stage::new(&root.join("permission"), &old, Theme::Dark, true, vec2(1280.0, 800.0));
    s.click(200.0, 116.0, PointerButton::Primary);
    s.settle();
    s.click(500.0, 480.0, PointerButton::Primary);
    s.press(Key::Delete, Modifiers::NONE);
    s.save(out.join("permission-dark.png"));
}

/// The bars on the large cover, with music that is made up.
fn bars(out: &Path, root: &Path) {
    let mock = Mock::start(covers(), Duration::from_millis(1));
    for (theme, name) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
        let mut s = Stage::new(&root.join("bars"), &mock, theme, true, vec2(1280.0, 800.0));
        s.app.make_up_music();
        s.app.show_bars();
        let play = |s: &mut Stage, file: String| {
            // The sound is a different one at each time.
            s.clock = Some(100.0);
            s.times.clear();
            for _ in 0..125 {
                s.clock = s.clock.map(|now| now + 1.0 / 60.0);
                s.frame(vec![]);
            }
            s.times.sort();
            println!("{:?} for a frame, at most {:?}", s.times[s.times.len() / 2], s.times[s.times.len() - 1]);
            s.paint(out.join(file));
            s.clock = None;
        };
        play(&mut s, format!("bars-{name}.png"));
        s.press(Key::N, Modifiers::NONE);
        s.settle();
        play(&mut s, format!("bars-large-{name}.png"));
        // The cover has round corners in here.
        s.size = vec2(1500.0, 800.0);
        s.settle();
        play(&mut s, format!("bars-round-{name}.png"));
        s.press(Key::P, Modifiers::NONE);
        s.press(Key::K, Modifiers::NONE);
        s.press(Key::K, Modifiers::NONE);
        s.size = vec2(300.0, 404.0);
        s.settle();
        play(&mut s, format!("bars-mini-{name}.png"));
    }
}

/// The page of an artist, in windows of different sizes and further down.
fn artist(out: &Path, root: &Path) {
    let mock = Mock::start(covers(), Duration::from_millis(1));
    for (name, theme, size) in [
        ("dark", Theme::Dark, vec2(1280.0, 1380.0)),
        ("light", Theme::Light, vec2(1280.0, 800.0)),
        ("small", Theme::Dark, vec2(640.0, 460.0)),
        ("wide", Theme::Dark, vec2(2200.0, 1080.0)),
    ] {
        let mut s = Stage::new(&root.join("artist"), &mock, theme, true, size);
        s.scale = 1.0;
        s.app.show_artist();
        s.settle();
        s.point(300.0, 330.0);
        s.save(out.join(format!("artist-{name}.png")));
        s.wheel(-600.0);
        s.settle();
        s.wheel(-600.0);
        s.save(out.join(format!("artist-{name}-down.png")));
        s.app.show_singles();
        s.settle();
        s.save(out.join(format!("artist-{name}-singles.png")));
    }
}

fn main() {
    let out = PathBuf::from(std::env::args().nth(1).expect("give a folder for the pictures"));
    std::fs::create_dir_all(&out).unwrap();
    let root = std::env::temp_dir().join(format!("hush-shots-{}", std::process::id()));
    if let Some(music) = std::env::args().nth(2) {
        home_with(Path::new(&music), &root, out.join("hush.png"));
        let _ = std::fs::remove_dir_all(&root);
        return;
    }
    match std::env::var("HUSH_SHOTS").as_deref() {
        Ok("editing") => return editing(&out, &root),
        Ok("bars") => return bars(&out, &root),
        Ok("artist") => return artist(&out, &root),
        _ => {}
    }
    let mock = Mock::start(covers(), Duration::from_millis(1));
    let full = vec2(1280.0, 800.0);

    // The home page begins with two rows of tiles, Liked Songs last in the first. The player begins at 800.
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut s = Stage::new(&root.join("welcome"), &mock, Theme::Dark, false, full);
            s.save(out.join("welcome-dark.png"));
            let mut s = Stage::new(&root.join("small"), &mock, Theme::Dark, true, vec2(640.0, 460.0));
            s.save(out.join("small-home-dark.png"));
            s.click(200.0, 96.0, PointerButton::Primary);
            s.save(out.join("small-playlist-dark.png"));
            s.press(Key::N, Modifiers::NONE);
            s.save(out.join("small-next-dark.png"));
            s.press(Key::K, Modifiers::NONE);
            s.press(Key::Tab, Modifiers::NONE);
            s.save(out.join("lyrics-offer-dark.png"));
            s.app.allow_lyrics();
            s.save(out.join("small-lyrics-dark.png"));
            for (theme, name) in [(Theme::Dark, "dark"), (Theme::Light, "light")] {
                let mut s = Stage::new(&root.join("mini"), &mock, theme, true, vec2(1280.0, 800.0));
                s.app.allow_lyrics();
                s.press(Key::P, Modifiers::NONE);
                s.size = vec2(380.0, 104.0);
                s.save(out.join(format!("mini-{name}.png")));
                s.press(Key::K, Modifiers::NONE);
                s.size = vec2(380.0, 380.0);
                s.save(out.join(format!("mini-lyrics-{name}.png")));
                s.press(Key::K, Modifiers::NONE);
                s.size = vec2(300.0, 404.0);
                s.save(out.join(format!("mini-cover-{name}.png")));
            }
            let mut s = Stage::new(&root.join("middle"), &mock, Theme::Dark, true, vec2(1080.0, 720.0));
            s.save(out.join("middle-home-dark.png"));
            s.press(Key::N, Modifiers::NONE);
            s.save(out.join("middle-next-dark.png"));
            // Wide enough for the column, but not high enough.
            let mut s = Stage::new(&root.join("low"), &mock, Theme::Dark, true, vec2(1400.0, 590.0));
            s.save(out.join("low-home-dark.png"));
            s.app.allow_lyrics();
            s.press(Key::K, Modifiers::NONE);
            s.save(out.join("low-lyrics-dark.png"));
            let mut s = Stage::new(&root.join("wide"), &mock, Theme::Dark, true, vec2(1920.0, 1080.0));
            s.scale = 1.0;
            s.save(out.join("wide-home-dark.png"));
            s.click(780.0, 194.0, PointerButton::Primary);
            s.save(out.join("wide-playlist-dark.png"));
        });
        scope.spawn(|| {
            let few = Mock::start(covers(), Duration::from_millis(1));
            few.script(|r| r.path.contains("recently-played").then(|| (200, vec![], hush::mock::one_sided())));
            let mut s = Stage::new(&root.join("few"), &few, Theme::Dark, true, vec2(1920.0, 1080.0));
            s.scale = 1.0;
            s.save(out.join("few-home-dark.png"));
            s.app.show_played();
            s.settle();
            s.click(600.0, 230.0, PointerButton::Primary);
            s.save(out.join("few-recent-dark.png"));
            let mut s = Stage::new(&root.join("few-small"), &few, Theme::Light, true, vec2(640.0, 460.0));
            s.app.show_played();
            s.settle();
            s.point(300.0, 230.0);
            s.save(out.join("few-small-light.png"));
        });
        scope.spawn(|| {
            let mut s = Stage::new(&root.join("dark"), &mock, Theme::Dark, true, full);
            s.point(500.0, 116.0);
            s.save(out.join("home-dark.png"));
            s.click(500.0, 182.0, PointerButton::Secondary);
            s.save(out.join("pin-dark.png"));
            s.press(Key::Escape, Modifiers::NONE);
            s.wheel(-422.0);
            s.save(out.join("home-more-dark.png"));
            s.click(735.0, 340.0, PointerButton::Primary);
            s.save(out.join("top-songs-dark.png"));
            s.press(Key::Home, Modifiers::ALT);
            s.settle();
            s.wheel(3000.0);
            s.settle();
            s.click(735.0, 260.0, PointerButton::Primary);
            s.save(out.join("recent-dark.png"));
            s.click(500.0, 230.0, PointerButton::Primary);
            s.save(out.join("recent-open-dark.png"));
            for _ in 0..12 {
                s.press(Key::ArrowDown, Modifiers::NONE);
            }
            s.save(out.join("recent-keys-dark.png"));
            s.press(Key::Home, Modifiers::NONE);
            s.settle();
            s.click(735.0, 108.0, PointerButton::Primary);
            s.point(300.0, 300.0);
            s.save(out.join("played-dark.png"));
            s.press(Key::Home, Modifiers::ALT);
            s.settle();
            s.click(500.0, 182.0, PointerButton::Primary);
            s.point(600.0, 520.0);
            s.save(out.join("playlist-dark.png"));
            s.wheel(-900.0);
            s.save(out.join("scrolled-dark.png"));
            // Upwards, so that the row has to come out from under the titles.
            for _ in 0..16 {
                s.press(Key::ArrowDown, Modifiers::NONE);
            }
            for _ in 0..8 {
                s.press(Key::ArrowUp, Modifiers::NONE);
            }
            s.save(out.join("keys-dark.png"));
            s.click(600.0, 400.0, PointerButton::Secondary);
            s.save(out.join("menu-dark.png"));
            s.press(Key::Escape, Modifiers::NONE);
            s.press(Key::K, Modifiers::COMMAND);
            s.frame(vec![Event::Text("harbour".into())]);
            std::thread::sleep(Duration::from_millis(200));
            s.save(out.join("search-dark.png"));
            s.press(Key::K, Modifiers::COMMAND);
            s.frame(vec![Event::Text("https://open.spotify.com/playlist/secret".into())]);
            std::thread::sleep(Duration::from_millis(400));
            s.settle();
            s.click(150.0, 200.0, PointerButton::Secondary);
            s.save(out.join("link-dark.png"));
            s.press(Key::Escape, Modifiers::NONE);
            s.press(Key::Escape, Modifiers::NONE);
            s.press(Key::N, Modifiers::NONE);
            s.point(1000.0, 190.0);
            s.save(out.join("next-dark.png"));
            s.press(Key::K, Modifiers::NONE);
            s.save(out.join("offer-dark.png"));
            s.press(Key::K, Modifiers::NONE);
            s.click(860.0, 764.0, PointerButton::Primary);
            s.save(out.join("devices-dark.png"));
            s.press(Key::Escape, Modifiers::NONE);
            s.app.allow_lyrics();
            s.press(Key::K, Modifiers::NONE);
            s.save(out.join("lyrics-dark.png"));
        });
        scope.spawn(|| {
            let mut s = Stage::new(&root.join("light"), &mock, Theme::Light, true, full);
            s.save(out.join("home-light.png"));
            s.point(300.0, 230.0);
            s.wheel(-5000.0);
            s.save(out.join("home-end-light.png"));
            s.click(735.0, 372.0, PointerButton::Primary);
            s.point(300.0, 230.0);
            s.save(out.join("albums-light.png"));
            s.click(270.0, 200.0, PointerButton::Primary);
            s.save(out.join("album-light.png"));
            s.press(Key::Home, Modifiers::ALT);
            s.settle();
            s.point(300.0, 230.0);
            s.wheel(3000.0);
            s.settle();
            s.wheel(-488.0);
            s.settle();
            s.click(735.0, 222.0, PointerButton::Primary);
            s.save(out.join("playlists-light.png"));
            s.press(Key::Home, Modifiers::ALT);
            s.settle();
            s.point(300.0, 230.0);
            s.wheel(3000.0);
            s.settle();
            s.click(690.0, 116.0, PointerButton::Primary);
            s.save(out.join("liked-light.png"));
            s.press(Key::Comma, Modifiers::COMMAND);
            s.save(out.join("settings-light.png"));
            for name in ["Design", "Playback", "Privacy", "Help"] {
                let at = s.ctx.read_response(egui::Id::unique(("part", name))).unwrap().rect.center();
                s.click(at.x, at.y, PointerButton::Primary);
                s.save(out.join(format!("settings-{}-light.png", name.to_lowercase())));
            }
            s.app.allow_lyrics();
            s.press(Key::K, Modifiers::NONE);
            s.frame(vec![Event::PointerMoved(pos2(1000.0, 300.0))]);
            for _ in 0..12 {
                s.wheel(-20.0);
            }
            s.save(out.join("lyrics-light.png"));
            let mut s = Stage::new(&root.join("large"), &mock, Theme::Light, true, vec2(2200.0, 1240.0));
            s.scale = 1.0;
            s.save(out.join("large-home-light.png"));
            s.click(990.0, 190.0, PointerButton::Primary);
            s.save(out.join("large-playlist-light.png"));
            s.press(Key::K, Modifiers::COMMAND);
            s.frame(vec![Event::Text("harbour".into())]);
            std::thread::sleep(Duration::from_millis(200));
            s.save(out.join("large-search-light.png"));
            s.press(Key::Escape, Modifiers::NONE);
            s.press(Key::Comma, Modifiers::COMMAND);
            s.save(out.join("large-settings-light.png"));
            s.press(Key::N, Modifiers::NONE);
            s.save(out.join("large-next-light.png"));
            editing(&out, &root);
            bars(&out, &root);
            let mut s = Stage::new(&root.join("full"), &mock, Theme::Dark, true, vec2(2560.0, 1400.0));
            s.scale = 1.0;
            s.save(out.join("full-home-dark.png"));
        });
    });

    // On the way from one page to another.
    let mut s = Stage::new(&root.join("moving"), &mock, Theme::Dark, true, full);
    s.click(500.0, 182.0, PointerButton::Primary);
    s.moving(Key::ArrowLeft, Modifiers::ALT, &out, "back-dark");
    s.moving(Key::ArrowRight, Modifiers::ALT, &out, "forward-dark");
    s.moving(Key::N, Modifiers::NONE, &out, "large-dark");
    s.moving(Key::K, Modifiers::NONE, &out, "words-dark");
    s.moving(Key::K, Modifiers::NONE, &out, "small-dark");
    let mut s = Stage::new(&root.join("moving-light"), &mock, Theme::Light, true, vec2(640.0, 460.0));
    s.click(200.0, 96.0, PointerButton::Primary);
    s.moving(Key::ArrowLeft, Modifiers::ALT, &out, "back-light");
    s.moving(Key::N, Modifiers::NONE, &out, "next-light");

    // Nothing is playing.
    let quiet = Mock::start(covers(), Duration::from_millis(1));
    quiet.script(|r| r.path.contains("me/player").then(|| (204, vec![], vec![])));
    let mut s = Stage::new(&root.join("quiet"), &quiet, Theme::Dark, true, full);
    s.save(out.join("quiet-dark.png"));
    s.press(Key::N, Modifiers::NONE);
    s.save(out.join("quiet-next-dark.png"));
    let mut s = Stage::new(&root.join("quiet-small"), &quiet, Theme::Dark, true, vec2(640.0, 460.0));
    s.save(out.join("small-quiet-dark.png"));

    // Signed in before Hush could show what was played.
    let old = Mock::start(covers(), Duration::from_millis(1));
    old.script(|r| {
        let no = br#"{"error":{"status":403,"message":"Insufficient client scope"}}"#;
        (r.path.contains("recently-played") || r.path.contains("me/top")).then(|| (403, vec![], no.to_vec()))
    });
    let mut s = Stage::new(&root.join("old"), &old, Theme::Dark, true, full);
    s.save(out.join("allow-dark.png"));
    s.click(66.0, 347.0, PointerButton::Primary);
    s.save(out.join("allowing-dark.png"));

    // Alone, so that nothing else is on the processor while it is measured.
    let mut s = Stage::new(&root.join("scroll"), &mock, Theme::Dark, true, full);
    s.click(200.0, 116.0, PointerButton::Primary);
    s.settle();
    s.point(500.0, 500.0);
    s.times.clear();
    for _ in 0..600 {
        s.wheel(-60.0);
        std::thread::sleep(Duration::from_millis(4));
    }
    s.times.sort();
    let at = |percent: usize| s.times[s.times.len() * percent / 100];
    println!("frame while scrolling 1,284 songs: median {:?}, slowest 1% {:?}", at(50), at(99));
    let _ = std::fs::remove_dir_all(root);
}
