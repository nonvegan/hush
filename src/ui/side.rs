//! The left column: the library, with names or as covers only.

use super::widgets::{self, Art, Button};
use super::{Act, App, Page, shelf_page};
use crate::api::Source;
use crate::icons::{self, Icon};
use crate::model::{Covers, Item, Text};
use crate::theme;
use eframe::egui::{self, Frame, Id, Panel, Rect, Response, Role, ScrollArea, Sense, Ui, WidgetInfo, pos2, vec2};

const ROW: f32 = 54.0;
const COVER: f32 = 40.0;

struct Entry<'a> {
    name: &'a str,
    detail: &'a str,
    /// Drawn instead of a cover.
    icon: Option<Icon>,
    cover: Option<&'a Covers>,
    here: bool,
    plays: bool,
}

impl App {
    pub(crate) fn side(&mut self, ui: &mut Ui, acts: &mut Vec<Act>) {
        let p = theme::palette(ui);
        let room = ui.available_width() >= 860.0;
        let narrow = self.config.narrow_library || !room;
        Panel::left(if narrow { "rail" } else { "side" })
            .exact_size(if narrow { 68.0 } else { 252.0 })
            .resizable(false)
            .show_separator_line(false)
            .frame(Frame::NONE.fill(p.side).inner_margin(egui::Margin { left: 7, right: 7, top: 0, bottom: 4 }))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                let (head, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
                let at = pos2(head.left() + 27.0, head.center().y - 2.0);
                if room {
                    let label = if narrow { "Show names (Ctrl B)" } else { "Show covers only (Ctrl B)" };
                    let button = Button { icon: Icon::Library, size: 16.0, label, on: false };
                    if widgets::button(ui, Id::unique("library"), at, &button, p, p.side).clicked() {
                        acts.push(Act::Library);
                    }
                } else {
                    icons::draw(ui.painter(), Icon::Library, at, 16.0, p.faint, p.side);
                }
                if !narrow {
                    widgets::text(ui, at + vec2(32.0, 0.0), "Your library", 14.0, 600.0, p.text, 160.0);
                }
                self.library(ui, narrow, acts);
            });
    }

    fn library(&mut self, ui: &mut Ui, narrow: bool, acts: &mut Vec<Act>) {
        let p = theme::palette(ui);
        let fixed = [("Liked Songs", Icon::Heart, Source::Liked), ("Albums", Icon::Album, Source::Albums)];
        let count = self.lists.get(&Source::Playlists).map_or(0, |l| l.slots.len());
        let failed = self.lists.get(&Source::Playlists).and_then(|l| l.failed.as_ref()).map(ToString::to_string);
        let sounding = self.now.context.clone().filter(|_| self.now.playing);
        let page = self.view().page.clone();
        let mut art = Art { covers: &mut self.covers, engine: &self.engine, p };
        let mut seen = 0..1;
        let mut again = false;
        let rows = fixed.len() + count + usize::from(failed.is_some());
        use egui::scroll_area::ScrollBarVisibility::{AlwaysHidden, VisibleWhenNeeded};
        let bar = if narrow { AlwaysHidden } else { VisibleWhenNeeded };
        let area = ScrollArea::vertical().id_salt("library").auto_shrink(false).scroll_bar_visibility(bar);
        area.show_rows(ui, ROW, rows, |ui, range| {
            seen = range.start.saturating_sub(fixed.len())..range.end.saturating_sub(fixed.len()).max(1);
            for index in range {
                if let Some((name, icon, source)) = fixed.get(index) {
                    let total = self.lists.get(source).and_then(|l| l.total);
                    let (kind, unknown) = match source {
                        Source::Liked => ("song", "Songs you saved"),
                        _ => ("album", "Albums you saved"),
                    };
                    let detail = total.map_or(unknown.to_owned(), |n| super::lists::count(n, kind));
                    let here = matches!(&page, Page::List(s, _) if s == source);
                    let entry = Entry { name, detail: &detail, icon: Some(*icon), cover: None, here, plays: false };
                    if row(ui, Id::unique(("library", index)), &entry, narrow, &mut art).1 {
                        acts.push(Act::Open(Page::List(source.clone(), None)));
                    }
                    continue;
                }
                let index = index - fixed.len();
                if let Some(why) = &failed {
                    let entry = Entry {
                        name: "Try again",
                        detail: why,
                        icon: Some(Icon::Repeat),
                        cover: None,
                        here: false,
                        plays: false,
                    };
                    again |= row(ui, Id::unique("playlists-again"), &entry, narrow, &mut art).1;
                    continue;
                }
                let slot = self.lists.get(&Source::Playlists).and_then(|l| l.slots.get(index)?.as_ref());
                let Some(Item::Shelf(shelf)) = slot else {
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
                    ui.painter().rect_filled(tile(rect), 4.0, p.hover);
                    continue;
                };
                let detail = shelf.count.map_or_else(|| shelf.detail.to_string(), |n| super::lists::count(n, "song"));
                let entry = Entry {
                    name: &shelf.name,
                    detail: &detail,
                    icon: None,
                    cover: shelf.cover.as_ref(),
                    here: matches!(&page, Page::List(Source::Playlist(id), _) if *id == shelf.id),
                    plays: sounding.as_ref().is_some_and(|c: &Text| **c == *shelf.uri()),
                };
                let (response, clicked) = row(ui, Id::unique(("playlist", index)), &entry, narrow, &mut art);
                super::cards::shelf_menu(&response, shelf, &self.now, acts);
                if clicked && !shelf.id.is_empty() {
                    acts.push(Act::Open(shelf_page(shelf)));
                }
            }
        });
        if again {
            self.lists.remove(&Source::Playlists);
        }
        self.want(&Source::Playlists, seen.start..seen.end + 30);
    }
}

fn tile(row: Rect) -> Rect {
    Rect::from_center_size(pos2(row.left() + 27.0, row.center().y), vec2(COVER, COVER))
}

/// Reacts when the button goes down rather than up, which feels about a tenth of a second faster.
fn row(ui: &mut Ui, id: Id, entry: &Entry<'_>, narrow: bool, art: &mut Art<'_>) -> (Response, bool) {
    let p = art.p;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover());
    let response = ui.interact(rect, id, Sense::click());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, entry.here, entry.name));
    let fill = match (entry.here, response.hovered()) {
        (true, _) => Some(p.chosen),
        (_, true) => Some(p.hover),
        _ => None,
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, 8.0, fill);
    }
    let square = tile(rect);
    match entry.icon {
        Some(icon) => {
            ui.painter().rect_filled(square, 4.0, if entry.here { p.side } else { p.chosen });
            icons::draw(ui.painter(), icon, square.center(), 17.0, p.text, p.chosen);
        }
        None => art.draw(ui, square, entry.cover, false),
    }
    widgets::focus(ui, &response, p);
    if !narrow {
        let left = square.right() + 12.0;
        let room = rect.right() - left - if entry.plays { 32.0 } else { 10.0 };
        let y = rect.center().y;
        let lift = if entry.detail.is_empty() { 0.0 } else { 9.0 };
        widgets::text(ui, pos2(left, y - lift), entry.name, 13.5, 500.0, p.text, room);
        if !entry.detail.is_empty() {
            widgets::text(ui, pos2(left, y + 9.5), entry.detail, 12.0, 400.0, p.dim, room);
        }
        if entry.plays {
            icons::draw(ui.painter(), Icon::Bars, pos2(rect.right() - 17.0, y), 12.0, p.text, p.side);
        }
    } else if entry.plays {
        let badge = square.right_bottom() - vec2(12.0, 12.0);
        ui.painter().circle_filled(badge, 9.0, p.side);
        icons::draw(ui.painter(), Icon::Bars, badge, 9.0, p.text, p.side);
    }
    let pressed = response.is_pointer_button_down_on() && ui.input(|i| i.pointer.primary_pressed());
    let clicked = pressed || response.clicked();
    let response = if narrow { response.on_hover_text(entry.name) } else { response };
    (response, clicked)
}
