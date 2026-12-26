//! The list of messages, what can be done with them, and the quick search.

use crate::icons;
use crate::theme::*;
use crate::widgets::*;
use crate::{folder, folder_icon, risk_name, App, Page, Place, Snap};
use eframe::egui::{self, pos2, vec2, Align2, Key as Press, RichText, Sense, Ui};
use ravnux_mail_core::engine::{Cmd, Key, Status};
use ravnux_mail_core::message::Entry;
use ravnux_mail_core::moves::{What, UNDO};
use ravnux_mail_core::safety::Risk;
use ravnux_mail_core::store::{Mark, Role};
use ravnux_mail_core::{t, util};
use std::collections::{HashMap, HashSet};

/// One line of the list: a message, or the newest one of a conversation.
pub struct Item<'a> {
    pub key: Key,
    pub e: &'a Entry,
    /// All messages of the conversation that lie in this list.
    pub all: Vec<Key>,
    pub unread: bool,
    pub star: bool,
}

#[derive(Clone, PartialEq)]
pub enum Act {
    Seen(bool),
    Star(bool),
    Trash,
    Archive,
    Junk,
    Inbox,
    /// To a folder of the same account.
    To(String),
    /// Keep the sender in the contacts, or never hear from them again.
    Contact,
    Block,
}

/// A question or a chance to change one's mind.
pub struct Undo {
    ids: Vec<String>,
    text: String,
    until: f64,
}

pub fn entry<'a>(s: &'a Snap, k: &Key) -> Option<&'a Entry> {
    s.mails.get(&(k.0.clone(), k.1.clone()))?.mails.get(&k.2)
}

fn role(s: &Snap, k: &Key) -> Role {
    s.folders.get(&k.0).and_then(|l| l.iter().find(|f| f.dir == k.1)).map(|f| f.role).unwrap_or(Role::Other)
}

fn target(s: &Snap, account: &str, r: Role) -> Option<String> {
    s.folders.get(account)?.iter().find(|f| f.role == r).map(|f| f.dir.clone())
}

/// The messages of a place, newest first.
pub fn select<'a>(s: &'a Snap, place: &Place, search: &str) -> Vec<(Key, &'a Entry)> {
    let q = search.trim().to_lowercase();
    let mut v: Vec<(Key, &Entry)> = Vec::new();
    for ((a, d), i) in &s.mails {
        let here = match place {
            Place::Folder(x, y) => a == x && d == y,
            Place::Starred => true,
            _ => s.folders.get(a).is_some_and(|l| l.iter().any(|f| f.dir == *d && f.role == Role::Inbox)),
        };
        if !here {
            continue;
        }
        v.extend(i.mails.iter().filter(|(_, e)| !e.gone && match place {
            Place::Unread => !e.seen,
            Place::Suspicious => e.level() > Risk::None,
            Place::Starred => e.star,
            _ => true,
        } && (q.is_empty() || e.matches(&q))).map(|(u, e)| ((a.clone(), d.clone(), *u), e)));
    }
    v.sort_by(|a, b| b.1.date.cmp(&a.1.date).then(b.0.cmp(&a.0)));
    v
}

/// Puts messages together that name each other.
pub fn group<'a>(mails: Vec<(Key, &'a Entry)>, on: bool) -> Vec<Item<'a>> {
    fn root(up: &mut [usize], mut i: usize) -> usize {
        while up[i] != i {
            up[i] = up[up[i]];
            i = up[i];
        }
        i
    }
    let mut up: Vec<usize> = (0..mails.len()).collect();
    if on {
        let mut by: HashMap<(&str, &str), usize> = HashMap::new();
        for (i, (k, e)) in mails.iter().enumerate() {
            for id in std::iter::once(&e.id).chain(&e.refs).filter(|x| !x.is_empty()) {
                let j = *by.entry((k.0.as_str(), id.as_str())).or_insert(i);
                let (a, b) = (root(&mut up, i), root(&mut up, j));
                up[a.max(b)] = a.min(b);
            }
        }
    }
    let mut out: Vec<Item<'a>> = Vec::new();
    let mut at: HashMap<usize, usize> = HashMap::new();
    for (i, (k, e)) in mails.into_iter().enumerate() {
        let r = root(&mut up, i);
        match at.get(&r) {
            Some(n) => {
                let x = &mut out[*n];
                x.all.push(k);
                x.unread |= !e.seen;
                x.star |= e.star;
            }
            None => {
                at.insert(r, out.len());
                out.push(Item { all: vec![k.clone()], key: k, e, unread: !e.seen, star: e.star });
            }
        }
    }
    out
}

/// The whole conversation of a message, own answers included, oldest first.
pub fn conversation<'a>(s: &'a Snap, k: &Key, e: &'a Entry) -> Vec<(Key, &'a Entry)> {
    let mut ids: HashSet<&str> = std::iter::once(&e.id).chain(&e.refs).map(String::as_str).filter(|x| !x.is_empty()).collect();
    let all: Vec<(Key, &Entry)> = s.mails.iter().filter(|(p, _)| p.0 == k.0).flat_map(|(p, i)| i.mails.iter().filter(|(_, e)| !e.gone).map(move |(u, e)| ((p.0.clone(), p.1.clone(), *u), e))).collect();
    let mut hit = vec![false; all.len()];
    for _ in 0..6 {
        let n = ids.len();
        for (h, (_, x)) in hit.iter_mut().zip(&all) {
            if !*h && !x.id.is_empty() && (ids.contains(x.id.as_str()) || x.refs.iter().any(|r| ids.contains(r.as_str()))) {
                *h = true;
                ids.insert(&x.id);
                ids.extend(x.refs.iter().map(String::as_str));
            }
        }
        if ids.len() == n {
            break;
        }
    }
    let mut out: Vec<(Key, &Entry)> = Vec::new();
    // The opened copy goes first, so that it wins against copies elsewhere.
    for (_, (x, y)) in hit.into_iter().zip(all).filter(|h| h.0 || h.1 .0 == *k) {
        match out.iter_mut().find(|o| !y.id.is_empty() && o.1.id == y.id) {
            Some(o) if x == *k => *o = (x, y),
            Some(_) => {}
            None => out.push((x, y)),
        }
    }
    out.sort_by(|a, b| a.1.date.cmp(&b.1.date).then(a.0.cmp(&b.0)));
    out
}

impl App {
    pub fn open(&mut self, s: &Snap, k: Key, now: f64) {
        self.ask_file = None;
        self.inside = false;
        self.read_at = None;
        if entry(s, &k).is_some_and(|e| !e.seen) {
            match s.settings.mark {
                Mark::Now => {
                    self.engine.act(std::slice::from_ref(&k), What::Seen(true));
                }
                Mark::Later => self.read_at = Some((k.clone(), now + 3.0)),
                Mark::Never => {}
            }
        }
        self.engine.send(Cmd::Read(k));
    }

    /// What the buttons and keys act on.
    pub fn chosen(&self, s: &Snap) -> Vec<Key> {
        if self.marked.is_empty() {
            s.open.iter().map(|o| o.0.clone()).filter(|k| entry(s, k).is_some_and(|e| !e.gone)).collect()
        } else {
            self.marked.iter().cloned().collect()
        }
    }

    pub fn act(&mut self, ui: &Ui, s: &Snap, keys: Vec<Key>, a: Act) {
        if keys.is_empty() {
            return;
        }
        let now = ui.input(|i| i.time);
        let goal = match &a {
            Act::Seen(v) => {
                self.read_at = None;
                self.engine.act(&keys, What::Seen(*v));
                return;
            }
            Act::Star(v) => {
                self.engine.act(&keys, What::Star(*v));
                return;
            }
            Act::Contact | Act::Block => {
                let Some(e) = keys.first().and_then(|k| entry(s, k)) else { return };
                let (name, from) = (e.from_name.clone(), e.from_addr.clone());
                if a == Act::Contact {
                    self.add_contact(ui, &name, &from);
                    return;
                }
                self.block(&from);
                let note = t("Gesperrt: {}", "Blocked: {}").replace("{}", &from);
                self.undo = None;
                self.act(ui, s, keys, Act::Junk);
                match &mut self.undo {
                    Some(u) => u.text = format!("{note}  ·  {}", u.text),
                    None => self.say(ui, note),
                }
                return;
            }
            Act::Trash => Role::Trash,
            Act::Archive => Role::Archive,
            Act::Junk => Role::Junk,
            Act::Inbox => Role::Inbox,
            Act::To(_) => Role::Other,
        };
        // In the trash, deleting is final. That needs a clear yes.
        // So it is where the server has no trash.
        if a == Act::Trash && keys.iter().all(|k| role(s, k) == Role::Trash || target(s, &k.0, Role::Trash).is_none()) {
            self.ask_erase = Some(keys);
            return;
        }
        let mut by: HashMap<String, Vec<Key>> = HashMap::new();
        for k in keys {
            by.entry(k.0.clone()).or_default().push(k);
        }
        let (mut ids, mut n, mut missing) = (Vec::new(), 0, false);
        let mut name = String::new();
        let mut left = Vec::new();
        for (account, l) in by {
            let dir = match &a {
                Act::To(d) => Some(d.clone()),
                _ => target(s, &account, goal),
            };
            let Some(d) = dir else {
                missing = true;
                continue;
            };
            if let Some(f) = s.folders.get(&account).and_then(|x| x.iter().find(|f| f.dir == d)) {
                name = folder(f);
            }
            n += l.len();
            ids.extend(self.engine.act(&l, What::Move(d)));
            left.extend(l);
        }
        if missing {
            self.say(ui, t("Dieses Konto hat keinen passenden Ordner.", "This account has no such folder.").into());
        }
        if ids.is_empty() {
            return;
        }
        let text = if n == 1 { t("Mail verschoben nach: {}", "Message moved to: {}").replace("{}", &name) } else { t("{} Mails verschoben nach: {}", "{} messages moved to: {}").replacen("{}", &n.to_string(), 1).replacen("{}", &name, 1) };
        self.undo = Some(Undo { ids, text, until: now + UNDO as f64 - 0.5 });
        self.marked.clear();
        self.leave(s, &left, now);
    }

    pub fn can_strip(&self, s: &Snap, k: &Key) -> bool {
        !matches!(role(s, k), Role::Trash)
    }

    /// Takes a file out of a message. No question, but a way back.
    pub fn strip(&mut self, ui: &Ui, s: &Snap, k: &Key, i: usize, name: &str) {
        let Some(trash) = target(s, &k.0, Role::Trash) else {
            self.say(ui, t("Dieses Konto hat keinen Papierkorb.", "This account has no trash.").into());
            return;
        };
        match self.engine.strip(k, i, &trash) {
            Some(id) => {
                self.toast = None;
                self.undo = Some(Undo { ids: vec![id], text: t("Datei gelöscht: {}", "File deleted: {}").replace("{}", &util::cut(name, 40)), until: ui.input(|i| i.time) + UNDO as f64 - 0.5 });
            }
            None => self.say(ui, t("Gerade wird schon etwas geändert. Versuche es gleich noch einmal.", "Something is being changed right now. Try again in a moment.").into()),
        }
    }

    /// Opens the next message when the open one leaves the list.
    fn leave(&mut self, s: &Snap, keys: &[Key], now: f64) {
        let Some((k, _)) = &s.open else { return };
        if !keys.contains(k) {
            return;
        }
        let i = self.order.iter().position(|o| o == k).unwrap_or(0);
        let next = self.order.iter().skip(i).chain(self.order.iter().take(i).rev()).find(|o| !keys.contains(o)).cloned();
        match next {
            Some(n) => self.open(s, n, now),
            None => ravnux_mail_core::engine::lock(&self.engine.shared).open = None,
        }
    }

    pub fn undo_bar(&mut self, ui: &mut Ui, s: &Snap) {
        let now = ui.input(|i| i.time);
        if self.undo.as_ref().is_some_and(|u| u.until < now) {
            self.undo = None;
        }
        let Some(u) = &self.undo else { return };
        let mut back = ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Press::Z)) && !ui.ctx().egui_wants_keyboard_input();
        egui::Area::new(egui::Id::unique("undo")).anchor(Align2::CENTER_BOTTOM, vec2(0.0, if s.outbox.is_empty() { -22.0 } else { -96.0 })).show(ui.ctx(), |ui| {
            float(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.set_min_height(40.0);
                    ui.label(&u.text);
                    ui.add_space(6.0);
                    back |= primary(ui, icons::UNDO, t("Rückgängig", "Undo"), true).clicked();
                });
                let left = ((u.until - now) / (UNDO as f64)).clamp(0.0, 1.0) as f32;
                let r = ui.min_rect();
                ui.painter().hline(r.left()..=r.left() + r.width() * left, r.bottom() + 6.0, egui::Stroke::new(2.0, ACCENT));
            });
        });
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(60));
        if back {
            let ids = std::mem::take(&mut self.undo).map(|u| u.ids).unwrap_or_default();
            if !self.engine.undo(&ids) {
                self.say(ui, t("Dafür war es schon zu spät. Du findest die Mail im Zielordner.", "It was too late for that. You find the message in the target folder.").into());
            }
        }
    }

    pub fn erase_dialog(&mut self, ui: &mut Ui, s: &Snap) {
        let Some(keys) = self.ask_erase.clone() else { return };
        let mut close = false;
        close |= crate::pgp::modal(ui, "erase", |ui| {
            ui.label(RichText::new(if keys.len() == 1 { t("Diese Mail endgültig löschen?", "Delete this message for good?").to_owned() } else { t("{} Mails endgültig löschen?", "Delete {} messages for good?").replace("{}", &keys.len().to_string()) }).font(bold(21.0)));
            ui.add_space(6.0);
            if keys.iter().any(|k| target(s, &k.0, Role::Trash).is_none()) {
                muted(ui, t("Dieses Konto hat keinen Papierkorb.", "This account has no trash."));
            }
            muted(ui, t("Sie verschwindet auch vom Server und lässt sich nicht zurückholen.", "It also disappears from the server and cannot be brought back."));
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                if primary(ui, icons::TRASH, t("Endgültig löschen", "Delete for good"), true).clicked() {
                    self.engine.act(&keys, What::Erase);
                    self.marked.clear();
                    let now = ui.input(|i| i.time);
                    self.leave(s, &keys, now);
                    close = true;
                }
                close |= quiet(ui, "", t("Abbrechen", "Cancel")).clicked();
            });
        });
        if close {
            self.ask_erase = None;
        }
    }

    /// Keys for the open or the chosen messages.
    pub fn keys(&mut self, ui: &mut Ui, s: &Snap) {
        if ui.ctx().egui_wants_keyboard_input() || self.link.is_some() || self.ask_erase.is_some() || self.palette.is_some() || self.viewer.is_some() || self.editor.is_some() {
            return;
        }
        let k = self.chosen(s);
        let Some(first) = k.first().and_then(|k| entry(s, k)) else { return };
        let none = egui::Modifiers::NONE;
        let hit = |ui: &Ui, p| ui.input_mut(|i| i.consume_key(none, p));
        if hit(ui, Press::Delete) || hit(ui, Press::Backspace) {
            self.act(ui, s, k, Act::Trash);
        } else if hit(ui, Press::M) {
            self.act(ui, s, k, Act::Seen(!first.seen));
        } else if hit(ui, Press::S) {
            self.act(ui, s, k, Act::Star(!first.star));
        } else if hit(ui, Press::E) {
            self.act(ui, s, k, Act::Archive);
        }
    }

    pub fn list(&mut self, ui: &mut Ui, s: &Snap, items: &[Item<'_>]) {
        let name = match &self.place {
            Place::Inbox => t("Posteingang", "Inbox").to_owned(),
            Place::Unread => t("Ungelesen", "Unread").into(),
            Place::Suspicious => t("Verdächtig", "Suspicious").into(),
            Place::Starred => t("Markiert", "Starred").into(),
            Place::Folder(a, d) => s.folders.get(a).and_then(|l| l.iter().find(|f| f.dir == *d)).map(folder).unwrap_or_default(),
        };
        self.marked.retain(|k| entry(s, k).is_some_and(|e| !e.gone));
        self.order = items.iter().map(|i| i.key.clone()).collect();
        let now = ui.input(|i| i.time);
        egui::Frame::new().inner_margin(egui::Margin { left: 20, right: 16, top: 16, bottom: 8 }).show(ui, |ui| {
            self.search_field(ui);
            ui.add_space(10.0);
            if self.marked.is_empty() {
                ui.horizontal(|ui| {
                    ui.set_min_height(40.0);
                    let n = items.iter().flat_map(|m| &m.all).filter(|k| entry(s, k).is_some_and(|e| !e.seen)).count();
                    ui.label(line(ui, &name, bold(22.0), TEXT, ui.available_width() - 60.0));
                    if n > 0 {
                        ui.label(RichText::new(n.to_string()).font(bold(15.0)).color(ACCENT_TEXT)).on_hover_text(t("ungelesen", "unread"));
                    }
                });
            } else {
                let l = self.chosen(s);
                let mut act = None;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    ui.set_min_height(40.0);
                    ui.label(RichText::new(t("{} gewählt", "{} chosen").replace("{}", &l.len().to_string())).font(bold(15.0)));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if tool(ui, icons::CLOSE, t("Auswahl aufheben", "Clear choice"), false).clicked() {
                            self.marked.clear();
                        }
                        act = self.tools(ui, s, &l, false);
                    });
                });
                if let Some(a) = act {
                    self.act(ui, s, l, a);
                }
            }
            for a in &s.accounts {
                if let Some(Status { error: Some(e), busy: false, .. }) = s.status.get(&a.id) {
                    ui.add(egui::Label::new(RichText::new(format!("{}: {e}", a.label)).color(ACCENT_TEXT)).wrap());
                }
            }
        });
        let current = s.open.as_ref().map(|o| &o.0);
        let at = items.iter().position(|m| current.is_some_and(|c| m.all.contains(c)));
        let free = !ui.ctx().egui_wants_keyboard_input() && self.link.is_none() && self.palette.is_none() && self.viewer.is_none();
        if !items.is_empty() && free {
            let (down, up) = ui.input(|i| (i.key_pressed(Press::ArrowDown) || i.key_pressed(Press::J), i.key_pressed(Press::ArrowUp) || i.key_pressed(Press::K) && i.modifiers.is_none()));
            let next = match at {
                Some(i) if down => Some((i + 1).min(items.len() - 1)),
                Some(i) if up => Some(i.saturating_sub(1)),
                None if down => Some(0),
                _ => None,
            };
            if let Some(n) = next.filter(|n| Some(*n) != at) {
                self.marked.clear();
                self.open(s, items[n].key.clone(), now);
                self.scroll_to = true;
            }
            if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Press::A)) {
                self.marked = items.iter().flat_map(|i| i.all.iter().cloned()).collect();
            }
            if !self.marked.is_empty() && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Press::Escape)) {
                self.marked.clear();
            }
        }
        if items.is_empty() {
            egui::Frame::new().inner_margin(egui::Margin::symmetric(20, 8)).show(ui, |ui| {
                let busy = s.status.values().any(|x| x.busy);
                muted(ui, if busy { t("Lade Mails …", "Loading messages …") } else if !self.search.trim().is_empty() { t("Nichts gefunden.", "Nothing found.") } else { t("Alles erledigt.", "All done.") });
            });
            return;
        }
        const H: f32 = 78.0;
        ui.spacing_mut().item_spacing.y = 0.0;
        let mut area = egui::ScrollArea::vertical().id_salt("list").auto_shrink(false);
        if std::mem::take(&mut self.scroll_to) {
            area = area.vertical_scroll_offset((at.unwrap_or(0) as f32 * H - ui.available_height() / 2.0 + H).max(0.0));
        }
        let (mut click, mut act) = (None, None);
        area.show_rows(ui, H, items.len(), |ui, rows| {
            for i in rows {
                let m = &items[i];
                let picked = self.marked.contains(&m.key);
                let (resp, star) = row(ui, m, at == Some(i) && self.marked.is_empty() || picked, picked, H);
                if star {
                    act = Some((if m.star { m.all.clone() } else { vec![m.key.clone()] }, Act::Star(!m.star)));
                } else if resp.clicked() {
                    click = Some(i);
                }
                let here = if picked { self.chosen(s) } else { m.all.clone() };
                resp.context_menu(|ui| {
                    if let Some(a) = menu(ui, s, &here) {
                        act = Some((here.clone(), a));
                    }
                });
            }
        });
        if let Some(i) = click {
            let (many, range) = ui.input(|x| (x.modifiers.command, x.modifiers.shift));
            let k = items[i].key.clone();
            if range {
                let from = self.anchor.as_ref().and_then(|a| items.iter().position(|m| m.key == *a)).or(at).unwrap_or(i);
                self.marked.extend(items[from.min(i)..=from.max(i)].iter().flat_map(|m| m.all.iter().cloned()));
            } else if many {
                if self.marked.is_empty() {
                    self.marked.extend(at.into_iter().flat_map(|a| items[a].all.iter().cloned()));
                }
                if self.marked.contains(&k) {
                    self.marked.retain(|x| !items[i].all.contains(x));
                } else {
                    self.marked.extend(items[i].all.iter().cloned());
                }
                self.anchor = Some(k);
            } else {
                self.marked.clear();
                self.anchor = Some(k.clone());
                self.open(s, k, now);
            }
        }
        if let Some((l, a)) = act {
            self.act(ui, s, l, a);
        }
    }

    fn search_field(&mut self, ui: &mut Ui) {
        let r = egui::Frame::new().fill(PANEL).corner_radius(10).inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.set_width(ui.available_width());
                symbol(ui, icons::SEARCH, 17.0, MUTED);
                let w = ui.available_width() - 28.0;
                let r = ui.add(egui::TextEdit::singleline(&mut self.search).frame(egui::Frame::NONE).font(regular(15.0)).hint_text(RichText::new(t("Suchen", "Search")).color(MUTED)).desired_width(w));
                if !self.search.is_empty() {
                    let (b, c) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::click());
                    icons::paint(ui.painter(), b, icons::CLOSE, MUTED, 0.0);
                    if c.clicked() {
                        self.search.clear();
                    }
                }
                r
            }).inner
        });
        if r.inner.has_focus() {
            ui.painter().rect_stroke(r.response.rect, 10.0, egui::Stroke::new(1.5, ACCENT), egui::StrokeKind::Inside);
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Press::F)) {
            r.inner.request_focus();
        }
    }

    /// Symbols for everything that can be done with messages. Drawn from the
    /// right to the left if `left` is false.
    pub fn tools(&mut self, ui: &mut Ui, s: &Snap, keys: &[Key], left: bool) -> Option<Act> {
        let first = keys.first().and_then(|k| entry(s, k))?;
        let here = role(s, &keys[0]);
        let mut act = None;
        let mut order = vec![0, 1, 2, 3, 4, 5];
        if !left {
            order.reverse();
        }
        for n in order {
            match n {
                0 if tool(ui, if first.star { icons::STAR_ON } else { icons::STAR }, if first.star { t("Markierung entfernen (S)", "Remove star (S)") } else { t("Markieren (S)", "Add star (S)") }, first.star).clicked() => act = Some(Act::Star(!first.star)),
                1 if tool(ui, if first.seen { icons::UNREAD } else { icons::READ }, if first.seen { t("Als ungelesen markieren (M)", "Mark as unread (M)") } else { t("Als gelesen markieren (M)", "Mark as read (M)") }, false).clicked() => act = Some(Act::Seen(!first.seen)),
                2 if here != Role::Archive && target(s, &keys[0].0, Role::Archive).is_some() && tool(ui, icons::ARCHIVE, t("Archivieren (E)", "Archive (E)"), false).clicked() => act = Some(Act::Archive),
                3 if here == Role::Junk && tool(ui, icons::INBOX, t("Kein Spam", "Not spam"), false).clicked() => act = Some(Act::Inbox),
                3 if !matches!(here, Role::Junk | Role::Sent | Role::Drafts) && target(s, &keys[0].0, Role::Junk).is_some() && tool(ui, icons::JUNK, t("Als Spam melden", "Report as spam"), false).clicked() => act = Some(Act::Junk),
                4 => {
                    let r = tool(ui, icons::FOLDER, t("Verschieben", "Move"), false);
                    egui::Popup::menu(&r).show(|ui| {
                        if let Some(a) = folders(ui, s, keys) {
                            act = Some(a);
                            ui.close();
                        }
                    });
                }
                5 if tool(ui, icons::TRASH, if here == Role::Trash { t("Endgültig löschen", "Delete for good") } else { t("Löschen (Entf)", "Delete (Del)") }, false).clicked() => act = Some(Act::Trash),
                _ => {}
            }
        }
        act
    }

    pub fn palette(&mut self, ui: &mut Ui, s: &Snap) {
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Press::K)) {
            self.palette = if self.palette.is_some() { None } else { Some((String::new(), 0)) };
        }
        let Some((mut q, mut at)) = self.palette.take() else { return };
        #[derive(Clone)]
        enum Go {
            Place(Place),
            Page(Page),
            Write,
            Sync,
            Updates,
            Mail(Key),
        }
        let mut list: Vec<(icons::Icon, String, String, Go)> = vec![
            (icons::DRAFT, t("Neue Mail", "New message").into(), t("Strg N", "Ctrl N").into(), Go::Write),
            (icons::REFRESH, t("Mails abrufen", "Check mail").into(), "F5".into(), Go::Sync),
            (icons::INBOX, t("Posteingang", "Inbox").into(), String::new(), Go::Place(Place::Inbox)),
            (icons::UNREAD, t("Ungelesen", "Unread").into(), String::new(), Go::Place(Place::Unread)),
            (icons::STAR, t("Markiert", "Starred").into(), String::new(), Go::Place(Place::Starred)),
            (icons::GEAR, t("Einstellungen", "Settings").into(), String::new(), Go::Page(Page::Settings)),
            (icons::SHIELD, t("Sicherheit", "Safety").into(), String::new(), Go::Page(Page::Safety)),
            (icons::REFRESH, "Updates".into(), String::new(), Go::Updates),
            (icons::ADD, t("Konto hinzufügen", "Add account").into(), String::new(), Go::Page(Page::Account)),
        ];
        if s.settings.pgp {
            list.push((icons::KEY, "OpenPGP".into(), String::new(), Go::Page(Page::Pgp)));
        }
        for a in &s.accounts {
            for f in s.folders.get(&a.id).into_iter().flatten() {
                list.push((folder_icon(f.role), folder(f), a.label.clone(), Go::Place(Place::Folder(a.id.clone(), f.dir.clone()))));
            }
        }
        let low = q.trim().to_lowercase();
        list.retain(|x| low.split_whitespace().all(|w| x.1.to_lowercase().contains(w) || x.2.to_lowercase().contains(w)));
        list.truncate(if low.is_empty() { 8 } else { 5 });
        if low.chars().count() > 1 {
            let mut m: Vec<(Key, &Entry)> = s.mails.iter().flat_map(|(p, i)| i.mails.iter().map(move |(u, e)| ((p.0.clone(), p.1.clone(), *u), e))).filter(|m| !m.1.gone && m.1.matches(&low)).collect();
            m.sort_by_key(|m| std::cmp::Reverse(m.1.date));
            list.extend(m.into_iter().take(7).map(|(k, e)| (icons::UNREAD, e.subject.clone(), format!("{}, {}", e.name(), util::short_date(e.date)), Go::Mail(k))));
        }
        let (mut go, mut close) = (None, false);
        let m = egui::Modal::new(egui::Id::unique("palette")).area(egui::Modal::default_area(egui::Id::unique("palette")).anchor(Align2::CENTER_TOP, vec2(0.0, 110.0))).frame(egui::Frame::new().fill(PANEL).stroke(egui::Stroke::new(1.0, RAISED)).corner_radius(16).inner_margin(10)).show(ui.ctx(), |ui| {
            ui.set_width(600.0);
            let (down, up) = ui.input_mut(|i| (i.consume_key(egui::Modifiers::NONE, Press::ArrowDown), i.consume_key(egui::Modifiers::NONE, Press::ArrowUp)));
            egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 10)).show(ui, |ui| {
                ui.horizontal(|ui| {
                    symbol(ui, icons::SEARCH, 20.0, MUTED);
                    let r = ui.add(egui::TextEdit::singleline(&mut q).frame(egui::Frame::NONE).font(regular(19.0)).hint_text(RichText::new(t("Suchen oder etwas tun …", "Search or do something …")).color(MUTED)).desired_width(f32::INFINITY));
                    r.request_focus();
                    if r.changed() {
                        at = 0;
                    }
                });
            });
            rule(ui);
            ui.add_space(4.0);
            if down {
                at += 1;
            }
            if up {
                at = at.saturating_sub(1);
            }
            at = at.min(list.len().saturating_sub(1));
            ui.spacing_mut().item_spacing.y = 0.0;
            for (i, (icon, a, b, g)) in list.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 42.0), Sense::click());
                resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, at == i, a));
                if at == i || resp.hovered() {
                    ui.painter().rect_filled(r, 10.0, if at == i { RAISED } else { EMPTY });
                }
                icons::paint(ui.painter(), egui::Rect::from_center_size(pos2(r.left() + 24.0, r.center().y), vec2(18.0, 18.0)), icon, if at == i { ACCENT_TEXT } else { MUTED }, 0.0);
                let y = line(ui, b, regular(14.0), MUTED, 200.0);
                let x = line(ui, a, regular(16.0), TEXT, r.width() - 80.0 - y.size().x);
                ui.painter().galley(pos2(r.left() + 46.0, r.center().y - x.size().y / 2.0), x, TEXT);
                ui.painter().galley(pos2(r.right() - 14.0 - y.size().x, r.center().y - y.size().y / 2.0), y, MUTED);
                if resp.clicked() || at == i && ui.input(|x| x.key_pressed(Press::Enter)) {
                    go = Some(g.clone());
                }
            }
            if list.is_empty() {
                egui::Frame::new().inner_margin(12).show(ui, |ui| muted(ui, t("Nichts gefunden.", "Nothing found.")));
            }
        });
        close |= m.should_close();
        match go {
            None if !close => self.palette = Some((q, at)),
            None => {}
            Some(Go::Write) => self.write(s),
            Some(Go::Sync) => self.engine.send(Cmd::Sync),
            Some(Go::Updates) => self.updates = true,
            Some(Go::Place(p)) => self.go(p),
            Some(Go::Page(p)) => {
                self.leave_letter();
                self.page = p;
            }
            Some(Go::Mail(k)) => {
                self.search.clear();
                self.go(Place::Folder(k.0.clone(), k.1.clone()));
                let now = ui.input(|i| i.time);
                self.open(s, k, now);
                self.scroll_to = true;
            }
        }
    }
}

fn folders(ui: &mut Ui, s: &Snap, keys: &[Key]) -> Option<Act> {
    let k = keys.first()?;
    if keys.iter().any(|x| x.0 != k.0) {
        muted(ui, t("Die Mails gehören zu verschiedenen Konten.", "The messages belong to different accounts."));
        return None;
    }
    let mut out = None;
    ui.set_width(230.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical().max_height(380.0).show(ui, |ui| {
        for f in s.folders.get(&k.0).into_iter().flatten().filter(|f| f.dir != k.1 && f.role != Role::Drafts) {
            if nav(ui, folder_icon(f.role), &folder(f), 0, false) {
                out = Some(Act::To(f.dir.clone()));
            }
        }
    });
    out
}

pub fn menu(ui: &mut Ui, s: &Snap, keys: &[Key]) -> Option<Act> {
    let first = keys.first().and_then(|k| entry(s, k))?;
    let here = role(s, &keys[0]);
    let mut out = None;
    ui.set_width(240.0);
    ui.spacing_mut().item_spacing.y = 0.0;
    let mut add = |ui: &mut Ui, icon, name: &str, a: Act| {
        if nav(ui, icon, name, 0, false) {
            out = Some(a);
            ui.close();
        }
    };
    add(ui, if first.seen { icons::UNREAD } else { icons::READ }, if first.seen { t("Als ungelesen markieren", "Mark as unread") } else { t("Als gelesen markieren", "Mark as read") }, Act::Seen(!first.seen));
    add(ui, icons::STAR, if first.star { t("Markierung entfernen", "Remove star") } else { t("Markieren", "Add star") }, Act::Star(!first.star));
    if here != Role::Archive && target(s, &keys[0].0, Role::Archive).is_some() {
        add(ui, icons::ARCHIVE, t("Archivieren", "Archive"), Act::Archive);
    }
    if here == Role::Junk {
        add(ui, icons::INBOX, t("Kein Spam", "Not spam"), Act::Inbox);
    } else if target(s, &keys[0].0, Role::Junk).is_some() {
        add(ui, icons::JUNK, t("Als Spam melden", "Report as spam"), Act::Junk);
    }
    if !first.outgoing {
        add(ui, icons::PERSON, t("Absender zu den Kontakten", "Add sender to contacts"), Act::Contact);
        add(ui, icons::CLOSE, t("Absender sperren", "Block sender"), Act::Block);
    }
    add(ui, icons::TRASH, if here == Role::Trash { t("Endgültig löschen", "Delete for good") } else { t("Löschen", "Delete") }, Act::Trash);
    out
}

/// One line of the list. Returns its response and whether the star was hit.
fn row(ui: &mut Ui, m: &Item<'_>, on: bool, picked: bool, h: f32) -> (egui::Response, bool) {
    let e = m.e;
    let (full, resp) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::click());
    let level = e.level();
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, format!("{} {}, {}, {}", if level > Risk::None { risk_name(level) } else { "" }, e.name(), e.subject, util::short_date(e.date))));
    let r = full.shrink2(vec2(8.0, 1.0));
    if on || resp.hovered() {
        ui.painter().rect_filled(r, 12.0, if on { RAISED } else { PANEL });
    }
    let p = ui.painter().with_clip_rect(full.intersect(ui.clip_rect()));
    let who = if e.outgoing && !e.to.is_empty() { format!("{}: {}", t("An", "To"), e.to) } else { e.name().to_owned() };
    let c = pos2(r.left() + 32.0, r.center().y);
    if picked {
        p.circle_filled(c, 19.0, ACCENT);
        icons::paint(&p, egui::Rect::from_center_size(c, vec2(20.0, 20.0)), icons::TICK, DARK, 0.0);
    } else {
        avatar(&p, c, 19.0, if e.outgoing { &e.to } else { e.name() }, level);
    }
    let (x0, x1) = (r.left() + 64.0, r.right() - 14.0);
    let font = |s| if m.unread { bold(s) } else { regular(s) };
    let d = p.text(pos2(x1, r.top() + 12.0), Align2::RIGHT_TOP, util::short_date(e.date), regular(14.0), if m.unread { ACCENT_TEXT } else { MUTED });
    let mut room = d.left() - x0 - 10.0;
    let count = (m.all.len() > 1).then(|| p.layout_no_wrap(m.all.len().to_string(), regular(14.0), MUTED));
    if let Some(g) = &count {
        room -= g.size().x + 8.0;
    }
    let g = line(ui, &who, font(16.0), TEXT, room);
    let w = g.size().x;
    p.galley(pos2(x0, r.top() + 10.0), g, TEXT);
    if let Some(g) = count {
        p.galley(pos2(x0 + w + 8.0, r.top() + 12.0), g, MUTED);
    }
    let closed = e.encrypted && !e.opened;
    let subject = if closed && matches!(e.subject.as_str(), "..." | "…" | "") { t("Verschlüsselte Mail", "Encrypted message") } else if e.subject.is_empty() { t("(ohne Betreff)", "(no subject)") } else { &e.subject };
    let mut right = x1;
    let mut hit = false;
    if m.star || resp.hovered() {
        let b = egui::Rect::from_min_size(pos2(right - 18.0, r.top() + 33.0), vec2(18.0, 18.0));
        let over = ui.rect_contains_pointer(b.expand(5.0));
        icons::paint(&p, b, if m.star { icons::STAR_ON } else { icons::STAR }, if m.star || over { ACCENT_TEXT } else { MUTED }, 0.0);
        hit = over && resp.clicked();
        right -= 25.0;
    }
    for (show, icon) in [(e.files > 0, icons::CLIP), (e.encrypted, icons::LOCK)] {
        if show {
            icons::paint(&p, egui::Rect::from_min_size(pos2(right - 15.0, r.top() + 34.0), vec2(15.0, 15.0)), icon, MUTED, 0.0);
            right -= 21.0;
        }
    }
    let g = line(ui, subject, font(15.0), if m.unread { TEXT } else { TEXT.gamma_multiply(0.86) }, right - x0);
    p.galley(pos2(x0, r.top() + 31.0), g, TEXT);
    let mut from = x0;
    if level > Risk::None {
        let g = p.layout_no_wrap(risk_name(level).to_owned(), bold(14.0), ACCENT_TEXT);
        from += g.size().x + 8.0;
        p.galley(pos2(x0, r.top() + 51.0), g, ACCENT_TEXT);
    }
    let g = line(ui, if closed { t("Zum Entschlüsseln öffnen", "Open to decrypt") } else { &e.preview }, regular(14.0), MUTED, x1 - from);
    p.galley(pos2(from, r.top() + 51.0), g, MUTED);
    focus_ring(ui, &resp);
    (resp, hit)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversations() {
        let e = |id: &str, refs: &[&str], date| Entry { id: id.into(), refs: refs.iter().map(|r| (*r).to_owned()).collect(), date, seen: date != 2, ..Default::default() };
        let (a, b, c, d, x) = (e("a", &[], 1), e("b", &["a"], 2), e("c", &["b"], 3), e("", &[], 4), e("", &[], 5));
        let k = |n| ("k".to_owned(), "in".to_owned(), n);
        let l = vec![(k(5), &x), (k(4), &d), (k(3), &c), (k(2), &b), (k(1), &a)];
        let g = group(l.clone(), true);
        // Messages without a number never belong together.
        assert_eq!(g.iter().map(|i| i.all.len()).collect::<Vec<_>>(), vec![1, 1, 3]);
        assert!(g[2].key == k(3) && g[2].unread);
        assert_eq!(group(l, false).len(), 5);
    }
}
