//! OpenPGP: own keys, keys of others, and the tool for texts and files.

use crate::icons;
use crate::theme::*;
use crate::widgets::*;
use crate::{App, Page, Snap};
use eframe::egui::{self, vec2, Label, RichText, Ui};
use ravnux_mail_core::desk::{Job, Outcome, Work};
use ravnux_mail_core::engine::{lock, Cmd};
use ravnux_mail_core::message::{Entry, View};
use ravnux_mail_core::pgp::{Info, Signed};
use ravnux_mail_core::store::Settings;
use ravnux_mail_core::{t, util};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver};
use zeroize::{Zeroize, Zeroizing};

const MIN: usize = 10;

#[derive(Default)]
pub struct Desk {
    tool: bool,
    paste: String,
    /// Own key whose backup is being made.
    backup: Option<String>,
    one: String,
    two: String,
    pub ask_drop: Option<Info>,
    unlock: String,
    open: bool,
    text: String,
    ids: Vec<String>,
    pass: String,
    unsigned: bool,
    pick: Option<Receiver<Vec<PathBuf>>>,
}

impl Desk {
    fn wipe(&mut self) {
        for s in [&mut self.one, &mut self.two, &mut self.unlock, &mut self.text, &mut self.pass, &mut self.paste] {
            s.zeroize();
        }
    }
}

impl App {
    /// Nothing secret stays behind when the page is left.
    pub fn leave_pgp(&mut self) {
        self.pgp.wipe();
        self.pgp = Desk::default();
        lock(&self.engine.shared).tool = Outcome::default();
    }

    fn save(&mut self, ui: &Ui, name: &str, data: &str) {
        let m = match util::save_download(name, data.as_bytes()) {
            Ok(p) => format!("{} {}", t("Gespeichert:", "Saved:"), p.display()),
            Err(e) => format!("{} {e}", t("Speichern fehlgeschlagen:", "Could not save:")),
        };
        self.say(ui, m);
    }
}

fn note(ui: &mut Ui, icon: icons::Icon, bad: bool, text: &str) {
    ui.horizontal_top(|ui| {
        let ink = if bad { ACCENT_TEXT } else { MUTED };
        symbol(ui, icon, 20.0, ink);
        ui.add(Label::new(RichText::new(text).color(ink)).wrap());
    });
    ui.add_space(4.0);
}

fn tab(ui: &mut Ui, text: &str, on: bool) -> bool {
    ui.add(egui::Button::selectable(on, RichText::new(text).font(if on { bold(16.0) } else { regular(16.0) })).min_size(vec2(0.0, 42.0))).clicked()
}

fn fingerprint(ui: &mut Ui, i: &Info) {
    ui.add(Label::new(RichText::new(i.grouped()).font(egui::FontId::monospace(14.0)).color(MUTED)).selectable(true).wrap()).on_hover_text(t("Fingerabdruck", "Fingerprint"));
}

fn state(i: &Info) -> String {
    let made = format!("{} {}", t("erstellt", "created"), util::short_date(i.created));
    match i.expires {
        _ if !i.usable => t("abgelaufen oder ungültig", "expired or not valid").into(),
        Some(e) => format!("{made}, {} {}", t("gültig bis", "valid until"), util::day_date(e)),
        None => made,
    }
}

pub fn show(app: &mut App, ui: &mut Ui, s: &Snap) {
    if !s.settings.pgp {
        app.page = Page::Safety;
        return;
    }
    title(ui, "OpenPGP", t("Nur wer den passenden Schlüssel hat, kann deine Mails, Texte und Dateien lesen", "Only those who have the right key can read your messages, texts and files"));
    ui.horizontal(|ui| {
        if tab(ui, t("Schlüssel", "Keys"), !app.pgp.tool) {
            app.pgp.tool = false;
        }
        if tab(ui, t("Verschlüsseln und entschlüsseln", "Encrypt and decrypt"), app.pgp.tool) {
            app.pgp.tool = true;
        }
    });
    ui.add_space(16.0);
    ui.scope(|ui| {
        ui.set_max_width(ui.available_width().min(900.0));
        if app.pgp.tool {
            tool(app, ui, s);
        } else {
            keys(app, ui, s);
        }
    });
}

fn keys(app: &mut App, ui: &mut Ui, s: &Snap) {
    h2(ui, t("Deine Schlüssel", "Your keys"));
    for a in s.accounts.iter().filter(|a| s.keys.mine(&a.email).is_none()) {
        card(ui, PANEL, |ui| {
            ui.horizontal(|ui| {
                symbol(ui, icons::KEY, 24.0, ACCENT_TEXT);
                ui.add_space(4.0);
                let w = ui.available_width() - 210.0;
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(line(ui, &a.email, bold(15.0), TEXT, w));
                    ui.label(line(ui, t("Noch kein Schlüssel", "No key yet"), regular(15.0), MUTED, w));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary(ui, icons::ADD, t("Schlüssel erstellen", "Create key"), true).clicked() {
                        app.engine.desk(Job::NewKey(a.name.clone(), a.email.clone()));
                    }
                });
            });
        });
        ui.add_space(8.0);
    }
    for o in &s.keys.own {
        card(ui, PANEL, |ui| {
            ui.horizontal(|ui| {
                symbol(ui, icons::KEY, 24.0, if o.info.usable { ACCENT_TEXT } else { MUTED });
                ui.add_space(4.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    let w = ui.available_width();
                    ui.label(line(ui, format!("{}  {}", o.info.name, o.info.emails.join(", ")).trim(), bold(16.0), TEXT, w));
                    muted(ui, state(&o.info));
                    fingerprint(ui, &o.info);
                });
            });
            ui.add_space(8.0);
            ui.horizontal_wrapped(|ui| {
                if plain(ui, icons::COPY, t("Öffentlichen Schlüssel kopieren", "Copy public key")).clicked() {
                    match o.public() {
                        Ok(k) => {
                            ui.ctx().copy_text(k);
                            app.say(ui, t("Kopiert. Diesen Teil darfst du jedem geben.", "Copied. You may give this part to anyone.").into());
                        }
                        Err(e) => app.say(ui, e),
                    }
                }
                if quiet(ui, icons::SAVE, t("Als Datei", "As a file")).clicked() {
                    let name = file(&o.info, "public");
                    match o.public() {
                        Ok(k) => app.save(ui, &name, &k),
                        Err(e) => app.say(ui, e),
                    }
                }
                if quiet(ui, icons::SHIELD, t("Sicherung", "Backup")).clicked() {
                    app.pgp.backup = if app.pgp.backup.as_ref() == Some(&o.info.id) { None } else { Some(o.info.id.clone()) };
                }
                if quiet(ui, icons::TRASH, t("Löschen", "Delete")).clicked() {
                    app.pgp.ask_drop = Some(o.info.clone());
                }
            });
            if app.pgp.backup.as_ref() == Some(&o.info.id) {
                ui.add_space(6.0);
                note(ui, icons::WARN, true, t("Die Sicherung enthält deinen geheimen Schlüssel. Gib sie niemandem und bewahre sie getrennt vom Rechner auf.", "The backup contains your secret key. Give it to nobody and keep it away from this computer."));
                field(ui, t("Passwort für die Sicherung, mindestens 10 Zeichen", "Password for the backup, at least 10 characters"), &mut app.pgp.one, true);
                field(ui, t("Passwort wiederholen", "Repeat password"), &mut app.pgp.two, true);
                let ok = app.pgp.one.chars().count() >= MIN && app.pgp.one == app.pgp.two;
                if primary(ui, icons::SAVE, t("Sicherung speichern", "Save backup"), ok).clicked() {
                    match o.backup(&app.pgp.one) {
                        Ok(k) => {
                            let k = Zeroizing::new(k);
                            app.save(ui, &file(&o.info, "SECRET"), &k);
                        }
                        Err(e) => app.say(ui, e),
                    }
                    app.pgp.one.zeroize();
                    app.pgp.two.zeroize();
                    app.pgp.backup = None;
                }
            }
        });
        ui.add_space(8.0);
    }
    if !s.keys.own.is_empty() {
        note(ui, icons::WARN, false, t("Ohne deinen Schlüssel kann niemand deine verschlüsselten Mails öffnen, auch wir nicht. Mach deshalb eine Sicherung.", "Without your key nobody can open your encrypted messages, not even we. So make a backup."));
    }

    ui.add_space(18.0);
    h2(ui, t("Schlüssel von anderen", "Keys of others"));
    muted(ui, t("Vergleiche den Fingerabdruck am Telefon oder persönlich. Nur dann weißt du sicher, dass der Schlüssel wirklich dieser Person gehört.", "Compare the fingerprint on the phone or in person. Only then can you be sure that the key really belongs to this person."));
    ui.add_space(8.0);
    for p in &s.keys.people {
        rule(ui);
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            symbol(ui, icons::PERSON, 22.0, if p.checked { ACCENT_TEXT } else { MUTED });
            let w = ui.available_width() - 320.0;
            ui.allocate_ui(vec2(w, 60.0), |ui| {
                ui.set_width(w);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.label(line(ui, format!("{}  {}", p.info.name, p.info.emails.join(", ")).trim(), bold(15.0), TEXT, w));
                    muted(ui, state(&p.info));
                    fingerprint(ui, &p.info);
                });
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if quiet(ui, icons::TRASH, t("Löschen", "Delete")).clicked() {
                    app.pgp.ask_drop = Some(p.info.clone());
                }
                let mut on = p.checked;
                if switch(ui, t("Fingerabdruck verglichen", "Fingerprint compared"), &mut on) {
                    app.engine.desk(Job::CheckedKey(p.info.id.clone(), on));
                }
                muted(ui, t("verglichen", "compared"));
            });
        });
        ui.add_space(6.0);
    }
    if s.keys.people.is_empty() {
        muted(ui, t("Noch keine. RAVNUX Mail sucht Schlüssel beim Anbieter des Empfängers und bietet dir Schlüssel an, die mit einer Mail kommen.", "None yet. RAVNUX Mail looks for keys at the provider of the recipient and offers you keys that come with a message."));
    }
    ui.add_space(16.0);
    h2(ui, t("Schlüssel hinzufügen", "Add a key"));
    area(ui, t("Schlüssel hier einfügen", "Paste a key here"), &mut app.pgp.paste, 4);
    ui.horizontal_wrapped(|ui| {
        if primary(ui, icons::ADD, t("Übernehmen", "Add"), !app.pgp.paste.trim().is_empty()).clicked() {
            app.engine.desk(Job::ReadKeys(app.pgp.paste.as_bytes().to_vec(), Zeroizing::default()));
            app.pgp.paste.zeroize();
        }
        if plain(ui, icons::FILE, t("Datei wählen", "Choose file")).clicked() {
            let (desk, name) = (app.engine.desk_sender(), t("Schlüssel wählen", "Choose a key"));
            std::thread::spawn(move || {
                if let Some(p) = rfd::FileDialog::new().set_title(name).pick_file() {
                    let _ = desk.send(Job::ReadKeyFile(p));
                }
            });
        }
    });
    muted(ui, t("Hier kannst du auch deinen eigenen Schlüssel aus einer Sicherung oder einem anderen Programm einlesen.", "Here you can also read your own key from a backup or another program."));
}

fn file(i: &Info, kind: &str) -> String {
    let who = i.emails.first().map(|e| e.replace('@', "-at-")).unwrap_or_else(|| "key".into());
    format!("{who}-{}-{kind}.asc", &i.id[i.id.len().saturating_sub(8)..])
}

pub fn area(ui: &mut Ui, label: &str, value: &mut String, rows: usize) -> bool {
    let l = ui.label(RichText::new(label).color(MUTED));
    let r = egui::Frame::new().fill(PANEL).stroke(egui::Stroke::new(1.0, FIELD)).corner_radius(10).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
        egui::ScrollArea::vertical().id_salt(label).max_height(rows as f32 * 22.0 + 6.0).min_scrolled_height(rows as f32 * 22.0 + 6.0).show(ui, |ui| ui.add(egui::TextEdit::multiline(value).frame(egui::Frame::NONE).font(regular(15.0)).desired_rows(rows).desired_width(f32::INFINITY))).inner
    });
    let i = r.inner.labelled_by(l.id);
    if i.has_focus() {
        ui.painter().rect_stroke(r.response.rect, 6.0, egui::Stroke::new(2.0, ACCENT), egui::StrokeKind::Inside);
    }
    ui.add_space(8.0);
    i.changed()
}

fn tool(app: &mut App, ui: &mut Ui, s: &Snap) {
    let d = &mut app.pgp;
    let mut fresh = false;
    ui.columns(2, |c| {
        if choice(&mut c[0], icons::LOCK, t("Verschlüsseln", "Encrypt"), !d.open) {
            fresh = d.open;
            d.open = false;
        }
        if choice(&mut c[1], icons::KEY, t("Entschlüsseln", "Decrypt"), d.open) {
            fresh = !d.open;
            d.open = true;
        }
    });
    if fresh {
        d.text.zeroize();
        d.pass.zeroize();
        lock(&app.engine.shared).tool = Outcome::default();
        return ui.ctx().request_repaint();
    }
    ui.add_space(14.0);
    let own = s.keys.own.iter().rev().find(|o| o.info.usable);
    if !d.open {
        ui.label(RichText::new(t("Für wen?", "For whom?")).color(MUTED));
        ui.horizontal_wrapped(|ui| {
            for i in s.keys.own.iter().map(|o| &o.info).chain(s.keys.people.iter().map(|p| &p.info)).filter(|i| i.usable) {
                let on = d.ids.contains(&i.id);
                let name = util::cut(&i.title(), 40);
                let b = if on { plain(ui, icons::LOCK, &name) } else { quiet(ui, icons::ADD, &name) };
                if b.on_hover_text(i.emails.join(", ")).clicked() {
                    if on {
                        d.ids.retain(|x| *x != i.id);
                    } else {
                        d.ids.push(i.id.clone());
                    }
                }
            }
            if own.is_none() && s.keys.people.is_empty() {
                muted(ui, t("Es gibt noch keine Schlüssel. Du kannst trotzdem ein Passwort benutzen.", "There are no keys yet. You can use a password all the same."));
            }
        });
        ui.add_space(10.0);
    }
    area(ui, if d.open { t("Verschlüsselter Text", "Encrypted text") } else { t("Dein Text", "Your text") }, &mut d.text, 8);
    field(ui, if d.open { t("Passwort, falls eines benutzt wurde", "Password, if one was used") } else { t("Passwort statt oder zusätzlich zu den Schlüsseln", "Password instead of or in addition to the keys") }, &mut d.pass, true);
    if !d.open {
        if let Some(o) = own {
            ui.horizontal(|ui| {
                let mut on = !d.unsigned;
                if switch(ui, t("Unterschreiben", "Sign"), &mut on) {
                    d.unsigned = !on;
                }
                ui.label(format!("{} {}", t("Unterschreiben als", "Sign as"), o.info.title()));
            });
            ui.add_space(8.0);
        }
    }
    let ready = !s.tool.busy && (d.open || !d.ids.is_empty() || !d.pass.is_empty());
    let mut files = Vec::new();
    if let Some(r) = &d.pick {
        match r.try_recv() {
            Ok(f) => {
                files = f;
                d.pick = None;
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => d.pick = None,
            _ => ui.ctx().request_repaint_after(std::time::Duration::from_millis(200)),
        }
    }
    let dropped: Vec<_> = ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| p.is_absolute()).collect());
    if ready {
        files.extend(dropped);
    }
    let mut go = !files.is_empty();
    ui.horizontal_wrapped(|ui| {
        let (a, b) = if d.open { (t("Text entschlüsseln", "Decrypt text"), t("Dateien entschlüsseln …", "Decrypt files …")) } else { (t("Text verschlüsseln", "Encrypt text"), t("Dateien verschlüsseln …", "Encrypt files …")) };
        go |= primary(ui, if d.open { icons::KEY } else { icons::LOCK }, a, ready && !d.text.trim().is_empty()).clicked();
        ui.add_enabled_ui(ready && d.pick.is_none(), |ui| {
            if plain(ui, icons::FILE, b).clicked() {
                let (tx, rx) = channel();
                d.pick = Some(rx);
                let ctx = ui.ctx().clone();
                std::thread::spawn(move || {
                    if let Some(p) = rfd::FileDialog::new().set_title(b).pick_files() {
                        let _ = tx.send(p);
                    }
                    ctx.request_repaint();
                });
            }
        });
        if s.tool.busy {
            ui.spinner();
        }
    });
    if !ready && !s.tool.busy {
        muted(ui, t("Wähle einen Empfänger oder ein Passwort.", "Choose a recipient or a password."));
    }
    if go {
        let sign = own.filter(|_| !d.unsigned).map(|o| o.info.id.clone());
        app.engine.desk(Job::Tool(Work { seal: !d.open, text: Zeroizing::new(d.text.clone()), files, ids: d.ids.clone(), pass: Zeroizing::new(d.pass.clone()), sign }));
    }

    let o = &s.tool;
    ui.add_space(14.0);
    if let Some(e) = &o.error {
        note(ui, icons::WARN, true, e);
    }
    let open = d.open;
    if open && (o.text.is_some() || !o.saved.is_empty()) {
        let (bad, text) = signature(&o.signed, None);
        note(ui, if bad { icons::WARN } else { icons::PERSON }, bad, &text);
    }
    for p in &o.saved {
        note(ui, icons::SAVE, false, &format!("{} {p}", t("Gespeichert:", "Saved:")));
    }
    if let Some(x) = &o.text {
        h2(ui, t("Ergebnis", "Result"));
        egui::Frame::new().fill(EMPTY).corner_radius(10).inner_margin(egui::Margin::symmetric(14, 12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            egui::ScrollArea::vertical().id_salt("result").max_height(260.0).min_scrolled_height(260.0).show(ui, |ui| {
                let mut v: &str = x.as_str();
                let font = if open { regular(16.0) } else { egui::FontId::monospace(13.0) };
                ui.add(egui::TextEdit::multiline(&mut v).frame(egui::Frame::NONE).font(font).desired_width(f32::INFINITY));
            });
        });
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            if plain(ui, icons::COPY, t("Kopieren", "Copy")).clicked() {
                ui.ctx().copy_text(x.to_string());
                app.say(ui, t("Kopiert", "Copied").into());
            }
            if quiet(ui, icons::SAVE, t("Als Datei", "As a file")).clicked() {
                app.save(ui, if open { "text.txt" } else { "text.asc" }, x);
            }
        });
    }
}

/// What a signature proves, in one sentence. True if it deserves a warning.
fn signature(s: &Signed, from: Option<&str>) -> (bool, String) {
    match s {
        Signed::No => (false, t("Ohne Unterschrift. Wer das geschrieben hat, lässt sich nicht beweisen.", "Not signed. There is no proof of who wrote this.").into()),
        Signed::Bad => (true, t("Die Unterschrift stimmt nicht. Der Inhalt wurde verändert oder der Schlüssel ist ungültig.", "The signature is wrong. The content was altered or the key is not valid.").into()),
        Signed::Unknown(i) => (false, format!("{} {i}", t("Unterschrieben, aber der Schlüssel dazu fehlt hier:", "Signed, but the key for it is missing here:"))),
        Signed::Good { own: true, .. } => (false, t("Von dir selbst unterschrieben", "Signed by yourself").into()),
        Signed::Good { who, .. } if from.is_some_and(|f| !who.has(f)) => (true, format!("{} {}", t("Die Unterschrift gehört nicht zum Absender, sondern zu", "The signature does not belong to the sender but to"), who.title())),
        Signed::Good { who, checked: true, .. } => (false, format!("{} {}", t("Echt unterschrieben von", "Genuinely signed by"), who.title())),
        Signed::Good { who, .. } => (false, format!("{} {}. {}", t("Unterschrieben mit dem Schlüssel von", "Signed with the key of"), who.title(), t("Den Fingerabdruck hast du noch nicht verglichen.", "You have not compared the fingerprint yet."))),
    }
}

/// Everything about OpenPGP in an opened message.
pub fn in_mail(app: &mut App, ui: &mut Ui, s: &Snap, e: &Entry, v: &View) {
    if !s.settings.pgp {
        if e.encrypted {
            card(ui, EMPTY, |ui| {
                muted(ui, t("Der Inhalt ist mit OpenPGP verschlüsselt. Schalte OpenPGP ein, um ihn zu lesen.", "The content is encrypted with OpenPGP. Switch OpenPGP on to read it."));
                ui.add_space(6.0);
                if primary(ui, icons::KEY, t("OpenPGP einschalten", "Switch on OpenPGP"), true).clicked() {
                    app.engine.send(Cmd::Settings(Settings { pgp: true, ..s.settings }));
                }
            });
            ui.add_space(12.0);
        }
        return;
    }
    let mut gap = false;
    match &v.open {
        Some(Err(x)) => {
            note(ui, icons::WARN, true, x);
            gap = true;
        }
        None if e.encrypted && !e.header_only => {
            muted(ui, t("Diese Art der Verschlüsselung kennt RAVNUX Mail nicht.", "RAVNUX Mail does not know this kind of encryption."));
            gap = true;
        }
        _ => {}
    }
    if v.signed != Signed::No || matches!(v.open, Some(Ok(()))) {
        let (bad, text) = signature(&v.signed, Some(&e.from_addr));
        note(ui, if bad { icons::WARN } else { icons::SHIELD }, bad, &text);
        gap = true;
    }
    for (i, raw) in v.found.iter().filter(|f| !s.keys.has(&f.0.id)) {
        egui::Frame::new().fill(EMPTY).inner_margin(egui::Margin::symmetric(18, 10)).show(ui, |ui| {
            ui.set_width(ui.available_width().min(684.0));
            ui.horizontal(|ui| {
                symbol(ui, icons::KEY, 24.0, ACCENT_TEXT);
                ui.add_space(4.0);
                let w = ui.available_width() - 170.0;
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui.label(line(ui, &format!("{} {}", t("Öffentlicher Schlüssel von", "Public key of"), i.title()), bold(15.0), TEXT, w)).on_hover_text(i.grouped());
                    ui.label(line(ui, t("Damit kannst du verschlüsselt antworten", "With it you can answer encrypted"), regular(15.0), MUTED, w));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if plain(ui, icons::ADD, t("Übernehmen", "Add")).clicked() {
                        app.engine.desk(Job::ReadKeys(raw.clone(), Zeroizing::default()));
                    }
                });
            });
        });
        gap = true;
    }
    if gap {
        ui.add_space(10.0);
    }
}

pub fn modal(ui: &Ui, id: &str, add: impl FnOnce(&mut Ui)) -> bool {
    egui::Modal::new(egui::Id::unique(id)).frame(egui::Frame::new().fill(PANEL).stroke(egui::Stroke::new(1.0, FIELD)).corner_radius(18).inner_margin(26)).show(ui.ctx(), |ui| {
        ui.set_width(480.0);
        add(ui);
    }).should_close()
}

pub fn dialogs(app: &mut App, ui: &mut Ui, s: &Snap) {
    if let Some((data, wrong)) = &s.locked {
        let (mut go, mut close) = (false, false);
        close |= modal(ui, "unlock-key", |ui| {
            ui.label(RichText::new(t("Dieser Schlüssel ist mit einem Passwort geschützt", "This key is protected with a password")).font(bold(21.0)));
            ui.add_space(8.0);
            if *wrong {
                ui.label(RichText::new(t("Das Passwort stimmt nicht.", "The password is wrong.")).color(ACCENT_TEXT));
            }
            let r = field(ui, t("Passwort des Schlüssels", "Password of the key"), &mut app.pgp.unlock, true);
            go = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if !go && ui.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            ui.horizontal(|ui| {
                go |= primary(ui, icons::KEY, t("Übernehmen", "Add"), !app.pgp.unlock.is_empty()).clicked();
                close |= quiet(ui, "", t("Abbrechen", "Cancel")).clicked();
            });
        });
        if go && !app.pgp.unlock.is_empty() {
            app.engine.desk(Job::ReadKeys(data.to_vec(), Zeroizing::new(std::mem::take(&mut app.pgp.unlock))));
        } else if close {
            app.pgp.unlock.zeroize();
            lock(&app.engine.shared).locked = None;
        }
    }
    if let Some(i) = app.pgp.ask_drop.clone() {
        let own = s.keys.own.iter().any(|o| o.info.id == i.id);
        let mut close = false;
        close |= modal(ui, "drop-key", |ui| {
            ui.label(RichText::new(t("Diesen Schlüssel löschen?", "Delete this key?")).font(bold(21.0)));
            ui.add_space(6.0);
            ui.label(i.title());
            fingerprint(ui, &i);
            if own {
                ui.add_space(6.0);
                note(ui, icons::WARN, true, t("Ohne Sicherung kannst du alle Mails, die mit diesem Schlüssel verschlüsselt sind, nie wieder lesen.", "Without a backup you can never again read any message encrypted with this key."));
            }
            ui.add_space(14.0);
            ui.horizontal(|ui| {
                if primary(ui, icons::TRASH, t("Endgültig löschen", "Delete for good"), true).clicked() {
                    app.engine.desk(Job::DropKey(i.id.clone()));
                    close = true;
                }
                close |= quiet(ui, "", t("Abbrechen", "Cancel")).clicked();
            });
        });
        if close {
            app.pgp.ask_drop = None;
        }
    }
}
