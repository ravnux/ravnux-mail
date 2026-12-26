//! Writing messages: the letter itself, the check beside it, the drafts and
//! the bar with which a message can be taken back.

use crate::editor::Pen;
use crate::icons;
use crate::theme::*;
use crate::widgets::*;
use crate::{App, Page, Snap};
use eframe::egui::{self, vec2, Label, RichText, Ui};
use ravnux_mail_core::compose::{self, Draft};
use ravnux_mail_core::desk::{Job, State};
use ravnux_mail_core::engine::{self, Key};
use ravnux_mail_core::message::{Entry, View};
use ravnux_mail_core::safety::Risk;
use ravnux_mail_core::sign::Rich;
use ravnux_mail_core::store::{self, Role};
use ravnux_mail_core::{t, util};
use std::collections::HashSet;
use std::time::Instant;

pub struct Letter {
    pub d: Draft,
    /// Time of the last change that is not stored yet.
    dirty: Option<f64>,
    more: bool,
    /// The message that is being answered looked suspicious.
    warn: bool,
    /// The message that is being answered was encrypted.
    secret: bool,
    focus: bool,
    pen: Pen,
}

impl Letter {
    fn new(d: Draft) -> Letter {
        let pen = Pen::new(&d.id, Rich::with(&d.body, d.design.as_ref()), 17.0 / 15.0);
        Letter { d, dirty: None, more: false, warn: false, secret: false, focus: false, pen }
    }

    /// Takes over what stands in the window.
    fn take(&mut self) {
        self.d.body.clone_from(&self.pen.rich.text);
        self.d.design = self.pen.rich.design();
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Reply,
    ReplyAll,
    Forward,
}

/// Number of the signature that belongs below a letter of this account.
fn signature(s: &Snap, account: &str, answer: bool) -> String {
    s.accounts.iter().find(|a| a.id == account).map(|a| if answer { &a.sign_answer } else { &a.sign_new }).filter(|i| s.book.sign(i).is_some()).cloned().unwrap_or_default()
}

fn prefixed(subject: &str, own: &str, known: &[&str]) -> String {
    let low = subject.to_lowercase();
    if known.iter().any(|k| low.starts_with(k)) {
        subject.to_owned()
    } else {
        format!("{own}{subject}")
    }
}

fn person(p: &(String, String)) -> String {
    if p.0.is_empty() {
        p.1.clone()
    } else {
        format!("\"{}\" <{}>", p.0.replace(['"', '<', '>'], ""), p.1)
    }
}

impl App {
    pub fn write(&mut self, s: &Snap) {
        self.write_to(s, Draft::default());
    }

    /// A new letter in which something stands already.
    pub fn write_to(&mut self, s: &Snap, d: Draft) {
        let Some(a) = s.accounts.first() else { return };
        let here = match &self.place {
            crate::Place::Folder(x, _) if s.accounts.iter().any(|a| a.id == *x) => x.clone(),
            _ => a.id.clone(),
        };
        self.leave_letter();
        let sign = signature(s, &here, false);
        self.letter = Some(Letter { focus: true, more: !d.cc.is_empty(), ..Letter::new(Draft { id: store::new_id(), account: here, sign, ..d }) });
        self.page = Page::Compose;
    }

    pub fn answer(&mut self, s: &Snap, k: &Key, e: &Entry, v: &View, kind: Kind) {
        let own: Vec<String> = s.accounts.iter().map(|a| a.email.to_lowercase()).collect();
        let mine = own.contains(&e.from_addr);
        let mut d = Draft { id: store::new_id(), account: k.0.clone(), ..Default::default() };
        let text = v.doc.blocks.iter().filter(|b| b.pic.is_none()).fold(String::new(), |mut a, b| {
            if !a.is_empty() {
                a.push_str(if b.tight { "\n" } else { "\n\n" });
            }
            a + &b.text()
        });
        let text = util::cut(text.trim_end(), 40_000);
        if kind == Kind::Forward {
            d.subject = prefixed(&e.subject, "Fwd: ", &["fwd:", "fw:", "wg:"]);
            d.quote = format!("----- {} -----", t("Weitergeleitete Mail", "Forwarded message"));
            d.body = format!("----- {} -----\n{}: {} <{}>\n{}: {}\n{}: {}\n\n{text}", t("Weitergeleitete Mail", "Forwarded message"), t("Von", "From"), e.name(), e.from_addr, t("Datum", "Date"), util::long_date(e.date), t("Betreff", "Subject"), e.subject);
        } else {
            let to = if mine { v.head.to.clone() } else if v.head.reply_to.is_empty() { vec![(e.from_name.clone(), e.from_addr.clone())] } else { v.head.reply_to.clone() };
            if kind == Kind::ReplyAll {
                let mut cc = v.head.cc.clone();
                if !mine {
                    cc.splice(0..0, v.head.to.iter().cloned());
                }
                cc.retain(|c| !own.contains(&c.1.to_lowercase()) && !to.iter().any(|x| x.1.eq_ignore_ascii_case(&c.1)));
                d.cc = cc.iter().map(person).collect::<Vec<_>>().join(", ");
            }
            d.to = to.iter().map(person).collect::<Vec<_>>().join(", ");
            d.subject = prefixed(&e.subject, "Re: ", &["re:", "aw:", "antw:"]);
            d.in_reply_to = v.head.message_id.clone();
            d.references = v.head.references.clone();
            d.references.push(v.head.message_id.clone());
            // Pictures leave gaps. One empty line is enough.
            let mut lines: Vec<&str> = text.lines().map(str::trim_end).collect();
            lines.dedup_by(|a, b| a.is_empty() && b.is_empty());
            let head = t("Am {} schrieb {}:", "On {}, {} wrote:").replacen("{}", &util::long_date(e.date), 1).replacen("{}", e.name(), 1);
            d.quote.clone_from(&head);
            d.body = if !s.settings.quote { String::new() } else { format!("{head}\n{}", lines.iter().map(|l| if l.is_empty() { ">".to_owned() } else { format!("> {l}") }).collect::<Vec<_>>().join("\n")) };
        }
        d.sign = signature(s, &d.account, true);
        let old = std::mem::take(&mut d.body);
        let mut at = 0;
        d.body = if old.is_empty() {
            old
        } else if s.settings.below && kind != Kind::Forward {
            at = old.chars().count() + 2;
            d.quote.clear();
            format!("{old}\n\n")
        } else {
            format!("\n\n{old}")
        };
        if e.encrypted {
            d.encrypt = Some(true);
        }
        self.leave_letter();
        if kind == Kind::Forward && !v.files.is_empty() {
            self.engine.desk(Job::Save(d.clone()));
            self.engine.desk(Job::AttachData(d.id.clone(), v.files.iter().filter(|f| !f.inside || f.data.len() > 20_000).map(|f| (f.name.clone(), f.data.clone())).collect()));
        }
        let mut l = Letter { more: !d.cc.is_empty(), warn: e.risk > Risk::None, secret: e.encrypted, focus: true, ..Letter::new(d) };
        l.pen.range = (at, at);
        self.letter = Some(l);
        self.page = Page::Compose;
    }

    pub fn reopen(&mut self, d: &Draft) {
        self.leave_letter();
        self.engine.desk(Job::ShowPics(d.pics.iter().map(|p| p.id.clone()).collect()));
        self.letter = Some(Letter { more: !d.cc.is_empty() || !d.bcc.is_empty(), ..Letter::new(d.clone()) });
        self.page = Page::Compose;
    }

    /// Stores the open letter as a draft and closes it.
    pub fn leave_letter(&mut self) {
        if let Some(mut l) = self.letter.take() {
            l.take();
            if l.dirty.is_some() && !l.d.empty() {
                self.engine.desk(Job::Save(l.d));
            }
        }
    }

    fn attach(&mut self, paths: Vec<std::path::PathBuf>) {
        if let Some(l) = &mut self.letter {
            l.dirty = None;
            self.engine.desk(Job::Save(l.d.clone()));
            self.engine.desk(Job::Attach(l.d.id.clone(), paths));
        }
    }

    /// Chooses pictures that stand in the text.
    fn photo(&mut self) {
        let Some(l) = &mut self.letter else { return };
        l.dirty = None;
        self.engine.desk(Job::Save(l.d.clone()));
        let id = l.d.id.clone();
        self.choose(t("Bild in den Text setzen", "Put a picture into the text"), Some(("PNG, JPG, GIF, WebP", &["png", "jpg", "jpeg", "gif", "webp"])), move |p| Job::LetterPics(id, p));
    }

    fn pick(&mut self) {
        let Some(l) = &mut self.letter else { return };
        l.dirty = None;
        self.engine.desk(Job::Save(l.d.clone()));
        let (id, desk) = (l.d.id.clone(), self.engine.desk_sender());
        let title = t("Datei anhängen", "Attach file");
        std::thread::spawn(move || {
            if let Some(p) = rfd::FileDialog::new().set_title(title).pick_files() {
                let _ = desk.send(Job::Attach(id, p));
            }
        });
    }
}

/// People from the stored messages that fit what is being typed.
fn suggestions<'a>(s: &'a Snap, line: &str) -> Vec<(&'a str, &'a str)> {
    let word = line.rsplit([',', ';']).next().unwrap_or_default().trim().to_lowercase();
    if word.chars().count() < 2 || word.contains('>') {
        return Vec::new();
    }
    let mut out: Vec<(&str, &str)> = s.book.contacts.iter().filter(|c| !c.email.is_empty() && c.email != word && (c.email.to_lowercase().contains(&word) || c.name.to_lowercase().contains(&word))).take(4).map(|c| (c.name.as_str(), c.email.as_str())).collect();
    if out.len() == 4 {
        return out;
    }
    for e in s.mails.values().flat_map(|i| i.mails.values()) {
        if e.risk == Risk::None && e.from_addr != word && (e.from_addr.contains(&word) || e.from_name.to_lowercase().contains(&word)) && !out.iter().any(|o| o.1 == e.from_addr) {
            out.push((&e.from_name, &e.from_addr));
            if out.len() == 4 {
                break;
            }
        }
    }
    out
}

fn recipients(ui: &mut Ui, s: &Snap, label: &str, value: &mut String, focus: bool) -> bool {
    let r = field(ui, label, value, false);
    if focus {
        r.request_focus();
    }
    let mut changed = r.changed();
    let key = ui.scope_id().with(label);
    let open = r.has_focus() || ui.memory(|m| m.data.get_temp::<bool>(key).unwrap_or(false));
    let list = if open { suggestions(s, value) } else { Vec::new() };
    let mut over = false;
    if !list.is_empty() {
        ui.horizontal_wrapped(|ui| {
            for (n, a) in list {
                let b = quiet(ui, icons::PERSON, &util::cut(&if n.is_empty() { a.to_owned() } else { format!("{n}  {a}") }, 60));
                over |= b.hovered() || b.has_focus();
                if b.clicked() {
                    let keep = value.rfind([',', ';']).map(|i| i + 1).unwrap_or(0);
                    value.truncate(keep);
                    if keep > 0 {
                        value.push(' ');
                    }
                    value.push_str(&person(&(n.to_owned(), a.to_owned())));
                    value.push_str(", ");
                    changed = true;
                    over = false;
                    r.request_focus();
                    let id = r.id;
                    let end = value.chars().count();
                    let mut st = egui::TextEdit::load_state(ui.ctx(), id).unwrap_or_default();
                    st.cursor.set_char_range(Some(egui::text::CCursorRange::one(egui::text::CCursor::new(end))));
                    st.store(ui.ctx(), id);
                }
            }
        });
        ui.add_space(8.0);
    }
    ui.memory_mut(|m| m.data.insert_temp(key, over));
    changed
}

pub fn show(app: &mut App, ui: &mut Ui, s: &Snap) {
    let Some(mut l) = app.letter.take() else {
        app.page = Page::Mail;
        return;
    };
    let dropped: Vec<_> = ui.input(|i| i.raw.dropped_files.iter().map(|f| f.path().to_path_buf()).filter(|p| p.is_absolute()).collect());
    let files = s.drafts.iter().find(|d| d.id == l.d.id).map(|d| d.files.clone()).unwrap_or_default();
    if !s.accounts.iter().any(|a| a.id == l.d.account) {
        l.d.account = s.accounts.first().map(|a| a.id.clone()).unwrap_or_default();
    }
    let account = s.accounts.iter().find(|a| a.id == l.d.account).cloned();
    let now = ui.input(|i| i.time);
    let mut key = false;
    let (mut send, mut pick, mut photo, mut discard, mut close, mut detach) = (false, false, false, false, false, None);
    // Pictures that were chosen for this letter and are ready by now.
    let placed: Vec<_> = {
        let mut g = engine::lock(&app.engine.shared);
        let all = std::mem::take(&mut g.placed);
        let (own, other) = all.into_iter().partition::<Vec<_>, _>(|p| p.0 == l.d.id);
        g.placed = other;
        own.into_iter().map(|p| p.1).collect()
    };

    let full = ui.available_width();
    let wide = full > 860.0;
    let main = if wide { (full - 330.0).min(820.0) } else { full };
    let left = |ui: &mut Ui| {
        ui.label(RichText::new(if l.d.in_reply_to.is_empty() { t("Neue Mail", "New message") } else { t("Antwort", "Reply") }).font(bold(32.0)));
        ui.add_space(12.0);
        let mut changed = false;
        if s.accounts.len() > 1 {
            muted(ui, t("Von", "From"));
            ui.horizontal_wrapped(|ui| {
                for a in &s.accounts {
                    if ui.add(egui::Button::selectable(a.id == l.d.account, &a.email).min_size(vec2(0.0, 40.0))).clicked() {
                        l.d.sign = signature(s, &a.id, !l.d.quote.is_empty() || !l.d.in_reply_to.is_empty());
                        l.d.account = a.id.clone();
                        changed = true;
                    }
                }
            });
            ui.add_space(8.0);
        }
        if account.as_ref().is_some_and(|a| a.name.is_empty()) {
            changed |= field(ui, t("Dein Name, so sehen ihn die Empfänger", "Your name as recipients see it"), &mut l.d.name, false).changed();
        }
        let first = std::mem::take(&mut l.focus);
        let reply = !l.d.in_reply_to.is_empty();
        changed |= recipients(ui, s, t("An", "To"), &mut l.d.to, first && !reply);
        if l.more {
            changed |= recipients(ui, s, t("Kopie", "Copy"), &mut l.d.cc, false);
            changed |= recipients(ui, s, t("Blindkopie, andere sehen diese Adressen nicht", "Blind copy, others cannot see these addresses"), &mut l.d.bcc, false);
        } else if quiet(ui, icons::ADD, t("Kopie oder Blindkopie", "Copy or blind copy")).clicked() {
            l.more = true;
        }
        changed |= field(ui, t("Betreff", "Subject"), &mut l.d.subject, false).changed();
        let lock = Lock::new(s, &l.d, account.as_ref());
        if s.settings.pgp {
            if lock.own {
                // Wait until the address has been typed to the end.
                let id = egui::Id::unique("find-keys");
                let open: Vec<String> = lock.missing.iter().filter(|a| !s.asked.contains_key(*a) && ravnux_mail_core::discover::complete(a)).cloned().collect();
                let now = ui.input(|i| i.time);
                let (old, since) = ui.memory(|m| m.data.get_temp::<(Vec<String>, f64)>(id)).unwrap_or_default();
                if old != open {
                    ui.memory_mut(|m| m.data.insert_temp(id, (open.clone(), now)));
                }
                if !open.is_empty() {
                    if old == open && now - since > 1.5 {
                        app.engine.desk(Job::FindKeys(open));
                    }
                    ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
                }
            }
            changed |= lock.show(ui, &mut l.d, &mut key);
            let busy: Vec<&str> = lock.missing.iter().filter(|a| s.asked.get(*a) == Some(&true)).map(String::as_str).collect();
            if !busy.is_empty() {
                muted(ui, format!("{} {}", t("Suche den Schlüssel von", "Looking for the key of"), busy.join(", ")));
            }
        }
        if first && reply {
            // Start above or below the quoted text.
            l.pen.focus = 3;
        }
        for f in placed {
            let w = engine::lock(&app.engine.shared).pics.get(&f.id).map_or(300, |p| p.w as u32);
            l.pen.picture(&f.id, w);
            l.d.pics.push(f);
            changed = true;
        }
        if crate::editor::letter(app, ui, &mut l.pen, &mut photo) || changed {
            l.take();
            changed = true;
        }
        if changed {
            l.dirty = Some(now);
        }
        ui.add_space(8.0);
        for f in &files {
            egui::Frame::new().fill(EMPTY).inner_margin(egui::Margin::symmetric(14, 6)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    symbol(ui, icons::FILE, 22.0, MUTED);
                    let note = if f.cleaned { format!("{}, {}", util::size(f.size), t("Ort und Aufnahmedaten entfernt", "place and camera data removed")) } else { util::size(f.size) };
                    let w = ui.available_width() - 150.0;
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 1.0;
                        ui.label(line(ui, &f.name, bold(15.0), TEXT, w));
                        ui.label(line(ui, &note, regular(14.0), MUTED, w));
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if quiet(ui, icons::TRASH, t("Entfernen", "Remove")).clicked() {
                            detach = Some(f.id.clone());
                        }
                    });
                });
            });
            ui.add_space(4.0);
        }
        ui.add_space(8.0);
        ui.horizontal_wrapped(|ui| {
            let ok = l.d.recipients().is_ok_and(|r| !r.is_empty()) && !(s.settings.pgp && Lock::new(s, &l.d, account.as_ref()).stops());
            send = primary(ui, icons::SENT, t("Senden", "Send"), ok).clicked() || (ok && ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter)));
            pick = plain(ui, icons::CLIP, t("Datei anhängen", "Attach file")).clicked();
            if let Some(x) = crate::book::pick(ui, s) {
                if l.d.subject.trim().is_empty() {
                    l.d.subject = x.subject;
                }
                // In the place where the cursor stands.
                l.pen.put(&x.text);
                l.take();
                l.dirty = Some(now);
            }
            if s.settings.pgp && account.as_ref().is_some_and(|a| s.keys.mine(&a.email).is_some()) {
                key |= quiet(ui, icons::KEY, t("Meinen Schlüssel anhängen", "Attach my key")).clicked();
            }
            close = quiet(ui, icons::DRAFT, t("Als Entwurf schließen", "Close as draft")).clicked();
            discard = quiet(ui, icons::TRASH, t("Verwerfen", "Discard")).clicked();
        });
        for x in [&l.d.to, &l.d.cc, &l.d.bcc] {
            // Complaints while an address is still being typed would only annoy.
            if let Err(e) = compose::addresses(x) {
                if x.trim_end().ends_with([',', ';']) || !ui.memory(|m| m.focused().is_some()) {
                    ui.label(RichText::new(e).color(ACCENT_TEXT));
                }
            }
        }
        ui.add_space(10.0);
        if !s.book.signs.is_empty() {
            egui::Frame::new().fill(PANEL).corner_radius(12).inner_margin(egui::Margin { left: 16, right: 10, top: 6, bottom: 10 }).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    muted(ui, t("Signatur", "Signature"));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let mut all = vec![(String::new(), t("Keine", "None").to_owned())];
                        all.extend(s.book.signs.iter().map(|x| (x.id.clone(), x.name.clone())));
                        if crate::book::select(ui, "", &all, &mut l.d.sign, 220.0) {
                            l.dirty = Some(now);
                        }
                    });
                });
                if let Some(x) = s.book.sign(&l.d.sign) {
                    ui.add_space(4.0);
                    crate::editor::show(app, ui, x);
                    for f in &x.files {
                        ui.horizontal(|ui| {
                            symbol(ui, icons::CLIP, 16.0, MUTED);
                            muted(ui, format!("{}, {}", f.name, util::size(f.size)));
                        });
                    }
                }
            });
            ui.add_space(8.0);
        }
    };
    if wide {
        let top = ui.cursor().min;
        let area = |x: f32, w: f32| egui::UiBuilder::new().max_rect(egui::Rect::from_min_size(top + vec2(x, 0.0), vec2(w, f32::INFINITY)));
        ui.scope_builder(area(0.0, main), left);
        ui.scope_builder(area(main + 34.0, 270.0), |ui| check(ui, s, &l, &files, account.as_ref()));
    } else {
        ui.scope(left);
        ui.add_space(24.0);
        check(ui, s, &l, &files, account.as_ref());
    }

    // Changes are stored after a short pause, so nothing gets lost.
    if l.dirty.is_some_and(|d| now - d > 2.0) {
        l.dirty = None;
        if !l.d.empty() {
            app.engine.desk(Job::Save(l.d.clone()));
        }
    } else if l.dirty.is_some() {
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(2100));
    }
    if let Some(f) = detach {
        app.engine.desk(Job::Detach(l.d.id.clone(), f));
    }
    if key {
        if let Some(a) = &account {
            match s.keys.mine(&a.email).map(|o| o.public()) {
                Some(Ok(k)) => {
                    app.engine.desk(Job::Save(l.d.clone()));
                    app.engine.desk(Job::AttachData(l.d.id.clone(), vec![("OpenPGP-public-key.asc".into(), k.into_bytes())]));
                }
                Some(Err(e)) => app.say(ui, e),
                None => app.engine.desk(Job::NewKey(if a.name.is_empty() { l.d.name.clone() } else { a.name.clone() }, a.email.clone())),
            }
        }
    }
    if send {
        if s.settings.pgp {
            // From now on this is fixed. Should a key disappear, the message stays.
            l.d.encrypt = Some(Lock::new(s, &l.d, account.as_ref()).on);
        }
        if !l.d.name.trim().is_empty() {
            app.engine.send(ravnux_mail_core::engine::Cmd::Name(l.d.account.clone(), l.d.name.clone()));
        }
        l.take();
        let id = l.d.id.clone();
        app.engine.desk(Job::Save(l.d));
        app.engine.desk(Job::Send(id));
        app.page = Page::Mail;
    } else if discard {
        app.engine.desk(Job::Discard(l.d.id));
        app.page = Page::Mail;
        app.say(ui, t("Verworfen", "Discarded").into());
    } else {
        app.letter = Some(l);
        if close {
            if let Some(l) = &mut app.letter {
                l.dirty = Some(now);
            }
            app.leave_letter();
            app.page = Page::Mail;
        } else if pick {
            app.pick();
        } else if photo {
            app.photo();
        } else if !dropped.is_empty() {
            app.attach(dropped);
        }
    }
}

/// Whether this letter gets encrypted, and what stands in the way.
struct Lock {
    on: bool,
    own: bool,
    from: String,
    missing: Vec<String>,
    blind: bool,
}

impl Lock {
    fn new(s: &Snap, d: &Draft, account: Option<&store::Account>) -> Lock {
        let from = account.map(|a| a.email.clone()).unwrap_or_default();
        let to = d.recipients().unwrap_or_default();
        let own = s.keys.mine(&from).is_some();
        let missing: Vec<String> = to.iter().filter(|r| !s.keys.knows(&r.1)).map(|r| r.1.clone()).collect();
        let blind = !d.bcc.trim().is_empty();
        // Without a decision, encryption is used as soon as it is possible.
        let on = s.settings.pgp && d.encrypt.unwrap_or(own && !blind && missing.is_empty() && !to.is_empty());
        Lock { on, own, from, missing, blind }
    }

    fn stops(&self) -> bool {
        self.on && (!self.own || self.blind || !self.missing.is_empty())
    }

    fn show(&self, ui: &mut Ui, d: &mut Draft, key: &mut bool) -> bool {
        let mut on = self.on;
        let mut changed = false;
        ui.horizontal(|ui| {
            changed = switch(ui, t("Ende zu Ende verschlüsseln", "Encrypt end to end"), &mut on);
            symbol(ui, icons::LOCK, 20.0, if on { ACCENT_TEXT } else { MUTED });
            ui.label(RichText::new(t("Ende zu Ende verschlüsseln", "Encrypt end to end")).font(bold(15.0)));
        });
        if changed {
            d.encrypt = Some(on);
        }
        if self.on {
            let mut say = |text: String| ui.add(Label::new(RichText::new(text).color(ACCENT_TEXT)).wrap());
            if self.blind {
                say(ravnux_mail_core::desk::blind().into());
            }
            if !self.missing.is_empty() {
                say(format!("{} {}. {}", t("Es fehlt der Schlüssel von", "Missing key of"), self.missing.join(", "), t("Bitte um den öffentlichen Schlüssel oder schalte die Verschlüsselung aus.", "Ask for the public key or switch encryption off.")));
            }
            if !self.own {
                say(format!("{} {}", t("Noch kein eigener Schlüssel für", "No key of your own yet for"), self.from));
                *key |= plain(ui, icons::KEY, t("Schlüssel erstellen", "Create key")).clicked();
            }
        } else if !self.missing.is_empty() && self.own {
            muted(ui, format!("{} {}", t("Es fehlt der Schlüssel von", "Missing key of"), self.missing.join(", ")));
        }
        ui.add_space(8.0);
        changed
    }
}

/// Everything worth a second look, beside the letter.
fn check(ui: &mut Ui, s: &Snap, l: &Letter, files: &[compose::Attached], account: Option<&store::Account>) {
    ui.add_space(6.0);
    h2(ui, t("Vor dem Senden geprüft", "Checked before sending"));
    let sent: HashSet<&str> = s.accounts.iter().flat_map(|a| s.folders.get(&a.id).into_iter().flatten().filter(|f| f.role == Role::Sent).filter_map(|f| s.mails.get(&(a.id.clone(), f.dir.clone())))).flat_map(|i| i.mails.values()).flat_map(|e| e.to.split(", ")).collect();
    let from: HashSet<&str> = s.mails.values().flat_map(|i| i.mails.values()).filter(|e| e.risk == Risk::None).map(|e| e.from_addr.as_str()).collect();
    let seen = |a: &str| sent.iter().any(|x| x.eq_ignore_ascii_case(a)) || from.contains(a.to_lowercase().as_str());
    let mut d = l.d.clone();
    d.files = files.to_vec();
    let mut list: Vec<(bool, String)> = Vec::new();
    if l.warn {
        list.push((true, t("Die Mail, auf die du antwortest, war auffällig. Schick keine Passwörter oder Kontodaten.", "The message you are answering looked unusual. Do not send passwords or bank details.").into()));
    }
    let sealed = Lock::new(s, &d, account).on;
    if l.secret && !sealed {
        list.push((true, t("Die ursprüngliche Mail war verschlüsselt. Deine Mail geht so lesbar hinaus.", "The original message was encrypted. Yours would go out readable.").into()));
    }
    if d.recipients().is_ok_and(|r| !r.is_empty()) {
        list.extend(compose::slips(&d, seen).into_iter().map(|x| (x.serious(), x.text())));
    }
    for (bad, text) in &list {
        ui.horizontal_top(|ui| {
            symbol(ui, if *bad { icons::WARN } else { icons::PERSON }, 20.0, if *bad { ACCENT_TEXT } else { MUTED });
            ui.add(Label::new(RichText::new(text).color(if *bad { ACCENT_TEXT } else { MUTED })).wrap());
        });
        ui.add_space(4.0);
    }
    if list.iter().all(|x| !x.0) && !d.to.trim().is_empty() {
        ui.horizontal_top(|ui| {
            symbol(ui, icons::SHIELD, 20.0, MUTED);
            ui.add(Label::new(RichText::new(t("Nichts Auffälliges", "Nothing unusual")).color(MUTED)).wrap());
        });
    }
    ui.add_space(14.0);
    rule(ui);
    ui.add_space(10.0);
    let to = account.and_then(ravnux_mail_core::desk::sender_of).map(|x| x.0).unwrap_or_default();
    for (icon, text) in [
        (icons::LOCK, if sealed { t("Ende zu Ende verschlüsselt. Nur du und die Empfänger können Text, Betreff und Anhänge lesen. Adressen und Zeit bleiben sichtbar.", "Encrypted end to end. Only you and the recipients can read text, subject and attachments. Addresses and time stay visible.").to_owned() } else { t("Verschlüsselt bis zu {}. Die beteiligten Anbieter könnten den Inhalt lesen.", "Encrypted on the way to {}. The providers involved could read the content.").replace("{}", &to) }),
        (icons::REFRESH, t("Nach dem Senden hast du {} Sekunden Zeit, die Mail zurückzuholen.", "After sending you have {} seconds to take the message back.").replace("{}", &s.settings.wait.to_string())),
        (icons::HIDDEN, t("Die Mail verrät weder dein Programm noch den Namen deines Rechners.", "The message reveals neither your program nor the name of your computer.").into()),
    ] {
        ui.horizontal_top(|ui| {
            symbol(ui, icon, 20.0, MUTED);
            ui.add(Label::new(RichText::new(text).color(MUTED)).wrap());
        });
        ui.add_space(4.0);
    }
}

pub fn drafts(app: &mut App, ui: &mut Ui, s: &Snap) {
    title(ui, t("Entwürfe", "Drafts"), t("Sie liegen verschlüsselt nur auf diesem Rechner", "They are stored encrypted, only on this computer"));
    let mut list: Vec<&Draft> = s.drafts.iter().filter(|d| !s.outbox.iter().any(|o| o.0 == d.id && !matches!(o.1, State::Failed(_)))).collect();
    list.sort_by_key(|d| std::cmp::Reverse(d.updated));
    if list.is_empty() {
        muted(ui, t("Hier ist nichts.", "There is nothing here."));
    }
    for d in list {
        rule(ui);
        ui.add_space(4.0);
        ui.horizontal(|ui| {
            symbol(ui, icons::DRAFT, 22.0, MUTED);
            let w = ui.available_width() - 330.0;
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                ui.label(line(ui, if d.subject.trim().is_empty() { t("(ohne Betreff)", "(no subject)") } else { &d.subject }, bold(15.0), TEXT, w));
                ui.label(line(ui, if d.to.trim().is_empty() { t("noch kein Empfänger", "no recipient yet") } else { &d.to }, regular(15.0), MUTED, w));
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if quiet(ui, icons::TRASH, t("Verwerfen", "Discard")).clicked() {
                    app.engine.desk(Job::Discard(d.id.clone()));
                }
                if plain(ui, icons::DRAFT, t("Weiterschreiben", "Continue writing")).clicked() {
                    app.reopen(d);
                }
                muted(ui, util::short_date(d.updated));
            });
        });
        ui.add_space(4.0);
    }
}

/// Bar at the bottom while messages are on their way.
pub fn outbox(app: &mut App, ui: &mut Ui, s: &Snap) {
    if s.outbox.is_empty() {
        return;
    }
    egui::Area::new(egui::Id::unique("outbox")).anchor(egui::Align2::CENTER_BOTTOM, vec2(0.0, -20.0)).show(ui.ctx(), |ui| {
        for (id, state) in &s.outbox {
            float(ui, |ui| {
                let d = s.drafts.iter().find(|d| d.id == *id);
                let name = util::cut(d.map(|d| d.subject.trim()).filter(|x| !x.is_empty()).unwrap_or(t("(ohne Betreff)", "(no subject)")), 40);
                ui.horizontal(|ui| match state {
                    State::Waiting(at) => {
                        let left = at.saturating_duration_since(Instant::now()).as_secs_f32();
                        symbol(ui, icons::SENT, 20.0, ACCENT_TEXT);
                        ui.label(RichText::new(t("„{}“ wird in {} s gesendet", "“{}” will be sent in {} s").replacen("{}", &name, 1).replacen("{}", &format!("{:.0}", left.ceil()), 1)));
                        if primary(ui, icons::REFRESH, t("Zurückholen", "Take back"), true).clicked() {
                            app.engine.desk(Job::TakeBack(id.clone()));
                            if let Some(d) = d {
                                app.reopen(d);
                            }
                        }
                        ui.ctx().request_repaint_after(std::time::Duration::from_millis(200));
                    }
                    State::Sending => {
                        ui.spinner();
                        ui.label(t("„{}“ wird gesendet …", "Sending “{}” …").replace("{}", &name));
                    }
                    State::Failed(e) => {
                        symbol(ui, icons::WARN, 20.0, ACCENT_TEXT);
                        ui.vertical(|ui| {
                            ui.set_max_width(520.0);
                            ui.label(RichText::new(t("„{}“ wurde nicht gesendet", "“{}” was not sent").replace("{}", &name)).font(bold(15.0)));
                            ui.add(Label::new(RichText::new(e).color(ACCENT_TEXT)).wrap());
                        });
                        if plain(ui, icons::DRAFT, t("Öffnen", "Open")).clicked() {
                            app.engine.desk(Job::TakeBack(id.clone()));
                            if let Some(d) = d {
                                app.reopen(d);
                            }
                        }
                    }
                });
            });
            ui.add_space(6.0);
        }
    });
}
