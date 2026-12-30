//! What was played, day by day. Songs from one place share a row, which opens to show them.

use super::cards::{self, heart, sounding, what};
use super::edit::Own;
use super::lists::{self, Columns, INSET, Row, SONG, Show, Spot, count, menu, song};
use super::motion;
use super::widgets::{self, Art};
use super::{Act, App, Do, List, shelf_page};
use crate::api::Source;
use crate::clock;
use crate::engine::Playing;
use crate::icons::{self, Icon};
use crate::model::{Item, Kind, Shelf, Text, Track};
use crate::theme::Palette;
use eframe::egui::{Id, Key, Rect, Role, Ui, WidgetInfo, pos2, vec2};
use std::collections::{HashMap, HashSet};
use std::time::SystemTime;

const DAY: f32 = 50.0;
const GROUP: f32 = 60.0;
const COVER: f32 = 44.0;
/// How far the second cover looks out behind the first one.
const BEHIND: f32 = 6.0;

/// The oldest song in a group and whether it is about saving. Stays the same while a group grows.
pub(crate) type Name = (u64, bool);

/// What the keyboard can choose here.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Line {
    Group(Name),
    Song(Source, usize),
}

/// Songs of one day that belong together.
#[derive(Debug, PartialEq)]
struct Group {
    day: i64,
    /// The latest time.
    at: u64,
    name: Name,
    /// Where they were played from. Nothing if Spotify doesn't tell, or not what it's called.
    from: Option<Text>,
    /// Places in the list, each song once.
    songs: Vec<usize>,
}

impl Group {
    /// These were saved, not played.
    fn saved(&self) -> bool {
        self.name.1
    }

    fn source(&self) -> Source {
        if self.saved() { Source::Liked } else { Source::Played }
    }

    /// One song from nowhere doesn't need to be opened.
    fn single(&self) -> bool {
        self.from.is_none() && self.songs.len() == 1
    }
}

fn tracks(list: Option<&List>) -> impl Iterator<Item = (usize, &Track)> {
    list.into_iter().flat_map(|l| l.slots.iter().enumerate()).filter_map(|(index, slot)| match slot {
        Some(Item::Track(track)) if track.at > 0 => Some((index, track)),
        _ => None,
    })
}

/// Both lists have the latest first. A place comes once a day, and songs from nowhere stay between
/// the places they were played between.
fn group<'a>(
    played: impl Iterator<Item = (usize, &'a Track)>,
    saved: impl Iterator<Item = (usize, &'a Track)>,
    known: impl Fn(&str) -> bool,
    day: impl Fn(u64) -> i64,
) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    let mut heard = HashSet::new();
    let mut last = usize::MAX;
    let mut oldest = i64::MAX;
    let new =
        |track: &Track, day, from, saved| Group { day, at: track.at, name: (track.at, saved), from, songs: Vec::new() };
    for (index, track) in played {
        let today = day(track.at);
        oldest = today;
        let from = track.from.clone().filter(|uri| known(uri));
        let at = match &from {
            Some(_) => out.iter().rposition(|g| g.day == today && g.from == from),
            None => out.get(last).is_some_and(|g| g.day == today && g.from.is_none()).then_some(last),
        };
        last = at.unwrap_or(out.len());
        if at.is_none() {
            out.push(new(track, today, from, false));
        }
        out[last].name.0 = track.at;
        if heard.insert((last, &track.uri)) {
            out[last].songs.push(index);
        }
    }
    let first = out.len();
    for (index, track) in saved {
        let today = day(track.at);
        // Only as far back as there is something to go with it.
        if today < oldest || oldest == i64::MAX {
            break;
        }
        if out[first..].last().is_none_or(|g| g.day != today) {
            out.push(new(track, today, Some(Shelf::liked().uri().into()), true));
        }
        let group = out.last_mut().unwrap();
        group.name.0 = track.at;
        group.songs.push(index);
    }
    out.sort_by_key(|g| std::cmp::Reverse(g.at));
    out
}

/// The artists of these songs, each once.
fn artists<'a>(tracks: impl Iterator<Item = &'a Track>) -> String {
    let mut names: Vec<&str> = Vec::new();
    for artist in tracks.filter_map(|t| t.artists.first()) {
        // More than this never fits.
        if names.len() < 12 && !names.contains(&&*artist.name) {
            names.push(&artist.name);
        }
    }
    names.join(", ")
}

impl App {
    /// For pictures.
    #[cfg(feature = "mock")]
    pub fn show_played(&mut self) {
        self.open(super::Page::List(Source::Recent, None));
    }

    /// Draws the days, `above` below the top. Returns where the chosen row is.
    pub(super) fn days(&mut self, ui: &mut Ui, above: f32, acts: &mut Vec<Act>, p: Palette) -> Option<Rect> {
        self.want(&Source::Liked, 0..1);
        let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let today = self.clock.day(now);
        let liked = Shelf::liked();
        let mut places = HashMap::from([(liked.uri(), &liked)]);
        for slot in self.lists.get(&Source::Recent).into_iter().flat_map(|l| &l.slots) {
            if let Some(Item::Shelf(shelf)) = slot {
                places.insert(shelf.uri(), shelf);
            }
        }
        let list = |source: &Source| self.lists.get(source);
        let track = |source: &Source, index: usize| match list(source)?.slots.get(index)? {
            Some(Item::Track(track)) => Some(track),
            _ => None,
        };
        let groups = group(
            tracks(list(&Source::Played)),
            tracks(list(&Source::Liked)),
            |uri| places.contains_key(uri),
            // A clock that is a little behind doesn't make a day of its own.
            |at| self.clock.day(at).min(today),
        );

        let area = ui.max_rect();
        let clip = ui.clip_rect();
        let width = area.width();
        let show = Show::fitting(width, &Source::Played);
        let mut art = Art { covers: &mut self.covers, engine: &self.engine, p };
        let selected = self.views[self.at].selected;
        let mut chosen = None;
        let mut lines = Vec::new();
        let mut y = area.top() + above;
        let mut day = None;
        for group in &groups {
            if day.replace(group.day) != Some(group.day) {
                let middle = pos2(area.left() + lists::EDGE + 4.0, y + DAY - 20.0);
                if ui.is_rect_visible(Rect::from_min_size(pos2(area.left(), y), vec2(width, DAY))) {
                    widgets::text(ui, middle, &clock::name(group.day, today), 17.0, 700.0, p.text, width - 80.0);
                }
                y += DAY;
            }
            let rect = Rect::from_min_size(pos2(area.left(), y), vec2(width, GROUP)).shrink2(vec2(INSET, 0.0));
            y += GROUP;
            let open = !group.single() && self.unfolded.contains(&group.name);
            let here = selected == Some(lines.len());
            if here {
                // The first one brings the header back into sight.
                chosen = Some(if lines.is_empty() { rect.with_min_y(area.top()) } else { rect });
            }
            let source = group.source();
            if rect.intersects(clip) {
                let songs: Vec<&Track> = group.songs.iter().filter_map(|index| track(&source, *index)).collect();
                let look = Look {
                    group,
                    shelf: group.from.as_ref().and_then(|uri| places.get(&**uri)).copied(),
                    songs: &songs,
                    time: self.clock.time(group.at),
                    line: lines.len(),
                    chosen: here,
                    open,
                    show,
                    now: &self.now,
                    own: Own { pinned: &self.config.pinned, mine: self.edits.mine.as_deref() },
                    saved: &self.saved,
                };
                look.draw(ui, rect, &mut art, acts);
            }
            lines.push(match group.single() {
                true => Line::Song(source.clone(), group.songs[0]),
                false => Line::Group(group.name),
            });
            for (number, index) in group.songs.iter().enumerate().filter(|_| open) {
                let rect = Rect::from_min_size(pos2(area.left(), y), vec2(width, SONG)).shrink2(vec2(INSET, 0.0));
                y += SONG;
                let here = selected == Some(lines.len());
                if here {
                    chosen = Some(rect);
                }
                if let Some(track) = track(&source, *index).filter(|_| rect.intersects(clip)) {
                    let row = Row {
                        source: &source,
                        index: *index,
                        spot: Some(Spot { line: lines.len(), number: number + 1, time: self.clock.time(track.at) }),
                        chosen: here,
                        current: self.now.track.as_ref().is_some_and(|t| t.uri == track.uri),
                        playing: self.now.playing,
                        saved: self.saved.get(&track.uri).copied(),
                        solo: false,
                        enter: false,
                        mine: self.edits.mine.as_deref(),
                        list: None,
                        show,
                    };
                    song(ui, rect, Id::unique(("day song", group.name, *index)), track, &row, &mut art, acts);
                }
                lines.push(Line::Song(source.clone(), *index));
            }
        }
        self.lines = lines;
        ui.set_height(y - area.top() + 20.0);
        chosen
    }
}

/// A group, or a single song that looks like one.
struct Look<'a> {
    group: &'a Group,
    /// The place, if it has a name.
    shelf: Option<&'a Shelf>,
    songs: &'a [&'a Track],
    time: String,
    line: usize,
    chosen: bool,
    open: bool,
    show: Show,
    now: &'a Playing,
    own: Own<'a>,
    saved: &'a HashMap<Text, bool>,
}

impl Look<'_> {
    fn draw(&self, ui: &Ui, rect: Rect, art: &mut Art<'_>, acts: &mut Vec<Act>) {
        let Some(first) = self.songs.first() else { return };
        let p = art.p;
        let id = Id::unique(("day", self.group.name));
        let (saved, single) = (self.group.saved(), self.group.single());
        let (name, detail): (&str, String) = match self.shelf {
            Some(shelf) if saved => (&shelf.name, format!("{} added", count(self.songs.len(), "song"))),
            Some(shelf) => (&shelf.name, format!("{} · {} played", what(shelf), count(self.songs.len(), "song"))),
            None if single => (&first.name, format!("Song · {}", first.by)),
            None => (&format!("{} played", count(self.songs.len(), "song")), artists(self.songs.iter().copied())),
        };

        let response = widgets::press(ui, rect, id);
        response.widget_info(|| WidgetInfo::selected(Role::Button, true, self.chosen, name));
        let over = response.contains_pointer();
        let back = if self.chosen { p.chosen } else { p.hover };
        let back = if over || self.chosen { back } else { p.back };
        ui.painter().rect_filled(rect, 8.0, back);
        widgets::focus(ui, &response, p);

        let y = rect.center().y;
        let square = Rect::from_min_size(pos2(rect.left() + 12.0, y - COVER / 2.0), vec2(COVER, COVER));
        // A second cover says that there are more.
        let second = self.songs.iter().find(|t| t.cover != first.cover).filter(|_| self.shelf.is_none());
        if let Some(second) = second {
            art.draw(ui, square.shrink(4.0).translate(vec2(4.0 + BEHIND, 0.0)), second.cover.as_ref(), false);
            ui.painter().rect_filled(square.with_max_x(square.right() + 1.5), 4.0, back);
        }
        let round = self.shelf.is_some_and(|s| s.kind == Kind::Artist);
        match self.shelf {
            // The play button takes the place of the heart.
            Some(shelf) if shelf.kind == Kind::Liked && over => {}
            Some(shelf) if shelf.kind == Kind::Liked => heart(ui, square, 4.0, p),
            Some(shelf) => art.draw(ui, square, shelf.cover.as_ref(), round),
            None => art.draw(ui, square, first.cover.as_ref(), false),
        }

        // The cover plays: the place, or else these songs.
        let current = self.now.track.as_ref().is_some_and(|t| t.uri == first.uri);
        let plays = match self.shelf {
            Some(shelf) => sounding(self.now, &shelf.uri()),
            None => single && current && self.now.playing,
        };
        let play = |acts: &mut Vec<Act>| {
            acts.push(match self.shelf {
                Some(shelf) => cards::start(shelf, self.now),
                None if single && current => Act::Do(Do::Toggle),
                None => Act::Play(self.group.source(), self.group.songs[0]),
            });
        };
        let mut on_cover = false;
        if over && (self.shelf.is_some() || first.playable) {
            let (icon, label) = if plays { (Icon::Pause, "Pause") } else { (Icon::Play, "Play") };
            let button = widgets::press(ui, square, id.with("play"));
            button.widget_info(|| WidgetInfo::labeled(Role::Button, true, label));
            ui.painter().rect_filled(square, if round { COVER / 2.0 } else { 4.0 }, widgets::VEIL);
            icons::draw(ui.painter(), icon, square.center(), 14.0, widgets::ON_VEIL, p.side);
            on_cover = button.contains_pointer();
            if button.on_hover_text(label).clicked() {
                play(acts);
            }
        }

        let at = Columns::of(rect, self.show);
        let left = square.right() + BEHIND + 12.0;
        let room = at.added - left - 18.0;
        match self.shelf {
            Some(shelf) => {
                if widgets::link(ui, id.with("name"), pos2(left, y - 9.5), name, 14.0, 560.0, p.text, room).clicked() {
                    acts.push(Act::Open(shelf_page(shelf)));
                }
            }
            None => drop(widgets::text(ui, pos2(left, y - 9.5), name, 14.0, 560.0, p.text, room)),
        }
        widgets::text(ui, pos2(left, y + 10.0), &detail, 12.5, 400.0, p.dim, room);
        if self.show.added() {
            widgets::text(ui, pos2(at.added, y), &self.time, 13.0, 400.0, p.dim, at.end - at.added);
        }
        if plays {
            motion::bars(ui, pos2(at.save, y), 13.0, p.main);
        }
        if single {
            let time = crate::theme::clock(first.ms);
            widgets::text(ui, pos2(at.time - widgets::width(ui, &time, 13.0), y), &time, 13.0, 400.0, p.dim, 60.0);
        } else {
            let icon = if self.open { Icon::Fold } else { Icon::Unfold };
            icons::draw(ui.painter(), icon, pos2(at.time - 7.0, y), 13.0, if over { p.text } else { p.dim }, p.back);
        }

        let enter = response.has_focus() && ui.input(|i| i.key_pressed(Key::Enter));
        if (response.clicked() || enter) && !on_cover {
            acts.push(Act::Select(self.line));
            if !single {
                acts.push(Act::Unfold(self.group.name));
            }
        }
        if single && (response.double_clicked() || enter) && !on_cover {
            play(acts);
        }
        match self.shelf {
            Some(shelf) => cards::shelf_menu(&response, shelf, self.now, self.own, acts),
            None if single => {
                let (source, index) = (self.group.source(), self.group.songs[0]);
                let row = Row {
                    source: &source,
                    index,
                    spot: Some(Spot { line: self.line, number: 1, time: String::new() }),
                    chosen: self.chosen,
                    current,
                    playing: self.now.playing,
                    saved: self.saved.get(&first.uri).copied(),
                    solo: false,
                    enter: false,
                    mine: self.own.mine,
                    list: None,
                    show: self.show,
                };
                menu(&response, first, &row, acts);
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 24 * 3600;

    fn track(uri: &str, from: Option<&str>, at: u64) -> Track {
        Track { uri: uri.into(), from: from.map(Into::into), at, ..Track::missing() }
    }

    /// Each group as day, place and songs.
    fn told(played: &[Track], saved: &[Track]) -> Vec<(i64, String, Vec<usize>)> {
        let known = |uri: &str| uri != "secret";
        group(played.iter().enumerate(), saved.iter().enumerate(), known, |at| (at / DAY) as i64)
            .into_iter()
            .map(|g| {
                let from = g.from.as_deref().unwrap_or("-");
                (g.day, if g.saved() { format!("{from} saved") } else { from.into() }, g.songs)
            })
            .collect()
    }

    #[test]
    fn songs_are_grouped_by_day_and_place() {
        let mix = Some("mix");
        let played = [
            track("a", None, 2 * DAY + 90),
            // Without a name it is as good as nowhere.
            track("b", Some("secret"), 2 * DAY + 80),
            track("a", None, 2 * DAY + 70),
            track("c", mix, 2 * DAY + 60),
            track("d", None, 2 * DAY + 50),
            track("e", mix, 2 * DAY + 40),
            track("c", mix, 2 * DAY + 30),
            track("f", mix, DAY + 90),
            track("g", None, DAY + 80),
        ];
        let expected = |day, from: &str, songs: &[usize]| (day, from.to_owned(), songs.to_vec());
        let all = told(&played, &[]);
        assert_eq!(
            all,
            [
                expected(2, "-", &[0, 1]),
                expected(2, "mix", &[3, 5]),
                expected(2, "-", &[4]),
                expected(1, "mix", &[7]),
                expected(1, "-", &[8]),
            ]
        );
        // What was saved stands where it belongs, but not on days before the first song.
        let saved = [track("x", None, 2 * DAY + 55), track("y", None, 2 * DAY + 5), track("z", None, 50)];
        let all = told(&played, &saved);
        assert_eq!((all.len(), &all[2]), (6, &expected(2, "spotify:collection saved", &[0, 1])));
        assert!(told(&[], &saved).is_empty());
    }

    #[test]
    fn a_group_keeps_its_name_while_it_grows() {
        let songs = [track("a", None, 90), track("b", None, 80), track("c", None, 70)];
        let name = |songs: &[Track]| group(songs.iter().enumerate(), [].into_iter(), |_| true, |_| 0)[0].name;
        assert_eq!(name(&songs), name(&songs[1..]));
    }
}
