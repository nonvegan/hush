//! First start and settings.

use super::lists::EDGE;
use super::{Act, App, Part, Stage, widgets};
use crate::auth::REDIRECT;
use crate::config::{Theme, valid_client_id};
use crate::secret::{Place, Secret};
use crate::soloist::{self, Status};
use crate::startup;
use crate::theme::{self, Palette};
use crate::update::{self, State};
use eframe::egui::{
    self, CentralPanel, Frame, Grid, Id, RichText, Role, ScrollArea, Sense, Stroke, Ui, WidgetInfo, pos2, vec2,
};
use zeroize::Zeroize;

const DASHBOARD: &str = "https://developer.spotify.com/dashboard";
const WIDTH: f32 = 520.0;
/// About as tall as the first page is.
const TALL: f32 = 420.0;
const ROW: f32 = 48.0;

impl App {
    pub(crate) fn welcome(&mut self, ui: &mut Ui) {
        let p = theme::palette(ui);
        let Stage::Welcome { waiting, trouble } = &self.stage else { return };
        let (waiting, trouble) = (waiting.clone(), trouble.clone());
        let mut acts = Vec::new();
        CentralPanel::no_frame().frame(Frame::NONE.fill(p.back)).show(ui, |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let side = ((ui.available_width() - WIDTH) / 2.0).max(24.0);
                let column = ui.max_rect().shrink2(vec2(side, 0.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(column), |ui| {
                    // Lines up text with the taller buttons next to it.
                    ui.spacing_mut().interact_size.y = 31.0;
                    ui.spacing_mut().item_spacing.y = 8.0;
                    // A little above the middle.
                    ui.add_space(((ui.ctx().content_rect().height() - TALL) * 0.36).max(24.0));
                    title(ui, "Hush", 28.0, p);
                    dim(ui, "A quiet Spotify player. Setting it up takes a few minutes, once.", p);
                    ui.add_space(18.0);
                    match &waiting {
                        Some(link) => self.waiting(ui, link, &mut acts, p),
                        None => self.steps(ui, trouble.as_deref(), &mut acts, p),
                    }
                });
            });
        });
        let ctx = ui.ctx().clone();
        self.run(&ctx, acts);
    }

    fn steps(&mut self, ui: &mut Ui, trouble: Option<&str>, acts: &mut Vec<Act>, p: Palette) {
        step(ui, "1", "Create an app on Spotify's developer dashboard", p);
        dim(
            ui,
            "Spotify asks everyone to use their own. Any name works. Choose Web API when it asks. You need Premium.",
            p,
        );
        if ui.button("Open the dashboard").clicked() {
            acts.push(Act::Link(DASHBOARD.into()));
        }
        ui.add_space(14.0);
        step(ui, "2", "Give the app this Redirect URI", p);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.label(RichText::new(REDIRECT).color(p.text));
            if ui.button("Copy").clicked() {
                acts.push(Act::Copy(REDIRECT.into()));
            }
        });
        ui.add_space(14.0);
        step(ui, "3", "Paste the app's Client ID", p);
        let mut go = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let field = egui::TextEdit::singleline(&mut self.config.client_id)
                .hint_text(RichText::new("32 letters and digits").color(p.faint))
                .margin(egui::Margin::symmetric(10, 7))
                .char_limit(64)
                .desired_width(330.0);
            let response = ui.add(field);
            let id = self.config.client_id.trim();
            let ready = valid_client_id(id);
            let entered = response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            go = ui.add_enabled(ready, widgets::primary("Sign in", p)).clicked() || entered && ready;
        });
        if let Some(why) = trouble {
            ui.add_space(4.0);
            ui.label(RichText::new(why).color(p.text));
        } else if !self.config.client_id.trim().is_empty() && !valid_client_id(self.config.client_id.trim()) {
            dim(ui, "A Client ID has exactly 32 characters, 0–9 and a–f.", p);
        }
        ui.add_space(18.0);
        dim(
            ui,
            "You sign in on Spotify's own page. Hush never sees your password, and it doesn't need the Client Secret.",
            p,
        );
        if go {
            self.config.client_id = self.config.client_id.trim().to_ascii_lowercase();
            self.store();
            let id = self.config.client_id.clone();
            self.engine.sign_in(&id, !self.config.no_cache);
        }
    }

    fn waiting(&mut self, ui: &mut Ui, link: &str, acts: &mut Vec<Act>, p: Palette) {
        ui.label(RichText::new("Finish signing in in your browser.").color(p.text));
        dim(ui, "This window continues by itself.", p);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if ui.button("Open the page again").clicked() {
                acts.push(Act::Link(link.to_owned()));
            }
            if ui.button("Copy link").clicked() {
                acts.push(Act::Copy(link.to_owned()));
            }
            if ui.button("Cancel").clicked() {
                self.engine.cancel_sign_in();
                self.stage = Stage::Welcome { waiting: None, trouble: None };
            }
        });
    }

    pub(crate) fn settings(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
        widgets::text(ui, pos2(head.left() + EDGE + 4.0, head.top() + 36.0), "Settings", 26.0, 750.0, p.text, 300.0);
        let (tabs, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
        let mut x = tabs.left() + EDGE + 4.0;
        for (part, name) in [
            (Part::General, "General"),
            (Part::Computer, "This computer"),
            (Part::Privacy, "Privacy"),
            (Part::Help, "Help"),
        ] {
            let at = pos2(x, tabs.center().y);
            let pill = widgets::pill(ui, Id::unique(("part", name)), at, name, self.part == part, p);
            if pill.clicked() {
                self.part = part;
                self.leaving = false;
            }
            x = pill.rect.right() + 8.0;
        }
        ScrollArea::vertical().id_salt(("settings", self.part as u8)).auto_shrink(false).show(ui, |ui| {
            Frame::NONE.inner_margin(egui::Margin { left: EDGE as i8 + 4, right: 24, top: 6, bottom: 30 }).show(
                ui,
                |ui| {
                    ui.set_max_width(WIDTH + 40.0);
                    match self.part {
                        Part::General => self.general(ui, acts, p),
                        Part::Computer => {
                            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
                            self.player_settings(ui, acts, p);
                        }
                        Part::Privacy => self.privacy(ui, p),
                        Part::Help => self.help(ui, acts, p),
                    }
                },
            );
        });
    }

    fn general(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
        widgets::text(ui, rect.left_center(), "Theme", 13.5, 500.0, p.text, 200.0);
        ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.line));
        let mut x = rect.right();
        for (theme, name) in [(Theme::Dark, "Dark"), (Theme::Light, "Light"), (Theme::System, "System")] {
            x -= widgets::pill_width(ui, name);
            let at = pos2(x, rect.center().y);
            if widgets::pill(ui, Id::unique(("theme", name)), at, name, self.config.theme == theme, p).clicked() {
                self.config.theme = theme;
                self.apply_theme(ui.ctx());
                self.store();
            }
            x -= 6.0;
        }

        if cfg!(any(windows, feature = "mock")) {
            if option(ui, "Start with Windows", "", self.autostart, p) {
                if !startup::turn(!self.autostart) {
                    self.say("Windows didn't accept the change.");
                }
                self.autostart = startup::on();
            }
            let words = "Its icon stays next to the clock. Click it to open Hush, or right-click it to quit.";
            if option(ui, "Keep running when closed", words, !self.config.quit_on_close, p) {
                self.config.quit_on_close = !self.config.quit_on_close;
                self.store();
            }
        }
        if self.place == Some(Place::Keychain) || cfg!(feature = "mock") {
            let words = "For a faster start. Encrypted, up to 100 MB, and deleted when you turn this off or sign out.";
            if option(ui, "Remember lists and covers", words, !self.config.no_cache, p) {
                self.config.no_cache = !self.config.no_cache;
                self.store();
                self.engine.keep(!self.config.no_cache);
            }
        }
        let words = "Sends the title, artist, album and length of the song while lyrics are open.";
        if option(ui, "Look up lyrics on LRCLIB", words, self.config.lyrics, p) {
            self.config.lyrics = !self.config.lyrics;
            self.store();
        }
        let words = "Asks GitHub after the start and once a day. GitHub sees your IP address, as any website does.";
        if option(ui, "Look for updates", words, self.config.updates, p) {
            self.config.updates = !self.config.updates;
            self.store();
            self.updater.daily(self.config.updates);
        }
        self.version(ui, acts, p);
    }

    /// Which Hush this is, and the way to a newer one.
    fn version(&self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        let state = self.updater.state();
        let words = match &state {
            State::Unasked => String::new(),
            State::Asking => "Asking GitHub…".into(),
            State::Latest => "This is the latest one.".into(),
            State::Found(new) if self.updates_itself => format!("{new} is out. Updating restarts Hush."),
            State::Found(new) => format!("{new} is out."),
            State::Fetching(new) => format!("Downloading {new}…"),
            State::Installing(new) => format!("Installing {new}. Hush restarts in a moment."),
            State::Failed(why, _) => why.clone(),
        };
        let button = match &state {
            State::Unasked | State::Latest => Some("Check for updates"),
            State::Found(_) | State::Failed(_, Some(_)) if !self.updates_itself => Some("Open the download page"),
            State::Found(_) => Some("Update"),
            State::Failed(..) => Some("Try again"),
            State::Asking | State::Fetching(_) | State::Installing(_) => None,
        };
        let room = button.map_or(0.0, |label| widgets::pill_width(ui, label) + 16.0);
        let width = (ui.available_width() - room).min(480.0);
        let words =
            (!words.is_empty()).then(|| ui.painter().layout_job(theme::lines(&words, 12.5, 400.0, 17.0, width)));
        let tall = words.as_ref().map_or(0.0, |words| words.size().y);
        let size = vec2(ui.available_width(), if tall > 0.0 { tall + 44.0 } else { ROW });
        let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
        let first = if tall > 0.0 { rect.top() + 21.0 } else { rect.center().y };
        let name = concat!("Hush ", env!("CARGO_PKG_VERSION"));
        widgets::text(ui, pos2(rect.left(), first), name, 13.5, 500.0, p.text, width);
        if let Some(words) = words {
            ui.painter().galley(pos2(rect.left(), first + 11.0), words, p.dim);
        }
        let Some(label) = button else { return };
        let at = pos2(rect.right() - widgets::pill_width(ui, label), rect.center().y);
        if !widgets::pill(ui, Id::unique("update"), at, label, matches!(state, State::Found(_)), p).clicked() {
            return;
        }
        match state {
            State::Found(_) | State::Failed(_, Some(_)) if !self.updates_itself => {
                acts.push(Act::Link(update::PAGE.into()));
            }
            State::Found(new) | State::Failed(_, Some(new)) => self.updater.install(new),
            _ => self.updater.look(),
        }
    }

    fn privacy(&mut self, ui: &mut Ui, p: Palette) {
        ui.spacing_mut().item_spacing = vec2(8.0, 12.0);
        dim(
            ui,
            "Hush talks only to Spotify, to LRCLIB if you turn lyrics on, and to GitHub when it looks for updates. It has no analytics and no crash reports.",
            p,
        );
        dim(
            ui,
            match self.place {
                Some(Place::Keychain) => {
                    "Your session is in the system keychain. What you played last comes from Spotify and is kept only encrypted, with the lists Hush remembers. What you search for is never written down."
                }
                _ => {
                    "No system keychain was found, so your session is in a file only your user can read. What you play or search for is not written down."
                }
            },
            p,
        );
        dim(
            ui,
            if self.config.local_playback {
                "Spotify still sees what you play, as with any Spotify app. Its player, Soloist, keeps its own session and up to 1 GB of encrypted songs in Hush's folder. Signing out here deletes both."
            } else {
                "Spotify still sees what you play, as with any Spotify app."
            },
            p,
        );
        ui.add_space(4.0);
        if !self.leaving {
            if ui.button("Sign out").clicked() {
                self.leaving = true;
            }
            return;
        }
        if self.config.local_playback {
            ui.label(RichText::new("This also unpairs this computer.").color(p.text));
        }
        ui.horizontal(|ui| {
            if ui.add(widgets::primary("Sign out", p)).clicked() {
                self.sign_out();
            }
            if ui.button("Cancel").clicked() {
                self.leaving = false;
            }
        });
    }

    fn help(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        title(ui, "Keyboard", 14.5, p);
        Grid::new("keys").num_columns(2).spacing(vec2(28.0, 6.0)).show(ui, |ui| {
            for (keys, what) in KEYS {
                ui.label(RichText::new(*keys).color(p.text));
                ui.label(RichText::new(*what).color(p.dim));
                ui.end_row();
            }
        });
        ui.add_space(18.0);
        title(ui, "Connection", 14.5, p);
        self.connection(ui, acts, p);
    }

    /// What to look at when something loads slowly. Shows kinds of requests, never what they were about.
    fn connection(&self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        let recent = self.engine.requests();
        if recent.is_empty() {
            return dim(ui, "Nothing has been asked of Spotify yet.", p);
        }
        let failed = recent.iter().filter(|r| r.failed()).count();
        let mut times: Vec<_> = recent.iter().map(|r| r.took).collect();
        times.sort();
        let usual = times[times.len() / 2].as_millis();
        let slowest = times[times.len() - 1].as_millis();
        let failures = if failed == 0 { "none failed".to_owned() } else { format!("{failed} failed") };
        let last =
            if recent.len() == 1 { "The last request".into() } else { format!("The last {} requests", recent.len()) };
        dim(ui, &format!("{last}: {failures}. Usually {usual} ms, at most {slowest} ms."), p);
        Grid::new("requests").num_columns(3).spacing(vec2(20.0, 3.0)).show(ui, |ui| {
            // Failures first, then the newest.
            let (bad, good): (Vec<_>, Vec<_>) = recent.iter().partition(|r| r.failed());
            for request in bad.into_iter().chain(good).take(8) {
                let result = match &request.result {
                    Ok(status) => status.to_string(),
                    Err(why) => why.clone(),
                };
                let color = if request.failed() { p.text } else { p.dim };
                for words in [&request.what, &result, &format!("{} ms", request.took.as_millis())] {
                    ui.label(RichText::new(words).size(12.0).color(color));
                }
                ui.end_row();
            }
        });
        if ui.button("Copy all").clicked() {
            acts.push(Act::Copy(recent.iter().map(|r| r.line() + "\n").collect()));
        }
    }

    fn other_key(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        ui.horizontal(|ui| {
            if ui.button("Use another key").clicked() {
                self.player = Status::NeedsKey;
            }
            self.details(ui, acts);
        });
    }

    fn details(&self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let button = ui.button("Copy details");
        if button.on_hover_text("What Soloist says about connecting. No key, names or music.").clicked() {
            acts.push(Act::Copy(self.engine.player_report(&self.player)));
        }
    }

    fn key_form(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        if ui.button("Open the key page").clicked() {
            acts.push(Act::Link(soloist::KEY_PAGE.into()));
        }
        let mut save = false;
        ui.horizontal(|ui| {
            let field = egui::TextEdit::singleline(&mut *self.key)
                .password(true)
                .margin(egui::Margin::symmetric(10, 7))
                .hint_text(RichText::new("Soloist API key").color(p.faint))
                .desired_width(330.0);
            ui.add(field);
            let key = self.key.trim();
            let ready = !key.is_empty()
                && key.len() <= 4096
                && key.bytes().all(|b| b.is_ascii_graphic())
                && key != self.config.client_id;
            save = ui.add_enabled(ready, widgets::primary("Save", p)).clicked();
        });
        let key = self.key.trim();
        if key.len() >= soloist::KEY_START.len() && !key.starts_with(soloist::KEY_START) {
            let words = if key.len() == 32 && key.bytes().all(|b| b.is_ascii_hexdigit()) {
                "This is a Client ID or Client Secret. A Soloist key starts with spak_ and comes from another page."
            } else {
                "This doesn't look like a Soloist key. Those start with spak_."
            };
            ui.label(RichText::new(words).color(p.text));
        }
        if save {
            let key = Secret::new(self.key.trim().to_owned());
            self.key.zeroize();
            self.engine.save_player_key(None, key);
        }
    }

    fn player_settings(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        if !self.config.local_playback {
            dim(
                ui,
                "Hush can already control your phone, speakers and the Spotify app. To hear music from this computer without the Spotify app, it uses Soloist, Spotify's own small player.",
                p,
            );
            ui.add_space(4.0);
            if ui.add(widgets::primary("Turn on", p)).clicked() {
                self.config.local_playback = true;
                self.store();
                self.engine.start_player(None);
            }
            return;
        }
        match self.player.clone() {
            Status::Ready => dim(ui, "Ready. This computer is called “Hush” in Spotify's device list.", p),
            Status::Starting => dim(ui, "Starting…", p),
            Status::Saving => dim(ui, "Saving the key…", p),
            Status::NeedsPairing => {
                ui.label(RichText::new("One step left: connect your account.").color(p.text));
                dim(
                    ui,
                    "Open Spotify on a phone or computer in the same network, play a song, tap the devices button and choose “Hush”. This is needed once.",
                    p,
                );
                dim(ui, "Not in the list? A firewall, a VPN or a guest network may be hiding it.", p);
                self.other_key(ui, acts);
            }
            Status::PairingStuck => {
                ui.label(RichText::new("Spotify found Hush, but signing in isn't finishing.").color(p.text));
                dim(
                    ui,
                    "Choose “Hush” from Spotify on your phone instead, in the same Wi-Fi. Spotify's computer app sometimes stays at “Connecting”. If the phone does too, try another key.",
                    p,
                );
                self.other_key(ui, acts);
            }
            Status::Refused(code) => {
                let (words, detail) = refusal(&code, self.engine.player_key_looks_right());
                ui.label(RichText::new(words).color(p.text));
                dim(ui, detail, p);
                if !code.is_empty() {
                    ui.label(RichText::new(format!("Spotify's answer: {code}")).size(12.0).color(p.faint));
                }
                ui.horizontal(|ui| {
                    // After one refusal Soloist turns down every further attempt until it starts again.
                    if ui.button("Try again").clicked() {
                        self.engine.start_player(None);
                    }
                    self.details(ui, acts);
                });
                self.key_form(ui, acts, p);
            }
            Status::NeedsKey => {
                ui.label(RichText::new("Soloist needs your personal API key.").color(p.text));
                dim(
                    ui,
                    "Create one on Spotify's Soloist page and paste it here. It is not your app's Client ID or Client Secret. Hush passes it to Soloist and keeps no copy.",
                    p,
                );
                self.key_form(ui, acts, p);
            }
            Status::NotFound | Status::Expired => {
                let words = if self.player == Status::Expired {
                    "This copy of Soloist has expired. Spotify limits each one to 90 days."
                } else {
                    "Soloist isn't installed yet."
                };
                ui.label(RichText::new(words).color(p.text));
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    dim(ui, "Download it from Spotify and unpack it into", p);
                    let place = egui::Label::new(RichText::new(soloist::PLACE).color(p.text).underline());
                    let place = ui.add(place.sense(egui::Sense::click()).selectable(false));
                    if place.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Open this folder").clicked()
                    {
                        acts.push(Act::SoloistFolder);
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button("Open the download page").clicked() {
                        acts.push(Act::Link(soloist::DOWNLOAD.into()));
                    }
                    if ui.button("Look again").clicked() {
                        self.engine.start_player(None);
                    }
                });
            }
            Status::Off | Status::Failed(_) => {
                if let Status::Failed(why) = &self.player {
                    ui.label(RichText::new(why).color(p.text));
                } else {
                    dim(ui, "Not running.", p);
                }
                if ui.button("Start").clicked() {
                    self.engine.start_player(None);
                }
                if matches!(self.player, Status::Failed(_)) {
                    self.other_key(ui, acts);
                }
            }
        }
        if ui.button("Turn off").clicked() {
            self.config.local_playback = false;
            self.store();
            self.engine.stop_player();
        }
    }
}

/// Why connecting an account failed, and what to do about it.
pub(super) fn refusal(code: &str, key_looks_right: Option<bool>) -> (&'static str, &'static str) {
    if ["transport", "timeout", "network", "connection", "dns"].iter().any(|part| code.contains(part)) {
        return (
            "Soloist couldn't reach Spotify to sign in.",
            "The key isn't the problem. A VPN, a proxy, an antivirus program or an ad blocker may be stopping Soloist. Turn it off for a moment, click “Try again”, then choose “Hush” in Spotify again.",
        );
    }
    match key_looks_right {
        Some(false) => (
            "The saved key isn't a Soloist key.",
            "Soloist keys start with spak_ and come from Spotify's Soloist page. The Client ID and Client Secret of your app don't work here.",
        ),
        _ => (
            "Spotify refused to sign Soloist in.",
            "The key must start with spak_ and belong to the same Premium account that your phone uses. Making a new key on the page replaces the old one. If the key is right, click “Try again”, then choose “Hush” in Spotify again.",
        ),
    }
}

const KEYS: &[(&str, &str)] = &[
    ("Space", "Play or pause"),
    (ctrl!("", "K  or  /"), "Search"),
    ("↑ ↓  Enter", "Choose a row and play it"),
    ("← →", "Back or forward 5 seconds"),
    (ctrl!("", "← →"), "Previous or next song"),
    (ctrl!("", "↑ ↓"), "Volume"),
    ("L", "Save or remove the current song"),
    ("Q", "Add the chosen song to the queue"),
    ("S,  R", "Shuffle, repeat"),
    ("M", "Mute"),
    ("N", "Large cover and what comes next"),
    ("K", "Lyrics"),
    ("P", "Small window on top of others, and back"),
    ("Backspace  or  Alt ←", "Go back"),
    ("Alt Home", "Home"),
    (ctrl!("", "R"), "Reload"),
    (ctrl!("", ","), "Settings"),
    (ctrl!("", "Q"), "Quit"),
];

fn title(ui: &mut Ui, words: &str, size: f32, p: Palette) {
    let width = ui.available_width();
    ui.label(theme::line(words, size, 650.0, p.text, width));
}

/// A setting to turn on and off. The whole row reacts. Returns true when it was clicked.
fn option(ui: &mut Ui, label: &str, detail: &str, on: bool, p: Palette) -> bool {
    let detail = (!detail.is_empty()).then(|| ui.painter().layout_job(theme::lines(detail, 12.5, 400.0, 17.0, 480.0)));
    let tall = detail.as_ref().map_or(0.0, |d| d.size().y);
    let size = vec2(ui.available_width(), if tall > 0.0 { tall + 44.0 } else { ROW });
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| WidgetInfo::selected(Role::CheckBox, true, on, label));
    let first = if tall > 0.0 { rect.top() + 21.0 } else { rect.center().y };
    widgets::text(ui, pos2(rect.left(), first), label, 13.5, 500.0, p.text, rect.width() - 40.0);
    if let Some(detail) = detail {
        ui.painter().galley(pos2(rect.left(), first + 11.0), detail, p.dim);
    }
    widgets::check(ui, pos2(rect.right() - 8.0, rect.center().y), on, response.hovered(), p);
    ui.painter().hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, p.line));
    widgets::focus(ui, &response, p);
    response.clicked()
}

fn step(ui: &mut Ui, number: &str, words: &str, p: Palette) {
    title(ui, &format!("{number}.  {words}"), 14.5, p);
}

fn dim(ui: &mut Ui, words: &str, p: Palette) {
    ui.label(RichText::new(words).color(p.dim));
}
