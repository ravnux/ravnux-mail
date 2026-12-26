//! Pages of the settings for signatures, templates, contacts and rules, and
//! for taking mail out and in.

use crate::editor::Editor;
use crate::icons;
use crate::theme::*;
use crate::widgets::*;
use crate::{App, Snap};
use eframe::egui::{self, pos2, vec2, Align2, CornerRadius, Id, RichText, Sense, Ui};
use ravnux_mail_core::book::{to_vcf, Book, Contact, Field, Rule, Template, Then};
use ravnux_mail_core::desk::Job;
use ravnux_mail_core::engine::Cmd;
use ravnux_mail_core::store::{Account, Role, Settings};
use ravnux_mail_core::{store, t, util};
use std::sync::Arc;

/// The book while it is being changed.
#[derive(Default)]
pub struct Edit {
    base: Option<Arc<Book>>,
    now: Book,
    sent: Option<Book>,
    account: String,
    contact: Option<Contact>,
    template: Option<Template>,
    block: String,
    find: String,
}

impl App {
    /// Changes are stored as soon as nobody is typing any more.
    pub fn keep_book(&mut self, ui: &Ui, s: &Snap, all: bool) {
        let e = &mut self.edit;
        if e.base.as_ref().is_none_or(|b| !Arc::ptr_eq(b, &s.book)) {
            if e.base.as_ref().is_none_or(|b| **b == e.now) || e.sent.as_ref() == Some(&e.now) {
                e.now = (*s.book).clone();
            }
            e.base = Some(s.book.clone());
            e.sent = None;
        }
        let calm = all || !ui.ctx().egui_wants_keyboard_input();
        if calm && e.now != *s.book && e.sent.as_ref() != Some(&e.now) {
            e.sent = Some(e.now.clone());
            self.engine.send(Cmd::Book(Box::new(e.now.clone())));
        }
    }

    pub fn add_contact(&mut self, ui: &Ui, name: &str, email: &str) {
        if self.edit.now.contacts.iter().any(|c| c.email.eq_ignore_ascii_case(email)) {
            self.say(ui, t("Steht schon in deinen Kontakten.", "Already in your contacts.").into());
            return;
        }
        self.edit.now.contacts.push(Contact { id: store::new_id(), name: name.to_owned(), email: email.to_owned(), ..Default::default() });
        self.say(ui, t("Zu den Kontakten hinzugefügt", "Added to the contacts").into());
    }

    pub fn block(&mut self, address: &str) {
        if !self.edit.now.blocks(address) {
            self.edit.now.blocked.push(address.to_lowercase());
        }
    }
}

/// Large head of a page with symbol, name and explanation.
pub fn head(ui: &mut Ui, icon: icons::Icon, name: &str, text: &str) {
    egui::Frame::new().fill(PANEL).corner_radius(14).inner_margin(egui::Margin::symmetric(24, 20)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.vertical_centered(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(46.0, 46.0), Sense::hover());
            icons::paint(ui.painter(), r, icon, ACCENT_TEXT, 0.0);
            ui.add_space(6.0);
            ui.label(RichText::new(name).font(bold(24.0)));
            ui.add(egui::Label::new(RichText::new(text).color(MUTED)).wrap());
        });
    });
    ui.add_space(20.0);
}

/// A field with a list to choose from.
pub fn select(ui: &mut Ui, label: &str, all: &[(String, String)], value: &mut String, wide: f32) -> bool {
    let now = all.iter().find(|a| a.0 == *value).or(all.first()).map(|a| a.1.as_str()).unwrap_or_default();
    let high = if label.is_empty() { 40.0 } else { 58.0 };
    let (r, resp) = ui.allocate_exact_size(vec2(wide, high), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, format!("{label} {now}")));
    ui.painter().rect_filled(r, CornerRadius::same(10), if resp.hovered() || label.is_empty() { RAISED } else { EMPTY });
    let mut y = r.center().y;
    if !label.is_empty() {
        let g = line(ui, label, regular(13.0), ACCENT_TEXT, wide - 60.0);
        ui.painter().galley(pos2(r.left() + 16.0, r.top() + 9.0), g, ACCENT_TEXT);
        y = r.top() + 39.0;
    }
    let g = line(ui, now, regular(16.0), TEXT, wide - 52.0);
    ui.painter().galley(pos2(r.left() + if label.is_empty() { 12.0 } else { 16.0 }, y - g.size().y / 2.0), g, TEXT);
    let c = pos2(r.right() - 22.0, r.center().y);
    ui.painter().add(egui::Shape::convex_polygon(vec![c + vec2(-6.0, -3.0), c + vec2(6.0, -3.0), c + vec2(0.0, 4.0)], TEXT, egui::Stroke::NONE));
    focus_ring(ui, &resp);
    let mut changed = false;
    egui::Popup::menu(&resp).show(|ui| {
        ui.set_width(wide.max(200.0) - 18.0);
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for (k, n) in all {
                if nav(ui, if k == value { icons::TICK } else { "" }, n, 0, k == value) {
                    changed = k != value;
                    value.clone_from(k);
                    ui.close();
                }
            }
        });
    });
    changed
}

fn label(ui: &mut Ui, text: &str) {
    ui.add_space(6.0);
    ui.label(RichText::new(text).font(bold(14.0)).color(MUTED));
    ui.add_space(6.0);
}

/// The account that a page is about, with a choice if there are several.
fn account(app: &mut App, ui: &mut Ui, s: &Snap) -> Option<Account> {
    if !s.accounts.iter().any(|a| a.id == app.edit.account) {
        app.edit.account = s.accounts.first()?.id.clone();
    }
    if s.accounts.len() > 1 {
        let all: Vec<_> = s.accounts.iter().map(|a| (a.id.clone(), a.email.clone())).collect();
        let w = ui.available_width();
        select(ui, t("Konto", "Account"), &all, &mut app.edit.account, w);
        ui.add_space(14.0);
    }
    s.accounts.iter().find(|a| a.id == app.edit.account).cloned()
}

/// One entry of a list. Returns whether it was opened or removed.
fn entry(ui: &mut Ui, name: &str, note: &str) -> (bool, bool) {
    let (mut edit, mut gone) = (false, false);
    egui::Frame::new().fill(PANEL).corner_radius(12).inner_margin(egui::Margin { left: 18, right: 8, top: 6, bottom: 6 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.set_min_height(42.0);
            let w = ui.available_width() - 110.0;
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                if note.is_empty() {
                    ui.add_space(9.0);
                }
                ui.label(line(ui, name, medium(16.0), TEXT, w));
                if !note.is_empty() {
                    ui.label(line(ui, note, regular(14.0), MUTED, w));
                }
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                gone = tool(ui, icons::TRASH, t("Löschen", "Delete"), false).clicked();
                edit = tool(ui, icons::DRAFT, t("Bearbeiten", "Edit"), false).clicked();
            });
        });
    });
    ui.add_space(6.0);
    (edit, gone)
}

fn add(ui: &mut Ui, name: &str) -> bool {
    ui.add_space(10.0);
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| primary(ui, icons::ADD, name, true).clicked()).inner
}

pub fn signs(app: &mut App, ui: &mut Ui, s: &Snap) {
    head(ui, icons::SIGN, t("Signaturen", "Signatures"), t("Wähle, welche Signatur unter neuen Mails und welche unter Antworten und Weiterleitungen steht, und verwalte deine eigenen.", "Choose which signature stands below new messages and which below answers and forwarded ones, and manage your own."));
    let a = account(app, ui, s);
    label(ui, t("Standardsignaturen", "Default signatures"));
    if let Some(mut a) = a {
        let mut all = vec![(String::new(), t("Keine", "None").to_owned())];
        all.extend(s.book.signs.iter().map(|x| (x.id.clone(), x.name.clone())));
        let w = ui.available_width();
        let mut c = select(ui, t("Signatur für neue Mails", "Signature for new messages"), &all, &mut a.sign_new, w);
        ui.add_space(8.0);
        c |= select(ui, t("Signatur für Antworten und Weiterleitungen", "Signature for answers and forwarded messages"), &all, &mut a.sign_answer, w);
        if c {
            app.engine.send(Cmd::Account(Box::new(a)));
        }
    }
    ui.add_space(18.0);
    label(ui, t("Eigene Signaturen", "Your signatures"));
    if s.book.signs.is_empty() {
        muted(ui, t("Noch keine. Lege deine erste an.", "None yet. Create your first one."));
    }
    for x in &s.book.signs {
        let n = x.files.len();
        let (edit, gone) = entry(ui, &x.name, &if n > 0 { t("Anhänge: {}", "Attachments: {}").replace("{}", &n.to_string()) } else { String::new() });
        if edit {
            app.editor = Some(Editor::new(Some(x)));
        }
        if gone {
            app.edit.now.signs.retain(|y| y.id != x.id);
        }
    }
    if add(ui, t("Signatur hinzufügen", "Add signature")) {
        app.editor = Some(Editor::new(None));
    }
}

pub fn templates(app: &mut App, ui: &mut Ui) {
    head(ui, icons::TEMPLATE, t("Meine Vorlagen", "My templates"), t("Texte, die du oft brauchst. Beim Schreiben fügst du sie mit einem Klick ein.", "Texts that you need often. Insert them with one click while writing."));
    let mut open = None;
    let list = app.edit.now.templates.clone();
    if list.is_empty() {
        muted(ui, t("Hier ist nichts.", "There is nothing here."));
    }
    for x in &list {
        let (edit, gone) = entry(ui, &x.name, &util::cut(&util::clean(&x.text), 90));
        if edit {
            open = Some(x.clone());
        }
        if gone {
            app.edit.now.templates.retain(|y| y.id != x.id);
        }
    }
    if add(ui, t("Vorlage hinzufügen", "Add template")) {
        open = Some(Template { id: store::new_id(), ..Default::default() });
    }
    if open.is_some() {
        app.edit.template = open;
    }
    let Some(mut x) = app.edit.template.take() else { return };
    let (mut ok, mut no) = (false, false);
    crate::pgp::modal(ui, "template", |ui| {
        ui.label(RichText::new(t("Vorlage", "Template")).font(bold(21.0)));
        ui.add_space(8.0);
        field(ui, t("Name", "Name"), &mut x.name, false);
        field(ui, t("Betreff", "Subject"), &mut x.subject, false);
        crate::pgp::area(ui, t("Text", "Text"), &mut x.text, 8);
        (ok, no) = buttons(ui, !x.name.trim().is_empty());
    });
    if ok {
        put(&mut app.edit.now.templates, x, |a, b| a.id == b.id);
    } else if !no {
        app.edit.template = Some(x);
    }
}

fn put<T>(l: &mut Vec<T>, x: T, same: impl Fn(&T, &T) -> bool) {
    match l.iter_mut().find(|y| same(y, &x)) {
        Some(y) => *y = x,
        None => l.push(x),
    }
}

fn buttons(ui: &mut Ui, good: bool) -> (bool, bool) {
    ui.add_space(8.0);
    ui.horizontal(|ui| (primary(ui, icons::TICK, t("Speichern", "Save"), good).clicked(), quiet(ui, "", t("Abbrechen", "Cancel")).clicked())).inner
}

pub fn contacts(app: &mut App, ui: &mut Ui) {
    head(ui, icons::PEOPLE, t("Kontakte", "Contacts"), t("Sie liegen verschlüsselt nur auf diesem Rechner und erscheinen als Vorschlag beim Schreiben.", "They are stored encrypted, only on this computer, and appear as suggestions while writing."));
    let mut open = None;
    ui.horizontal_wrapped(|ui| {
        if plain(ui, icons::IMPORT, t("Aus Datei übernehmen (VCF)", "Take from file (VCF)")).clicked() {
            app.choose(t("Kontakte übernehmen", "Take over contacts"), Some(("VCF", &["vcf", "vcard"])), |p| Job::Contacts(p.into_iter().next().unwrap_or_default()));
        }
        if !app.edit.now.contacts.is_empty() && plain(ui, icons::EXPORT, t("Als Datei speichern (VCF)", "Save as file (VCF)")).clicked() {
            let m = match util::save_download("RAVNUX contacts.vcf", to_vcf(&app.edit.now.contacts).as_bytes()) {
                Ok(p) => format!("{} {}", t("Gespeichert:", "Saved:"), p.display()),
                Err(e) => format!("{} {e}", t("Speichern fehlgeschlagen:", "Could not save:")),
            };
            app.say(ui, m);
        }
    });
    ui.add_space(10.0);
    if app.edit.now.contacts.len() > 8 {
        field(ui, t("Suchen", "Search"), &mut app.edit.find, false);
    }
    let q = app.edit.find.trim().to_lowercase();
    let mut list: Vec<Contact> = app.edit.now.contacts.iter().filter(|c| q.is_empty() || format!("{} {} {}", c.name, c.email, c.phone).to_lowercase().contains(&q)).cloned().collect();
    list.sort_by_key(|c| if c.name.is_empty() { c.email.to_lowercase() } else { c.name.to_lowercase() });
    if list.is_empty() {
        muted(ui, t("Hier ist nichts.", "There is nothing here."));
    }
    for c in list.iter().take(500) {
        let note = [&c.email, &c.phone, &c.note].into_iter().filter(|x| !x.is_empty()).cloned().collect::<Vec<_>>().join("  ·  ");
        let (edit, gone) = entry(ui, if c.name.is_empty() { &c.email } else { &c.name }, &note);
        if edit {
            open = Some(c.clone());
        }
        if gone {
            app.edit.now.contacts.retain(|y| y.id != c.id);
        }
    }
    if add(ui, t("Kontakt hinzufügen", "Add contact")) {
        open = Some(Contact { id: store::new_id(), ..Default::default() });
    }
    if open.is_some() {
        app.edit.contact = open;
    }
    let Some(mut c) = app.edit.contact.take() else { return };
    let (mut ok, mut no) = (false, false);
    crate::pgp::modal(ui, "contact", |ui| {
        ui.label(RichText::new(t("Kontakt", "Contact")).font(bold(21.0)));
        ui.add_space(8.0);
        field(ui, t("Name", "Name"), &mut c.name, false);
        field(ui, t("E-Mail-Adresse", "Mail address"), &mut c.email, false);
        field(ui, t("Telefon", "Phone"), &mut c.phone, false);
        field(ui, t("Notiz", "Note"), &mut c.note, false);
        (ok, no) = buttons(ui, c.email.contains('@') || c.email.is_empty() && !c.phone.trim().is_empty());
    });
    if ok {
        put(&mut app.edit.now.contacts, c, |a, b| a.id == b.id);
    } else if !no {
        app.edit.contact = Some(c);
    }
}

pub fn rules(app: &mut App, ui: &mut Ui, s: &Snap) {
    head(ui, icons::FILTER, t("Posteingangs-Regeln", "Inbox rules"), t("Sie sortieren neue Mails, sobald sie ankommen, solange RAVNUX Mail läuft. Die erste passende Regel, die verschiebt, gewinnt.", "They sort new messages on arrival while RAVNUX Mail is running. The first matching rule that moves a message wins."));
    let fields: Vec<(String, String)> = [("f", t("Absender", "Sender")), ("t", t("Empfänger", "Recipient")), ("s", t("Betreff", "Subject")), ("x", t("Text", "Text"))].map(|x| (x.0.to_owned(), x.1.to_owned())).to_vec();
    let mut acts: Vec<(String, String)> = [("archive", t("ins Archiv", "to the archive")), ("junk", t("in den Spam-Ordner", "to the spam folder")), ("trash", t("in den Papierkorb", "to the trash")), ("read", t("als gelesen markieren", "mark as read")), ("star", t("markieren", "add a star"))].map(|x| (x.0.to_owned(), x.1.to_owned())).to_vec();
    let mut names: Vec<String> = s.folders.values().flatten().filter(|f| f.role == Role::Other).map(|f| f.name.clone()).collect();
    names.sort();
    names.dedup();
    acts.extend(names.into_iter().map(|n| (format!("/{n}"), t("in den Ordner {}", "to the folder {}").replace("{}", &n))));
    let mut gone = None;
    for (i, r) in app.edit.now.rules.iter_mut().enumerate() {
        egui::Frame::new().fill(PANEL).corner_radius(12).inner_margin(egui::Margin::symmetric(16, 12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            let w = ui.available_width();
            ui.horizontal(|ui| {
                ui.set_min_height(42.0);
                ui.label(RichText::new(t("Wenn", "If")).color(MUTED));
                let mut f = fields[r.field as usize].0.clone();
                if select(ui, "", &fields, &mut f, 150.0) {
                    r.field = [Field::From, Field::To, Field::Subject, Field::Text][fields.iter().position(|x| x.0 == f).unwrap_or(0)];
                }
                ui.label(RichText::new(t("enthält", "contains")).color(MUTED));
                let id = Id::unique(("rule", &r.id));
                let b = egui::Frame::new().fill(EMPTY).stroke(egui::Stroke::new(1.0, FIELD)).corner_radius(10).inner_margin(egui::Margin::symmetric(10, 9)).show(ui, |ui| ui.add(egui::TextEdit::singleline(&mut r.word).id(id).frame(egui::Frame::NONE).desired_width((w - 400.0).max(120.0))));
                if b.inner.has_focus() {
                    ui.painter().rect_stroke(b.response.rect, 10.0, egui::Stroke::new(2.0, ACCENT), egui::StrokeKind::Inside);
                }
            });
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.set_min_height(42.0);
                ui.label(RichText::new(t("dann", "then")).color(MUTED));
                let mut a = match &r.then {
                    Then::Archive => "archive".to_owned(),
                    Then::Junk => "junk".into(),
                    Then::Trash => "trash".into(),
                    Then::Read => "read".into(),
                    Then::Star => "star".into(),
                    Then::Folder(n) => format!("/{n}"),
                };
                if select(ui, "", &acts, &mut a, 300.0) {
                    r.then = match a.as_str() {
                        "junk" => Then::Junk,
                        "trash" => Then::Trash,
                        "read" => Then::Read,
                        "star" => Then::Star,
                        "archive" => Then::Archive,
                        n => Then::Folder(n[1..].to_owned()),
                    };
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if tool(ui, icons::TRASH, t("Löschen", "Delete"), false).clicked() {
                        gone = Some(i);
                    }
                    let mut on = !r.off;
                    if switch(ui, t("Regel aktiv", "Rule active"), &mut on) {
                        r.off = !on;
                    }
                });
            });
        });
        ui.add_space(8.0);
    }
    if let Some(i) = gone {
        app.edit.now.rules.remove(i);
    }
    if app.edit.now.rules.is_empty() {
        muted(ui, t("Hier ist nichts.", "There is nothing here."));
    }
    if add(ui, t("Regel hinzufügen", "Add rule")) {
        app.edit.now.rules.push(Rule { id: store::new_id(), ..Default::default() });
    }
}

pub fn spam(app: &mut App, ui: &mut Ui, n: &mut Settings) {
    head(ui, icons::JUNK, t("Spam-Filter", "Spam filter"), t("Mails von gesperrten Absendern landen sofort im Spam-Ordner.", "Messages from blocked senders go straight to the spam folder."));
    crate::settings::flip(ui, t("Gefährliche Mails aussortieren", "Sort out dangerous messages"), t("Neue Mails mit der Warnung „Gefahr“ kommen von selbst in den Spam-Ordner", "New messages with the warning “Danger” go to the spam folder by themselves"), &mut n.junk);
    ui.add_space(14.0);
    label(ui, t("Gesperrte Absender", "Blocked senders"));
    let mut gone = None;
    for (i, b) in app.edit.now.blocked.iter().enumerate() {
        egui::Frame::new().fill(PANEL).corner_radius(10).inner_margin(egui::Margin { left: 16, right: 6, top: 1, bottom: 1 }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_min_height(40.0);
                ui.label(line(ui, b, regular(16.0), TEXT, ui.available_width() - 60.0));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if tool(ui, icons::TRASH, t("Entfernen", "Remove"), false).clicked() {
                        gone = Some(i);
                    }
                });
            });
        });
        ui.add_space(4.0);
    }
    if let Some(i) = gone {
        app.edit.now.blocked.remove(i);
    }
    ui.add_space(8.0);
    let r = field(ui, t("Adresse oder ganze Domain, zum Beispiel werbung.example", "Address or whole domain, for example ads.example"), &mut app.edit.block, false);
    let good = app.edit.block.trim().trim_start_matches('@').contains('.') && !app.edit.block.trim().contains(' ');
    if primary(ui, icons::ADD, t("Sperren", "Block"), good).clicked() || good && r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
        let b = std::mem::take(&mut app.edit.block);
        app.block(b.trim().trim_start_matches('@'));
    }
}

pub fn export(app: &mut App, ui: &mut Ui, s: &Snap) {
    head(ui, icons::EXPORT, t("E-Mail-Export", "Mail export"), t("Speichert alle Mails, die auf diesem Rechner liegen, als MBOX-Dateien in deinem Download-Ordner. Thunderbird und andere Programme können sie lesen.", "Saves all messages that lie on this computer as MBOX files in your download folder. Thunderbird and other programs can read them."));
    let Some(a) = account(app, ui, s) else { return };
    ui.horizontal_top(|ui| {
        symbol(ui, icons::WARN, 20.0, ACCENT_TEXT);
        ui.add(egui::Label::new(RichText::new(t("Die Dateien sind nicht verschlüsselt. Bewahre sie gut auf.", "The files are not encrypted. Keep them safe.")).color(MUTED)).wrap());
    });
    ui.add_space(12.0);
    if primary(ui, icons::EXPORT, &t("Mails von {} speichern", "Save messages of {}").replace("{}", &a.email), true).clicked() {
        app.engine.desk(Job::Export(a.id));
    }
}

pub fn import(app: &mut App, ui: &mut Ui, s: &Snap) {
    head(ui, icons::IMPORT, t("E-Mail-Import", "Mail import"), t("Übernimmt Mails aus EML- und MBOX-Dateien, zum Beispiel aus Thunderbird. Sie kommen in das Archiv deines Kontos auf dem Server.", "Takes over messages from EML and MBOX files, for example from Thunderbird. They go to the archive of your account on the server."));
    let Some(a) = account(app, ui, s) else { return };
    if primary(ui, icons::IMPORT, t("Dateien wählen", "Choose files"), true).clicked() {
        app.choose(t("Mails übernehmen", "Take over messages"), None, move |p| Job::Import(a.id, p));
    }
}

/// A button for templates while writing. Returns the chosen one.
pub fn pick(ui: &mut Ui, s: &Snap) -> Option<Template> {
    if s.book.templates.is_empty() {
        return None;
    }
    let r = quiet(ui, icons::TEMPLATE, t("Vorlage", "Template"));
    let mut out = None;
    egui::Popup::menu(&r).show(|ui| {
        ui.set_width(260.0);
        for x in &s.book.templates {
            if nav(ui, icons::TEMPLATE, &x.name, 0, false) {
                out = Some(x.clone());
                ui.close();
            }
        }
    });
    out
}

/// Small heading in the menu of the settings.
pub fn heading(ui: &mut Ui, text: &str) {
    ui.add_space(12.0);
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover());
    ui.painter().text(pos2(r.left() + 12.0, r.center().y), Align2::LEFT_CENTER, text, bold(13.0), MUTED);
}
