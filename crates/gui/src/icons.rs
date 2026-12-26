//! The symbols of the program, drawn as lines on a grid of 24 by 24.
//!
//! They share one line width and the cut corner of the RAVNUX design, and
//! stay sharp at every size because no pictures are involved.

use eframe::egui::{emath::Rot2, vec2, Color32, Painter, Pos2, Rect, Shape, Stroke};

/// Commands: `M x y` starts a line, `L x y` continues it, `Z` closes it,
/// `O x y r` is a circle, `D x y r` a filled dot, `A x y r from to` an arc
/// in degrees.
pub type Icon = &'static str;

pub const INBOX: Icon = "M 3 13 L 6 4 L 16 4 L 18.6 6.6 L 21 13 L 21 20 L 3 20 Z M 3 13 L 8.5 13 L 10 16 L 14 16 L 15.5 13 L 21 13";
pub const UNREAD: Icon = "M 14 5 L 3 5 L 3 19 L 21 19 L 21 11 M 3 6.5 L 12 13.5 L 16 10.4 D 19 6 2.7";
pub const WARN: Icon = "M 12 3.5 L 21.5 20 L 2.5 20 Z M 12 9.5 L 12 14 D 12 16.9 1.1";
pub const DRAFT: Icon = "M 4 20 L 5 15.5 L 16.5 4 L 20 7.5 L 8.5 19 Z M 13.8 6.7 L 17.3 10.2";
pub const SENT: Icon = "M 21 3 L 3 10.5 L 10 14 L 13.5 21 Z M 21 3 L 10 14";
pub const REPLY: Icon = "M 9.5 5 L 3.5 11 L 9.5 17 M 3.5 11 L 14.5 11 L 20 15 L 20 20";
pub const REPLY_ALL: Icon = "M 8 5 L 2 11 L 8 17 M 13 5 L 7 11 L 13 17 M 7 11 L 16 11 L 21 15 L 21 20";
pub const FORWARD: Icon = "M 14.5 5 L 20.5 11 L 14.5 17 M 20.5 11 L 9.5 11 L 4 15 L 4 20";
pub const ARCHIVE: Icon = "M 3 4 L 18 4 L 21 7 L 21 9 L 3 9 Z M 4.5 9 L 4.5 20 L 19.5 20 L 19.5 9 M 9.5 13 L 14.5 13";
pub const JUNK: Icon = "M 8 3 L 16 3 L 21 8 L 21 16 L 16 21 L 8 21 L 3 16 L 3 8 Z M 8.5 8.5 L 15.5 15.5 M 15.5 8.5 L 8.5 15.5";
pub const TRASH: Icon = "M 3.5 6.5 L 20.5 6.5 M 9 6.5 L 9 3.5 L 15 3.5 L 15 6.5 M 5.5 6.5 L 6.5 20.5 L 17.5 20.5 L 18.5 6.5 M 10 10.5 L 10 16.5 M 14 10.5 L 14 16.5";
pub const STAR: Icon = "M 12 3.2 L 14.7 9 L 21 9.7 L 16.3 13.9 L 17.6 20.2 L 12 17 L 6.4 20.2 L 7.7 13.9 L 3 9.7 L 9.3 9 Z";
pub const STAR_ON: Icon = "F 12 3.2 L 14.7 9 L 21 9.7 L 16.3 13.9 L 17.6 20.2 L 12 17 L 6.4 20.2 L 7.7 13.9 L 3 9.7 L 9.3 9 Z";
pub const GEAR: Icon = "O 12 12 3.2 M 10.2 3 L 13.8 3 L 14.4 5.8 L 16.6 7 L 19.3 6.1 L 21 9.2 L 18.9 11 L 18.9 13 L 21 14.8 L 19.3 17.9 L 16.6 17 L 14.4 18.2 L 13.8 21 L 10.2 21 L 9.6 18.2 L 7.4 17 L 4.7 17.9 L 3 14.8 L 5.1 13 L 5.1 11 L 3 9.2 L 4.7 6.1 L 7.4 7 L 9.6 5.8 Z";
pub const READ: Icon = "M 3 10 L 12 3.5 L 21 10 L 21 20 L 3 20 Z M 3 10.5 L 12 16 L 21 10.5";
pub const UNDO: Icon = "M 8.5 4.5 L 4 9 L 8.5 13.5 M 4 9 L 15 9 L 20 13 L 20 16 L 16 20 L 9 20";
pub const SIGN: Icon = "M 2.5 17 L 5 13 L 7 6.5 L 5.6 4.5 L 4.2 7 L 5.5 14 L 7.5 18 L 9.5 14.5 L 11 18 M 12.2 19.5 L 12.6 15.2 L 18 4.5 L 21.3 6.2 L 15.9 17 Z M 16.6 7.3 L 19.9 9";
pub const FILTER: Icon = "M 3 4.5 L 21 4.5 L 14 12.5 L 14 18 L 10 20.5 L 10 12.5 Z";
pub const PEOPLE: Icon = "O 9 8.5 3.6 M 2.5 19.5 L 3.5 16 L 6.5 14.5 L 11.5 14.5 L 14.5 16 L 15.5 19.5 M 14.5 5.4 A 15.5 8.5 3.2 260 440 M 17 14.5 L 20 16 L 21.5 19.5";
pub const BELL: Icon = "M 5 17 L 6.5 14.5 L 6.5 9.5 L 9 5.5 L 15 5.5 L 17.5 9.5 L 17.5 14.5 L 19 17 Z M 10 20 L 14 20 M 12 5.5 L 12 3.5";
pub const PALETTE: Icon = "M 12 3.5 L 18 5.5 L 20.5 11 L 19 14.5 L 14.5 14.5 L 13.5 17 L 14 20 L 11 20.5 L 5.5 17.5 L 3.5 12 L 6 6 Z D 8 10.5 1.2 D 12 7.7 1.2 D 16 10 1.2 D 8.5 14.8 1.2";
pub const EXPORT: Icon = "M 12 16 L 12 4.5 M 7 9 L 12 4 L 17 9 M 4 14.5 L 4 20.5 L 20 20.5 L 20 14.5";
pub const IMPORT: Icon = "M 12 3.5 L 12 15 M 7 10.5 L 12 15.5 L 17 10.5 M 4 14.5 L 4 20.5 L 20 20.5 L 20 14.5";
pub const TEMPLATE: Icon = "M 3 4 L 21 4 L 21 20 L 3 20 Z M 3 8 L 21 8 M 6.5 12 L 17.5 12 M 6.5 16 L 13.5 16";
pub const KEYBOARD: Icon = "M 2.5 6 L 21.5 6 L 21.5 18 L 2.5 18 Z M 7.5 14.5 L 16.5 14.5 D 6 10 1 D 10 10 1 D 14 10 1 D 18 10 1";
pub const SMILE: Icon = "O 12 12 8.6 D 9 10 1.2 D 15 10 1.2 M 8 14 L 10 16.2 L 14 16.2 L 16 14";
pub const LEFT: Icon = "M 4 6 L 20 6 M 4 10 L 13 10 M 4 14 L 20 14 M 4 18 L 13 18";
pub const MIDDLE: Icon = "M 4 6 L 20 6 M 7.5 10 L 16.5 10 M 4 14 L 20 14 M 7.5 18 L 16.5 18";
pub const RIGHT: Icon = "M 4 6 L 20 6 M 11 10 L 20 10 M 4 14 L 20 14 M 11 18 L 20 18";
pub const DOTS: Icon = "D 4.5 6 1.3 D 4.5 12 1.3 D 4.5 18 1.3 M 9 6 L 21 6 M 9 12 L 21 12 M 9 18 L 21 18";
pub const NUMBERS: Icon = "M 3.4 4.6 L 4.8 3.6 L 4.8 8.4 M 3.2 15.8 L 5.8 15.8 L 5.8 17.6 L 3.4 20.4 L 6 20.4 M 9.5 6 L 21 6 M 9.5 12 L 21 12 M 9.5 18 L 21 18";
pub const SIZE: Icon = "M 2.5 10 L 10.5 10 M 6.5 10 L 6.5 19 M 9.5 5 L 21.5 5 M 15.5 5 L 15.5 19";
pub const COLOR: Icon = "M 6.5 15 L 12 3.5 L 17.5 15 M 8.4 11 L 15.6 11 M 4 20 L 20 20 M 4 19 L 20 19";
pub const PLAIN: Icon = "M 6 5 L 19 5 M 12.5 5 L 11 19 M 4 3.5 L 20 20.5";
pub const NEXT: Icon = "M 9 5 L 16 12 L 9 19";
pub const BACK: Icon = "M 15 5 L 8 12 L 15 19";
pub const LESS: Icon = "M 5 12 L 19 12";
pub const MORE: Icon = "D 5 12 1.5 D 12 12 1.5 D 19 12 1.5";
pub const CLOSE: Icon = "M 6 6 L 18 18 M 18 6 L 6 18";
pub const TICK: Icon = "M 5.5 12.5 L 10 17 L 18.5 7.5";
pub const FOLDER: Icon = "M 3 5 L 9.5 5 L 12 8 L 18.5 8 L 21 10.5 L 21 19 L 3 19 Z";
pub const ADD: Icon = "M 12 4.5 L 12 19.5 M 4.5 12 L 19.5 12";
pub const REFRESH: Icon = "A 12 12 8 10 290 M 12.3 1.1 L 14.9 4.6 L 10.7 5.9";
pub const SHIELD: Icon = "M 12 2.8 L 20 6 L 20 12 L 17.5 17 L 12 21.2 L 6.5 17 L 4 12 L 4 6 Z M 8.3 11.8 L 11 14.5 L 15.8 9";
pub const SEARCH: Icon = "O 10.5 10.5 6.5 M 15.3 15.3 L 21 21";
pub const PERSON: Icon = "O 12 8 4.2 M 4 20.5 L 5.5 16 L 9 14.5 L 15 14.5 L 18.5 16 L 20 20.5";
pub const LOCK: Icon = "M 5 11 L 17 11 L 19 13 L 19 20.5 L 5 20.5 Z M 8 11 L 8 7.5 A 12 7.5 4 180 360 M 16 7.5 L 16 11 M 12 14.5 L 12 17";
pub const HIDDEN: Icon = "M 2.5 12 L 6.5 7.5 L 12 5.8 L 17.5 7.5 L 21.5 12 L 17.5 16.5 L 12 18.2 L 6.5 16.5 Z O 12 12 2.8 M 4 20 L 20 4";
pub const EYE: Icon = "M 2.5 12 L 6.5 7.5 L 12 5.8 L 17.5 7.5 L 21.5 12 L 17.5 16.5 L 12 18.2 L 6.5 16.5 Z O 12 12 2.8";
pub const LINK: Icon = "M 10 7 L 7 7 L 3 12 L 7 17 L 10 17 M 14 7 L 17 7 L 21 12 L 17 17 L 14 17 M 8.5 12 L 15.5 12";
pub const CLIP: Icon = "M 19.5 11 L 12 18.7 A 9.2 15.9 3.95 45 225 M 6.4 13.1 L 14 5.4 A 15.9 7.3 2.68 225 405 M 17.8 9.2 L 10.6 16.4";
pub const SAVE: Icon = "M 12 3.5 L 12 15 M 7 10.5 L 12 15.5 L 17 10.5 M 4 16.5 L 4 20.5 L 20 20.5 L 20 16.5";
pub const OPEN: Icon = "M 11 5 L 4 5 L 4 20 L 19 20 L 19 13 M 14.5 3.5 L 20.5 3.5 L 20.5 9.5 M 20.5 3.5 L 11 13";
pub const COPY: Icon = "M 8.5 8.5 L 17.5 8.5 L 20.5 11.5 L 20.5 20.5 L 8.5 20.5 Z M 15.5 5.5 L 15.5 3.5 L 3.5 3.5 L 3.5 15.5 L 5.5 15.5";
pub const PICTURE: Icon = "M 3 5 L 18 5 L 21 8 L 21 19 L 3 19 Z O 8.5 10 1.6 M 3.5 18 L 10 13.5 L 13 16 L 16.5 12 L 21 16.5";
pub const CODE: Icon = "M 8 7 L 3 12 L 8 17 M 16 7 L 21 12 L 16 17 M 13.5 5 L 10.5 19";
pub const DISK: Icon = "M 4 4 L 16.5 4 L 20 7.5 L 20 20 L 4 20 Z M 8 4 L 8 9 L 15 9 L 15 4 M 7.5 20 L 7.5 13.5 L 16.5 13.5 L 16.5 20";
pub const KEY: Icon = "O 8 15.5 4.2 M 11 12.5 L 20 3.5 M 16 7.5 L 19 10.5 M 13.4 10.1 L 15.6 12.3";
pub const SERVER: Icon = "M 3 4 L 18.5 4 L 21 6.5 L 21 11 L 3 11 Z M 3 14 L 21 14 L 21 20 L 3 20 Z D 7 7.5 1.1 D 7 17 1.1 M 11 7.5 L 16 7.5 M 11 17 L 16 17";
pub const FILE: Icon = "M 5 3 L 14 3 L 19 8 L 19 21 L 5 21 Z M 14 3 L 14 8 L 19 8";

/// Draws a symbol into the square `r`, turned by `angle`.
pub fn paint(p: &Painter, r: Rect, icon: Icon, color: Color32, angle: f32) {
    let k = r.width() / 24.0;
    let s = Stroke::new((1.7 * k).max(1.25), color);
    let rot = Rot2::from_angle(angle);
    let at = |x: f32, y: f32| -> Pos2 { r.center() + rot * vec2((x - 12.0) * k, (y - 12.0) * k) };
    let mut w = icon.split(' ');
    let mut line: Vec<Pos2> = Vec::new();
    let end = |l: &mut Vec<Pos2>, closed: bool| {
        if l.len() > 1 {
            let v = std::mem::take(l);
            p.add(if closed { Shape::closed_line(v, s) } else { Shape::line(v, s) });
        }
        l.clear();
    };
    while let Some(c) = w.next() {
        let mut n = || w.next().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
        match c {
            "M" => {
                end(&mut line, false);
                line.push(at(n(), n()));
            }
            // A filled star. Its shape is not convex, so it is built from
            // triangles around the middle.
            "F" => {
                let mut v = vec![at(n(), n())];
                while w.next() == Some("L") {
                    let mut n = || w.next().and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
                    v.push(at(n(), n()));
                }
                let mut m = eframe::egui::Mesh::default();
                m.colored_vertex(at(12.0, 12.4), color);
                for q in &v {
                    m.colored_vertex(*q, color);
                }
                for i in 0..v.len() as u32 {
                    m.add_triangle(0, i + 1, (i + 1) % v.len() as u32 + 1);
                }
                p.add(Shape::mesh(m));
                p.add(Shape::closed_line(v, s));
            }
            "L" => line.push(at(n(), n())),
            "Z" => end(&mut line, true),
            "O" => {
                p.circle_stroke(at(n(), n()), n() * k, s);
            }
            "D" => {
                p.circle_filled(at(n(), n()), n() * k, color);
            }
            // An arc continues the line before it.
            "A" => {
                let (x, y, rad, from, to) = (n(), n(), n(), n().to_radians(), n().to_radians());
                for i in 0..=24 {
                    let a = from + (to - from) * i as f32 / 24.0;
                    line.push(at(x + rad * a.cos(), y + rad * a.sin()));
                }
            }
            _ => {}
        }
    }
    end(&mut line, false);
}
