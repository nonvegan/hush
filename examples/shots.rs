//! Draws every screen without a window or a graphics card, against the stand-in server.
//!
//!     cargo run --release --features mock --example shots -- out-folder
//!
//! Also prints how long the interface needs per frame.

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
            time: Some(self.start.elapsed().as_secs_f64()),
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

fn main() {
    let out = PathBuf::from(std::env::args().nth(1).expect("give a folder for the pictures"));
    std::fs::create_dir_all(&out).unwrap();
    let root = std::env::temp_dir().join(format!("hush-shots-{}", std::process::id()));
    let mock = Mock::start(covers(), Duration::from_millis(1));
    let full = vec2(1280.0, 800.0);

    // The library: Liked Songs at 121, Albums at 175, playlists from 229, 54 apart.
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let mut s = Stage::new(&root.join("welcome"), &mock, Theme::Dark, false, full);
            s.save(out.join("welcome-dark.png"));
            let mut s = Stage::new(&root.join("small"), &mock, Theme::Dark, true, vec2(640.0, 460.0));
            s.save(out.join("small-home-dark.png"));
            s.click(34.0, 337.0, PointerButton::Primary);
            s.save(out.join("small-playlist-dark.png"));
            s.press(Key::K, Modifiers::NONE);
            s.press(Key::Tab, Modifiers::NONE);
            s.save(out.join("lyrics-offer-dark.png"));
            s.app.allow_lyrics();
            s.save(out.join("small-lyrics-dark.png"));
        });
        scope.spawn(|| {
            let mut s = Stage::new(&root.join("dark"), &mock, Theme::Dark, true, full);
            s.point(700.0, 110.0);
            s.save(out.join("home-dark.png"));
            s.click(100.0, 337.0, PointerButton::Primary);
            s.point(600.0, 520.0);
            s.save(out.join("playlist-dark.png"));
            s.frame(vec![Event::MouseWheel {
                unit: egui::MouseWheelUnit::Point,
                delta: vec2(0.0, -900.0),
                phase: egui::TouchPhase::Move,
                modifiers: Modifiers::NONE,
                source: egui::MouseWheelSource::Wheel,
            }]);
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
            s.press(Key::Escape, Modifiers::NONE);
            s.app.allow_lyrics();
            s.press(Key::K, Modifiers::NONE);
            s.save(out.join("lyrics-dark.png"));
        });
        scope.spawn(|| {
            let mut s = Stage::new(&root.join("light"), &mock, Theme::Light, true, full);
            s.save(out.join("home-light.png"));
            s.click(100.0, 175.0, PointerButton::Primary);
            s.point(370.0, 200.0);
            s.save(out.join("albums-light.png"));
            s.click(370.0, 200.0, PointerButton::Primary);
            s.save(out.join("album-light.png"));
            s.press(Key::B, Modifiers::COMMAND);
            s.click(34.0, 121.0, PointerButton::Primary);
            s.save(out.join("liked-light.png"));
            s.press(Key::Comma, Modifiers::COMMAND);
            s.save(out.join("settings-light.png"));
            for (x, name) in [(170.0, "computer"), (290.0, "privacy"), (370.0, "help")] {
                s.click(68.0 + x, 54.0 + 87.0, PointerButton::Primary);
                s.save(out.join(format!("settings-{name}-light.png")));
            }
            s.app.allow_lyrics();
            s.press(Key::K, Modifiers::NONE);
            s.frame(vec![Event::PointerMoved(pos2(600.0, 400.0))]);
            for _ in 0..12 {
                s.frame(vec![Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: vec2(0.0, -20.0),
                    phase: egui::TouchPhase::Move,
                    modifiers: Modifiers::NONE,
                    source: egui::MouseWheelSource::Wheel,
                }]);
            }
            s.save(out.join("lyrics-light.png"));
        });
    });

    // Alone, so that nothing else is on the processor while it is measured.
    let mut s = Stage::new(&root.join("scroll"), &mock, Theme::Dark, true, full);
    s.click(100.0, 121.0, PointerButton::Primary);
    s.settle();
    s.point(700.0, 500.0);
    s.times.clear();
    for _ in 0..600 {
        s.frame(vec![Event::MouseWheel {
            unit: egui::MouseWheelUnit::Point,
            delta: vec2(0.0, -60.0),
            phase: egui::TouchPhase::Move,
            modifiers: Modifiers::NONE,
            source: egui::MouseWheelSource::Wheel,
        }]);
        std::thread::sleep(Duration::from_millis(4));
    }
    s.times.sort();
    let at = |percent: usize| s.times[s.times.len() * percent / 100];
    println!("frame while scrolling 1,284 songs: median {:?}, slowest 1% {:?}", at(50), at(99));
    let _ = std::fs::remove_dir_all(root);
}
