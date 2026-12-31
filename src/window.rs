//! Opens the window, connects it to the app, and hides it when only the icon should stay.

use crate::config::Paths;
use crate::engine::Engine;
use crate::icon;
use crate::instance::{Ask, Instance};
use crate::net::Net;
use crate::secret::Vault;
use crate::tray::Tray;
use crate::ui::{App, Do, mini};
use eframe::{EframeWinitApplication, UserEvent, egui};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, OnceLock};
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, EventLoop};
#[cfg(target_os = "macos")]
use winit::platform::macos::ActiveEventLoopExtMacOS;
use winit::window::WindowId;

#[derive(Default)]
pub struct Start {
    pub instance: Option<Instance>,
    /// Only the icon at first, if there can be one.
    pub background: bool,
    /// Prints how long the first frame took.
    pub timing: Option<Instant>,
}

#[cfg_attr(not(windows), allow(dead_code))]
pub(crate) enum Signal {
    Open,
    #[cfg(target_os = "macos")]
    Hide,
    Quit,
    /// Asks Spotify what is playing.
    Glance,
    /// The window was hidden and is about to be drawn again.
    Back,
    /// Plays or pauses, whichever it is that doesn't happen already.
    Play(bool),
    Do(Do),
}

/// Reaches the window from anywhere, also while it is hidden.
#[derive(Clone)]
pub(crate) struct Bell {
    tx: Sender<Signal>,
    ctx: Arc<OnceLock<egui::Context>>,
}

impl Bell {
    pub fn ring(&self, signal: Signal) {
        let _ = self.tx.send(signal);
        if let Some(ctx) = self.ctx.get() {
            ctx.request_repaint();
        }
    }
}

/// What the app and the event loop around it have to know of each other.
#[derive(Default)]
struct Shared {
    window: RefCell<Option<Arc<winit::window::Window>>>,
    hidden: Cell<bool>,
    /// Whether closing the window leaves the icon.
    stays: Cell<bool>,
    icon: Cell<bool>,
    ended: Cell<bool>,
    for_app: RefCell<Vec<Signal>>,
}

struct Window {
    app: App,
    shared: Rc<Shared>,
    bell: Bell,
    timing: Option<Instant>,
    /// What the system calls the window.
    title: String,
    /// The theme that the title bar has.
    #[cfg(windows)]
    dark: Option<bool>,
    /// Whether it is the small window, which Windows doesn't round by itself.
    #[cfg(windows)]
    round: bool,
    /// The media keys. From the first song on, so that the start doesn't wait for them.
    #[cfg(windows)]
    media: Option<crate::media::Media>,
    /// The buttons below the preview on the taskbar, from the first song on as well.
    #[cfg(windows)]
    buttons: Option<crate::taskbar::Buttons>,
    /// Asked for only once, also if they aren't there.
    #[cfg(windows)]
    media_asked: bool,
}

/// The icon at the size that Windows wants for `points` on this screen.
#[cfg(windows)]
fn picture(window: &winit::window::Window, points: f64) -> Option<winit::window::Icon> {
    let size = (points * window.scale_factor()).round() as u32;
    winit::window::Icon::from_rgba(icon::rgba(size), size, size).ok()
}

#[cfg(windows)]
impl Window {
    /// Gives the title bar the colour of the top of the window, which Windows 10 ignores.
    fn caption(&mut self, dark: bool) {
        use winit::platform::windows::{Color, WindowExtWindows};
        if self.dark.replace(dark) == Some(dark) {
            return;
        }
        let window = self.shared.window.borrow();
        let Some(window) = window.as_ref() else { return };
        let p = if dark { crate::theme::DARK } else { crate::theme::LIGHT };
        let [back, text, line] = [p.back, p.text, p.line].map(|c| Color::from_rgb(c.r(), c.g(), c.b()));
        window.set_title_background_color(Some(back));
        window.set_title_text_color(text);
        window.set_border_color(Some(line));
    }

    fn media(&mut self) {
        if self.app.now.track.is_some() && !std::mem::replace(&mut self.media_asked, true) {
            let window = self.shared.window.borrow();
            if let Some(window) = window.as_ref() {
                let (now, liked) = (&self.app.now, self.app.liked());
                self.media = crate::media::Media::new(window, &self.bell);
                self.buttons = crate::taskbar::Buttons::new(window, &self.bell, now, liked);
            }
        }
        if let Some(buttons) = &mut self.buttons {
            buttons.tell(&self.app.now, self.app.liked());
        }
        if let Some(media) = &mut self.media {
            media.tell(&self.app.now);
        }
    }

    /// Windows 10 has no round corners and ignores this.
    fn corners(&mut self) {
        use winit::platform::windows::{CornerPreference, WindowExtWindows};
        let round = self.app.mini.on;
        if std::mem::replace(&mut self.round, round) == round {
            return;
        }
        if let Some(window) = &*self.shared.window.borrow() {
            window.set_corner_preference(if round { CornerPreference::Round } else { CornerPreference::Default });
        }
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        // The window only goes away when nobody holds it any more.
        self.shared.window.take();
        self.shared.ended.set(true);
    }
}

impl eframe::App for Window {
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        // First, so that "Play or pause" in the menu knows what was found out when it opened.
        self.app.receive(ctx);
        for signal in self.shared.for_app.take() {
            match signal {
                Signal::Do(what) => self.app.act(what),
                Signal::Glance => self.app.glance(),
                Signal::Back => self.app.back(),
                Signal::Play(on) if on != self.app.now.playing => self.app.act(Do::Toggle),
                Signal::Play(_) => {}
                #[cfg(target_os = "macos")]
                Signal::Hide => {}
                Signal::Open | Signal::Quit => {}
            }
        }
        #[cfg(windows)]
        self.media();
        if self.app.mini.on {
            let screen = self.shared.window.borrow().as_ref().and_then(|window| window.current_monitor());
            self.app.mini.screen = screen.map(|screen| {
                let (at, size) = (screen.position(), screen.size());
                let [x, y, width, height] = [at.x as f32, at.y as f32, size.width as f32, size.height as f32];
                // In the same points as egui's position of the window.
                egui::Rect::from_min_size(egui::pos2(x, y), egui::vec2(width, height)) / ctx.pixels_per_point()
            });
        }
        let title = self.app.window_title();
        if title != self.title {
            if let Some(window) = &*self.shared.window.borrow() {
                window.set_title(&title);
            }
            self.title = title;
        }
        self.shared.stays.set(self.shared.icon.get() && !self.app.config.quit_on_close);
        if self.shared.hidden.get() && self.app.asks_for_device() {
            // Nothing to play on. Only the window can ask where.
            self.bell.ring(Signal::Open);
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _: &mut eframe::Frame) {
        #[cfg(windows)]
        self.caption(ui.visuals().dark_mode);
        #[cfg(target_os = "macos")]
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::W)) {
            self.bell.ring(Signal::Hide);
        }
        self.app.ui(ui);
        #[cfg(windows)]
        self.corners();
        if std::mem::take(&mut self.app.quit) {
            self.bell.ring(Signal::Quit);
        }
        if let Some(started) = self.timing.take() {
            eprintln!("first frame after {} ms", started.elapsed().as_millis());
        }
    }
}

/// OpenGL can return from two swaps close together on ProMotion displays. Keep
/// redraws on a steady cadence while still accepting input between frames.
#[cfg(target_os = "macos")]
#[derive(Default)]
struct Frames {
    interval: Option<std::time::Duration>,
    next: Option<Instant>,
    pending: Option<WindowId>,
}

#[cfg(target_os = "macos")]
impl Frames {
    fn defer(&mut self, id: WindowId, now: Instant) -> bool {
        let Some(interval) = self.interval else {
            *self = Self::default();
            return false;
        };
        let next = self.next.unwrap_or(now);
        if now < next {
            self.pending = Some(id);
            return true;
        }
        self.pending = None;
        // Keep small timer delays from accumulating. After a stall or idle time,
        // start a fresh interval instead of drawing several frames to catch up.
        self.next = Some(if now - next > interval / 2 { now + interval } else { next + interval });
        false
    }
}

/// Stands between the system and eframe. While only the icon is there, eframe is told that
/// something covers the window. It then draws nothing, and the app still hears its messages.
struct Host<'a> {
    #[cfg(target_os = "macos")]
    frames: Frames,
    inner: EframeWinitApplication<'a>,
    shared: Rc<Shared>,
    bell: Bell,
    signals: Receiver<Signal>,
    tray: Option<Tray>,
    background: bool,
}

impl Host<'_> {
    fn window(&self) -> Option<Arc<winit::window::Window>> {
        self.shared.window.borrow().clone()
    }

    fn hide(&mut self, event_loop: &ActiveEventLoop) {
        let Some(window) = self.window() else { return };
        window.set_visible(false);
        self.shared.hidden.set(true);
        self.inner.window_event(event_loop, window.id(), WindowEvent::Occluded(true));
    }

    fn open(&mut self, event_loop: &ActiveEventLoop) {
        let Some(window) = self.window() else { return };
        let minimized = window.is_minimized() != Some(false);
        if self.shared.hidden.replace(false) {
            if minimized {
                // Its first time. The other way round it would show up, vanish and show up again.
                window.set_visible(true);
                window.set_minimized(false);
            }
            self.shared.for_app.borrow_mut().push(Signal::Back);
            // Draws first, so that the window doesn't appear empty.
            self.inner.window_event(event_loop, window.id(), WindowEvent::Occluded(false));
            window.set_visible(true);
        } else if minimized {
            window.set_minimized(false);
        }
        window.focus_window();
    }

    /// Windows shows another size on the taskbar than on the title bar.
    #[cfg(windows)]
    fn paint(&self) {
        if let Some(window) = self.window() {
            use winit::platform::windows::WindowExtWindows;
            window.set_window_icon(picture(&window, 16.0));
            window.set_taskbar_icon(picture(&window, 32.0));
        }
    }

    /// Carries out what came in since the last event.
    fn settle(&mut self, event_loop: &ActiveEventLoop) {
        if self.shared.ended.get() {
            // eframe waits for one more event, and a hidden window may never get one.
            return event_loop.exit();
        }
        while let Ok(signal) = self.signals.try_recv() {
            match signal {
                Signal::Open => self.open(event_loop),
                #[cfg(target_os = "macos")]
                Signal::Hide => event_loop.hide_application(),
                Signal::Quit => {
                    if let Some(window) = self.window() {
                        self.inner.window_event(event_loop, window.id(), WindowEvent::CloseRequested);
                    }
                }
                other => self.shared.for_app.borrow_mut().push(other),
            }
        }
    }
}

impl ApplicationHandler<UserEvent> for Host<'_> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.tray.is_none() {
            self.tray = Tray::new(&self.bell);
            self.shared.icon.set(self.tray.is_some());
        }
        let hidden = self.tray.is_some() && std::mem::take(&mut self.background);
        self.shared.hidden.set(hidden);
        self.inner.resumed(event_loop);
        if hidden {
            self.hide(event_loop);
        }
        #[cfg(windows)]
        self.paint();
        self.settle(event_loop);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        #[cfg(target_os = "macos")]
        if let Some(window) = self.window().filter(|w| w.id() == id) {
            match event {
                WindowEvent::Moved(_) | WindowEvent::ScaleFactorChanged { .. } => {
                    self.frames.interval = None;
                }
                WindowEvent::Occluded(true) | WindowEvent::Destroyed => {
                    self.frames = Frames::default();
                }
                WindowEvent::RedrawRequested => {
                    if self.frames.interval.is_none() {
                        self.frames.interval = window
                            .current_monitor()
                            .and_then(|screen| screen.refresh_rate_millihertz())
                            .filter(|&rate| rate > 0)
                            .map(|rate| std::time::Duration::from_secs_f64(1000.0 / f64::from(rate)));
                    }
                    if self.frames.defer(id, Instant::now()) {
                        return;
                    }
                }
                _ => {}
            }
        }
        match event {
            #[cfg(target_os = "macos")]
            WindowEvent::RedrawRequested if self.background => {
                // eframe makes the window visible on the first frame.
                self.background = false;
                self.inner.window_event(event_loop, id, event);
                event_loop.hide_application();
            }
            // Let macOS restore the window from the Dock. An explicit Quit goes
            // straight to eframe in settle(), bypassing this close handler.
            #[cfg(target_os = "macos")]
            WindowEvent::CloseRequested if self.window().is_some_and(|w| w.id() == id) => event_loop.hide_application(),
            WindowEvent::CloseRequested if self.shared.stays.get() => self.hide(event_loop),
            // The system's own idea of it doesn't count while only the icon is there.
            WindowEvent::Occluded(_) if self.shared.hidden.get() => {}
            event => self.inner.window_event(event_loop, id, event),
        }
        self.settle(event_loop);
    }

    fn new_events(&mut self, event_loop: &ActiveEventLoop, cause: StartCause) {
        self.inner.new_events(event_loop, cause);
        self.settle(event_loop);
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        self.inner.user_event(event_loop, event);
        self.settle(event_loop);
    }

    fn device_event(&mut self, event_loop: &ActiveEventLoop, id: DeviceId, event: DeviceEvent) {
        self.inner.device_event(event_loop, id, event);
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        self.inner.about_to_wait(event_loop);
        #[cfg(target_os = "macos")]
        if let (Some(id), Some(next)) = (self.frames.pending, self.frames.next) {
            use winit::event_loop::ControlFlow;
            if Instant::now() >= next {
                self.window_event(event_loop, id, WindowEvent::RedrawRequested);
            } else {
                match event_loop.control_flow() {
                    ControlFlow::Poll => {}
                    ControlFlow::WaitUntil(time) if time <= next => {}
                    _ => event_loop.set_control_flow(ControlFlow::WaitUntil(next)),
                }
            }
        }
    }

    fn suspended(&mut self, event_loop: &ActiveEventLoop) {
        self.inner.suspended(event_loop);
    }

    fn exiting(&mut self, event_loop: &ActiveEventLoop) {
        self.inner.exiting(event_loop);
    }

    fn memory_warning(&mut self, event_loop: &ActiveEventLoop) {
        self.inner.memory_warning(event_loop);
    }
}

pub fn run(net: Net, vault: Vault, paths: Paths, start: Start) -> eframe::Result {
    // Keep the native Windows icons and let macOS select the bundle icon for the Dock.
    let icon = if cfg!(any(windows, target_os = "macos")) {
        egui::IconData::default()
    } else {
        egui::IconData { rgba: icon::rgba(64), width: 64, height: 64 }
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Hush")
            .with_app_id("hush")
            .with_icon(icon)
            .with_inner_size(mini::START)
            .with_min_inner_size(mini::SMALLEST),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    let (tx, signals) = mpsc::channel();
    let bell = Bell { tx, ctx: Arc::default() };
    if let Some(instance) = start.instance {
        let bell = bell.clone();
        instance.serve(move |ask| {
            bell.ring(match ask {
                Ask::Open => Signal::Open,
                Ask::Quit => Signal::Quit,
            });
        });
    }
    let shared = Rc::new(Shared::default());
    let mut builder = EventLoop::<UserEvent>::with_user_event();
    #[cfg(target_os = "macos")]
    if start.background {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        builder.with_activate_ignoring_other_apps(false);
    }
    let event_loop = builder.build()?;
    let (ours, ring) = (shared.clone(), bell.clone());
    let create: eframe::AppCreator<'_> = Box::new(move |cc| {
        let window = cc.winit_window().cloned();
        if let Some(window) = window.as_ref().filter(|_| ours.hidden.get()) {
            // eframe shows a new window with its first frame. It draws none for a minimized one.
            window.set_minimized(true);
        }
        *ours.window.borrow_mut() = window;
        let _ = ring.ctx.set(cc.egui_ctx.clone());
        let ctx = cc.egui_ctx.clone();
        let engine = Engine::new(net, vault, paths.clone(), move || ctx.request_repaint());
        #[cfg_attr(not(feature = "mock"), expect(unused_mut))]
        let mut app = App::new(engine, paths);
        // The demo makes no sound that could be heard.
        #[cfg(feature = "mock")]
        app.make_up_music();
        app.setup(&cc.egui_ctx);
        Ok(Box::new(Window {
            app,
            shared: ours,
            bell: ring,
            timing: start.timing,
            title: String::new(),
            #[cfg(windows)]
            dark: None,
            #[cfg(windows)]
            round: false,
            #[cfg(windows)]
            media: None,
            #[cfg(windows)]
            buttons: None,
            #[cfg(windows)]
            media_asked: false,
        }))
    });
    let inner = eframe::create_native("hush", options, create, &event_loop);
    let mut host = Host {
        #[cfg(target_os = "macos")]
        frames: Frames::default(),
        inner,
        shared,
        bell,
        signals,
        tray: None,
        background: start.background,
    };
    event_loop.run_app(&mut host)?;
    Ok(())
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn redraws_keep_the_display_cadence_and_restart_after_idle() {
    use std::time::Duration;
    let interval = Duration::from_secs_f64(1.0 / 120.0);
    let mut frames = Frames { interval: Some(interval), ..Frames::default() };
    let id = WindowId::dummy();
    let start = Instant::now();
    assert!(!frames.defer(id, start));
    assert!(frames.defer(id, start + interval / 3));
    assert!(frames.defer(id, start + interval / 2));
    assert_eq!(frames.pending, Some(id));
    assert!(!frames.defer(id, start + interval + Duration::from_micros(300)));
    assert_eq!(frames.pending, None);
    assert_eq!(frames.next, Some(start + 2 * interval));
    let later = start + Duration::from_secs(3);
    assert!(!frames.defer(id, later));
    assert_eq!(frames.next, Some(later + interval));
}
