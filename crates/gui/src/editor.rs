//! The editor for signatures, and the list of emojis.

use crate::icons::{self, Icon};
use crate::theme::*;
use crate::widgets::*;
use crate::App;
use eframe::egui::{self, pos2, text::CCursor, text::CCursorRange, vec2, Align2, Color32, CornerRadius, Galley, Id, RichText, Sense, TextureHandle, Ui};
use ravnux_mail_core::desk::Job;
use ravnux_mail_core::engine::{lock, Cmd};
use ravnux_mail_core::sign::{self, Look, Rich, Sign, PIC, SIZES};
use ravnux_mail_core::{store, t, util};
use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

const EMOJIS: &str = include_str!("../../../assets/emojis.txt");
/// Widest picture in a signature.
const WIDE: u32 = 600;

/// A designed text while it is being written.
pub struct Pen {
    id: Id,
    pub rich: Rich,
    /// Selected characters, kept while a button is being pressed.
    pub range: (usize, usize),
    link: Option<String>,
    /// The same as `focus`, for the address of a link.
    ask: u8,
    paper: bool,
    /// The text gets the keyboard for some frames, because a click on a
    /// button takes it away in between.
    pub focus: u8,
    /// Size of the letters on the screen.
    scale: f32,
}

impl Pen {
    /// `name` differs for each text, so that nothing of an earlier one can be
    /// brought back with undo.
    pub fn new(name: &str, rich: Rich, scale: f32) -> Pen {
        Pen { id: Id::unique(("pen", name)), rich, range: (0, 0), link: None, ask: 0, paper: false, focus: 0, scale }
    }

    /// Puts text in the place of what is selected.
    pub fn put(&mut self, x: &str) {
        let (a, b) = self.range;
        self.rich.put(a, b, x);
        self.place(a + x.chars().count());
    }

    pub fn place(&mut self, n: usize) {
        self.range = (n, n);
        self.focus = 3;
    }

    pub fn picture(&mut self, id: &str, width: u32) {
        let n = self.rich.picture(self.range.1, id, width.min(WIDE));
        self.place(n);
    }
}

pub struct Editor {
    sign: Sign,
    pen: Pen,
    html: String,
    /// Something in the HTML does not fit into the simple view.
    lossy: bool,
    /// Files that were stored since the window was opened.
    added: Vec<String>,
    /// Name and content at the beginning.
    first: (String, String, String),
}

impl Editor {
    pub fn new(s: Option<&Sign>) -> Editor {
        let sign = s.cloned().unwrap_or_else(|| Sign { id: store::new_id(), ..Default::default() });
        let (rich, simple) = sign::read(&sign.html);
        let pen = Pen::new(&sign.id, rich, 1.0);
        Editor { first: (sign.name.clone(), sign.html.clone(), pen.rich.html()), html: sign.html.clone(), lossy: !simple, sign, pen: Pen { focus: 3, ..pen }, added: Vec::new() }
    }
}

/// Emojis in groups. Returns what was chosen.
pub fn emojis(ui: &mut Ui) -> Option<&'static str> {
    let groups: Vec<&str> = EMOJIS.lines().collect();
    let names = [t("Kontakt und Zeichen", "Contact and signs"), t("Gesichter", "Faces"), t("Menschen", "People"), t("Natur", "Nature"), t("Essen", "Food"), t("Freizeit", "Leisure"), t("Reisen", "Travel"), t("Dinge", "Things"), t("Symbole", "Symbols")];
    let id = Id::unique("emoji-group");
    let mut now: usize = ui.memory(|m| m.data.get_temp(id)).unwrap_or(0);
    let mut out = None;
    ui.set_width(392.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.0;
        for (i, g) in groups.iter().enumerate() {
            let (r, resp) = ui.allocate_exact_size(vec2(41.0, 38.0), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, i == now, names.get(i).copied().unwrap_or_default()));
            if i == now || resp.hovered() {
                ui.painter().rect_filled(r, CornerRadius::same(9), if i == now { RAISED } else { EMPTY });
            }
            ui.painter().text(r.center(), Align2::CENTER_CENTER, g.split(' ').next().unwrap_or_default(), regular(19.0), TEXT);
            focus_ring(ui, &resp);
            if resp.on_hover_text(names.get(i).copied().unwrap_or_default()).clicked() {
                now = i;
            }
        }
    });
    ui.memory_mut(|m| m.data.insert_temp(id, now));
    ui.add_space(4.0);
    muted(ui, names.get(now).copied().unwrap_or_default());
    ui.add_space(2.0);
    let all: Vec<&'static str> = EMOJIS.lines().nth(now).unwrap_or_default().split(' ').collect();
    ui.spacing_mut().item_spacing = vec2(1.0, 1.0);
    egui::ScrollArea::vertical().id_salt(now).max_height(260.0).min_scrolled_height(260.0).auto_shrink(false).show_rows(ui, 38.0, all.len().div_ceil(10), |ui, rows| {
        for l in all.chunks(10).skip(rows.start).take(rows.len()) {
            ui.horizontal(|ui| {
                for e in l {
                    let (r, resp) = ui.allocate_exact_size(vec2(37.0, 37.0), Sense::click());
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, *e));
                    if resp.hovered() {
                        ui.painter().rect_filled(r, CornerRadius::same(9), RAISED);
                    }
                    ui.painter().text(r.center(), Align2::CENTER_CENTER, *e, regular(22.0), TEXT);
                    focus_ring(ui, &resp);
                    if resp.clicked() {
                        out = Some(*e);
                        ui.close();
                    }
                }
            });
        }
    });
    out
}

pub type Pics = HashMap<String, TextureHandle>;

fn pic_size(p: &(String, u32), pics: &Pics, wide: f32) -> egui::Vec2 {
    let s = pics.get(&p.0).map_or(vec2(120.0, 60.0), |t| t.resolution_vec2());
    let w = if p.1 == 0 { s.x.min(WIDE as f32) } else { p.1 as f32 }.min(wide);
    vec2(w, w * s.y / s.x.max(1.0))
}

fn layout(ui: &Ui, r: &Rich, wide: f32, scale: f32, ink: Color32, link: Color32, pics: &Pics) -> Arc<Galley> {
    let mut job = egui::text::LayoutJob::default();
    job.wrap.max_width = (wide - 24.0).max(60.0);
    let mut at = r.text.char_indices().map(|c| c.0).chain([r.text.len()]).peekable();
    let mut i = 0;
    while i < r.look.len() {
        let l = r.look[i];
        let n = if l.pic > 0 { 1 } else { r.look[i..].iter().take_while(|x| **x == l).count() };
        let from = at.next().unwrap_or(0);
        for _ in 1..n {
            at.next();
        }
        let to = at.peek().copied().unwrap_or(r.text.len());
        let size = SIZES[l.size.min(3) as usize] as f32 * scale;
        let font = if l.mono { egui::FontId::monospace(size) } else if l.bold { bold(size) } else { regular(size) };
        let mut f = egui::TextFormat { font_id: font, color: if l.link > 0 { link } else { l.color.map_or(ink, |c| Color32::from_rgb(c[0], c[1], c[2])) }, italics: l.italic, ..Default::default() };
        if l.under || l.link > 0 {
            f.underline = egui::Stroke::new(1.0, f.color);
        }
        if let Some(p) = (l.pic as usize).checked_sub(1).and_then(|k| r.pics.get(k)) {
            f.color = Color32::TRANSPARENT;
            f.line_height = Some(pic_size(p, pics, wide).y + 8.0);
        }
        job.append(&r.text[from..to], 0.0, f);
        i += n;
    }
    if job.sections.is_empty() {
        job.append("", 0.0, egui::TextFormat { font_id: regular(15.0 * scale), color: ink, ..Default::default() });
    }
    let mut g = ui.fonts_mut(|f| f.layout_job(job));
    let (mut line, mut k) = (0, 0);
    if r.para.iter().any(|p| *p != Default::default()) {
        let m = Arc::make_mut(&mut g);
        for row in &mut m.rows {
            let p = r.para.get(line).copied().unwrap_or_default();
            let w = if let Some(x) = r.look.get(k).and_then(|l| (l.pic as usize).checked_sub(1)).and_then(|i| r.pics.get(i)) { pic_size(x, pics, wide).x } else { row.row.size.x };
            row.pos.x += if p.list > 0 { 24.0 } else { (wide - w).max(0.0) * f32::from(p.align) / 2.0 };
            k += row.row.glyphs.len() + usize::from(row.ends_with_newline);
            line += usize::from(row.ends_with_newline);
        }
        m.rect.max.x = m.rect.max.x.max(wide);
        m.mesh_bounds.min.x = m.mesh_bounds.min.x.min(0.0);
        m.mesh_bounds.max.x = m.mesh_bounds.max.x.max(wide);
    }
    g
}

/// Pictures and the marks of lists, which are not part of the text.
fn extras(ui: &Ui, g: &Galley, at: egui::Pos2, r: &Rich, wide: f32, scale: f32, ink: Color32, pics: &Pics) {
    let (mut line, mut k, mut number, mut fresh) = (0, 0, 0, true);
    for row in &g.rows {
        let p = r.para.get(line).copied().unwrap_or_default();
        let q = row.rect().translate(at.to_vec2());
        if fresh {
            number = if p.list == 2 { number + 1 } else { 0 };
            let y = q.center().y;
            if p.list == 1 {
                ui.painter().circle_filled(pos2(at.x + 12.0, y), 2.6, ink);
            } else if p.list == 2 {
                ui.painter().text(pos2(at.x + 19.0, y), Align2::RIGHT_CENTER, format!("{number}."), regular(15.0 * scale), ink);
            }
        }
        if let Some(x) = r.look.get(k).and_then(|l| (l.pic as usize).checked_sub(1)).and_then(|i| r.pics.get(i)) {
            let s = pic_size(x, pics, wide);
            let b = egui::Rect::from_min_size(pos2(q.left(), q.top() + 4.0), s);
            match pics.get(&x.0) {
                Some(t) => ui.painter().image(t.id(), b, egui::Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE),
                None => {
                    ui.painter().rect_filled(b, 6.0, RAISED)
                }
            };
        }
        k += row.row.glyphs.len() + usize::from(row.ends_with_newline);
        fresh = row.ends_with_newline;
        line += usize::from(fresh);
    }
}

/// Shows a signature the way it will look.
pub fn show(app: &mut App, ui: &mut Ui, s: &Sign) {
    let r = sign::read(&s.html).0;
    let pics = app.sign_pics(ui.ctx(), &r);
    let wide = ui.available_width();
    let g = layout(ui, &r, wide, 1.0, TEXT, ACCENT_TEXT, &pics);
    let (q, _) = ui.allocate_exact_size(vec2(wide, g.size().y), Sense::hover());
    ui.painter().galley(q.min, g.clone(), TEXT);
    extras(ui, &g, q.min, &r, wide, 1.0, TEXT, &pics);
}

/// A button of the bar: a letter or a symbol.
fn mark(ui: &mut Ui, letter: Option<(&str, bool, bool)>, icon: Icon, name: &str, on: bool) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(vec2(33.0, 36.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name));
    if on || resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(9), if on { RAISED.lerp_to_gamma(FIELD, 0.3) } else { RAISED });
    }
    let ink = if on { ACCENT_TEXT } else { TEXT };
    match letter {
        Some((l, italic, under)) => {
            let mut x = RichText::new(l).font(bold(18.0)).color(ink);
            if italic {
                x = x.italics();
            }
            if under {
                x = x.underline();
            }
            let g = egui::WidgetText::from(x).into_galley(ui, None, 40.0, egui::TextStyle::Body);
            ui.painter().galley(r.center() - g.size() / 2.0, g, ink);
        }
        None => icons::paint(ui.painter(), egui::Rect::from_center_size(r.center(), vec2(20.0, 20.0)), icon, ink, 0.0),
    }
    focus_ring(ui, &resp);
    resp.on_hover_text(name)
}

const COLORS: [[u8; 3]; 15] = [[0, 0, 0], [68, 68, 68], [136, 136, 136], [200, 200, 200], [255, 255, 255], [200, 30, 30], [255, 86, 48], [230, 140, 0], [190, 160, 0], [30, 140, 60], [0, 140, 140], [70, 180, 200], [30, 90, 200], [110, 60, 190], [200, 50, 130]];

impl App {
    pub fn sign_pics(&mut self, ctx: &egui::Context, r: &Rich) -> Pics {
        let mut out = Pics::new();
        for (id, _) in &r.pics {
            if !self.sign_tex.contains_key(id) {
                let Some(p) = lock(&self.engine.shared).pics.get(id).cloned() else { continue };
                self.sign_tex.insert(id.clone(), ctx.load_texture("sign", egui::ColorImage::from_rgba_unmultiplied([p.w, p.h], &p.rgba), egui::TextureOptions::LINEAR));
            }
            out.extend(self.sign_tex.get(id).map(|t| (id.clone(), t.clone())));
        }
        out
    }

    /// Opens the file chooser and hands over what was picked.
    pub fn choose(&self, name: &str, kinds: Option<(&'static str, &'static [&'static str])>, job: impl FnOnce(Vec<std::path::PathBuf>) -> Job + Send + 'static) {
        let (desk, name) = (self.engine.desk_sender(), name.to_owned());
        // For tests without a desktop. Not part of finished packages.
        #[cfg(debug_assertions)]
        if let Ok(p) = std::env::var("PICK_FILES") {
            let kinds = kinds.map(|k| k.1).unwrap_or_default();
            let l = p.split(':').map(std::path::PathBuf::from).filter(|p| p.extension().is_some_and(|e| if kinds.is_empty() { e != "png" } else { kinds.contains(&&*e.to_string_lossy()) })).collect();
            let _ = desk.send(job(l));
            return;
        }
        std::thread::spawn(move || {
            let mut d = rfd::FileDialog::new().set_title(name);
            if let Some((n, k)) = kinds {
                d = d.add_filter(n, k);
            }
            if let Some(p) = d.pick_files() {
                let _ = desk.send(job(p));
            }
        });
    }
}

pub fn window(app: &mut App, ui: &mut Ui) {
    let Some(mut e) = app.editor.take() else { return };
    // Taken out first: the lock must be free again inside the loop.
    let loaded = std::mem::take(&mut lock(&app.engine.shared).loaded);
    for (pic, f) in loaded {
        e.added.push(f.id.clone());
        if pic {
            let w = lock(&app.engine.shared).pics.get(&f.id).map_or(300, |p| (p.w as u32).min(WIDE));
            if e.sign.raw {
                e.html.push_str(&format!("\n<img src=\"cid:{}\" width=\"{w}\" alt=\"\">", f.id));
            } else {
                e.pen.picture(&f.id, w);
            }
            e.sign.pics.push(f);
        } else {
            e.sign.files.push(f);
        }
    }
    let pics = {
        let r = if e.sign.raw { sign::read(&e.html).0 } else { e.pen.rich.clone() };
        app.sign_pics(ui.ctx(), &r)
    };
    let (mut save, mut close) = (false, false);
    let room = ui.ctx().content_rect().height();
    let m = egui::Modal::new(Id::unique("signature")).frame(egui::Frame::new().fill(PANEL).stroke(egui::Stroke::new(1.0, RAISED)).corner_radius(18).inner_margin(egui::Margin::symmetric(24, 18))).show(ui.ctx(), |ui| {
        ui.set_width(780.0);
        ui.horizontal(|ui| {
            ui.set_min_height(40.0);
            let w = ui.available_width();
            let x = ui.cursor().left();
            close |= quiet(ui, "", t("Abbrechen", "Cancel")).clicked();
            ui.painter().text(pos2(x + w / 2.0, ui.min_rect().center().y), Align2::CENTER_CENTER, t("E-Mail-Signatur", "Mail signature"), bold(19.0), TEXT);
        });
        ui.add_space(8.0);
        field(ui, t("Name der Signatur", "Name of the signature"), &mut e.sign.name, false);
        egui::Frame::new().fill(EMPTY).stroke(egui::Stroke::new(1.0, FIELD)).corner_radius(12).inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            bar(app, ui, &mut e);
            rule(ui);
            if e.pen.link.is_some() && !e.sign.raw {
                let w = ui.available_width();
                let (q, _) = ui.allocate_exact_size(vec2(w, 46.0), Sense::hover());
                ui.scope_builder(egui::UiBuilder::new().max_rect(q), |ui| link_line(ui, &mut e.pen));
            }
            ui.add_space(6.0);
            let high = (room - 420.0).clamp(150.0, 330.0) - if e.pen.link.is_some() && !e.sign.raw { 52.0 } else { 0.0 };
            if e.sign.raw {
                egui::ScrollArea::vertical().id_salt("html").max_height(high * 0.5).min_scrolled_height(high * 0.5).auto_shrink(false).show(ui, |ui| {
                    ui.add(egui::TextEdit::multiline(&mut e.html).code_editor().frame(egui::Frame::NONE).font(egui::FontId::monospace(14.0)).desired_rows(8).desired_width(f32::INFINITY));
                });
                rule(ui);
                muted(ui, t("Vorschau", "Preview"));
                let (_, out) = sign::clean(&e.html, &|i| Some(i.to_owned()));
                if out {
                    ui.add(egui::Label::new(RichText::new(t("Skripte und Dinge aus dem Internet werden beim Senden entfernt.", "Scripts and things from the internet are removed when sending.")).color(ACCENT_TEXT)).wrap());
                }
                let (r, _) = sign::read(&e.html);
                sheet(ui, true, |ui, ink, tint| {
                    egui::ScrollArea::vertical().id_salt("look").max_height(high * 0.5).auto_shrink([false, true]).show(ui, |ui| {
                        let wide = ui.available_width();
                        let g = layout(ui, &r, wide, 1.0, ink, tint, &pics);
                        let (q, _) = ui.allocate_exact_size(vec2(wide, g.size().y), Sense::hover());
                        ui.painter().galley(q.min, g.clone(), ink);
                        extras(ui, &g, q.min, &r, wide, 1.0, ink, &pics);
                    });
                });
            } else {
                let paper = e.pen.paper;
                sheet(ui, paper, |ui, ink, tint| {
                    egui::ScrollArea::vertical().id_salt("rich").max_height(high).min_scrolled_height(high).auto_shrink(false).show(ui, |ui| rich(ui, &mut e.pen, ink, tint, &pics, high, t("Schreibe hier deine Signatur …", "Write your signature here …")));
                });
            }
        });
        for i in (0..e.sign.files.len()).rev() {
            let f = &e.sign.files[i];
            let mut gone = false;
            ui.add_space(4.0);
            egui::Frame::new().fill(EMPTY).corner_radius(10).inner_margin(egui::Margin::symmetric(12, 4)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.set_min_height(40.0);
                    symbol(ui, icons::CLIP, 18.0, MUTED);
                    ui.label(line(ui, &f.name, medium(15.0), TEXT, 420.0));
                    muted(ui, format!("{}  ·  {}", util::size(f.size), t("geht mit jeder Mail mit", "goes along with every message")));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| gone = tool(ui, icons::TRASH, t("Entfernen", "Remove"), false).clicked());
                });
            });
            if gone {
                e.sign.files.remove(i);
            }
        }
        let hint = lock(&app.engine.shared).hint.clone();
        if let Some(h) = hint {
            ui.label(RichText::new(h).color(ACCENT_TEXT));
        }
        ui.add_space(12.0);
        let w = ui.available_width();
        ui.allocate_ui_with_layout(vec2(w, 42.0), egui::Layout::right_to_left(egui::Align::Center), |ui| save = primary(ui, icons::TICK, t("Speichern", "Save"), true).clicked());
    });
    // A click beside the window must never cost any work.
    let _ = m;
    let same = e.added.is_empty() && e.sign.name == e.first.0 && if e.sign.raw { e.html == e.first.1 } else { e.pen.rich.html() == e.first.2 };
    close |= same && e.pen.link.is_none() && ui.input(|i| i.key_pressed(egui::Key::Escape));
    if save {
        let mut s = e.sign;
        if !s.raw {
            s.html = e.pen.rich.html();
        } else {
            s.html = e.html;
        }
        s.name = util::cut(&util::clean(&s.name), 60);
        if s.name.is_empty() {
            s.name = t("Meine Signatur", "My signature").into();
        }
        s.pics.retain(|p| s.html.contains(&p.id));
        let used: Vec<&String> = s.pics.iter().chain(&s.files).map(|f| &f.id).collect();
        let lost: Vec<String> = e.added.into_iter().filter(|a| !used.contains(&a)).collect();
        if !lost.is_empty() {
            app.engine.desk(Job::DropFiles(lost));
        }
        let mut b = (*lock(&app.engine.shared).book).clone();
        match b.signs.iter_mut().find(|x| x.id == s.id) {
            Some(x) => *x = s,
            None => {
                // The first one is used at once, everything else is a choice.
                if b.signs.is_empty() {
                    let all = lock(&app.engine.shared).accounts.clone();
                    for mut a in all.into_iter().filter(|a| a.sign_new.is_empty() && a.sign_answer.is_empty()) {
                        (a.sign_new, a.sign_answer) = (s.id.clone(), s.id.clone());
                        app.engine.send(Cmd::Account(Box::new(a)));
                    }
                }
                b.signs.push(s);
            }
        }
        app.engine.send(Cmd::Book(Box::new(b)));
        app.say(ui, t("Gespeichert", "Saved").into());
    } else if close {
        if !e.added.is_empty() {
            app.engine.desk(Job::DropFiles(e.added));
        }
    } else {
        app.editor = Some(e);
    }
}

fn sheet(ui: &mut Ui, paper: bool, add: impl FnOnce(&mut Ui, Color32, Color32)) {
    egui::Frame::new().fill(if paper { Color32::WHITE } else { EMPTY }).corner_radius(8).inner_margin(10).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if paper {
            add(ui, Color32::from_rgb(20, 20, 20), Color32::from_rgb(0, 80, 200));
        } else {
            add(ui, TEXT, ACCENT_TEXT);
        }
    });
}

/// The text itself. Returns whether something was typed.
fn rich(ui: &mut Ui, e: &mut Pen, ink: Color32, tint: Color32, pics: &Pics, high: f32, hint: &str) -> bool {
    let (id, scale) = (e.id, e.scale);
    let wide = ui.available_width() - 4.0;
    if e.focus > 0 {
        e.focus -= 1;
        ui.ctx().request_repaint();
        let mut st = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
        st.cursor.set_char_range(Some(CCursorRange::two(CCursor::new(e.range.0), CCursor::new(e.range.1))));
        st.store(ui.ctx(), id);
        ui.memory_mut(|m| m.request_focus(id));
    }
    let mut text = e.rich.text.clone();
    let model = RefCell::new(&mut e.rich);
    let mut lay = |ui: &Ui, b: &dyn egui::TextBuffer, _: f32| {
        let mut m = model.borrow_mut();
        m.sync(b.as_str());
        layout(ui, &m, wide, scale, ink, tint, pics)
    };
    ui.visuals_mut().text_cursor.stroke.color = ink;
    let o = egui::TextEdit::multiline(&mut text).id(id).frame(egui::Frame::NONE).margin(egui::Margin::ZERO).desired_width(wide).min_size(vec2(wide, high - 8.0)).layouter(&mut lay).show(ui);
    // The text was already taken over while it was laid out, so comparing
    // both is not enough.
    let changed = text != e.rich.text || o.response.response.changed();
    e.rich.sync(&text);
    if changed {
        e.rich.next = None;
        ui.ctx().request_repaint();
    }
    extras(ui, &o.galley, o.galley_pos, &e.rich, wide, scale, ink, pics);
    if e.rich.text.is_empty() {
        ui.painter().text(o.galley_pos, Align2::LEFT_TOP, hint, regular(15.0 * scale), if ink == TEXT { MUTED } else { Color32::from_gray(110) });
    }
    if let Some(c) = o.cursor_range {
        let (a, b) = (c.primary.index.min(c.secondary.index), c.primary.index.max(c.secondary.index));
        let now = (usize::from(a), usize::from(b));
        if now != e.range {
            e.range = now;
            e.rich.next = None;
        }
    }
    changed
}

/// The line for the address of a link. Returns whether a link was set.
fn link_line(ui: &mut Ui, e: &mut Pen) -> bool {
    let Some(mut to) = e.link.take() else { return false };
    let field = e.id.with("link");
    let (mut done, mut off) = (false, false);
    if e.ask > 0 {
        e.ask -= 1;
        ui.memory_mut(|m| m.request_focus(field));
        ui.ctx().request_repaint();
    }
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        symbol(ui, icons::LINK, 20.0, MUTED);
        let r = egui::Frame::new().fill(PANEL).stroke(egui::Stroke::new(1.0, FIELD)).corner_radius(9).inner_margin(egui::Margin::symmetric(10, 8)).show(ui, |ui| ui.add(egui::TextEdit::singleline(&mut to).id(field).frame(egui::Frame::NONE).hint_text(t("www.beispiel.de, Mailadresse oder Telefonnummer", "www.example.com, mail address or phone number")).desired_width(390.0))).inner;
        let ok = sign::guess(&to).is_some();
        done = primary(ui, icons::TICK, t("Einfügen", "Insert"), ok).clicked() || ok && r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        off = quiet(ui, "", t("Kein Link", "No link")).clicked();
    });
    let (a, b) = e.range;
    if done {
        if let Some(u) = sign::guess(&to) {
            e.rich.links.push(u);
            let n = e.rich.links.len() as u16;
            let mut end = b;
            if a == b {
                let shown = to.trim().trim_start_matches("https://").trim_start_matches("mailto:").trim_start_matches("tel:").to_owned();
                end = a + shown.chars().count();
                e.rich.put(a, a, &shown);
            }
            e.rich.style(a, end, |l| l.link = n);
            e.range = (end, end);
            e.rich.next = Some(Look { link: 0, pic: 0, ..e.rich.at(a) });
            e.focus = 3;
        }
    } else if off {
        e.rich.style(a, b, |l| l.link = 0);
        e.focus = 3;
    } else {
        e.link = Some(to);
    }
    done || off
}

fn bar(app: &mut App, ui: &mut Ui, e: &mut Editor) {
    ui.horizontal(|ui| {
        ui.set_min_height(38.0);
        ui.spacing_mut().item_spacing.x = 1.0;
        let mut raw = e.sign.raw;
        ui.scope(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            if check_box(ui, t("Als HTML bearbeiten", "Edit as HTML"), &mut raw) {
                e.sign.raw = raw;
                if raw {
                    // Only a changed text replaces what was written by hand.
                    let (r, _) = sign::read(&e.html);
                    if r.html() != e.pen.rich.html() {
                        e.html = e.pen.rich.html();
                    }
                    e.pen.link = None;
                } else {
                    let (r, simple) = sign::read(&e.html);
                    (e.pen.rich, e.lossy) = (r, !simple);
                    e.pen.place(e.pen.rich.text.chars().count());
                    if e.lossy {
                        app.say(ui, t("Tabellen und besondere Stile bleiben nur in der HTML-Ansicht erhalten.", "Tables and special styles are only kept in the HTML view.").into());
                    }
                }
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            // Drawn from the right to the left.
            if mark(ui, None, icons::CLIP, t("Anhang, geht mit jeder Mail mit", "Attachment, goes along with every message"), false).clicked() {
                app.choose(t("Anhang für die Signatur", "Attachment for the signature"), None, |p| Job::SignFiles(p, false));
            }
            let r = mark(ui, None, icons::SMILE, t("Symbole und Emojis", "Symbols and emojis"), false);
            let mut pick = None;
            egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| pick = emojis(ui));
            if let Some(x) = pick {
                if e.sign.raw {
                    e.html.push_str(x);
                } else {
                    e.pen.put(x);
                }
            }
            if mark(ui, None, icons::PICTURE, t("Bild oder Logo", "Picture or logo"), false).clicked() {
                app.choose(t("Bild für die Signatur", "Picture for the signature"), Some(("PNG, JPG, GIF, WebP", &["png", "jpg", "jpeg", "gif", "webp"])), |p| Job::SignFiles(p, true));
            }
            if !e.sign.raw {
                marks_of(ui, &mut e.pen);
            }
        });
    });
}

/// The buttons for the design, drawn from the right to the left. Returns
/// whether something was changed.
fn marks_of(ui: &mut Ui, e: &mut Pen) -> bool {
    let (a, b) = e.range;
    let look = if a == b { e.rich.at(a) } else { e.rich.look.get(a).copied().unwrap_or_default() };
    let lines = e.rich.lines(a, b);
    let para = e.rich.para.get(*lines.start()).copied().unwrap_or_default();
    let mut act = false;
    if mark(ui, None, icons::EYE, t("So sieht es auf weißem Grund aus", "How it looks on white"), e.paper).clicked() {
        e.paper = !e.paper;
    }
    if mark(ui, None, icons::PLAIN, t("Gestaltung entfernen", "Remove design"), false).clicked() {
        e.rich.style(a, b, |l| *l = Look::default());
        for i in lines.clone() {
            e.rich.para[i] = Default::default();
        }
        act = true;
    }
    let r = mark(ui, None, icons::COLOR, t("Farbe", "Color"), look.color.is_some());
    egui::Popup::menu(&r).show(|ui| {
        ui.set_width(196.0);
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        for c in COLORS.chunks(5) {
            ui.horizontal(|ui| {
                for x in c {
                    let (q, resp) = ui.allocate_exact_size(vec2(35.0, 32.0), Sense::click());
                    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("#{:02x}{:02x}{:02x}", x[0], x[1], x[2])));
                    ui.painter().rect_filled(q, CornerRadius::same(8), Color32::from_rgb(x[0], x[1], x[2]));
                    ui.painter().rect_stroke(q, CornerRadius::same(8), egui::Stroke::new(if look.color == Some(*x) || resp.hovered() { 2.0 } else { 1.0 }, if look.color == Some(*x) { ACCENT } else { FIELD }), egui::StrokeKind::Inside);
                    if resp.clicked() {
                        e.rich.style(a, b, |l| l.color = Some(*x));
                        act = true;
                        ui.close();
                    }
                }
            });
        }
        if nav(ui, icons::CLOSE, t("Keine Farbe", "No color"), 0, false) {
            e.rich.style(a, b, |l| l.color = None);
            act = true;
            ui.close();
        }
    });
    // On the line of a picture the size belongs to the picture.
    let pic = e.rich.text.split('\n').scan(0, |n, l| { let s = *n; *n += l.chars().count() + 1; Some((s, l)) }).nth(*lines.start()).filter(|x| x.1.contains(PIC)).and_then(|x| (e.rich.look[x.0 + x.1.chars().take_while(|c| *c != PIC).count()].pic as usize).checked_sub(1));
    let r = mark(ui, None, icons::SIZE, if pic.is_some() { t("Größe des Bildes", "Size of the picture") } else { t("Schriftgröße", "Text size") }, look.size > 0);
    egui::Popup::menu(&r).show(|ui| {
        ui.set_width(180.0);
        if let Some(p) = pic {
            for (w, n) in [(120, t("klein", "small")), (240, t("mittel", "medium")), (400, t("groß", "large")), (WIDE, t("volle Breite", "full width"))] {
                if nav(ui, icons::PICTURE, n, 0, e.rich.pics[p].1 == w) {
                    e.rich.pics[p].1 = w;
                    act = true;
                    ui.close();
                }
            }
            return;
        }
        for (i, n) in [(1u8, t("klein", "small")), (0, t("normal", "normal")), (2, t("groß", "large")), (3, t("sehr groß", "very large"))] {
            if nav(ui, icons::SIZE, n, 0, look.size == i) {
                e.rich.style(a, b, |l| l.size = i);
                act = true;
                ui.close();
            }
        }
    });
    let sides = [(icons::LEFT, t("Links", "Left")), (icons::MIDDLE, t("Mitte", "Center")), (icons::RIGHT, t("Rechts", "Right"))];
    let r = mark(ui, None, sides[para.align.min(2) as usize].0, t("Ausrichtung", "Alignment"), para.align > 0);
    egui::Popup::menu(&r).show(|ui| {
        ui.set_width(160.0);
        for (i, (icon, n)) in sides.iter().enumerate() {
            if nav(ui, icon, n, 0, para.align as usize == i) {
                for l in lines.clone() {
                    e.rich.para[l] = sign::Para { align: i as u8, list: 0 };
                }
                act = true;
                ui.close();
            }
        }
    });
    for (n, icon, name) in [(1u8, icons::DOTS, t("Aufzählung", "Bullet list")), (2, icons::NUMBERS, t("Nummerierte Liste", "Numbered list"))] {
        if mark(ui, None, icon, name, para.list == n).clicked() {
            for l in lines.clone() {
                e.rich.para[l] = sign::Para { align: 0, list: if para.list == n { 0 } else { n } };
            }
            act = true;
        }
    }
    if mark(ui, None, icons::LINK, t("Link", "Link"), look.link > 0).clicked() {
        e.link = match e.link {
            Some(_) => None,
            None => {
                e.ask = 3;
                Some((look.link as usize).checked_sub(1).and_then(|i| e.rich.links.get(i)).cloned().unwrap_or_default())
            }
        };
    }
    if mark(ui, None, icons::CODE, t("Schreibmaschine", "Typewriter"), look.mono).clicked() {
        e.rich.style(a, b, |l| l.mono = !look.mono);
        act = true;
    }
    let mut keys = [false; 3];
    // Only while the text is being written, other fields keep their keys.
    if e.link.is_none() && (e.focus > 0 || ui.memory(|m| m.has_focus(e.id))) {
        for (k, x) in keys.iter_mut().zip([egui::Key::U, egui::Key::I, egui::Key::B]) {
            *k = ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, x));
        }
    }
    if mark(ui, Some(("U", false, true)), "", t("Unterstrichen", "Underlined"), look.under).clicked() || keys[0] {
        e.rich.style(a, b, |l| l.under = !look.under);
        act = true;
    }
    if mark(ui, Some(("I", true, false)), "", t("Kursiv", "Italic"), look.italic).clicked() || keys[1] {
        e.rich.style(a, b, |l| l.italic = !look.italic);
        act = true;
    }
    if mark(ui, Some(("B", false, false)), "", t("Fett", "Bold"), look.bold).clicked() || keys[2] {
        e.rich.style(a, b, |l| l.bold = !look.bold);
        act = true;
    }
    if act {
        e.focus = 3;
    }
    act
}

fn check_box(ui: &mut Ui, name: &str, on: &mut bool) -> bool {
    let g = ui.painter().layout_no_wrap(name.to_owned(), regular(14.0), TEXT);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 30.0, 36.0), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, *on, name));
    let b = egui::Rect::from_center_size(pos2(r.left() + 10.0, r.center().y), vec2(17.0, 17.0));
    ui.painter().rect(b, 4.0, if *on { ACCENT } else { Color32::TRANSPARENT }, egui::Stroke::new(1.5, if *on { ACCENT } else { FIELD }), egui::StrokeKind::Inside);
    if *on {
        icons::paint(ui.painter(), b, icons::TICK, DARK, 0.0);
    }
    ui.painter().galley(pos2(r.left() + 27.0, r.center().y - g.size().y / 2.0), g, TEXT);
    focus_ring(ui, &resp);
    if resp.clicked() {
        *on = !*on;
        return true;
    }
    false
}

/// The place for the text of a letter, with its buttons. Returns whether
/// something was changed.
pub fn letter(app: &mut App, ui: &mut Ui, e: &mut Pen, picture: &mut bool) -> bool {
    let pics = app.sign_pics(ui.ctx(), &e.rich);
    let mut changed = false;
    let on = ui.memory(|m| m.has_focus(e.id));
    let frame = egui::Frame::new().fill(PANEL).stroke(egui::Stroke::new(1.0, FIELD)).corner_radius(12).inner_margin(egui::Margin::symmetric(10, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.set_min_height(38.0);
            ui.spacing_mut().item_spacing.x = 1.0;
            ui.add_space(4.0);
            muted(ui, t("Nachricht", "Message"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let r = mark(ui, None, icons::SMILE, t("Symbole und Emojis", "Symbols and emojis"), false);
                let mut pick = None;
                egui::Popup::menu(&r).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| pick = emojis(ui));
                if let Some(x) = pick {
                    e.put(x);
                    changed = true;
                }
                *picture = mark(ui, None, icons::PICTURE, t("Bild in den Text setzen", "Put a picture into the text"), false).clicked();
                changed |= marks_of(ui, e);
            });
        });
        rule(ui);
        if e.link.is_some() {
            changed |= link_line(ui, e);
        }
        ui.add_space(4.0);
        let paper = e.paper;
        let hint = t("Schreibe hier deine Nachricht …", "Write your message here …");
        egui::Frame::new().fill(if paper { Color32::WHITE } else { PANEL }).corner_radius(8).inner_margin(egui::Margin::symmetric(4, 4)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let (ink, tint) = if paper { (Color32::from_rgb(20, 20, 20), Color32::from_rgb(0, 80, 200)) } else { (TEXT, ACCENT_TEXT) };
            changed |= rich(ui, e, ink, tint, &pics, 280.0, hint);
        });
    });
    if on {
        ui.painter().rect_stroke(frame.response.rect, 12.0, egui::Stroke::new(2.0, ACCENT), egui::StrokeKind::Inside);
    }
    changed
}
