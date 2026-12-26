//! Building blocks of the window.

use crate::icons::{self, Icon};
use crate::theme::*;
use eframe::egui::{self, pos2, text::LayoutJob, vec2, Align2, Color32, CornerRadius, FontId, Galley, Rect, Response, RichText, Sense, Stroke, StrokeKind, TextFormat, Ui};
use std::sync::Arc;

/// One line of text that ends with "…" when it does not fit.
pub fn line(ui: &Ui, text: &str, font: FontId, color: Color32, width: f32) -> Arc<Galley> {
    let mut j = LayoutJob::single_section(text.to_owned(), TextFormat::simple(font, color));
    j.wrap = egui::text::TextWrapping { max_width: width.max(10.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.painter().layout_job(j)
}

pub fn title(ui: &mut Ui, text: &str, sub: &str) {
    ui.label(RichText::new(text).font(bold(32.0)));
    ui.add_space(2.0);
    ui.label(RichText::new(sub).font(regular(17.0)).color(MUTED));
    ui.add_space(20.0);
}

pub fn h2(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(bold(19.0)));
    ui.add_space(6.0);
}

pub fn muted(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text).color(MUTED));
}

/// Button with a symbol in front of the text. An empty symbol is left out.
fn button(ui: &mut Ui, icon: Icon, text: &str, on: bool, look: (FontId, Color32, Color32), h: f32, angle: f32) -> Response {
    let (font, ink, fill) = if on { look } else { (look.0, MUTED, RAISED) };
    let g = ui.painter().layout_no_wrap(text.to_owned(), font, ink);
    let lead = if icon.is_empty() { 0.0 } else { 27.0 };
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + lead + 30.0, h), if on { Sense::click() } else { Sense::hover() });
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, on, text));
    let back = match (resp.hovered() && on, fill == Color32::TRANSPARENT) {
        (true, true) => RAISED,
        (true, false) => fill.lerp_to_gamma(Color32::WHITE, 0.1),
        _ => fill,
    };
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(10), back);
    if lead > 0.0 {
        icons::paint(p, Rect::from_center_size(pos2(r.left() + 24.0, r.center().y), vec2(19.0, 19.0)), icon, ink, angle);
    }
    p.galley_with_override_text_color(pos2(r.left() + 15.0 + lead, r.center().y - g.size().y / 2.0), g, ink);
    focus_ring(ui, &resp);
    resp
}

pub fn primary(ui: &mut Ui, icon: Icon, text: &str, on: bool) -> Response {
    button(ui, icon, text, on, (bold(15.0), DARK, ACCENT), 42.0, 0.0)
}

pub fn plain(ui: &mut Ui, icon: Icon, text: &str) -> Response {
    button(ui, icon, text, true, (regular(15.0), TEXT, RAISED), 42.0, 0.0)
}

pub fn quiet(ui: &mut Ui, icon: Icon, text: &str) -> Response {
    button(ui, icon, text, true, (regular(15.0), TEXT, Color32::TRANSPARENT), 42.0, 0.0)
}

/// The main action, as wide as its column.
pub fn wide(ui: &mut Ui, icon: Icon, text: &str) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, text));
    let k = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.12);
    ui.painter().rect_filled(r, CornerRadius::same(12), ACCENT.lerp_to_gamma(Color32::WHITE, k * 0.12));
    let g = ui.painter().layout_no_wrap(text.to_owned(), bold(15.0), DARK);
    let x = r.center().x - (g.size().x + 27.0) / 2.0;
    icons::paint(ui.painter(), Rect::from_center_size(pos2(x + 9.0, r.center().y), vec2(18.0, 18.0)), icon, DARK, 0.0);
    ui.painter().galley(pos2(x + 27.0, r.center().y - g.size().y / 2.0), g, DARK);
    focus_ring(ui, &resp);
    resp
}

/// Its symbol turns while messages are being loaded.
pub fn spin(ui: &mut Ui, name: &str, busy: bool) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, !busy, name));
    let angle = if busy { (ui.input(|i| i.time) * 4.0 % std::f64::consts::TAU) as f32 } else { 0.0 };
    if busy {
        ui.ctx().request_repaint();
    } else if resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(10), RAISED);
    }
    icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(20.0, 20.0)), icons::REFRESH, if busy { ACCENT_TEXT } else { MUTED }, angle);
    focus_ring(ui, &resp);
    resp.on_hover_text(name)
}

/// A symbol that stands alone in a row.
pub fn symbol(ui: &mut Ui, icon: Icon, size: f32, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(size, size), Sense::hover());
    icons::paint(ui.painter(), r, icon, color, 0.0);
}

/// Text field with its label above.
pub fn field(ui: &mut Ui, label: &str, value: &mut String, secret: bool) -> Response {
    let l = ui.label(RichText::new(label).color(MUTED));
    let r = egui::Frame::new()
        .fill(PANEL)
        .stroke(Stroke::new(1.0, FIELD))
        .corner_radius(10)
        .inner_margin(egui::Margin::symmetric(12, 11))
        .show(ui, |ui| ui.add(egui::TextEdit::singleline(value).password(secret).frame(egui::Frame::NONE).font(regular(16.0)).desired_width(f32::INFINITY)))
        .inner
        .labelled_by(l.id);
    if r.has_focus() {
        ui.painter().rect_stroke(r.rect.expand2(vec2(12.0, 11.0)), CornerRadius::same(10), Stroke::new(2.0, ACCENT), StrokeKind::Inside);
    }
    ui.add_space(10.0);
    r
}

/// A calm area for things that belong together.
pub fn card<R>(ui: &mut Ui, fill: Color32, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::new().fill(fill).corner_radius(14).inner_margin(egui::Margin::symmetric(20, 16)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui)
    }).inner
}

/// Something that floats above the window.
pub fn float<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    let shadow = egui::Shadow { offset: [0, 8], blur: 28, spread: 0, color: Color32::from_black_alpha(150) };
    egui::Frame::new().fill(RAISED).corner_radius(14).shadow(shadow).inner_margin(egui::Margin::symmetric(16, 8)).show(ui, add).inner
}

/// A symbol that can be pressed. Its name appears when pointed at.
pub fn tool(ui: &mut Ui, icon: Icon, name: &str, on: bool) -> Response {
    let (r, resp) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    let k = ui.ctx().animate_bool_with_time(resp.id, resp.hovered(), 0.1);
    ui.painter().rect_filled(r, CornerRadius::same(10), RAISED.gamma_multiply(if on { 1.0 } else { k }));
    icons::paint(ui.painter(), Rect::from_center_size(r.center(), vec2(20.0, 20.0)), icon, if on { ACCENT_TEXT } else { MUTED.lerp_to_gamma(TEXT, k) }, 0.0);
    focus_ring(ui, &resp);
    resp.on_hover_text(name)
}

/// A word that does something.
pub fn link(ui: &mut Ui, icon: Icon, text: &str) -> Response {
    let g = ui.painter().layout_no_wrap(text.to_owned(), medium(15.0), TEXT);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 38.0, 36.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, text));
    let on = resp.hovered();
    if on {
        ui.painter().rect_filled(r, CornerRadius::same(10), RAISED);
    }
    icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 17.0, r.center().y), vec2(16.0, 16.0)), icon, ACCENT_TEXT, 0.0);
    let at = pos2(r.left() + 30.0, r.center().y - g.size().y / 2.0);
    if on {
        ui.painter().hline(at.x..=at.x + g.size().x, at.y + g.size().y, Stroke::new(1.0, ACCENT_TEXT));
    }
    ui.painter().galley(at, g, TEXT);
    focus_ring(ui, &resp);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// First letters of a name in a circle. A ring warns.
pub fn avatar(p: &egui::Painter, c: egui::Pos2, radius: f32, name: &str, level: ravnux_mail_core::safety::Risk) {
    use ravnux_mail_core::safety::Risk;
    p.circle_filled(c, radius, RAISED.lerp_to_gamma(FIELD, 0.22));
    if level > Risk::None {
        p.circle_filled(c, radius, if level == Risk::Danger { ACCENT } else { RAISED });
        p.circle_stroke(c, radius, Stroke::new(1.5, ACCENT));
        icons::paint(p, Rect::from_center_size(c - vec2(0.0, 1.0), vec2(radius, radius) * 1.05), icons::WARN, if level == Risk::Danger { DARK } else { ACCENT_TEXT }, 0.0);
        return;
    }
    let mut w = name.split(|c: char| !c.is_alphanumeric()).filter_map(|w| w.chars().next());
    let (a, b) = (w.next(), if name.contains('@') { None } else { w.next_back() });
    let text: String = a.into_iter().chain(b).flat_map(char::to_uppercase).take(2).collect();
    p.text(c, Align2::CENTER_CENTER, text, medium(radius * 0.8), TEXT);
}

/// Some options side by side, of which one is chosen.
pub fn segments<T: PartialEq + Copy>(ui: &mut Ui, name: &str, all: &[(T, &str)], value: &mut T) -> bool {
    let mut changed = false;
    egui::Frame::new().fill(PANEL).corner_radius(12).inner_margin(3).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            // Beside a name the row is laid out from the right.
            let mut order: Vec<_> = all.iter().collect();
            if ui.layout().prefer_right_to_left() {
                order.reverse();
            }
            for (v, text) in order {
                let on = v == value;
                let g = ui.painter().layout_no_wrap((*text).to_owned(), if on { bold(15.0) } else { regular(15.0) }, TEXT);
                let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 26.0, 36.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, format!("{name}: {text}")));
                if on || resp.hovered() {
                    ui.painter().rect_filled(r, 10.0, if on { RAISED.lerp_to_gamma(FIELD, 0.25) } else { EMPTY });
                }
                ui.painter().galley(r.center() - g.size() / 2.0, g, TEXT);
                focus_ring(ui, &resp);
                if resp.clicked() && !on {
                    *value = *v;
                    changed = true;
                }
            }
        });
    });
    changed
}

pub fn rule(ui: &mut Ui) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, LINE);
}

/// Entry of the navigation.
pub fn nav(ui: &mut Ui, icon: Icon, text: &str, count: usize, on: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
    let n = if count > 0 { count.to_string() } else { String::new() };
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("{text} {n}")));
    if on || resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(10), if on { RAISED } else { EMPTY });
    }
    focus_ring(ui, &resp);
    let g = line(ui, text, if on { bold(15.0) } else { regular(15.0) }, TEXT, r.width() - 56.0 - if count > 0 { 34.0 } else { 0.0 });
    icons::paint(ui.painter(), Rect::from_center_size(pos2(r.left() + 21.0, r.center().y), vec2(18.0, 18.0)), icon, if on { ACCENT_TEXT } else { MUTED }, 0.0);
    ui.painter().galley(pos2(r.left() + 42.0, r.center().y - g.size().y / 2.0), g, TEXT);
    ui.painter().text(r.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, n, regular(14.0), if on { ACCENT_TEXT } else { MUTED });
    resp.clicked()
}

pub fn switch(ui: &mut Ui, name: &str, on: &mut bool) -> bool {
    let (r, mut resp) = ui.allocate_exact_size(vec2(56.0, 44.0), Sense::click());
    if resp.clicked() {
        *on = !*on;
        resp.mark_changed();
    }
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, name));
    // A round slider that glides from one side to the other. The tick shows
    // the state without relying on the colour.
    let k = ui.ctx().animate_bool_with_time(resp.id, *on, 0.16);
    let b = Rect::from_center_size(r.center(), vec2(50.0, 28.0));
    let p = ui.painter();
    p.rect_filled(b, 14.0, EMPTY.lerp_to_gamma(ACCENT, k));
    p.rect_stroke(b, 14.0, Stroke::new(1.5, FIELD.lerp_to_gamma(ACCENT, k)), StrokeKind::Inside);
    let c = pos2(egui::lerp(b.left() + 14.0..=b.right() - 14.0, k), b.center().y);
    p.circle_filled(c + vec2(0.0, 1.0), 10.5, Color32::from_black_alpha(70));
    p.circle_filled(c, if resp.hovered() { 10.5 } else { 10.0 }, MUTED.lerp_to_gamma(Color32::WHITE, k));
    if k > 0.5 {
        p.line(vec![c + vec2(-4.2, 0.2), c + vec2(-1.2, 3.2), c + vec2(4.4, -3.2)], Stroke::new(2.0, DARK));
    }
    focus_ring(ui, &resp);
    resp.changed()
}

/// One of several options, of which exactly one is chosen.
pub fn choice(ui: &mut Ui, icon: Icon, text: &str, on: bool) -> bool {
    let w = ui.available_width();
    let g = ui.painter().layout(text.to_owned(), if on { bold(15.0) } else { regular(15.0) }, TEXT, w - 104.0);
    let (r, resp) = ui.allocate_exact_size(vec2(w, g.size().y + 30.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, text));
    let p = ui.painter();
    p.rect_filled(r, CornerRadius::same(10), if on || resp.hovered() { EMPTY } else { PANEL });
    p.rect_stroke(r, CornerRadius::same(10), Stroke::new(1.5, if on { ACCENT } else { LINE }), StrokeKind::Inside);
    icons::paint(p, Rect::from_center_size(pos2(r.left() + 28.0, r.center().y), vec2(22.0, 22.0)), icon, if on { ACCENT_TEXT } else { MUTED }, 0.0);
    p.galley(pos2(r.left() + 52.0, r.center().y - g.size().y / 2.0), g, TEXT);
    let c = pos2(r.right() - 26.0, r.center().y);
    if on {
        p.circle_filled(c, 10.0, ACCENT);
        p.line(vec![c + vec2(-4.2, 0.2), c + vec2(-1.2, 3.2), c + vec2(4.4, -3.2)], Stroke::new(2.0, DARK));
    } else {
        p.circle_stroke(c, 9.0, Stroke::new(1.5, FIELD));
    }
    focus_ring(ui, &resp);
    resp.clicked()
}

pub fn focus_ring(ui: &Ui, resp: &Response) {
    if resp.has_focus() {
        ui.painter().rect_stroke(resp.rect.shrink(1.0), CornerRadius::same(10), Stroke::new(2.0, ACCENT), StrokeKind::Inside);
    }
}
