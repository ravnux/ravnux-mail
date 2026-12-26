//! Start screen: the RAVNUX medal turns above the progress bar.

use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align2, Color32, Mesh, Pos2, Rect, Shape, Stroke, TextureId, Ui};
use std::f32::consts::{PI, TAU};

/// Seconds for one full turn.
const TURN: f32 = 6.0;
/// The bar never fills faster than this, otherwise nobody could see it.
const LEAST: f32 = 3.0;

pub struct Splash {
    began: f64,
    shown: f32,
}

fn mix(a: f32, b: f32, k: f32) -> f32 {
    a + (b - a) * k
}

fn grey(v: f32) -> Color32 {
    let v = v.clamp(0.0, 1.0);
    Color32::from_rgb(mix(38.0, 226.0, v) as u8, mix(45.0, 232.0, v) as u8, mix(56.0, 241.0, v) as u8)
}

/// Draws the medal, turned by `angle` around its vertical axis.
pub fn medal(ui: &Ui, tex: TextureId, c: Pos2, radius: f32, angle: f32) {
    let (sin, cos) = angle.sin_cos();
    let thick = radius * 0.085;
    let far = radius * 5.0;
    // Position of a point on the medal, seen in perspective.
    let at = |x: f32, y: f32, z: f32| {
        let (rx, rz) = (x * cos + z * sin, -x * sin + z * cos);
        let k = far / (far - rz);
        pos2(c.x + rx * k, c.y + y * k)
    };
    let p = ui.painter();
    p.add(Shape::ellipse_filled(pos2(c.x, c.y + radius * 1.13), vec2(radius * mix(0.18, 0.82, cos.abs()), radius * 0.045), Color32::from_black_alpha(110)));

    let front = if cos >= 0.0 { 1.0 } else { -1.0 };
    // The rim: many thin strips around the circle.
    let mut rim = Mesh::default();
    let n = 160;
    for i in 0..=n {
        let a = i as f32 / n as f32 * TAU;
        let (y, x) = (a.sin() * radius, a.cos() * radius);
        let light = 0.32 + 0.5 * (a.cos() * cos.signum() * 0.5 + 0.5) * sin.abs() - 0.18 * a.sin() + if i % 2 == 0 { 0.14 } else { 0.0 };
        rim.colored_vertex(at(x, y, -thick), grey(light * 0.75));
        rim.colored_vertex(at(x, y, thick), grey(light));
        if i > 0 {
            let b = 2 * i as u32;
            rim.add_triangle(b - 2, b - 1, b);
            rim.add_triangle(b - 1, b + 1, b);
        }
    }
    p.add(Shape::mesh(rim));

    // The face, split into columns so that the perspective is right. The back
    // carries the same picture and is readable as well.
    let mut face = Mesh::with_texture(tex);
    let cols = 40;
    let rows = 8;
    for i in 0..=cols {
        for j in 0..=rows {
            let (u, v) = (i as f32 / cols as f32, j as f32 / rows as f32);
            let x = (u * 2.0 - 1.0) * radius * front;
            let shine = (1.0 - ((u - 0.5) * 1.6 + sin * front * 1.5).abs() * 0.42).clamp(0.62, 1.0);
            let g = (255.0 * shine) as u8;
            face.vertices.push(egui::epaint::Vertex { pos: at(x, (v * 2.0 - 1.0) * radius, thick * front), uv: pos2(u, v), color: Color32::from_rgb(g, g, g) });
        }
    }
    let s = rows as u32 + 1;
    for i in 0..cols as u32 {
        for j in 0..rows as u32 {
            let a = i * s + j;
            face.add_triangle(a, a + 1, a + s);
            face.add_triangle(a + 1, a + s + 1, a + s);
        }
    }
    p.add(Shape::mesh(face));
}

impl Splash {
    pub fn new(now: f64) -> Self {
        Splash { began: now, shown: 0.0 }
    }

    /// Returns true when the bar has reached the end.
    pub fn show(&mut self, ui: &mut Ui, tex: TextureId, real: u8, step: &str) -> bool {
        let now = ui.input(|i| i.time);
        let age = (now - self.began) as f32;
        let aim = (real as f32).min(age / LEAST * 100.0);
        self.shown = self.shown.max(aim).min(100.0);
        let r = ui.max_rect();
        let radius = (r.height() * 0.27).min(r.width() * 0.3).min(230.0);
        let c = pos2(r.center().x, r.center().y - radius * 0.32);
        medal(ui, tex, c, radius, age / TURN * TAU + PI * 1.75);

        let w = (radius * 2.1).min(r.width() - 60.0);
        let bar = Rect::from_center_size(pos2(c.x, c.y + radius * 1.13 + 62.0), vec2(w, 10.0));
        let p = ui.painter();
        p.rect_filled(bar, 0.0, LINE);
        let mut f = bar;
        f.set_width(w * self.shown / 100.0);
        // The end is cut like the corners of the design.
        if f.width() > 6.0 {
            p.add(Shape::convex_polygon(vec![f.left_top(), pos2(f.right() - 6.0, f.top()), f.right_bottom(), f.left_bottom()], ACCENT, Stroke::NONE));
        }
        p.text(bar.left_bottom() + vec2(0.0, 12.0), Align2::LEFT_TOP, step, regular(15.0), MUTED);
        let pct = format!("{} %", self.shown.round() as u32);
        let t = p.text(bar.right_bottom() + vec2(0.0, 8.0), Align2::RIGHT_TOP, &pct, medium(20.0), TEXT);
        ui.interact(bar.union(t), ui.scope_id().with("progress"), egui::Sense::hover()).widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, format!("{pct} {step}")));
        ui.ctx().request_repaint();
        self.shown >= 100.0
    }
}
