//! Attached files: what was found in them, looking at them, saving and
//! deleting them.

use crate::icons;
use crate::mailbox::entry;
use crate::theme::*;
use crate::widgets::*;
use crate::{App, Snap};
use eframe::egui::{self, pos2, vec2, Label, RichText, TextureHandle, Ui};
use ravnux_mail_core::engine::Key;
use ravnux_mail_core::message::{File, View};
use ravnux_mail_core::preview::{self, Shown};
use ravnux_mail_core::scan::{self, Verdict, Why};
use ravnux_mail_core::{t, util, Res};
use std::sync::mpsc::{channel, Receiver};
use std::sync::Arc;

/// A file that is being looked at.
pub struct Viewer {
    view: Arc<View>,
    at: usize,
    pages: Vec<TextureHandle>,
    total: usize,
    text: Option<String>,
    error: Option<String>,
    wait: Option<Receiver<Res<Shown>>>,
    zoom: f32,
}

impl Viewer {
    pub fn new(ctx: &egui::Context, view: Arc<View>, at: usize) -> Viewer {
        let mut v = Viewer { view, at, pages: Vec::new(), total: 0, text: None, error: None, wait: None, zoom: 1.0 };
        v.load(ctx);
        v
    }

    fn load(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let (view, at, from, ctx) = (self.view.clone(), self.at, self.pages.len(), ctx.clone());
        std::thread::spawn(move || {
            let f = &view.files[at];
            let _ = tx.send(preview::show(&f.name, &f.kind, &f.data, from));
            ctx.request_repaint();
        });
        self.wait = Some(rx);
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(r) = self.wait.as_ref().and_then(|w| w.try_recv().ok()) else { return };
        self.wait = None;
        match r {
            Ok(Shown::Text(s)) => self.text = Some(s),
            Ok(Shown::Pages(p, from, all)) if from == self.pages.len() => {
                self.total = all;
                for x in p {
                    self.pages.push(ctx.load_texture("page", egui::ColorImage::from_rgba_unmultiplied([x.w, x.h], &x.rgba), egui::TextureOptions::LINEAR));
                }
            }
            Ok(_) => {}
            // What is already there stays.
            Err(_) if !self.pages.is_empty() => self.total = self.pages.len(),
            Err(e) => self.error = Some(e),
        }
    }
}

fn worst(f: &File) -> Verdict {
    if f.virus.get().is_some_and(|v| !v.is_empty()) {
        return Verdict::Danger;
    }
    scan::worst(&f.found)
}

fn sees(f: &File) -> bool {
    worst(f) < Verdict::Danger && preview::possible(&f.name, &f.kind, &f.data)
}

fn save(f: &File) -> String {
    match util::save_download(&f.name, &f.data) {
        Ok(p) => format!("{} {}", t("Gespeichert:", "Saved:"), p.display()),
        Err(e) => format!("{} {e}", t("Speichern fehlgeschlagen:", "Could not save:")),
    }
}

/// The files below the text. Pictures in `done` have their row in the text.
pub fn list(app: &mut App, ui: &mut Ui, s: &Snap, k: &Key, v: &Arc<View>, locked: bool, done: &[usize]) {
    let (inside, files): (Vec<usize>, Vec<usize>) = (0..v.files.len()).filter(|i| !done.contains(i)).partition(|i| v.files[*i].inside);
    if files.len() > 1 {
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.set_min_height(36.0);
            ui.label(RichText::new(t("{} Anhänge", "{} attachments").replace("{}", &files.len().to_string())).font(bold(16.0)));
            if !locked {
                ui.add_space(8.0);
                if link(ui, icons::SAVE, t("Alle herunterladen", "Download all")).clicked() {
                    // Dangerous files are only saved one by one.
                    let good: Vec<_> = files.iter().filter(|i| worst(&v.files[**i]) < Verdict::Danger).collect();
                    let n = good.iter().filter(|i| util::save_download(&v.files[***i].name, &v.files[***i].data).is_ok()).count();
                    app.say(ui, t("{} von {} Dateien gespeichert", "{} of {} files saved").replacen("{}", &n.to_string(), 1).replacen("{}", &files.len().to_string(), 1));
                }
            }
        });
    }
    for i in files {
        row(app, ui, s, k, v, i, locked);
    }
    if inside.is_empty() {
        return;
    }
    let all = app.inside;
    ui.add_space(14.0);
    if all {
        ui.label(RichText::new(t("Kleine Bilder im Text", "Small pictures in the text")).font(bold(16.0)));
        for i in inside {
            row(app, ui, s, k, v, i, locked);
        }
    } else if link(ui, icons::PICTURE, &t("Kleine Bilder im Text: {}", "Small pictures in the text: {}").replace("{}", &inside.len().to_string())).clicked() {
        app.inside = true;
    }
}

pub fn row(app: &mut App, ui: &mut Ui, s: &Snap, k: &Key, v: &Arc<View>, i: usize, locked: bool) {
    let f = &v.files[i];
    let bad = worst(f);
    let going = entry(s, k).is_some_and(|e| e.cut.contains(&i));
    ui.add_space(8.0);
    egui::Frame::new().fill(EMPTY).corner_radius(12).inner_margin(egui::Margin { left: 16, right: 12, top: 10, bottom: 10 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        let small = ui.available_width() < 560.0;
        ui.horizontal(|ui| {
            let icon = if bad >= Verdict::Careful { icons::WARN } else if f.kind.starts_with("image/") { icons::PICTURE } else { icons::FILE };
            symbol(ui, icon, 24.0, if bad >= Verdict::Careful { ACCENT_TEXT } else { MUTED });
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let w = ui.available_width() - if small { 0.0 } else { 340.0 };
                let g = line(ui, &f.name, bold(15.0), if going { MUTED } else { TEXT }, w);
                let r = ui.label(g).on_hover_text(&f.name).rect;
                if going {
                    ui.painter().hline(r.x_range(), r.center().y + 1.0, egui::Stroke::new(1.5, MUTED));
                }
                let state = if going {
                    t("wird gelöscht", "being deleted")
                } else if bad == Verdict::Danger {
                    t("gefährlich", "dangerous")
                } else if bad == Verdict::Careful {
                    t("Vorsicht", "Caution")
                } else if f.virus.get().is_some() {
                    t("geprüft, auch vom Virenscanner", "checked, also by the virus scanner")
                } else {
                    t("geprüft, nichts gefunden", "checked, nothing found")
                };
                let state = if f.found == [Why::Locked] && !going { t("nicht prüfbar", "cannot be checked") } else { state };
                let ink = if bad >= Verdict::Careful && !going { ACCENT_TEXT } else { MUTED };
                ui.label(line(ui, &format!("{}  ·  {state}", f.size), regular(14.0), ink, w));
                if small && !going {
                    ui.horizontal(|ui| links(app, ui, s, k, v, i, locked));
                }
            });
            if !small && !going {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                        // Three links next to each other, up to the right edge.
                        let w = ui.memory(|m| m.data.get_temp::<f32>(egui::Id::unique(("links", i)))).unwrap_or(330.0);
                        ui.add_space((ui.available_width() - w).max(0.0));
                        let from = ui.cursor().left();
                        links(app, ui, s, k, v, i, locked);
                        let n = ui.min_rect().right() - from;
                        if (n - w).abs() > 0.5 {
                            ui.memory_mut(|m| m.data.insert_temp(egui::Id::unique(("links", i)), n));
                            ui.ctx().request_repaint();
                        }
                    });
                });
            }
        });
        let virus = f.virus.get().filter(|v| !v.is_empty()).map(|v| Why::Virus(v.clone()));
        for w in virus.iter().chain(&f.found) {
            ui.add(Label::new(RichText::new(format!("•  {}", w.text())).color(if w.verdict() == Verdict::Note { MUTED } else { ACCENT_TEXT })).wrap());
        }
        if let Some(x) = app.shown.small.get(i).and_then(Option::as_ref).filter(|_| !locked && !going && !f.inside) {
            let x = x.clone();
            ui.add_space(8.0);
            crate::reader::image(ui, &x, 420.0);
        }
    });
}

/// Look, download, delete.
fn links(app: &mut App, ui: &mut Ui, s: &Snap, k: &Key, v: &Arc<View>, i: usize, locked: bool) {
    let f = &v.files[i];
    ui.spacing_mut().item_spacing.x = 4.0;
    if locked {
        muted(ui, t("gesperrt", "locked"));
    } else {
        if sees(f) && link(ui, icons::EYE, t("Anzeigen", "View")).on_hover_text(t("Öffnet die Datei abgeschottet, ohne Zugriff auf deinen Rechner", "Opens the file locked in, without access to your computer")).clicked() {
            app.viewer = Some(Viewer::new(ui.ctx(), v.clone(), i));
        }
        let danger = worst(f) == Verdict::Danger;
        let sure = app.ask_file == Some(i);
        if link(ui, icons::SAVE, if sure { t("Trotzdem herunterladen", "Download anyway") } else { t("Herunterladen", "Download") }).clicked() {
            if danger && !sure {
                app.ask_file = Some(i);
                app.say(ui, t("Diese Datei kann deinem Rechner schaden. Speichere sie nur, wenn du sie erwartet hast.", "This file can harm your computer. Save it only if you expected it.").into());
            } else {
                app.ask_file = None;
                app.say(ui, save(f));
            }
        }
    }
    if v.can_strip && app.can_strip(s, k) && link(ui, icons::TRASH, t("Löschen", "Delete")).on_hover_text(t("Entfernt nur diese Datei, die Mail bleibt. Das Original kommt in den Papierkorb.", "Removes only this file, the message stays. The original goes to the trash.")).clicked() {
        app.strip(ui, s, k, i, &f.name);
    }
}

pub fn viewer(app: &mut App, ui: &mut Ui) {
    let Some(mut w) = app.viewer.take() else { return };
    w.poll(ui.ctx());
    let size = ui.ctx().content_rect().size() - vec2(64.0, 56.0);
    let good: Vec<usize> = (0..w.view.files.len()).filter(|i| sees(&w.view.files[*i])).collect();
    let here = good.iter().position(|i| *i == w.at).unwrap_or(0);
    let mut go = None;
    let mut close = false;
    let m = egui::Modal::new(egui::Id::unique("viewer")).frame(egui::Frame::new().fill(BG).stroke(egui::Stroke::new(1.0, RAISED)).corner_radius(18).inner_margin(egui::Margin::same(14))).show(ui.ctx(), |ui| {
        ui.set_width(size.x - 28.0);
        ui.set_height(size.y - 28.0);
        let f = &w.view.files[w.at];
        ui.horizontal(|ui| {
            ui.set_min_height(42.0);
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.add_space(6.0);
            let n = line(ui, &f.name, bold(17.0), TEXT, ui.available_width() - 560.0);
            ui.label(n);
            ui.add_space(6.0);
            let pages = if w.total > 1 { format!("  ·  {}", t("{} Seiten", "{} pages").replace("{}", &w.total.to_string())) } else { String::new() };
            muted(ui, format!("{}{pages}", f.size));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                close |= tool(ui, icons::CLOSE, t("Schließen (Esc)", "Close (Esc)"), false).clicked();
                if link(ui, icons::SAVE, t("Herunterladen", "Download")).clicked() {
                    let m = save(f);
                    app.say(ui, m);
                }
                if good.len() > 1 {
                    if tool(ui, icons::NEXT, t("Nächste Datei", "Next file"), false).clicked() || ui.input(|i| i.key_pressed(egui::Key::ArrowRight)) {
                        go = good.get(here + 1).or(good.first()).copied();
                    }
                    if tool(ui, icons::BACK, t("Vorige Datei", "Previous file"), false).clicked() || ui.input(|i| i.key_pressed(egui::Key::ArrowLeft)) {
                        go = good.get(here.wrapping_sub(1)).or(good.last()).copied();
                    }
                }
                if tool(ui, icons::ADD, t("Größer (+)", "Larger (+)"), false).clicked() || ui.input(|i| i.key_pressed(egui::Key::Plus)) {
                    w.zoom = (w.zoom * 1.25).min(4.0);
                }
                if tool(ui, icons::LESS, t("Kleiner (-)", "Smaller (-)"), false).clicked() || ui.input(|i| i.key_pressed(egui::Key::Minus)) {
                    w.zoom = (w.zoom / 1.25).max(0.3);
                }
            });
        });
        ui.add_space(6.0);
        let paper = f.kind == "application/pdf" || w.total > 1;
        let mut more = false;
        egui::Frame::new().fill(PANEL).corner_radius(12).show(ui, |ui| {
            ui.set_min_size(ui.available_size() - vec2(0.0, 30.0));
            let room = vec2(ui.available_width(), ui.available_height() - 30.0);
            egui::ScrollArea::both().id_salt(("viewer", w.at)).auto_shrink(false).max_height(room.y).show(ui, |ui| {
                if let Some(e) = &w.error {
                    ui.add_space(room.y / 2.0 - 20.0);
                    ui.vertical_centered(|ui| muted(ui, e));
                } else if let Some(x) = &w.text {
                    egui::Frame::new().inner_margin(24).show(ui, |ui| {
                        let mono = !f.name.to_lowercase().ends_with(".docx") && !f.name.to_lowercase().ends_with(".odt");
                        let font = if mono { egui::FontId::monospace(15.0 * w.zoom) } else { regular(17.0 * w.zoom) };
                        ui.set_max_width(room.x - 48.0);
                        ui.add(Label::new(RichText::new(x).font(font)).selectable(true).wrap());
                    });
                } else {
                    for (i, p) in w.pages.iter().enumerate() {
                        let s = p.resolution_vec2();
                        let fit = if paper { (room.x - 48.0).min(900.0) / s.x } else { ((room.x - 32.0) / s.x).min((room.y - 32.0) / s.y).min(1.0) };
                        let s = s * fit * w.zoom;
                        ui.add_space(if paper { 16.0 } else { ((room.y - s.y) / 2.0).max(16.0) });
                        let (r, _) = ui.allocate_exact_size(vec2(s.x.max(room.x), s.y), egui::Sense::hover());
                        if ui.is_rect_visible(r) {
                            let r = egui::Rect::from_center_size(r.center(), s);
                            ui.painter().add(egui::epaint::RectShape::filled(r, if paper { 4.0 } else { 8.0 }, egui::Color32::WHITE).with_texture(p.id(), egui::Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0))));
                            more |= i + 2 >= w.pages.len();
                        }
                    }
                    ui.add_space(16.0);
                    if w.wait.is_some() {
                        ui.vertical_centered(|ui| muted(ui, t("Wird geöffnet …", "Opening …")));
                    }
                }
            });
        });
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.add_space(6.0);
            symbol(ui, icons::SHIELD, 15.0, MUTED);
            let only = if w.text.is_some() { format!("  {}", t("Es wird nur der Text gezeigt.", "Only the text is shown.")) } else { String::new() };
            if w.wait.is_none() && w.pages.is_empty() && w.text.is_none() {
                muted(ui, t("Die Datei wurde nicht geöffnet.", "The file was not opened."));
            } else {
                muted(ui, format!("{}{only}", t("Abgeschottet geöffnet: ohne Internet, ohne Zugriff auf deine Dateien.", "Opened locked in: no internet, no access to your files.")));
            }
        });
        if more && w.pages.len() < w.total && w.wait.is_none() {
            w.load(ui.ctx());
        }
    });
    if close || m.should_close() {
        return;
    }
    app.viewer = Some(match go.filter(|g| *g != w.at) {
        Some(g) => Viewer::new(ui.ctx(), w.view, g),
        None => w,
    });
}
