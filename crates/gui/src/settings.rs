//! Settings: accounts with name and signature, reading, writing, checking.

use crate::icons;
use crate::theme::*;
use crate::widgets::*;
use crate::{App, Page, Snap};
use eframe::egui::{self, vec2, Label, RichText, Ui};
use ravnux_mail_core::engine::Cmd;
use ravnux_mail_core::store::{Account, Mark, Settings};
use ravnux_mail_core::{compose, lang, set_lang, store, t, Lang, VERSION};
use zeroize::{Zeroize, Zeroizing};

#[derive(Clone, Copy, PartialEq, Default)]
pub enum Tab {
    #[default]
    Accounts,
    Reading,
    Writing,
    Signs,
    Templates,
    Rules,
    Spam,
    Contacts,
    Checking,
    Export,
    Import,
    Looks,
    Updates,
    Keys,
}

#[derive(Default)]
pub struct Prefs {
    tab: Tab,
    /// The account as it is being edited.
    edit: Option<Account>,
    pass: String,
    /// Whether the program starts with the desktop, once it was looked up.
    login: Option<bool>,
}

/// One setting: name and explanation on the left, the control on the right.
fn set(ui: &mut Ui, name: &str, text: &str, add: impl FnOnce(&mut Ui) -> bool) -> bool {
    let mut changed = false;
    ui.add_space(9.0);
    ui.horizontal(|ui| {
        let w = (ui.available_width() * 0.56).min(ui.available_width() - 190.0);
        ui.allocate_ui(vec2(w, 40.0), |ui| {
            ui.set_width(w);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                if text.is_empty() {
                    ui.add_space(9.0);
                }
                ui.label(RichText::new(name).font(medium(16.0)));
                if !text.is_empty() {
                    ui.add(Label::new(RichText::new(text).color(MUTED)).wrap());
                }
            });
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| changed = add(ui));
    });
    ui.add_space(9.0);
    rule(ui);
    changed
}

pub fn show(app: &mut App, ui: &mut Ui, s: &Snap) {
    let high = ui.available_height();
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(224.0);
            egui::ScrollArea::vertical().id_salt("settings-menu").max_height(high).auto_shrink([false, true]).show(ui, |ui| menu(app, ui));
        });
        ui.add_space(26.0);
        egui::ScrollArea::vertical().id_salt(("settings", app.prefs.tab as u8)).max_height(high).auto_shrink(false).show(ui, |ui| {
            egui::Frame::new().inner_margin(egui::Margin { left: 2, right: 24, top: 0, bottom: 40 }).show(ui, |ui| ui.vertical(|ui| content(app, ui, s)));
        });
    });
}

fn menu(app: &mut App, ui: &mut Ui) {
    ui.spacing_mut().item_spacing.y = 1.0;
    ui.label(RichText::new(t("Einstellungen", "Settings")).font(bold(26.0)));
    let groups = [
        ("E-Mail", vec![
            (Tab::Accounts, icons::PERSON, t("Konten", "Accounts")),
            (Tab::Reading, icons::READ, t("Lesen", "Reading")),
            (Tab::Writing, icons::DRAFT, t("Schreiben", "Writing")),
            (Tab::Signs, icons::SIGN, t("Signaturen", "Signatures")),
            (Tab::Templates, icons::TEMPLATE, t("Meine Vorlagen", "My templates")),
            (Tab::Rules, icons::FILTER, t("Posteingangs-Regeln", "Inbox rules")),
            (Tab::Spam, icons::JUNK, t("Spam-Filter", "Spam filter")),
            (Tab::Contacts, icons::PEOPLE, t("Kontakte", "Contacts")),
            (Tab::Checking, icons::BELL, t("Benachrichtigungen", "Notifications")),
        ]),
        (t("Daten", "Data"), vec![(Tab::Export, icons::EXPORT, t("E-Mail-Export", "Mail export")), (Tab::Import, icons::IMPORT, t("E-Mail-Import", "Mail import"))]),
        (t("Programm", "Program"), vec![(Tab::Looks, icons::PALETTE, t("Aussehen", "Appearance")), (Tab::Updates, icons::REFRESH, "Updates"), (Tab::Keys, icons::KEYBOARD, t("Tastenkürzel", "Keyboard shortcuts"))]),
    ];
    for (name, l) in groups {
        crate::book::heading(ui, name);
        for (tab, icon, text) in l {
            if nav(ui, icon, text, 0, app.prefs.tab == tab) {
                app.prefs.tab = tab;
            }
        }
    }
    if nav(ui, icons::SHIELD, t("Sicherheit", "Safety"), 0, false) {
        app.page = Page::Safety;
    }
    if nav(ui, icons::KEY, "OpenPGP", 0, false) {
        app.page = Page::Pgp;
    }
}

fn content(app: &mut App, ui: &mut Ui, s: &Snap) {
    ui.set_max_width(ui.available_width().min(760.0));
    let mut n = s.settings;
    let tab = app.prefs.tab;
    let name = match tab {
        Tab::Accounts => t("Konten", "Accounts"),
        Tab::Reading => t("Lesen", "Reading"),
        Tab::Writing => t("Schreiben", "Writing"),
        Tab::Checking => t("Benachrichtigungen", "Notifications"),
        Tab::Looks => t("Aussehen", "Appearance"),
        Tab::Updates => "Updates",
        Tab::Keys => t("Tastenkürzel", "Keyboard shortcuts"),
        _ => "",
    };
    if !name.is_empty() {
        ui.label(RichText::new(name).font(bold(26.0)));
        ui.add_space(10.0);
    }
    match tab {
        Tab::Accounts => accounts(app, ui, s),
        Tab::Reading => reading(ui, &mut n),
        Tab::Writing => writing(ui, &mut n),
        Tab::Signs => crate::book::signs(app, ui, s),
        Tab::Templates => crate::book::templates(app, ui),
        Tab::Rules => crate::book::rules(app, ui, s),
        Tab::Spam => crate::book::spam(app, ui, &mut n),
        Tab::Contacts => crate::book::contacts(app, ui),
        Tab::Checking => checking(app, ui, &mut n),
        Tab::Export => crate::book::export(app, ui, s),
        Tab::Import => crate::book::import(app, ui, s),
        Tab::Looks => looks(app, ui, &mut n),
        Tab::Updates => updates(app, ui, &mut n),
        Tab::Keys => shortcuts(ui),
    }
    if n != s.settings {
        app.engine.send(Cmd::Settings(n));
    }
}

fn accounts(app: &mut App, ui: &mut Ui, s: &Snap) {
    if app.prefs.edit.as_ref().is_none_or(|e| !s.accounts.iter().any(|a| a.id == e.id)) {
        app.prefs.edit = s.accounts.first().cloned();
    }
    let Some(mut e) = app.prefs.edit.take() else { return };
    ui.horizontal_wrapped(|ui| {
        for a in &s.accounts {
            let on = a.id == e.id;
            if ui.add(egui::Button::selectable(on, RichText::new(&a.label).font(if on { bold(15.0) } else { regular(15.0) })).min_size(vec2(0.0, 40.0))).on_hover_text(&a.email).clicked() && !on {
                e = a.clone();
                app.prefs.pass.zeroize();
            }
        }
        if quiet(ui, icons::ADD, t("Konto hinzufügen", "Add account")).clicked() {
            app.page = Page::Account;
        }
    });
    ui.add_space(12.0);
    let Some(old) = s.accounts.iter().find(|a| a.id == e.id) else { return };
    muted(ui, format!("{}  ·  {}", old.email, old.host));
    ui.add_space(12.0);
    ui.columns(2, |c| {
        field(&mut c[0], t("Name des Kontos", "Name of the account"), &mut e.label, false);
        field(&mut c[1], t("Dein Name, so sehen ihn die Empfänger", "Your name as recipients see it"), &mut e.name, false);
    });
    field(ui, t("Antworten gehen an eine andere Adresse (leer lassen, wenn nicht)", "Answers go to another address (leave empty if not)"), &mut e.reply_to, false);
    let good = compose::addresses(&e.reply_to).is_ok();
    if !good {
        ui.label(RichText::new(t("Diese Adresse ist nicht vollständig.", "This address is not complete.")).color(ACCENT_TEXT));
        ui.add_space(6.0);
    }
    if plain(ui, icons::SIGN, t("Signaturen verwalten", "Manage signatures")).clicked() {
        app.prefs.tab = Tab::Signs;
    }
    ui.add_space(12.0);
    let changed = (&e.label, &e.name, &e.reply_to) != (&old.label, &old.name, &old.reply_to);
    // Chosen on another page, so never overwritten from here.
    (e.sign_new, e.sign_answer) = (old.sign_new.clone(), old.sign_answer.clone());
    ui.horizontal_wrapped(|ui| {
        if primary(ui, icons::TICK, t("Änderungen speichern", "Save changes"), changed && good).clicked() {
            app.engine.send(Cmd::Account(Box::new(e.clone())));
            app.say(ui, t("Gespeichert", "Saved").into());
        }
        if s.accounts.first().is_some_and(|a| a.id != e.id) && plain(ui, icons::STAR, t("Als Standard benutzen", "Use as default")).clicked() {
            app.engine.send(Cmd::First(e.id.clone()));
        }
        if quiet(ui, icons::TRASH, t("Konto entfernen", "Remove account")).clicked() {
            app.ask_remove = Some(e.id.clone());
        }
    });
    ui.add_space(24.0);
    if !old.microsoft.is_empty() {
        h2(ui, t("Anmeldung bei Microsoft", "Sign-in at Microsoft"));
        muted(ui, t("Nötig, wenn du dein Passwort geändert oder den Zugriff entzogen hast. Dein Browser öffnet dafür die Seite von Microsoft.", "Needed if you changed your password or withdrew the access. Your browser opens the page of Microsoft for this."));
        ui.add_space(6.0);
        if s.waiting {
            ui.horizontal(|ui| {
                ui.spinner();
                muted(ui, t("Warte auf die Anmeldung in deinem Browser …", "Waiting for the sign-in in your browser …"));
                if quiet(ui, icons::CLOSE, t("Anmeldung abbrechen", "Cancel sign-in")).clicked() {
                    app.engine.send(Cmd::Leave);
                }
            });
        } else if plain(ui, icons::REFRESH, t("Neu anmelden", "Sign in again")).clicked() {
            app.engine.send(Cmd::Renew(e.id.clone()));
        }
        app.prefs.edit = Some(e);
        return;
    }
    h2(ui, t("Passwort geändert?", "Password changed?"));
    muted(ui, t("Das neue Passwort wird erst gespeichert, wenn der Server es annimmt.", "The new password is stored only after the server accepts it."));
    ui.add_space(6.0);
    ui.scope(|ui| {
        ui.set_max_width(420.0);
        field(ui, t("Neues Passwort", "New password"), &mut app.prefs.pass, true);
    });
    if plain(ui, icons::KEY, t("Prüfen und speichern", "Check and save")).clicked() && !app.prefs.pass.is_empty() {
        app.engine.send(Cmd::Password(e.id.clone(), Zeroizing::new(std::mem::take(&mut app.prefs.pass))));
        app.say(ui, t("Melde mich an …", "Signing in …").into());
    }
    app.prefs.edit = Some(e);
}

pub fn flip(ui: &mut Ui, name: &str, text: &str, v: &mut bool) {
    set(ui, name, text, |ui| switch(ui, name, v));
}

fn reading(ui: &mut Ui, n: &mut Settings) {
    flip(ui, t("Unterhaltungen bündeln", "Group conversations"), t("Antworten stehen zusammen mit der Mail, auf die sie sich beziehen", "Answers are shown together with the message they belong to"), &mut n.threads);
    let name = t("Als gelesen markieren", "Mark as read");
    set(ui, name, "", |ui| segments(ui, name, &[(Mark::Now, t("sofort", "at once")), (Mark::Later, t("nach 3 Sekunden", "after 3 seconds")), (Mark::Never, t("von Hand", "by hand"))], &mut n.mark));
    flip(ui, t("Gelesen auch auf dem Server", "Read on the server too"), t("Dann stimmt der Stand auch auf dem Handy", "Then your phone shows the same"), &mut n.mark_server);
    flip(ui, t("Mitgeschickte Bilder zeigen", "Show pictures that came along"), t("Nur Bilder, die in der Mail stecken. Aus dem Internet wird nie etwas geladen.", "Only pictures inside the message. Nothing is ever loaded from the internet."), &mut n.pictures);
}

fn writing(ui: &mut Ui, n: &mut Settings) {
    flip(ui, t("Ursprüngliche Mail zitieren", "Quote the original message"), t("Beim Antworten steht der alte Text mit dabei", "Answers contain the old text"), &mut n.quote);
    let name = t("Antwort schreiben", "Write the answer");
    set(ui, name, "", |ui| segments(ui, name, &[(false, t("über dem Zitat", "above the quote")), (true, t("unter dem Zitat", "below the quote"))], &mut n.below));
    let name = t("Zeit zum Zurückholen", "Time to take back");
    set(ui, name, t("So lange wartet eine Mail nach dem Senden", "A message waits this long after sending"), |ui| segments(ui, name, &[(5, "5 s"), (10, "10 s"), (30, "30 s"), (60, "60 s")], &mut n.wait));
    flip(ui, t("Bilder beim Senden säubern", "Clean pictures when sending"), t("Ort, Gerät und Zeit der Aufnahme werden entfernt", "Place, device and time of the picture are removed"), &mut n.strip_pictures);
}

fn checking(app: &mut App, ui: &mut Ui, n: &mut Settings) {
    flip(ui, t("Im Hintergrund weiterlaufen", "Keep running in the background"), t("Neue Mails werden auch gemeldet, wenn das Fenster zu ist. Ein Symbol in der Leiste holt es zurück.", "New mail is reported even when the window is closed. A symbol in the panel brings it back."), &mut n.background);
    let mut login = *app.prefs.login.get_or_insert_with(store::at_login);
    let name = t("Mit dem Computer starten", "Start with the computer");
    if set(ui, name, t("Startet nach der Anmeldung leise im Hintergrund", "Starts quietly in the background after you sign in"), |ui| switch(ui, name, &mut login)) {
        match store::set_at_login(login) {
            // Without the first switch this one would only open the window.
            Ok(()) => n.background |= login,
            Err(e) => app.say(ui, e),
        }
        app.prefs.login = None;
    }
    flip(ui, t("Neue Mails sofort zeigen", "Show new mail at once"), t("Hält eine ruhige Verbindung zum Server offen, wenn er das kann", "Keeps a quiet connection to the server open if it can do that"), &mut n.push);
    let name = t("Außerdem nachsehen alle", "Also look every");
    set(ui, name, "", |ui| segments(ui, name, &[(2, "2 min"), (5, "5 min"), (15, "15 min"), (30, "30 min"), (60, "60 min")], &mut n.minutes));
    flip(ui, t("Bei neuen Mails melden", "Tell me about new mail"), t("Mit einer Meldung deines Desktops", "With a note on your desktop"), &mut n.notify);
    if n.notify {
        flip(ui, t("Absender und Betreff in der Meldung", "Sender and subject in the note"), t("Ausgeschaltet kann niemand mitlesen, der auf deinen Bildschirm schaut", "Switched off, nobody looking at your screen can read along"), &mut n.notify_text);
    }
    let name = t("Mails pro Ordner auf diesem Rechner", "Messages per folder on this computer");
    set(ui, name, t("Diese Mails kannst du ohne Internet lesen und durchsuchen", "You can read and search these without internet"), |ui| segments(ui, name, &[(300, "300"), (1000, "1000"), (3000, "3000")], &mut n.keep));
    ui.add_space(14.0);
    if plain(ui, icons::CLOSE, t("RAVNUX Mail beenden", "Quit RAVNUX Mail")).on_hover_text(t("Strg Q", "Ctrl Q")).clicked() {
        app.quit(ui.ctx());
    }
}

fn looks(app: &mut App, ui: &mut Ui, n: &mut Settings) {
    let name = t("Schriftgröße der Mails", "Text size of messages");
    set(ui, name, "", |ui| segments(ui, name, &[(90, t("klein", "small")), (100, t("normal", "normal")), (120, t("groß", "large")), (145, t("sehr groß", "very large"))], &mut n.zoom));
    ui.add_space(18.0);
    h2(ui, t("Sprache", "Language"));
    ui.horizontal_wrapped(|ui| {
        for l in Lang::ALL {
            if crate::flag_button(ui, &app.pics.flags[l as usize], l, l == lang(), vec2(150.0, 42.0)).clicked() {
                set_lang(l);
                store::save_lang(l);
            }
        }
    });
}

fn updates(app: &mut App, ui: &mut Ui, n: &mut Settings) {
    flip(ui, t("Nach Updates suchen", "Look for updates"), t("Fragt bei GitHub nach und meldet neue Versionen", "Asks GitHub and tells you about new versions"), &mut n.updates);
    set(ui, &format!("RAVNUX Mail {VERSION}"), "", |ui| {
        if plain(ui, icons::REFRESH, t("Update-Einstellungen", "Update settings")).clicked() {
            app.updates = true;
        }
        false
    });
}

fn shortcuts(ui: &mut Ui) {
    for (k, x) in [
        (t("Strg K", "Ctrl K"), t("Suchen oder etwas tun", "Search or do something")),
        (t("Strg N", "Ctrl N"), t("Neue Mail", "New message")),
        ("K J", t("Vorige und nächste Mail", "Previous and next message")),
        ("M", t("Gelesen oder ungelesen", "Read or unread")),
        ("S", t("Markieren", "Add star")),
        ("E", t("Archivieren", "Archive")),
        (t("Entf", "Del"), t("Löschen", "Delete")),
        (t("Strg Z", "Ctrl Z"), t("Rückgängig", "Undo")),
        (t("Strg A", "Ctrl A"), t("Alle auswählen", "Choose all")),
        ("F5", t("Mails abrufen", "Check mail")),
        (t("Strg B  I  U", "Ctrl B  I  U"), t("Fett, kursiv, unterstrichen", "Bold, italic, underlined")),
        (t("Strg Q", "Ctrl Q"), t("Beenden", "Quit")),
    ] {
        ui.horizontal(|ui| {
            let g = ui.painter().layout_no_wrap(k.to_owned(), medium(14.0), TEXT);
            let (r, _) = ui.allocate_exact_size(vec2(86.0, 28.0), egui::Sense::hover());
            let b = egui::Rect::from_min_size(r.min, vec2(g.size().x + 18.0, 26.0));
            ui.painter().rect_filled(b, 7.0, RAISED);
            ui.painter().galley(b.center() - g.size() / 2.0, g, TEXT);
            muted(ui, x);
        });
    }
}
