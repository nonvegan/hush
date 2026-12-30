//! The first start.

use super::{Act, App, Stage, widgets};
use crate::auth::REDIRECT;
use crate::config::valid_client_id;
use crate::theme::{self, Palette};
use eframe::egui::{self, CentralPanel, Frame, RichText, ScrollArea, Ui, vec2};

const DASHBOARD: &str = "https://developer.spotify.com/dashboard";
const WIDTH: f32 = 520.0;
/// About as tall as the first page is.
const TALL: f32 = 420.0;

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
}

pub(super) fn title(ui: &mut Ui, words: &str, size: f32, p: Palette) {
    let width = ui.available_width();
    ui.label(theme::line(words, size, 650.0, p.text, width));
}

fn step(ui: &mut Ui, number: &str, words: &str, p: Palette) {
    title(ui, &format!("{number}.  {words}"), 14.5, p);
}

pub(super) fn dim(ui: &mut Ui, words: &str, p: Palette) {
    ui.label(RichText::new(words).color(p.dim));
}
