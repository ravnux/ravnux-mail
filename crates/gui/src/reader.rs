//! The opened message.

use crate::compose::Kind as Answer;
use crate::icons;
use crate::mailbox::{conversation, entry};
use crate::theme::*;
use crate::widgets::*;
use crate::{App, Snap};
use eframe::egui::{self, vec2, Label, RichText, Ui};
use ravnux_mail_core::auth::Sender;
use ravnux_mail_core::engine::Cmd;
use ravnux_mail_core::html::Kind;
use ravnux_mail_core::message::{Entry, View};
use ravnux_mail_core::picture::Pic;
use ravnux_mail_core::safety::{self, Risk};
use ravnux_mail_core::{t, util};

/// A link that was clicked and waits for a decision.
pub struct Target {
    pub url: url::Url,
    pub cleaned: bool,
}

/// Pictures of the open message on the graphics card.
#[derive(Default)]
pub struct Shown {
    at: usize,
    text: Vec<(String, egui::TextureHandle)>,
    pub small: Vec<Option<egui::TextureHandle>>,
}

impl Shown {
    fn load(&mut self, ctx: &egui::Context, v: &std::sync::Arc<View>) {
        let at = std::sync::Arc::as_ptr(v) as usize;
        if self.at == at {
            return;
        }
        let up = |p: &Pic| ctx.load_texture("mail", egui::ColorImage::from_rgba_unmultiplied([p.w, p.h], &p.rgba), egui::TextureOptions::LINEAR);
        *self = Shown { at, text: v.pics.iter().map(|(n, p)| (n.clone(), up(p))).collect(), small: v.small.iter().map(|p| p.as_ref().map(up)).collect() };
    }
}

pub fn image(ui: &mut Ui, t: &egui::TextureHandle, height: f32) {
    let s = t.resolution_vec2();
    let k = (ui.available_width() / s.x).min(height / s.y).min(1.0);
    let (r, _) = ui.allocate_exact_size(s * k, egui::Sense::hover());
    ui.painter().add(egui::epaint::RectShape::filled(r, 8.0, egui::Color32::WHITE).with_texture(t.id(), egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0))));
}

/// A fact about the message. Pointing at it explains more.
fn chip(ui: &mut Ui, icon: icons::Icon, text: &str, bad: bool, why: &str) {
    let ink = if bad { ACCENT_TEXT } else { MUTED };
    let g = ui.painter().layout_no_wrap(text.to_owned(), regular(14.0), ink);
    let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 38.0, 28.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 14.0, EMPTY);
    icons::paint(ui.painter(), egui::Rect::from_center_size(egui::pos2(r.left() + 17.0, r.center().y), vec2(14.0, 14.0)), icon, ink, 0.0);
    ui.painter().galley(egui::pos2(r.left() + 28.0, r.center().y - g.size().y / 2.0), g, ink);
    if !why.is_empty() {
        resp.on_hover_text(why);
    }
}

/// What can be done with the open message.
pub fn bar(app: &mut App, ui: &mut Ui, s: &Snap) {
    let Some((k, view)) = &s.open else { return };
    let Some(e) = entry(s, k).filter(|e| !e.gone) else { return };
    let locked = e.level() == Risk::Danger && s.settings.lock_links;
    let (mut answer, mut act) = (None, None);
    egui::Frame::new().inner_margin(egui::Margin { left: 24, right: 20, top: 12, bottom: 2 }).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            if let (Some(v), false) = (view, locked) {
                let small = ui.available_width() < 520.0;
                if if small { tool(ui, icons::REPLY, t("Antworten", "Reply"), false) } else { plain(ui, icons::REPLY, t("Antworten", "Reply")) }.clicked() {
                    answer = Some((v.clone(), Answer::Reply));
                }
                if v.head.to.len() + v.head.cc.len() > 1 && tool(ui, icons::REPLY_ALL, t("Allen antworten", "Reply to all"), false).clicked() {
                    answer = Some((v.clone(), Answer::ReplyAll));
                }
                if tool(ui, icons::FORWARD, t("Weiterleiten", "Forward"), false).clicked() {
                    answer = Some((v.clone(), Answer::Forward));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let m = tool(ui, icons::MORE, t("Mehr", "More"), false);
                egui::Popup::menu(&m).show(|ui| {
                    if let Some(a) = crate::mailbox::menu(ui, s, std::slice::from_ref(k)) {
                        act = Some(a);
                    }
                });
                let x = app.tools(ui, s, std::slice::from_ref(k), false);
                act = act.take().or(x);
            });
        });
    });
    if let Some((v, a)) = answer {
        app.answer(s, k, e, &v, a);
    } else if let Some(a) = act {
        app.act(ui, s, vec![k.clone()], a);
    }
}

const MAX_BLOCKS: usize = 4_000;

fn sender(e: &Entry) -> (String, bool, String) {
    if e.outgoing {
        return (t("du selbst", "yourself").into(), false, String::new());
    }
    let d = util::org(util::domain_of(&e.from_addr));
    match &e.sender {
        Sender::Verified => (t("bestätigt", "confirmed").into(), false, format!("{} {d}", t("Die Signatur gehört zu", "The signature belongs to"))),
        Sender::Other(o) => (t("nicht bestätigt", "not confirmed").into(), true, format!("{} {o}", t("Unterschrieben von einer anderen Adresse:", "Signed by a different domain:"))),
        Sender::Broken => (t("verändert", "changed").into(), true, t("Die Unterschrift passt nicht, der Inhalt wurde unterwegs verändert", "The signature does not match, the content was changed on the way").into()),
        Sender::Expired => (t("nicht mehr prüfbar", "no longer checkable").into(), false, t("Der Schlüssel zu dieser Mail ist nicht mehr veröffentlicht. Bei älteren Mails ist das normal.", "The key for this message is no longer published. This is normal for older messages.").into()),
        Sender::Unsigned => (t("nicht bestätigt", "not confirmed").into(), true, t("Diese Mail trägt keine Unterschrift.", "This message carries no signature.").into()),
        Sender::Unknown => (t("noch nicht geprüft", "not checked yet").into(), false, t("Die Prüfung ist ausgeschaltet oder es gab keine Verbindung.", "The check is switched off or there was no connection.").into()),
    }
}

pub fn show(app: &mut App, ui: &mut Ui, s: &Snap) {
    let Some((k, view)) = &s.open else {
        ui.add_space(ui.available_height().min(500.0) * 0.4);
        ui.vertical_centered(|ui| {
            muted(ui, t("Wähle links eine Mail aus.", "Choose a message on the left."));
            muted(ui, t("Strg K findet alles.", "Ctrl K finds everything."));
        });
        return;
    };
    let Some(e) = entry(s, k).filter(|e| !e.gone) else {
        muted(ui, t("Diese Mail gibt es nicht mehr.", "This message no longer exists."));
        return;
    };
    let level = e.level();
    let locked = level == Risk::Danger && s.settings.lock_links;

    let closed = e.encrypted && !e.opened && matches!(e.subject.as_str(), "..." | "…" | "");
    ui.add(Label::new(RichText::new(if closed { t("Verschlüsselte Mail", "Encrypted message") } else if e.subject.is_empty() { t("(ohne Betreff)", "(no subject)") } else { &e.subject }).font(bold(26.0))).selectable(true).wrap());
    ui.add_space(10.0);
    let all = if s.settings.threads { conversation(s, k, e) } else { Vec::new() };
    let mut go = None;
    let at = all.iter().position(|m| m.0 == *k).unwrap_or(0);
    for m in all.iter().take(at) {
        if step(ui, m.1) {
            go = Some(m.0.clone());
        }
    }
    if at > 0 {
        ui.add_space(10.0);
    }
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(vec2(44.0, 44.0), egui::Sense::hover());
        avatar(ui.painter(), r.center(), 22.0, e.name(), level);
        ui.add_space(4.0);
        let small = ui.available_width() < 480.0;
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.horizontal(|ui| {
                let w = ui.available_width() - if small { 0.0 } else { 200.0 };
                ui.scope(|ui| {
                    ui.set_max_width(w);
                    ui.add(Label::new(RichText::new(e.name()).font(bold(16.0))).selectable(true).truncate());
                    if !e.from_name.is_empty() {
                        ui.add(Label::new(RichText::new(&e.from_addr).color(MUTED)).selectable(true).truncate());
                    }
                });
                if !small {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| muted(ui, util::long_date(e.date)));
                }
            });
            if small {
                muted(ui, util::long_date(e.date));
            }
            if !e.to.is_empty() {
                ui.add(Label::new(RichText::new(format!("{} {}", t("an", "to"), e.to)).color(MUTED)).truncate());
            }
        });
    });
    ui.add_space(12.0);
    let (name, bad, why) = sender(e);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
        chip(ui, icons::PERSON, &format!("{} {name}", t("Absender", "Sender")), bad, &why);
        chip(ui, icons::LOCK, if e.encrypted { t("Ende zu Ende verschlüsselt", "Encrypted end to end") } else { t("nur unterwegs verschlüsselt", "encrypted in transit only") }, false, "");
        if e.trackers > 0 {
            chip(ui, icons::HIDDEN, &t("Tracker blockiert: {}", "Trackers blocked: {}").replace("{}", &e.trackers.to_string()), false, t("Unsichtbare Bilder, die dem Absender melden, dass du liest", "Invisible pictures that tell the sender that you are reading"));
        }
        if e.images > 0 {
            chip(ui, icons::PICTURE, &t("Bilder blockiert: {}", "Pictures blocked: {}").replace("{}", &e.images.to_string()), false, t("Sie liegen im Internet. So sieht der Absender nicht, dass du die Mail liest.", "They lie on the internet. This way the sender cannot see that you are reading."));
        }
        if e.links > 0 {
            chip(ui, icons::LINK, &if locked { t("Links gesperrt: {}", "Links locked: {}") } else { t("Links geprüft: {}", "Links checked: {}") }.replace("{}", &e.links.to_string()), locked, "");
        }
    });
    ui.add_space(18.0);

    if level > Risk::None {
        let (fill, ink) = if level == Risk::Danger { (ACCENT, DARK) } else { (EMPTY, TEXT) };
        card(ui, fill, |ui| {
            let head = if level == Risk::Danger { t("Vorsicht, diese Mail will dich wahrscheinlich täuschen", "Careful, this message probably wants to deceive you") } else { t("An dieser Mail ist etwas auffällig", "Something about this message is unusual") };
            let tone = if level == Risk::Danger { DARK } else { ACCENT_TEXT };
            ui.horizontal(|ui| {
                symbol(ui, icons::WARN, 24.0, tone);
                ui.add_space(2.0);
                ui.label(RichText::new(head).font(bold(18.0)).color(tone));
            });
            for r in e.reasons.iter().take(6) {
                ui.add(Label::new(RichText::new(format!("•  {}", r.text())).color(ink)).wrap());
            }
            if locked {
                ui.add_space(2.0);
                ui.label(RichText::new(t("Links und Anhänge sind gesperrt.", "Links and attachments are locked.")).color(ink));
            }
            ui.add_space(6.0);
            let b = egui::Button::new(RichText::new(t("Ich kenne den Absender, Warnung ausblenden", "I know the sender, hide the warning")).color(if level == Risk::Danger { DARK } else { TEXT })).fill(egui::Color32::TRANSPARENT).stroke(egui::Stroke::new(1.0, ink)).min_size(vec2(0.0, 42.0));
            if ui.add(b).clicked() {
                app.engine.send(Cmd::Trust(k.clone(), true));
            }
        });
        ui.add_space(14.0);
    } else if e.trusted && e.risk > Risk::None {
        ui.horizontal(|ui| {
            muted(ui, t("Du hast die Warnung ausgeblendet.", "You have hidden the warning."));
            if quiet(ui, icons::WARN, t("Wieder anzeigen", "Show again")).clicked() {
                app.engine.send(Cmd::Trust(k.clone(), false));
            }
        });
    }

    let Some(v) = view else {
        muted(ui, t("Öffne …", "Opening …"));
        return;
    };
    app.shown.load(ui.ctx(), v);
    if e.header_only {
        muted(ui, t("Diese Mail ist sehr groß. Der Inhalt wird in dieser Version nicht geladen.", "This message is very large. This version does not load its content."));
    }
    crate::pgp::in_mail(app, ui, s, e, v);

    let mut click = None;
    let mut done = Vec::new();
    ui.scope(|ui| {
        ui.set_max_width(ui.available_width().min(720.0));
        ui.spacing_mut().item_spacing.y = 0.0;
        for (n, b) in v.doc.blocks.iter().take(MAX_BLOCKS).enumerate() {
            if let Some(p) = &b.pic {
                if let Some(x) = app.shown.text.iter().find(|x| x.0 == *p).map(|x| x.1.clone()) {
                    let big = x.resolution_vec2().min_elem() >= 90.0;
                    if let Some(i) = v.files.iter().position(|f| f.inside && f.cid == *p).filter(|i| big && !done.contains(i)) {
                        done.push(i);
                        crate::files::row(app, ui, s, k, v, i, locked);
                        ui.add_space(6.0);
                    }
                    image(ui, &x, 900.0);
                    ui.add_space(12.0);
                }
                continue;
            }
            let size = if b.kind == Kind::Heading { 21.0 } else { 17.0 } * s.settings.zoom.clamp(70, 200) as f32 / 100.0;
            let ink = if b.kind == Kind::Quote || level == Risk::Danger { MUTED } else { TEXT };
            let left = match b.kind {
                Kind::Quote => 16,
                Kind::Item => 6,
                _ => 0,
            };
            let r = egui::Frame::new().inner_margin(egui::Margin { left, ..Default::default() }).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(0.0, 3.0);
                    if b.kind == Kind::Item {
                        ui.label(RichText::new("•  ").font(regular(size)).color(MUTED));
                    }
                    for x in &b.spans {
                        let mut text = RichText::new(&x.text).font(if x.bold || b.kind == Kind::Heading { bold(size) } else { regular(size) }).color(ink);
                        if x.italic {
                            text = text.italics();
                        }
                        match x.link {
                            Some(l) if !locked => {
                                let resp = ui.add(Label::new(text.color(ACCENT_TEXT).underline()).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand);
                                let to = safety::target(&v.doc.links[l].href);
                                if let Some(u) = &to {
                                    resp.clone().on_hover_text(u.host_str().unwrap_or_default());
                                }
                                if resp.clicked() {
                                    click = Some(to);
                                }
                            }
                            Some(_) => {
                                if ui.add(Label::new(text.strikethrough()).sense(egui::Sense::click())).on_hover_text(t("Dieser Link ist gesperrt", "This link is locked")).clicked() {
                                    click = Some(None);
                                }
                            }
                            None => {
                                ui.add(Label::new(text).selectable(true));
                            }
                        }
                    }
                });
            });
            if b.kind == Kind::Quote {
                let q = r.response.rect;
                ui.painter().vline(q.left() + 3.0, q.y_range(), egui::Stroke::new(2.0, FIELD));
            }
            let tight = v.doc.blocks.get(n + 1).is_some_and(|x| x.tight);
            ui.add_space(if tight { 3.0 } else if b.kind == Kind::Item { 5.0 } else { 12.0 });
        }
        if v.doc.blocks.len() > MAX_BLOCKS {
            muted(ui, t("Der Rest dieser sehr langen Mail wird nicht angezeigt.", "The rest of this very long message is not shown."));
        }
    });
    match click {
        Some(Some(u)) => {
            let c = if s.settings.strip_links { safety::strip(&u) } else { u.clone() };
            app.link = Some(Target { cleaned: c != u, url: c });
        }
        Some(None) => app.say(ui, if locked { t("Dieser Link ist gesperrt", "This link is locked") } else { t("Nur Webseiten lassen sich öffnen.", "Only web pages can be opened.") }.into()),
        None => {}
    }

    crate::files::list(app, ui, s, k, v, locked, &done);
    if at + 1 < all.len() {
        ui.add_space(22.0);
    }
    for m in all.iter().skip(at + 1) {
        if step(ui, m.1) {
            go = Some(m.0.clone());
        }
    }
    if let Some(k) = go {
        let now = ui.input(|i| i.time);
        app.open(s, k, now);
    }
}

/// Another message of the same conversation in one line.
fn step(ui: &mut Ui, e: &Entry) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 46.0), egui::Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, format!("{}, {}", e.name(), util::short_date(e.date))));
    ui.painter().rect_filled(r, 12.0, if resp.hovered() { RAISED } else { EMPTY });
    avatar(ui.painter(), egui::pos2(r.left() + 25.0, r.center().y), 14.0, e.name(), e.level());
    let d = ui.painter().text(egui::pos2(r.right() - 14.0, r.center().y), egui::Align2::RIGHT_CENTER, util::short_date(e.date), regular(14.0), MUTED);
    let g = line(ui, e.name(), if e.seen { medium(15.0) } else { bold(15.0) }, TEXT, 170.0);
    let x = r.left() + 50.0 + g.size().x + 12.0;
    let y = r.center().y - g.size().y / 2.0;
    ui.painter().galley(egui::pos2(r.left() + 50.0, y), g, TEXT);
    let g = line(ui, &e.preview, regular(15.0), MUTED, d.left() - x - 14.0);
    ui.painter().galley(egui::pos2(x, y), g, MUTED);
    focus_ring(ui, &resp);
    ui.add_space(6.0);
    resp.clicked()
}

/// Shows where a link really leads before anything is opened.
pub fn link_dialog(app: &mut App, ui: &mut Ui, _s: &Snap) {
    let Some(l) = &app.link else { return };
    let host = l.url.host_str().unwrap_or_default().to_owned();
    let full = l.url.to_string();
    let mut close = false;
    let mut said = None;
    let m = egui::Modal::new(egui::Id::unique("link")).frame(egui::Frame::new().fill(PANEL).stroke(egui::Stroke::new(1.0, FIELD)).corner_radius(18).inner_margin(26)).show(ui.ctx(), |ui| {
        ui.set_width(520.0);
        ui.label(RichText::new(t("Diese Seite öffnen?", "Open this page?")).font(bold(21.0)));
        ui.add_space(8.0);
        muted(ui, t("Der Link führt zu", "The link leads to"));
        ui.add(Label::new(RichText::new(util::org(&host)).font(bold(24.0)).color(ACCENT_TEXT)).selectable(true).wrap());
        ui.add_space(4.0);
        ui.add(Label::new(RichText::new(util::cut(&full, 400)).color(MUTED)).selectable(true).wrap());
        if l.url.scheme() == "http" {
            ui.add_space(4.0);
            ui.label(RichText::new(t("Die Verbindung dorthin ist nicht verschlüsselt.", "The connection to it is not encrypted.")).color(ACCENT_TEXT));
        }
        if l.cleaned {
            ui.add_space(4.0);
            muted(ui, t("Zusätze zur Wiedererkennung wurden entfernt.", "Additions that identify you were removed."));
        }
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if primary(ui, icons::OPEN, t("Im Browser öffnen", "Open in browser"), true).clicked() {
                if !util::open_link(&full) {
                    said = Some(t("Es wurde kein Browser gefunden.", "No browser was found."));
                }
                close = true;
            }
            if plain(ui, icons::COPY, t("Adresse kopieren", "Copy address")).clicked() {
                ui.ctx().copy_text(full.clone());
                said = Some(t("Kopiert", "Copied"));
                close = true;
            }
            if quiet(ui, "", t("Abbrechen", "Cancel")).clicked() {
                close = true;
            }
        });
    });
    if close || m.should_close() {
        app.link = None;
    }
    if let Some(x) = said {
        app.say(ui, x.into());
    }
}
