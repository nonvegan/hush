//! Icons drawn as shapes, so they stay sharp at any scale and need no font or image file.

use eframe::egui::{Align2, Color32, FontId, Painter, Pos2, Rect, Shape, Stroke, StrokeKind, Vec2, pos2, vec2};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    Play,
    Pause,
    Next,
    Previous,
    Shuffle,
    Repeat,
    RepeatOne,
    Save,
    Saved,
    Device,
    Volume,
    Muted,
    Search,
    Settings,
    Back,
    Forward,
    Home,
    Library,
    Album,
    Heart,
    Panel,
    More,
    Close,
    Clock,
    Bars,
    Lyrics,
}

/// Draws into a 16 × 16 box around `center`, scaled by `size / 16`.
pub fn draw(painter: &Painter, icon: Icon, center: Pos2, size: f32, color: Color32, behind: Color32) {
    let k = size / 16.0;
    let at = |x: f32, y: f32| center + vec2(x - 8.0, y - 8.0) * k;
    let pen = Stroke::new(1.5 * k, color);
    let area = |x: f32, y: f32, w: f32, h: f32| Rect::from_min_size(at(x, y), vec2(w, h) * k);
    let line = |points: &[(f32, f32)]| {
        painter.add(Shape::line(points.iter().map(|(x, y)| at(*x, *y)).collect(), pen));
    };
    let solid = |points: &[(f32, f32)]| {
        let points = points.iter().map(|(x, y)| at(*x, *y)).collect();
        // The outline rounds the corners a little.
        painter.add(Shape::convex_polygon(points, color, Stroke::new(k, color)));
    };
    let bar = |x: f32, y: f32, w: f32, h: f32| {
        painter.rect_filled(area(x, y, w, h), k, color);
    };
    match icon {
        Icon::Play => solid(&[(4.5, 2.5), (13.5, 8.0), (4.5, 13.5)]),
        Icon::Pause => {
            bar(3.5, 2.5, 3.0, 11.0);
            bar(9.5, 2.5, 3.0, 11.0);
        }
        Icon::Next => {
            solid(&[(3.0, 3.0), (10.5, 8.0), (3.0, 13.0)]);
            bar(11.5, 2.5, 2.0, 11.0);
        }
        Icon::Previous => {
            solid(&[(13.0, 3.0), (13.0, 13.0), (5.5, 8.0)]);
            bar(2.5, 2.5, 2.0, 11.0);
        }
        Icon::Shuffle => {
            line(&[(1.0, 4.0), (4.0, 4.0), (10.0, 12.0), (14.5, 12.0)]);
            line(&[(1.0, 12.0), (4.0, 12.0), (5.6, 9.9)]);
            line(&[(8.4, 6.1), (10.0, 4.0), (14.5, 4.0)]);
            line(&[(12.5, 2.0), (14.7, 4.0), (12.5, 6.0)]);
            line(&[(12.5, 10.0), (14.7, 12.0), (12.5, 14.0)]);
        }
        Icon::Repeat | Icon::RepeatOne => {
            line(&[(10.0, 3.5), (3.5, 3.5), (1.5, 5.5), (1.5, 9.0)]);
            line(&[(6.0, 12.5), (12.5, 12.5), (14.5, 10.5), (14.5, 7.0)]);
            line(&[(8.5, 1.3), (10.7, 3.5), (8.5, 5.7)]);
            line(&[(7.5, 10.3), (5.3, 12.5), (7.5, 14.7)]);
            if icon == Icon::RepeatOne {
                painter.text(at(8.0, 8.0), Align2::CENTER_CENTER, "1", FontId::proportional(8.0 * k), color);
            }
        }
        Icon::Save => {
            painter.circle_stroke(center, 6.5 * k, pen);
            line(&[(8.0, 5.0), (8.0, 11.0)]);
            line(&[(5.0, 8.0), (11.0, 8.0)]);
        }
        Icon::Saved => {
            painter.circle_filled(center, 7.2 * k, color);
            let check = [(4.9, 8.2), (7.1, 10.4), (11.2, 5.9)].map(|(x, y)| at(x, y));
            painter.add(Shape::line(check.to_vec(), Stroke::new(1.6 * k, behind)));
        }
        Icon::Device => {
            painter.rect_stroke(area(1.5, 2.5, 13.0, 8.5), 1.5 * k, pen, StrokeKind::Middle);
            line(&[(5.0, 13.8), (11.0, 13.8)]);
        }
        Icon::Volume | Icon::Muted => {
            bar(1.5, 5.8, 3.0, 4.4);
            solid(&[(4.0, 5.8), (8.0, 2.8), (8.0, 13.2), (4.0, 10.2)]);
            if icon == Icon::Muted {
                line(&[(10.8, 6.0), (14.8, 10.0)]);
                line(&[(14.8, 6.0), (10.8, 10.0)]);
            } else {
                for radius in [3.2f32, 6.0] {
                    let arc = (-4..=4).map(|i| {
                        let angle = i as f32 * 0.21;
                        at(8.0, 8.0) + Vec2::angled(angle) * (radius + 0.6) * k
                    });
                    painter.add(Shape::line(arc.collect(), pen));
                }
            }
        }
        Icon::Search => {
            painter.circle_stroke(at(7.0, 7.0), 4.8 * k, pen);
            line(&[(10.6, 10.6), (14.2, 14.2)]);
        }
        Icon::Settings => {
            painter.circle_stroke(center, 2.2 * k, pen);
            painter.circle_stroke(center, 5.0 * k, pen);
            for turn in 0..8 {
                let out = Vec2::angled(turn as f32 * std::f32::consts::FRAC_PI_4) * k;
                painter.add(Shape::line(vec![center + out * 5.0, center + out * 7.2], Stroke::new(2.0 * k, color)));
            }
        }
        Icon::Back => line(&[(10.0, 3.0), (5.0, 8.0), (10.0, 13.0)]),
        Icon::Forward => line(&[(6.0, 3.0), (11.0, 8.0), (6.0, 13.0)]),
        Icon::Home => {
            line(&[(2.0, 7.4), (8.0, 2.2), (14.0, 7.4)]);
            line(&[(3.6, 6.4), (3.6, 13.8), (12.4, 13.8), (12.4, 6.4)]);
            line(&[(8.0, 13.8), (8.0, 9.8)]);
        }
        Icon::Library => {
            line(&[(2.5, 2.5), (2.5, 13.5)]);
            line(&[(6.5, 2.5), (6.5, 13.5)]);
            line(&[(10.0, 3.0), (13.8, 13.3)]);
        }
        Icon::Album => {
            painter.circle_stroke(center, 6.5 * k, pen);
            painter.circle_filled(center, 1.8 * k, color);
        }
        Icon::Heart => {
            // Two circles, and straight lines that leave them without a kink.
            let (r, tip) = (3.6f32, vec2(3.1, 7.9));
            let turn = (r / tip.length()).acos();
            let lean = tip.y.atan2(tip.x) + turn;
            let side = Vec2::angled(lean) * r;
            for x in [4.9, 11.1] {
                painter.circle_filled(at(x, 6.0), r * k, color);
            }
            let outline =
                [(4.9 + side.x, 6.0 + side.y), (4.9, 6.0), (11.1, 6.0), (11.1 - side.x, 6.0 + side.y), (8.0, 13.9)];
            let outline = outline.map(|(x, y)| at(x, y)).to_vec();
            painter.add(Shape::convex_polygon(outline, color, Stroke::NONE));
        }
        Icon::Panel => {
            painter.rect_stroke(area(1.5, 2.5, 13.0, 11.0), 1.5 * k, pen, StrokeKind::Middle);
            line(&[(9.8, 2.5), (9.8, 13.5)]);
        }
        Icon::More => {
            for x in [3.0, 8.0, 13.0] {
                painter.circle_filled(at(x, 8.0), 1.4 * k, color);
            }
        }
        Icon::Close => {
            line(&[(4.0, 4.0), (12.0, 12.0)]);
            line(&[(12.0, 4.0), (4.0, 12.0)]);
        }
        Icon::Clock => {
            painter.circle_stroke(center, 6.3 * k, pen);
            line(&[(8.0, 4.6), (8.0, 8.2), (10.6, 9.4)]);
        }
        Icon::Lyrics => {
            painter.circle_stroke(at(10.8, 5.2), 3.2 * k, pen);
            line(&[(7.9, 5.9), (2.2, 12.4), (3.6, 13.8), (10.1, 8.1)]);
        }
        Icon::Bars => {
            let base = pos2(0.0, 13.0);
            for (x, h) in [(2.5, 6.0), (6.75, 10.0), (11.0, 4.0)] {
                bar(x, base.y - h, 2.5, h);
            }
        }
    }
}
