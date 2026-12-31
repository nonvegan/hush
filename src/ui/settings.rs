//! The settings: cards with one row for each thing.

use super::lists::EDGE;
use super::pages::{dim, title};
use super::{Act, App, Part, motion, widgets};
use crate::secret::{Place, Secret};
use crate::soloist::{self, Status};
use crate::startup;
use crate::theme::{self, Palette};
use crate::update::{self, State};
use eframe::egui::{
    self, Color32, CornerRadius, Frame, Grid, Id, Margin, Pos2, Rect, Response, RichText, Role, ScrollArea, Sense,
    Stroke, Ui, WidgetInfo, pos2, vec2,
};
use zeroize::Zeroize;

/// As wide as what is above it in a window of the usual size. Longer lines are hard to read.
const WIDTH: f32 = 736.0;
/// From the edge of a card to what is in it.
pub(super) const PAD: f32 = 16.0;
/// A row with nothing but its name.
pub(super) const ROW: f32 = 52.0;
/// Between two cards.
const APART: f32 = 12.0;

const PARTS: [(Part, &str); 5] = [
    (Part::General, "General"),
    (Part::Design, "Design"),
    (Part::Playback, "Playback"),
    (Part::Privacy, "Privacy"),
    (Part::Help, "Help"),
];

impl App {
    pub(crate) fn settings(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
        widgets::text(ui, pos2(head.left() + EDGE + 4.0, head.top() + 36.0), "Settings", 26.0, 750.0, p.text, 300.0);
        let (tabs, _) = ui.allocate_exact_size(vec2(ui.available_width(), 58.0), Sense::hover());
        let mut x = tabs.left() + EDGE + 4.0;
        for (part, name) in PARTS {
            let at = pos2(x, tabs.center().y);
            let pill = widgets::pill(ui, Id::unique(("part", name)), at, name, self.part == part, p);
            if pill.clicked() {
                self.part = part;
                self.leaving = false;
            }
            x = pill.rect.right() + 8.0;
        }
        ScrollArea::vertical().id_salt(("settings", self.part as u8)).auto_shrink(false).show(ui, |ui| {
            let side = EDGE as i8 + 4;
            Frame::NONE.inner_margin(Margin { left: side, right: side, top: 14, bottom: 8 }).show(ui, |ui| {
                ui.set_max_width(ui.available_width().min(WIDTH));
                ui.spacing_mut().item_spacing.y = 0.0;
                match self.part {
                    Part::General => self.general(ui, acts, p),
                    Part::Design => self.design(ui, p),
                    Part::Playback => self.playback(ui, acts, p),
                    Part::Privacy => self.privacy(ui, p),
                    Part::Help => self.help(ui, acts, p),
                }
            });
        });
    }

    fn general(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        // What is new comes first.
        let newer = matches!(self.updater.state(), State::Found(_));
        if newer {
            self.updates(ui, acts, p);
        }
        if cfg!(target_os = "macos") {
            card(ui, "Window", p, |ui| {
                let words = "Hush starts hidden. Click its Dock icon to open the window.";
                if switch(ui, "Start at login", words, self.autostart, p) {
                    if !startup::turn(!self.autostart) {
                        self.say("Couldn't change login settings. Make sure Hush is installed in Applications.");
                    }
                    self.autostart = startup::on();
                }
            });
        } else if cfg!(any(windows, feature = "mock")) {
            card(ui, "Window", p, |ui| {
                if switch(
                    ui,
                    "Start with Windows",
                    "Hush waits next to the clock until you open it.",
                    self.autostart,
                    p,
                ) {
                    if !startup::turn(!self.autostart) {
                        self.say("Windows didn't accept the change.");
                    }
                    self.autostart = startup::on();
                }
                let words = "Its icon stays next to the clock. Click it to open Hush, or right-click it to quit.";
                if switch(ui, "Keep running when closed", words, !self.config.quit_on_close, p) {
                    self.config.quit_on_close = !self.config.quit_on_close;
                    self.store();
                }
            });
        }
        if !newer {
            self.updates(ui, acts, p);
        }
        card(ui, "Account", p, |ui| self.account(ui, p));
    }

    fn account(&mut self, ui: &mut Ui, p: Palette) {
        if !self.leaving {
            let words = "Signing out deletes everything Hush keeps about this account.";
            if action(ui, "Signed in to Spotify", words, &[("sign out", "Sign out", false)], p) == Some("sign out") {
                self.leaving = true;
            }
            return;
        }
        let words = if self.config.local_playback {
            "This deletes your session, the lists, the covers and what you pinned. It also unpairs this computer."
        } else {
            "This deletes your session, the lists, the covers and what you pinned."
        };
        // "Cancel" is where the pointer is after the first click.
        let buttons = [("leave", "Sign out", true), ("stay", "Cancel", false)];
        match action(ui, "Sign out of Spotify?", words, &buttons, p) {
            Some("leave") => self.sign_out(),
            Some(_) => self.leaving = false,
            None => {}
        }
    }

    fn updates(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        card(ui, "Updates", p, |ui| {
            self.version(ui, acts, p);
            let words = "Asks GitHub after the start and once a day. GitHub sees your IP address, as any website does.";
            if switch(ui, "Look for updates by itself", words, self.config.updates, p) {
                self.config.updates = !self.config.updates;
                self.store();
                self.updater.daily(self.config.updates);
            }
        });
    }

    /// Which Hush this is, and the way to a newer one.
    fn version(&self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        let state = self.updater.state();
        let words = match &state {
            // So that the row keeps its height.
            State::Unasked => "Not checked since Hush was started.".into(),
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
        let buttons: Vec<_> = button.iter().map(|label| ("update", *label, matches!(state, State::Found(_)))).collect();
        if action(ui, concat!("Hush ", env!("CARGO_PKG_VERSION")), &words, &buttons, p).is_none() {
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

    fn playback(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        card(ui, "This computer", p, |ui| {
            let words = "Without the Spotify app, through Soloist, Spotify's own small player. Hush can control your phone, speakers and the Spotify app either way.";
            if switch(ui, "Play on this computer", words, self.config.local_playback, p) {
                self.config.local_playback = !self.config.local_playback;
                self.store();
                if self.config.local_playback {
                    self.engine.start_player(None);
                } else {
                    self.engine.stop_player();
                }
            }
            if self.config.local_playback {
                inside(ui, p, |ui| self.player_settings(ui, acts, p));
            }
        });
        card(ui, "Lyrics", p, |ui| {
            let words = "Sends the title, artist, album and length of the song while lyrics are open.";
            if switch(ui, "Look up lyrics on LRCLIB", words, self.config.lyrics, p) {
                self.config.lyrics = !self.config.lyrics;
                self.store();
            }
        });
    }

    fn privacy(&mut self, ui: &mut Ui, p: Palette) {
        card(ui, "Who Hush talks to", p, |ui| {
            fact(ui, "Spotify", "Sees what you play, as with any Spotify app.", "Always", p);
            let lyrics = if self.config.lyrics { "While lyrics are open" } else { "Off" };
            fact(ui, "LRCLIB", "Gets the title, artist, album and length of the song.", lyrics, p);
            let updates = if self.config.updates { "Once a day" } else { "When you check for updates" };
            fact(ui, "GitHub", "Says whether a newer Hush is out.", updates, p);
            fact(ui, "Analytics and crash reports", "", "None", p);
        });
        let place = self.engine.place();
        // The keychain may have stopped working since, but then the lists are still there.
        let keychain = [self.place, place].contains(&Some(Place::Keychain));
        card(ui, "What stays on this computer", p, |ui| {
            if keychain || cfg!(feature = "mock") {
                let words = "For a faster start, also of what you played last. Encrypted, up to 100 MB, and deleted when you turn this off or sign out.";
                if switch(ui, "Remember lists and covers", words, !self.config.no_cache, p) {
                    self.config.no_cache = !self.config.no_cache;
                    self.store();
                    self.engine.keep(!self.config.no_cache);
                }
            }
            let (words, answer) = whereabouts(place);
            fact(ui, "Your session", words, answer, p);
            if self.config.local_playback {
                let words = "Its own session, and up to 1 GB of encrypted songs. Signing out deletes both.";
                fact(ui, "Soloist", words, "In Hush's folder", p);
            }
            fact(ui, "What you search for", "", "Never written down", p);
            if self.config.cover_bars {
                fact(ui, "What the bars on the cover hear", "", "Never kept or sent", p);
            }
        });
    }

    fn help(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        if ui.available_width() >= 660.0 {
            ui.spacing_mut().item_spacing.x = APART;
            ui.columns_const(|[left, right]| {
                keys(left, "Playing", PLAYING, p);
                keys(right, "Getting around", AROUND, p);
            });
        } else {
            keys(ui, "Playing", PLAYING, p);
            keys(ui, "Getting around", AROUND, p);
        }
        card(ui, "Connection", p, |ui| self.connection(ui, acts, p));
    }

    /// What to look at when something loads slowly. Shows kinds of requests, never what they were about.
    fn connection(&self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        let recent = self.engine.requests();
        if recent.is_empty() {
            return fact(ui, "Nothing has been asked of Spotify yet", "", "", p);
        }
        let failed = recent.iter().filter(|r| r.failed()).count();
        let mut times: Vec<_> = recent.iter().map(|r| r.took).collect();
        times.sort();
        let usual = times[times.len() / 2].as_millis();
        let slowest = times[times.len() - 1].as_millis();
        let failures = if failed == 0 { "None failed".to_owned() } else { format!("{failed} failed") };
        let last =
            if recent.len() == 1 { "The last request".into() } else { format!("The last {} requests", recent.len()) };
        let words = format!("{failures}. Usually {usual} ms, at most {slowest} ms.");
        let id = Id::unique("requests");
        let open = ui.data(|data| data.get_temp(id).unwrap_or(false));
        let buttons = [("list", if open { "Hide" } else { "Show" }, false), ("copy", "Copy all", false)];
        match action(ui, &last, &words, &buttons, p) {
            Some("list") => drop(ui.data_mut(|data| data.insert_temp(id, !open))),
            Some(_) => acts.push(Act::Copy(recent.iter().map(|r| r.line() + "\n").collect())),
            None => {}
        }
        if !open {
            return;
        }
        inside(ui, p, |ui| {
            Grid::new("requests").num_columns(3).spacing(vec2(20.0, 3.0)).show(ui, |ui| {
                // Failures first, then the newest.
                let (bad, good): (Vec<_>, Vec<_>) = recent.iter().partition(|r| r.failed());
                for request in bad.into_iter().chain(good).take(12) {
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
        });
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

    /// How far the player on this computer is, and what to do next.
    fn player_settings(&mut self, ui: &mut Ui, acts: &mut Vec<Act>, p: Palette) {
        match self.player.clone() {
            Status::Ready => {
                says(ui, "Ready");
                dim(ui, &format!("This computer is called “{}” in Spotify's device list.", soloist::device()), p);
            }
            Status::Starting => dim(ui, "Starting…", p),
            Status::Saving => dim(ui, "Saving the key…", p),
            Status::NeedsPairing => {
                step(ui, 3, p);
                says(ui, "Connect your account");
                dim(
                    ui,
                    &format!(
                        "Open Spotify on a phone or computer in the same network, play a song, tap the devices button and choose “{}”. This is needed once.",
                        soloist::device()
                    ),
                    p,
                );
                dim(ui, "Not in the list? A firewall, a VPN or a guest network may be hiding it.", p);
                self.other_key(ui, acts);
            }
            Status::PairingStuck => {
                says(ui, "Spotify found Hush, but signing in isn't finishing");
                dim(
                    ui,
                    &format!(
                        "Choose “{}” from Spotify on your phone instead, in the same Wi-Fi. Spotify's computer app sometimes stays at “Connecting”. If the phone does too, try another key.",
                        soloist::device()
                    ),
                    p,
                );
                self.other_key(ui, acts);
            }
            Status::Refused(code) => {
                let (words, detail) = refusal(&code, self.engine.player_key_looks_right());
                says(ui, words);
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
                step(ui, 2, p);
                says(ui, "Give Soloist your personal API key");
                dim(
                    ui,
                    "Create one on Spotify's Soloist page and paste it here. It is not your app's Client ID or Client Secret. Hush passes it to Soloist and keeps no copy.",
                    p,
                );
                dim(
                    ui,
                    "Making a new key stops Soloist on every computer that uses the old one, so keep it somewhere safe.",
                    p,
                );
                self.key_form(ui, acts, p);
            }
            Status::NotFound | Status::Expired => {
                if self.player == Status::Expired {
                    says(ui, "This copy of Soloist has expired. Spotify limits each one to 90 days");
                } else {
                    // With a key it has been here before.
                    if self.engine.player_key_looks_right().is_none() {
                        step(ui, 1, p);
                    }
                    says(ui, "Install Soloist");
                }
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
                    says(ui, why);
                } else {
                    says(ui, "Not running");
                }
                if ui.button("Start").clicked() {
                    self.engine.start_player(None);
                }
                if matches!(self.player, Status::Failed(_)) {
                    self.other_key(ui, acts);
                }
            }
        }
    }
}

/// Where the session is, with an explanation if that isn't the usual place.
pub(super) fn whereabouts(place: Option<Place>) -> (&'static str, &'static str) {
    match place {
        Some(Place::Keychain) => ("", "In the system keychain"),
        Some(Place::PrivateFile) => ("The system keychain can't be used.", "In a file only your user can read"),
        None => (
            "It could not be saved. Hush tries again. Until then, the next start has to ask you to sign in.",
            "Not stored",
        ),
    }
}

/// Why connecting an account failed, and what to do about it.
pub(super) fn refusal(code: &str, key_looks_right: Option<bool>) -> (&'static str, &'static str) {
    if ["transport", "timeout", "network", "connection", "dns"].iter().any(|part| code.contains(part)) {
        return (
            "Soloist couldn't reach Spotify to sign in.",
            "The key isn't the problem. A VPN, a proxy, an antivirus program or an ad blocker may be stopping Soloist. Turn it off for a moment, click “Try again”, then choose Hush in Spotify again.",
        );
    }
    match key_looks_right {
        Some(false) => (
            "The saved key isn't a Soloist key.",
            "Soloist keys start with spak_ and come from Spotify's Soloist page. The Client ID and Client Secret of your app don't work here.",
        ),
        _ => (
            "Spotify refused to sign Soloist in.",
            "The key must start with spak_ and belong to the same Premium account that your phone uses. Making a new key on the page replaces the old one. If the key is right, click “Try again”, then choose Hush in Spotify again.",
        ),
    }
}

/// One of the three things to do before music comes out of this computer.
fn step(ui: &mut Ui, number: u8, p: Palette) {
    ui.label(RichText::new(format!("Step {number} of 3")).size(12.0).color(p.dim));
}

fn says(ui: &mut Ui, words: &str) {
    ui.add(egui::Label::new(theme::lines(words, 13.5, 500.0, 18.0, ui.available_width())));
}

/// What belongs together, with a heading.
pub(super) fn card(ui: &mut Ui, heading: &str, p: Palette, rows: impl FnOnce(&mut Ui)) {
    title(ui, heading, 14.0, p);
    ui.add_space(8.0);
    Frame::NONE.fill(p.hover).corner_radius(10).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        // What usually lies on the page lies on something brighter here.
        let look = ui.visuals_mut();
        look.text_edit_bg_color = Some(p.back);
        look.widgets.inactive.weak_bg_fill = p.chosen;
        look.widgets.hovered.weak_bg_fill = lit(p);
        look.widgets.active.weak_bg_fill = lit(p);
        rows(ui);
    });
    ui.add_space(24.0);
}

/// A button on a card, under the pointer.
fn lit(p: Palette) -> Color32 {
    p.chosen.lerp_to_gamma(p.text, 0.1)
}

/// Room for a row, below a thin line if there is one above it already.
pub(super) fn room(ui: &mut Ui, height: f32, p: Palette) -> Rect {
    let first = ui.cursor().top() - ui.max_rect().top() < 1.0;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
    if !first {
        ui.painter().hline(rect.shrink2(vec2(PAD, 0.0)).x_range(), rect.top(), Stroke::new(1.0, p.chosen));
    }
    rect
}

/// A row for more than words and a button.
fn inside(ui: &mut Ui, p: Palette, add: impl FnOnce(&mut Ui)) {
    let _ = room(ui, 1.0, p);
    Frame::NONE.inner_margin(Margin::symmetric(PAD as i8, 14)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
        add(ui);
    });
}

/// A row with its name and what it means, `end` narrower for what stands at its end. With an `id` all
/// of it can be clicked.
fn row(ui: &mut Ui, label: &str, detail: &str, end: f32, id: Option<Id>, p: Palette) -> (Rect, Option<Response>) {
    let width = (ui.available_width() - 2.0 * PAD - end).max(60.0);
    let detail = (!detail.is_empty())
        .then(|| ui.painter().layout_job(theme::lines(detail, 12.5, 400.0, 17.0, width.min(600.0))));
    let tall = detail.as_ref().map_or(0.0, |d| d.size().y);
    let rect = room(ui, if tall > 0.0 { tall + 46.0 } else { ROW }, p);
    let response = id.map(|id| widgets::press(ui, rect, id));
    if response.as_ref().is_some_and(Response::hovered) {
        ui.painter().rect_filled(rect.shrink(4.0), 7.0, p.hover.lerp_to_gamma(p.chosen, 0.6));
    }
    let first = if tall > 0.0 { rect.top() + 22.0 } else { rect.center().y };
    widgets::text(ui, pos2(rect.left() + PAD, first), label, 13.5, 500.0, p.text, width);
    if let Some(detail) = detail {
        ui.painter().galley(pos2(rect.left() + PAD, first + 11.0), detail, p.dim);
    }
    (rect.shrink2(vec2(PAD, 0.0)), response)
}

/// A setting to turn on and off. The whole row reacts. Returns true when it was clicked.
pub(super) fn switch(ui: &mut Ui, label: &str, detail: &str, on: bool, p: Palette) -> bool {
    let id = Id::unique(("switch", label));
    let (rect, response) = row(ui, label, detail, 60.0, Some(id), p);
    let Some(response) = response else { return false };
    response.widget_info(|| WidgetInfo::selected(Role::Switch, true, on, label));
    let time = if motion::unwanted() { 0.0 } else { 0.12 };
    let along = ui.ctx().animate_bool_with_time(id.with("along"), on, time);
    let track = Rect::from_center_size(rect.right_center() - vec2(18.0, 0.0), vec2(36.0, 20.0));
    let over = response.hovered();
    ui.painter().rect_filled(track, 10.0, p.main.gamma_multiply(along));
    if along < 1.0 {
        let pen = Stroke::new(1.25, if over { p.text } else { p.faint }.gamma_multiply(1.0 - along));
        ui.painter().rect_stroke(track, 10.0, pen, egui::StrokeKind::Inside);
    }
    let knob = pos2(egui::lerp(track.left() + 10.0..=track.right() - 10.0, along), track.center().y);
    let rest = if over { p.text } else { p.dim };
    ui.painter().circle_filled(knob, egui::lerp(5.0..=6.5, along), rest.lerp_to_gamma(p.ink, along));
    if response.has_focus() {
        ui.painter().rect_stroke(response.rect.shrink(4.0), 7.0, Stroke::new(1.5, p.text), egui::StrokeKind::Inside);
    }
    response.clicked()
}

/// Something to know, with the short answer at the end.
fn fact(ui: &mut Ui, label: &str, detail: &str, answer: &str, p: Palette) {
    let wide = if answer.is_empty() { 0.0 } else { widgets::width(ui, answer, 12.5) };
    let (rect, _) = row(ui, label, detail, wide + PAD, None, p);
    widgets::text(ui, rect.right_center() - vec2(wide, 0.0), answer, 12.5, 400.0, p.dim, wide + 1.0);
}

/// A row with buttons at its end: how to tell them apart, what they say, and whether it is the one to
/// click. Returns the one that was clicked.
fn action(
    ui: &mut Ui,
    label: &str,
    detail: &str,
    buttons: &[(&'static str, &str, bool)],
    p: Palette,
) -> Option<&'static str> {
    const GAP: f32 = 8.0;
    let wide: f32 = buttons.iter().map(|(_, words, _)| widgets::pill_width(ui, words) + GAP).sum();
    let (rect, _) = row(ui, label, detail, wide + 8.0, None, p);
    let mut right = rect.right_center();
    let mut clicked = None;
    for (id, words, strong) in buttons.iter().rev() {
        let left = right - vec2(widgets::pill_width(ui, words), 0.0);
        if button(ui, Id::unique(*id), left, words, *strong, p).clicked() {
            clicked = Some(*id);
        }
        right = left - vec2(GAP, 0.0);
    }
    clicked
}

/// Looks like the buttons of egui.
fn button(ui: &Ui, id: Id, left: Pos2, words: &str, strong: bool, p: Palette) -> Response {
    let color = if strong { p.ink } else { p.text };
    let area = Rect::from_min_size(left - vec2(0.0, 15.0), vec2(widgets::pill_width(ui, words), 30.0));
    let response = widgets::press(ui, area, id);
    response.widget_info(|| WidgetInfo::labeled(Role::Button, true, words));
    let fill = match (strong, response.hovered()) {
        (true, over) => p.main.lerp_to_gamma(p.hover, if over { 0.12 } else { 0.0 }),
        (_, true) => lit(p),
        _ => p.chosen,
    };
    ui.painter().rect_filled(area, 6.0, fill);
    widgets::focus(ui, &response, p);
    let galley = ui.painter().layout_job(theme::line(words, 13.0, 500.0, color, 240.0));
    ui.painter().galley(area.center() - galley.size() / 2.0, galley, color);
    response
}

/// What each key does. A word between two of them is not a key.
type Keys = &'static [(&'static str, &'static str)];

const PLAYING: Keys = &[
    ("Space", "Play or pause"),
    (ctrl!("", "← →"), "Previous or next song"),
    ("← →", "Back or forward 5 seconds"),
    (ctrl!("", "↑ ↓"), "Volume"),
    ("M", "Mute"),
    ("S", "Shuffle"),
    ("R", "Repeat"),
    ("L", "Save or remove the song"),
    ("↑ ↓ Enter", "Choose a row and play it"),
    ("Q", "Add the chosen song to the queue"),
    ("Alt ↑ ↓", "Move it in your playlist"),
    ("Delete", "Remove it from your playlist"),
    (ctrl!("", "Z"), "Undo that"),
];

const AROUND: Keys = &[
    (ctrl!("", "K or /"), "Search"),
    ("N", "Large cover and what comes next"),
    ("K", "Lyrics"),
    ("P", "Small window, and back"),
    ("Backspace or Alt ←", "Go back"),
    ("Alt →", "Go forward"),
    ("Alt Home", "Home"),
    (ctrl!("", ","), "Settings"),
    (ctrl!("", "R"), "Reload"),
    (ctrl!("", "Q"), "Quit"),
];

fn keys(ui: &mut Ui, heading: &str, keys: Keys, p: Palette) {
    card(ui, heading, p, |ui| {
        for (keys, what) in keys {
            let rect = room(ui, 38.0, p).shrink2(vec2(PAD, 0.0));
            let mut right = rect.right_center();
            for key in keys.split(' ').rev() {
                let plain = key == "or";
                let color = if plain { p.dim } else { p.text };
                let galley = ui.painter().layout_job(theme::line(key, 12.0, 500.0, color, 120.0));
                let wide = if plain { galley.size().x } else { (galley.size().x + 12.0).max(22.0) };
                let cap = Rect::from_min_size(right - vec2(wide, 11.0), vec2(wide, 22.0));
                if !plain {
                    ui.painter().rect_filled(cap, CornerRadius::same(5), p.chosen);
                }
                ui.painter().galley(cap.center() - galley.size() / 2.0, galley, color);
                right.x = cap.left() - if plain { 6.0 } else { 4.0 };
            }
            widgets::text(ui, rect.left_center(), what, 13.0, 400.0, p.text, right.x - rect.left() - 8.0);
        }
    });
}
