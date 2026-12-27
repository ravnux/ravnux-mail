//! First start, account setup and the safety page.

use crate::icons::{self, Icon};
use crate::theme::*;
use crate::widgets::*;
use crate::{flag_button, App, Page, Snap};
use eframe::egui::{self, vec2, Label, RichText, Ui};
use ravnux_mail_core::discover::{self, Found, Note};
use ravnux_mail_core::engine::{Cmd, Phase, Setup};
use ravnux_mail_core::{lang, set_lang, store, t, util, Lang};
use zeroize::{Zeroize, Zeroizing};

#[derive(Default)]
pub struct Form {
    label: String,
    name: String,
    sending: String,
    email: String,
    pass: String,
    host: String,
    port: String,
    manual: bool,
    user: String,
    smtp: Option<String>,
    /// Time at which the search for an own domain starts.
    due: Option<f64>,
    key: String,
    again: String,
    own: bool,
    show: bool,
    /// Number of the registration at Microsoft.
    number: String,
}

/// Takes the password out of the field, nothing stays behind in the window.
fn take(s: &mut String) -> Zeroizing<String> {
    let z = Zeroizing::new(s.clone());
    s.zeroize();
    z
}

fn narrow(ui: &mut Ui, w: f32, add: impl FnOnce(&mut Ui)) {
    let w = ui.available_width().min(w);
    ui.allocate_ui(vec2(w, 0.0), |ui| {
        ui.set_width(w);
        ui.vertical(add);
    });
}

fn enter(ui: &Ui) -> bool {
    ui.input(|i| i.key_pressed(egui::Key::Enter))
}

pub fn start(app: &mut App, ui: &mut Ui, s: &Snap) {
    narrow(ui, 760.0, |ui| match &s.phase {
        Phase::Starting => muted(ui, &s.progress.1),
        Phase::Failed(e) if e == ravnux_mail_core::store::running() => {
            title(ui, t("RAVNUX Mail ist schon offen", "RAVNUX Mail is already open"), t("Schließ das andere Fenster. Hier geht es dann von selbst weiter.", "Close the other window. This one then continues by itself."));
            ui.spinner();
            // Looks every second whether the other window is gone.
            let (id, now) = (egui::Id::unique("other-window"), ui.input(|i| i.time));
            let last = ui.memory(|m| m.data.get_temp::<f64>(id)).unwrap_or(now);
            if now - last >= 1.0 && !s.busy {
                app.engine.send(Cmd::Unlock(None));
            }
            if now - last >= 1.0 || last == now {
                ui.memory_mut(|m| m.data.insert_temp(id, now));
            }
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(300));
        }
        Phase::Failed(e) => {
            title(ui, t("RAVNUX Mail kann nicht starten", "RAVNUX Mail cannot start"), e);
            if primary(ui, icons::REFRESH, t("Noch einmal versuchen", "Try again"), !s.busy).clicked() {
                app.engine.send(Cmd::Unlock(None));
            }
        }
        Phase::Password => {
            title(ui, t("Willkommen zurück", "Welcome back"), t("Deine Mails sind verschlüsselt. Gib dein Passwort für RAVNUX Mail ein.", "Your messages are encrypted. Enter your password for RAVNUX Mail."));
            narrow(ui, 420.0, |ui| {
                let r = field(ui, t("Passwort", "Password"), &mut app.form.key, true);
                if !s.busy && app.form.key.is_empty() && ui.memory(|m| m.focused().is_none()) {
                    r.request_focus();
                }
                hint(ui, s);
                let go = primary(ui, icons::KEY, if s.busy { t("Entsperre …", "Unlocking …") } else { t("Entsperren", "Unlock") }, !s.busy && !app.form.key.is_empty()).clicked();
                if go || (r.lost_focus() && enter(ui) && !s.busy && !app.form.key.is_empty()) {
                    app.engine.send(Cmd::Unlock(Some(take(&mut app.form.key))));
                }
            });
        }
        Phase::New { keyring } => {
            title(ui, t("Willkommen bei RAVNUX Mail", "Welcome to RAVNUX Mail"), t("Wähle deine Sprache", "Choose your language"));
            let w = (ui.available_width() - 16.0) / 3.0;
            for row in Lang::ALL.chunks(3) {
                ui.horizontal(|ui| {
                    for l in row {
                        if flag_button(ui, &app.pics.flags[*l as usize], *l, *l == lang(), vec2(w, 58.0)).clicked() {
                            set_lang(*l);
                            store::save_lang(*l);
                        }
                    }
                });
            }
            ui.add_space(22.0);
            h2(ui, t("Schutz für deine Mails", "Protection for your messages"));
            let own = app.form.own || !keyring;
            if *keyring {
                if choice(ui, icons::KEY, if cfg!(windows) { t("Schlüssel im Passwortspeicher von Windows aufbewahren", "Keep the key in the Windows password store") } else { t("Schlüssel im Schlüsselbund von Linux aufbewahren", "Keep the key in the Linux keyring") }, !app.form.own) {
                    app.form.own = false;
                }
                if choice(ui, icons::LOCK, t("Mit einem eigenen Passwort schützen, das ich bei jedem Start eingebe", "Protect with my own password that I enter at every start"), app.form.own) {
                    app.form.own = true;
                }
            } else {
                muted(ui, t("Auf diesem System gibt es keinen Schlüsselbund. Wähle deshalb ein eigenes Passwort, das du bei jedem Start eingibst.", "This system has no keyring. Please choose your own password that you enter at every start."));
            }
            ui.add_space(10.0);
            narrow(ui, 420.0, |ui| {
                let mut ok = true;
                if own {
                    field(ui, t("Neues Passwort, mindestens 10 Zeichen", "New password, at least 10 characters"), &mut app.form.key, true);
                    field(ui, t("Passwort wiederholen", "Repeat password"), &mut app.form.again, true);
                    muted(ui, t("Wenn du es vergisst, kann niemand es zurücksetzen.", "If you forget it, nobody can reset it."));
                    ok = app.form.key.chars().count() >= 10 && app.form.key == app.form.again;
                    if !app.form.again.is_empty() && app.form.key != app.form.again {
                        ui.label(RichText::new(t("Die Passwörter sind verschieden.", "The passwords are different.")).color(ACCENT_TEXT));
                    }
                    ui.add_space(8.0);
                }
                hint(ui, s);
                if primary(ui, "", if s.busy { t("Richte ein …", "Setting up …") } else { t("Weiter", "Continue") }, ok && !s.busy).clicked() {
                    store::save_lang(lang());
                    app.form.again.zeroize();
                    let p = take(&mut app.form.key);
                    app.engine.send(Cmd::Create(own.then_some(p)));
                }
            });
        }
        Phase::Ready => {}
    });
}

fn hint(ui: &mut Ui, s: &Snap) {
    if let Some(h) = &s.hint {
        ui.label(RichText::new(h).color(ACCENT_TEXT));
        ui.add_space(8.0);
    }
}

fn pair(ui: &mut Ui, a: &str, b: &str, c: &str) {
    rule(ui);
    ui.add_space(6.0);
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.label(RichText::new(a).font(bold(15.0)));
            ui.add(Label::new(RichText::new(b).color(MUTED)).selectable(true));
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.label(c));
    });
    ui.add_space(6.0);
}

const GMAIL: &str = "imap.gmail.com";

/// Page of the provider on which mail programs are allowed.
fn page_of(host: &str) -> Option<&'static str> {
    Some(match host {
        GMAIL => "https://myaccount.google.com/apppasswords",
        "imap.gmx.net" => "https://hilfe.gmx.net/pop-imap/einschalten.html",
        "imap.web.de" => "https://hilfe.web.de/pop-imap/einschalten.html",
        "imap.mail.yahoo.com" => "https://login.yahoo.com/account/security",
        "imap.mail.me.com" => "https://account.apple.com",
        _ => return None,
    })
}

/// Many providers refuse mail programs until something is switched on. The
/// steps stand right above the password, where they are needed.
fn first_steps(ui: &mut Ui, f: &Found) {
    let (head, why) = match f.note {
        Note::Enable => (t("Zuerst IMAP einschalten", "Switch on IMAP first"), t("Dein Anbieter sperrt andere Mailprogramme zuerst. Schalte IMAP in den Einstellungen auf seiner Webseite ein.", "Your provider blocks other mail programs at first. Switch on IMAP in the settings on its website.")),
        Note::AppPassword => (t("App-Passwort nötig", "App password needed"), t("Dein Anbieter verlangt ein eigenes Passwort für Mailprogramme. Du erstellst es in den Sicherheitseinstellungen auf seiner Webseite.", "Your provider requires a separate password for mail programs. You create it in the security settings on its website.")),
        _ => return,
    };
    let steps: &[&str] = match f.host.as_str() {
        "imap.gmx.net" | "imap.web.de" => &[
            t("Auf der Webseite anmelden, oben auf deine Initialen klicken, dann auf „E-Mail-Einstellungen“", "Sign in on the website, click your initials at the top, then “E-Mail-Einstellungen”"),
            t("Unter „E-Mail empfangen“ auf „POP3/IMAP“ klicken", "Under “E-Mail empfangen” click “POP3/IMAP”"),
            t("Zugriff erlauben und die Sicherheitsfrage lösen", "Allow access and solve the security question"),
        ],
        GMAIL => &[
            t("Im Google-Konto die Bestätigung in zwei Schritten einschalten", "Switch on 2-Step Verification in your Google account"),
            t("Auf der Seite für App-Passwörter „RAVNUX Mail“ eingeben und auf „Erstellen“ klicken", "Enter “RAVNUX Mail” on the page for app passwords and click “Create”"),
            t("Die 16 Buchstaben kopieren und hier als Passwort einfügen", "Copy the 16 letters and paste them here as password"),
        ],
        _ => &[],
    };
    card(ui, EMPTY, |ui| {
        ui.horizontal(|ui| {
            symbol(ui, icons::WARN, 22.0, ACCENT_TEXT);
            ui.label(RichText::new(head).font(bold(17.0)).color(ACCENT_TEXT));
        });
        ui.add(Label::new(RichText::new(why).color(MUTED)).wrap());
        for (i, x) in steps.iter().enumerate() {
            ui.add(Label::new(format!("{}.  {x}", i + 1)).wrap());
        }
        if let Some(u) = page_of(&f.host) {
            ui.add_space(4.0);
            if plain(ui, icons::OPEN, t("Seite öffnen", "Open page")).clicked() {
                util::open_link(u);
            }
        }
    });
    ui.add_space(12.0);
}

pub fn account(app: &mut App, ui: &mut Ui, s: &Snap) {
    if s.setup == Setup::Done {
        app.form.pass.zeroize();
        app.form = Form::default();
        app.page = Page::Mail;
        ravnux_mail_core::engine::lock(&app.engine.shared).setup = Setup::Idle;
        return;
    }
    let busy = matches!(s.setup, Setup::Busy(_));
    let mail = app.form.email.trim().to_owned();
    // Built-in providers are recognised at once, without the network.
    let quick = discover::instant(&mail);
    let found: Option<Found> = match (&s.setup, &quick) {
        _ if app.form.manual => None,
        (_, Some(Ok(f))) => Some(f.clone()),
        (Setup::Found(a, f), None) if *a == mail => Some(f.clone()),
        _ => None,
    };
    let problem = match (&s.setup, quick) {
        (Setup::Failed(e), _) => Some(e.clone()),
        _ if app.form.manual => None,
        (_, Some(Err(e))) => Some(e),
        (Setup::NotFound(a, e), None) if *a == mail => Some(e.clone()),
        _ => None,
    };
    if let Some(f) = &found {
        (app.form.host, app.form.port, app.form.user, app.form.smtp) = (f.host.clone(), f.port.to_string(), f.user(&mail), f.smtp.clone());
    } else if !app.form.manual {
        app.form.host.clear();
    }
    let now = ui.input(|i| i.time);
    if app.form.due.is_some_and(|d| now >= d) {
        app.form.due = None;
        app.engine.send(Cmd::Find(mail.clone()));
    }
    title(ui, t("Konto hinzufügen", "Add account"), t("RAVNUX Mail sucht den Server zu deiner Adresse", "RAVNUX Mail finds the server for your address"));
    let number = ravnux_mail_core::oauth::number(&app.form.number);
    let browser = found.as_ref().is_some_and(|f| f.note == Note::Browser);
    let wide = ui.available_width() > 760.0;
    let w = if wide { (ui.available_width() - 64.0) / 2.0 } else { ui.available_width() }.min(440.0);
    let left = |app: &mut App, ui: &mut Ui| {
        let signing = busy && !app.form.host.is_empty();
        ui.add_enabled_ui(!signing, |ui| {
            let r = field(ui, t("E-Mail-Adresse", "E-mail address"), &mut app.form.email, false);
            if r.changed() && !app.form.manual {
                ravnux_mail_core::engine::lock(&app.engine.shared).setup = Setup::Idle;
                // Own domains are looked up after a short pause in typing.
                let m = app.form.email.trim();
                app.form.due = (discover::instant(m).is_none() && discover::complete(m)).then_some(now + 0.9);
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(950));
            }
            let ready = !app.form.host.trim().is_empty();
            if r.lost_focus() && enter(ui) && !ready && !app.form.manual {
                app.engine.send(Cmd::Find(app.form.email.trim().into()));
            }
            field(ui, t("Dein Name, so sehen ihn die Empfänger", "Your name as recipients see it"), &mut app.form.name, false);
            field(ui, t("Name des Kontos, zum Beispiel Privat", "Name of the account, for example Private"), &mut app.form.label, false);
            if app.form.manual {
                field(ui, t("IMAP-Server", "IMAP server"), &mut app.form.host, false);
                field(ui, t("Port, nur mit TLS", "Port, TLS only"), &mut app.form.port, false);
                field(ui, t("Anmeldename, falls er nicht deine Adresse ist", "Login name, if it is not your address"), &mut app.form.user, false);
                field(ui, t("SMTP-Server zum Senden, zum Beispiel smtp.example.org:465", "SMTP server for sending, for example smtp.example.org:465"), &mut app.form.sending, false);
            }
            if ready {
                if let Some(f) = &found {
                    first_steps(ui, f);
                }
            }
            if ready && browser {
                card(ui, EMPTY, |ui| {
                    ui.horizontal(|ui| {
                        symbol(ui, icons::SHIELD, 22.0, TEXT);
                        ui.label(RichText::new(t("Anmeldung bei Microsoft", "Sign-in at Microsoft")).font(bold(17.0)));
                    });
                    ui.add(Label::new(RichText::new(t("Du meldest dich in deinem Browser an, RAVNUX Mail sieht dein Passwort nie. Microsoft verlangt dafür einmalig eine eigene Nummer für das Programm:", "You sign in in your browser, RAVNUX Mail never sees your password. Microsoft requires a number of your own for the program once:")).color(MUTED)).wrap());
                    for (i, x) in [
                        t("Seite öffnen und anmelden. Microsoft verlangt ein kostenloses Azure-Konto, zur Prüfung mit einer Karte", "Open the page and sign in. Microsoft requires a free Azure account, with a card for verification"),
                        t("„App registrations“, dann „New registration“, als Name „RAVNUX Mail“", "“App registrations”, then “New registration”, with the name “RAVNUX Mail”"),
                        t("Bei den Kontotypen „Any Entra ID Tenant + Personal Microsoft accounts“ wählen", "For the account types choose “Any Entra ID Tenant + Personal Microsoft accounts”"),
                        t("Bei „Redirect URI“ „Public client/native“ wählen und http://localhost eintragen", "For “Redirect URI” choose “Public client/native” and enter http://localhost"),
                        t("Registrieren und die „Application (client) ID“ hier einfügen", "Register and paste the “Application (client) ID” here"),
                    ].iter().enumerate() {
                        ui.add(Label::new(format!("{}.  {x}", i + 1)).wrap());
                    }
                    ui.add_space(4.0);
                    if plain(ui, icons::OPEN, t("Seite öffnen", "Open page")).clicked() {
                        util::open_link("https://entra.microsoft.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade");
                    }
                });
                ui.add_space(12.0);
                field(ui, "Application (client) ID", &mut app.form.number, false);
                if !app.form.number.trim().is_empty() && number.is_none() {
                    ui.label(RichText::new(t("Diese Nummer ist nicht vollständig.", "This number is not complete.")).color(ACCENT_TEXT));
                    ui.add_space(6.0);
                }
            } else if ready {
                let show = app.form.show;
                field(ui, t("Passwort", "Password"), &mut app.form.pass, !show);
                if quiet(ui, if show { icons::HIDDEN } else { icons::EYE }, if show { t("Passwort verbergen", "Hide password") } else { t("Passwort anzeigen", "Show password") }).clicked() {
                    app.form.show = !show;
                }
                muted(ui, if s.keyring { if cfg!(windows) { t("Das Passwort wird verschlüsselt gespeichert. Es wird nur zum Anmelden bei deinem Anbieter benutzt.", "The password is stored encrypted. It is only used to sign in at your provider.") } else { t("Das Passwort kommt in den Schlüsselbund von Linux. Es wird nur zum Anmelden bei deinem Anbieter benutzt.", "The password goes into the Linux keyring. It is only used to sign in at your provider.") } } else { t("Das Passwort wird verschlüsselt gespeichert. Es wird nur zum Anmelden bei deinem Anbieter benutzt.", "The password is stored encrypted. It is only used to sign in at your provider.") });
                ui.add_space(8.0);
            }
        });
        if let Some(e) = &problem {
            ui.label(RichText::new(e).color(ACCENT_TEXT));
            ui.add_space(6.0);
        }
        if let Setup::Busy(b) = &s.setup {
            ui.horizontal(|ui| {
                ui.spinner();
                muted(ui, b);
            });
            ui.add_space(6.0);
        }
        let ready = !app.form.host.trim().is_empty();
        ui.horizontal(|ui| {
            if s.waiting {
                if plain(ui, icons::CLOSE, t("Anmeldung abbrechen", "Cancel sign-in")).clicked() {
                    app.engine.send(Cmd::Leave);
                }
                return;
            }
            if let Some(f) = found.as_ref().filter(|_| browser) {
                if primary(ui, icons::LINK, t("Mit Microsoft anmelden", "Sign in with Microsoft"), !busy && number.is_some()).clicked() {
                    app.engine.send(Cmd::Microsoft { label: app.form.label.clone(), email: mail.clone(), name: app.form.name.clone(), number: number.clone().unwrap_or_default(), found: f.clone() });
                }
            } else if ready || app.form.manual {
                let port = app.form.port.trim().parse::<u16>().ok().filter(|p| *p > 0);
                let ok = !busy && ready && port.is_some() && !app.form.pass.is_empty() && app.form.email.contains('@');
                if primary(ui, icons::LINK, t("Konto verbinden", "Connect account"), ok).clicked() {
                    // The field keeps its content until the login has worked.
                    let mut pass = Zeroizing::new(app.form.pass.clone());
                    if app.form.host == GMAIL {
                        // Google shows its app passwords in groups of four.
                        pass.retain(|c| !c.is_whitespace());
                    }
                    app.form.show = false;
                    app.engine.send(Cmd::Add { label: app.form.label.clone(), email: app.form.email.trim().into(), host: app.form.host.trim().to_lowercase(), port: port.unwrap_or(993), user: app.form.user.trim().into(), smtp: app.form.smtp.clone().or_else(|| Some(app.form.sending.trim().to_owned()).filter(|x| !x.is_empty())), name: app.form.name.clone(), pass });
                }
            } else if primary(ui, icons::SEARCH, t("Server suchen", "Find server"), !busy && app.form.email.contains('@')).clicked() {
                app.engine.send(Cmd::Find(app.form.email.trim().into()));
            }
            if !app.form.manual && quiet(ui, icons::SERVER, t("Von Hand einstellen", "Set up by hand")).clicked() {
                app.form.manual = true;
                app.form.due = None;
                (app.form.smtp, app.form.user) = (None, String::new());
                ravnux_mail_core::engine::lock(&app.engine.shared).setup = Setup::Idle;
                if app.form.port.is_empty() {
                    app.form.port = "993".into();
                }
            }
            if !s.accounts.is_empty() && quiet(ui, "", t("Abbrechen", "Cancel")).clicked() {
                app.form.pass.zeroize();
                app.form = Form::default();
                ravnux_mail_core::engine::lock(&app.engine.shared).setup = Setup::Idle;
                app.page = Page::Mail;
            }
        });
    };
    let right = |ui: &mut Ui| {
        if let Some(f) = &found {
            h2(ui, &t("Erkannt: {}", "Recognised: {}").replace("{}", &f.name));
            pair(ui, t("Empfangen (IMAP)", "Receive (IMAP)"), &format!("{}, Port {}", f.host, f.port), "TLS");
            for (name, v) in [(t("Abholen (POP3)", "Collect (POP3)"), &f.pop), (t("Senden (SMTP)", "Send (SMTP)"), &f.smtp)] {
                if let Some((h, p)) = v.as_deref().and_then(|v| v.split_once(':')) {
                    pair(ui, name, &format!("{h}, Port {}", p.trim_end_matches('+')), if p.ends_with('+') { "STARTTLS" } else { "TLS" });
                }
            }
            pair(ui, t("Anmeldename", "Login name"), &f.user(&mail), "");
            muted(ui, t("RAVNUX Mail benutzt IMAP, weil dabei alle Mails und Ordner auf dem Server bleiben.", "RAVNUX Mail uses IMAP because all messages and folders stay on the server."));
            ui.add_space(8.0);
            ui.add_space(16.0);
        }
        h2(ui, t("Deine Mails bleiben sicher auf dem Server", "Your messages stay safe on the server"));
        muted(ui, t("RAVNUX Mail löscht und verschiebt nur, was du selbst auswählst. Gelöschtes kommt zuerst in den Papierkorb, endgültig wird es erst nach einer Rückfrage.", "RAVNUX Mail only deletes and moves what you choose yourself. Deleted messages go to the trash first, and for good only after a question."));
    };
    if wide {
        ui.horizontal_top(|ui| {
            narrow(ui, w, |ui| left(app, ui));
            ui.add_space(56.0);
            narrow(ui, w, right);
        });
    } else {
        narrow(ui, w, |ui| left(app, ui));
        ui.add_space(26.0);
        narrow(ui, w, right);
    }
}

fn protect(ui: &mut Ui, icon: Icon, name: &str, text: &str, value: Option<&mut bool>) -> bool {
    rule(ui);
    ui.add_space(4.0);
    let mut changed = false;
    ui.horizontal(|ui| {
        symbol(ui, icon, 24.0, ACCENT_TEXT);
        ui.add_space(6.0);
        let w = ui.available_width() - 90.0;
        ui.allocate_ui(vec2(w, 40.0), |ui| {
            ui.set_width(w);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(RichText::new(name).font(bold(15.0)));
                ui.add(Label::new(RichText::new(text).color(MUTED)).wrap());
            });
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| match value {
            Some(v) => changed = switch(ui, name, v),
            None => {
                ui.label(RichText::new(t("immer an", "always on")).font(bold(15.0)));
            }
        });
    });
    ui.add_space(4.0);
    changed
}

pub fn safety(app: &mut App, ui: &mut Ui, s: &Snap) {
    title(ui, t("Sicherheit", "Safety"), t("Der Schutz ist ab Werk an. Die wichtigsten Funktionen lassen sich nicht abschalten.", "Protection is switched on from the start. The most important functions cannot be switched off."));
    let mut n = s.settings;
    let mut changed = false;
    let w = (ui.available_width() - 44.0) / 2.0;
    ui.horizontal_top(|ui| {
        narrow(ui, w, |ui| {
            h2(ui, t("Beim Lesen", "While reading"));
            changed |= protect(ui, icons::PERSON, t("Absender prüfen", "Check senders"), t("Prüft die digitale Unterschrift jeder Mail. Dafür wird der öffentliche Schlüssel des Absenders abgefragt.", "Checks the digital signature of every message. For this, the sender's public key is looked up."), Some(&mut n.check_sender));
            changed |= protect(ui, icons::WARN, t("Verdächtige Mails sperren", "Lock suspicious messages"), t("Links und Anhänge bleiben zu, solange die Warnung steht", "Links and attachments stay closed while the warning is shown"), Some(&mut n.lock_links));
            changed |= protect(ui, icons::LINK, t("Tracker aus Links entfernen", "Remove trackers from links"), t("Zusätze, an denen man dich wiedererkennt, fallen weg", "Additions that identify you are dropped"), Some(&mut n.strip_links));
            changed |= protect(ui, icons::PICTURE, t("Bilder beim Senden säubern", "Clean pictures when sending"), t("Ort, Gerät und Zeit der Aufnahme werden entfernt", "Place, device and time of the picture are removed"), Some(&mut n.strip_pictures));
            protect(ui, icons::PICTURE, t("Externe Bilder blockieren", "Block external pictures"), t("Absender sehen nicht, ob und wann du liest", "Senders cannot see if and when you read"), None);
            protect(ui, icons::FILE, t("Dateien prüfen", "Check files"), if cfg!(windows) { t("Jeder Anhang wird von innen untersucht. Der Virenscanner von Windows prüft mit.", "Every attachment is examined from the inside. The virus scanner of Windows checks too.") } else { t("Jeder Anhang wird von innen untersucht. Läuft ClamAV auf deinem Rechner, prüft es mit.", "Every attachment is examined from the inside. If ClamAV runs on your computer, it checks too.") }, None);
            protect(ui, icons::EYE, t("Dateien abgeschottet anzeigen", "Show files locked in"), t("PDF, Office und Bilder öffnen sich ohne Internet und ohne Zugriff auf deine Dateien", "PDF, Office and pictures open without internet and without access to your files"), None);
            protect(ui, icons::CODE, t("Aktive Inhalte sperren", "Block active content"), t("Skripte und Formulare in Mails laufen nie", "Scripts and forms in messages never run"), None);
        });
        ui.add_space(36.0);
        narrow(ui, w, |ui| {
            h2(ui, t("Ende zu Ende", "End to end"));
            changed |= protect(ui, icons::KEY, t("OpenPGP-Verschlüsselung", "OpenPGP encryption"), t("Schlüssel erstellen, Mails, Texte und Dateien ver- und entschlüsseln", "Create keys, encrypt and decrypt messages, texts and files"), Some(&mut n.pgp));
            if n.pgp && plain(ui, icons::KEY, t("Schlüssel verwalten", "Manage keys")).clicked() {
                app.page = crate::Page::Pgp;
            }
            ui.add_space(16.0);
            h2(ui, t("Auf diesem Rechner", "On this computer"));
            protect(ui, icons::DISK, t("Mails verschlüsselt speichern", "Store messages encrypted"), t("XChaCha20-Poly1305 mit einem Schlüssel, den nur du hast", "XChaCha20-Poly1305 with a key that only you have"), None);
            protect(ui, icons::KEY, t("Passwörter schützen", "Protect passwords"), if s.keyring { if cfg!(windows) { t("Sie liegen im Passwortspeicher von Windows, nie im Klartext auf der Festplatte", "They are kept in the Windows password store, never as plain text on the disk") } else { t("Sie liegen im Schlüsselbund von Linux, nie im Klartext auf der Festplatte", "They are kept in the Linux keyring, never as plain text on the disk") } } else { t("Sie sind mit deinem eigenen Passwort verschlüsselt", "They are encrypted with your own password") }, None);
            protect(ui, icons::LOCK, t("Nur sichere Verbindungen", "Secure connections only"), t("Server ohne TLS oder mit falschem Zertifikat werden abgelehnt", "Servers without TLS or with a wrong certificate are refused"), None);
            protect(ui, icons::UNDO, t("Löschen mit Netz", "Delete with a safety net"), t("Gelöschtes kommt in den Papierkorb und lässt sich zurückholen. Nichts geht ohne Internet verloren.", "Deleted messages go to the trash and can be brought back. Nothing is lost without internet."), None);
            changed |= protect(ui, icons::REFRESH, t("Nach Updates suchen", "Look for updates"), t("Fragt bei GitHub nach und meldet neue Versionen", "Asks GitHub and tells you about new versions"), Some(&mut n.updates));
            if plain(ui, icons::REFRESH, t("Update-Einstellungen", "Update settings")).clicked() {
                app.updates = true;
            }
        });
    });
    if changed {
        app.engine.send(Cmd::Settings(n));
    }
    ui.add_space(26.0);
    h2(ui, t("Konten und Verbindungen", "Accounts and connections"));
    muted(ui, t("RAVNUX Mail spricht mit deinen Mail-Servern, mit dem DNS und für Updates mit GitHub. Mit OpenPGP fragt es auch den Anbieter des Empfängers nach dem Schlüssel. Es gibt keine Statistik und keine Werbung.", "RAVNUX Mail talks to your mail servers, to the DNS and, for updates, to GitHub. With OpenPGP it also asks the provider of the recipient for the key. There are no statistics and no advertising."));
    ui.add_space(8.0);
    for a in &s.accounts {
        let st = s.status.get(&a.id).cloned().unwrap_or_default();
        rule(ui);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            let w = ui.available_width();
            let cell = |ui: &mut Ui, w: f32, x: &str, y: &str| {
                ui.allocate_ui(vec2(w, 40.0), |ui| {
                    ui.set_width(w);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(line(ui, x, bold(15.0), TEXT, w - 12.0));
                        ui.label(line(ui, y, regular(15.0), MUTED, w - 12.0)).on_hover_text(y);
                    });
                });
            };
            cell(ui, w * 0.27, &a.label, &a.email);
            cell(ui, w * 0.27, &a.host, &format!("Port {}", a.port));
            let (v, q) = match &st.security {
                Some(x) => (x.version.clone(), if x.quantum { t("auch gegen Quantencomputer", "also against quantum computers") } else { t("verschlüsselt", "encrypted") }.to_owned()),
                None => (t("nicht verbunden", "not connected").into(), String::new()),
            };
            cell(ui, w * 0.24, &v, st.error.as_deref().unwrap_or(&q));
            let seen = st.checked.map(util::short_date).unwrap_or_default();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if quiet(ui, icons::TRASH, t("Entfernen", "Remove")).clicked() {
                    app.ask_remove = Some(a.id.clone());
                }
                muted(ui, seen);
            });
        });
        ui.add_space(4.0);
    }
    ui.add_space(20.0);
    ui.horizontal(|ui| {
        use ravnux_mail_core::update::State;
        ui.set_min_height(46.0);
        ui.label(RichText::new(format!("RAVNUX Mail {}", ravnux_mail_core::VERSION)).font(bold(15.0)));
        muted(ui, crate::updates::state(s));
        if matches!(s.update, State::New(_)) {
            if primary(ui, icons::OPEN, t("Herunterladen", "Download"), true).clicked() {
                app.download(ui);
            }
        } else if quiet(ui, icons::REFRESH, "Updates").clicked() {
            app.updates = true;
        }
    });
}

pub fn remove_dialog(app: &mut App, ui: &mut Ui, s: &Snap) {
    let Some(a) = app.ask_remove.as_ref().and_then(|id| s.accounts.iter().find(|a| a.id == *id)) else { return };
    let mut close = false;
    let m = egui::Modal::new(egui::Id::unique("remove")).frame(egui::Frame::new().fill(PANEL).stroke(egui::Stroke::new(1.0, FIELD)).corner_radius(18).inner_margin(26)).show(ui.ctx(), |ui| {
        ui.set_width(480.0);
        ui.label(RichText::new(t("Konto von diesem Rechner entfernen?", "Remove account from this computer?")).font(bold(21.0)));
        ui.add_space(6.0);
        ui.label(&a.email);
        muted(ui, t("Die gespeicherten Mails und das Passwort werden hier gelöscht. Auf dem Server bleibt alles erhalten.", "The stored messages and the password are deleted here. Everything stays on the server."));
        ui.add_space(16.0);
        ui.horizontal(|ui| {
            if primary(ui, icons::TRASH, t("Entfernen", "Remove"), true).clicked() {
                app.engine.send(Cmd::Remove(a.id.clone()));
                close = true;
            }
            if quiet(ui, "", t("Abbrechen", "Cancel")).clicked() {
                close = true;
            }
        });
    });
    if close || m.should_close() {
        app.ask_remove = None;
    }
}
