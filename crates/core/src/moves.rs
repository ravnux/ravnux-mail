//! Marks, moving and deleting on the server.
//!
//! Every change is first written down in the encrypted store and only then
//! carried out, so nothing is lost without a connection. A change belongs to
//! one numbering of a folder (UIDVALIDITY). If the server numbers anew, the
//! change is dropped instead of hitting another message.

use crate::engine::{lock, Cmd, Shared, Slot, Wake};
use crate::imap::Imap;
use crate::store::{Account, Store};
use crate::{t, util, Res};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender as Tx};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum What {
    Seen(bool),
    Star(bool),
    /// Directory name of the target folder.
    Move(String),
    /// For good. Only offered in the trash, and only after a question.
    Erase,
    /// Take these attachments out. The original goes to the folder.
    Strip(Vec<usize>, String),
}

impl What {
    fn kind(&self) -> u8 {
        match self {
            What::Seen(_) => 0,
            What::Star(_) => 1,
            What::Move(_) | What::Erase => 2,
            What::Strip(..) => 3,
        }
    }

    pub fn is_seen(&self) -> bool {
        self.kind() == 0
    }

    pub fn is_star(&self) -> bool {
        self.kind() == 1
    }

    /// Can be taken back before it starts.
    fn waits(&self) -> bool {
        self.kind() >= 2
    }

    /// The message leaves its folder.
    pub fn leaves(&self) -> bool {
        self.kind() == 2
    }
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Op {
    pub id: String,
    pub account: String,
    pub dir: String,
    pub validity: u32,
    pub uids: Vec<u32>,
    pub what: What,
    /// Not before this time, so that it can be taken back.
    pub due: i64,
    #[serde(skip)]
    pub running: bool,
}

/// Seconds in which moving and deleting can be taken back.
pub const UNDO: i64 = 8;

/// Carries out a change in the lists at once and writes it down for the
/// server. Returns the numbers of the new changes.
pub(crate) fn note(s: &mut Shared, keys: &[(String, String, u32)], what: &What) -> (Vec<String>, Vec<(String, String)>) {
    let mut by: HashMap<(String, String), Vec<u32>> = HashMap::new();
    for k in keys {
        by.entry((k.0.clone(), k.1.clone())).or_default().push(k.2);
    }
    let quiet = what.is_seen() && !s.settings.mark_server;
    let (mut ids, mut at) = (Vec::new(), Vec::new());
    for (place, uids) in by {
        let Some(i) = s.mails.get_mut(&place) else { continue };
        if matches!(what, What::Move(d) if *d == place.1) {
            continue;
        }
        let i = Arc::make_mut(i);
        let mut hit = Vec::new();
        for u in uids {
            let Some(e) = i.mails.get_mut(&u).filter(|e| !e.gone) else { continue };
            let old = (e.seen, e.star, e.gone);
            match what {
                What::Seen(v) => e.seen = *v,
                What::Star(v) => e.star = *v,
                What::Strip(..) => {}
                _ => {
                    e.gone = true;
                    e.cut.clear();
                }
            }
            if old != (e.seen, e.star, e.gone) {
                hit.push(u);
            }
        }
        if hit.is_empty() {
            continue;
        }
        if what.leaves() {
            // Moving the whole message comes first. Its attachments stay.
            for o in s.ops.iter_mut().filter(|o| !o.running && o.account == place.0 && o.dir == place.1 && matches!(o.what, What::Strip(..))) {
                o.uids.retain(|u| !hit.contains(u));
            }
            s.ops.retain(|o| !o.uids.is_empty());
        }
        let validity = i.validity;
        at.push(place.clone());
        if quiet {
            continue;
        }
        // A newer mark replaces an older one that is still waiting.
        if !what.leaves() {
            for o in s.ops.iter_mut().filter(|o| !o.running && o.account == place.0 && o.dir == place.1 && o.what.kind() == what.kind()) {
                o.uids.retain(|u| !hit.contains(u));
            }
            s.ops.retain(|o| !o.uids.is_empty());
        }
        let wait = match what {
            What::Move(_) | What::Strip(..) => UNDO,
            What::Erase => 0,
            _ => 2,
        };
        let id = crate::store::new_id();
        s.ops.push(Op { id: id.clone(), account: place.0, dir: place.1, validity, uids: hit, what: what.clone(), due: util::now() + wait, running: false });
        ids.push(id);
    }
    (ids, at)
}

/// Notes that attachments shall go. Everything chosen for one message within
/// the waiting time is done in one step. Returns nothing if it is too late.
pub(crate) fn strip(s: &mut Shared, k: &(String, String, u32), which: usize, trash: &str) -> Option<String> {
    let at = (k.0.clone(), k.1.clone());
    let i = Arc::make_mut(s.mails.get_mut(&at)?);
    let validity = i.validity;
    let e = i.mails.get_mut(&k.2).filter(|e| !e.gone && !e.cut.contains(&which))?;
    let mine = |o: &Op| o.account == k.0 && o.dir == k.1 && o.uids == [k.2] && matches!(o.what, What::Strip(..));
    if s.ops.iter().any(|o| o.running && mine(o)) {
        return None;
    }
    e.cut.push(which);
    let due = util::now() + UNDO;
    if let Some(o) = s.ops.iter_mut().find(|o| mine(o)) {
        o.what = What::Strip(e.cut.clone(), trash.to_owned());
        o.due = due;
        return Some(o.id.clone());
    }
    let id = crate::store::new_id();
    s.ops.push(Op { id: id.clone(), account: k.0.clone(), dir: k.1.clone(), validity, uids: vec![k.2], what: What::Strip(e.cut.clone(), trash.to_owned()), due, running: false });
    Some(id)
}

/// Takes changes back that have not started yet.
pub(crate) fn undo(s: &mut Shared, ids: &[String]) -> Vec<(String, String)> {
    let (back, rest): (Vec<Op>, Vec<Op>) = std::mem::take(&mut s.ops).into_iter().partition(|o| ids.contains(&o.id) && !o.running && o.what.waits());
    s.ops = rest;
    let mut at = Vec::new();
    for o in back {
        restore(s, &o);
        at.push((o.account, o.dir));
    }
    at
}

fn restore(s: &mut Shared, o: &Op) {
    if let Some(i) = s.mails.get_mut(&(o.account.clone(), o.dir.clone())) {
        let i = Arc::make_mut(i);
        for u in &o.uids {
            if let Some(e) = i.mails.get_mut(u) {
                e.gone = false;
                e.cut.clear();
            }
        }
    }
}

pub(crate) struct Mover {
    pub s: Arc<Mutex<Shared>>,
    pub wake: Wake,
    pub slot: Slot,
    pub engine: Tx<Cmd>,
    pub read: Tx<(String, String, u32)>,
    /// Held while a folder is being compared with the server.
    pub net: Arc<Mutex<()>>,
}

enum End {
    Done,
    /// The server refuses. Trying again would not help.
    Refused(String),
    /// No connection. Tried again later.
    Later,
}

impl Mover {
    /// A nudge says that there is something new. `true` means at once.
    pub fn run(self, rx: Receiver<bool>) {
        let mut pause: HashMap<String, Instant> = HashMap::new();
        let mut stored: Vec<Op> = Vec::new();
        loop {
            let (now, ops) = (util::now(), lock(&self.s).ops.clone());
            let store = lock(&self.slot).clone();
            if let Some(st) = &store {
                if ops != stored && st.save_ops(&ops).is_ok() {
                    stored.clone_from(&ops);
                }
            }
            let free = |o: &&Op| pause.get(&o.account).is_none_or(|p| *p <= Instant::now());
            if let (Some(st), Some(o)) = (&store, ops.iter().filter(free).find(|o| o.due <= now)) {
                let a = o.account.clone();
                if self.account(st, &a) {
                    pause.remove(&a);
                } else {
                    pause.insert(a, Instant::now() + Duration::from_secs(30));
                }
                continue;
            }
            let wait = ops.iter().map(|o| (o.due - now).max(1) as u64).min().unwrap_or(20).min(if store.is_none() { 1 } else if pause.is_empty() { 20 } else { 5 });
            match rx.recv_timeout(Duration::from_secs(wait)) {
                Ok(true) => {
                    pause.clear();
                    for o in &mut lock(&self.s).ops {
                        o.due = 0;
                    }
                }
                Ok(false) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    /// Carries out everything that is due for one account. False if there is
    /// no connection.
    fn account(&self, store: &Store, id: &str) -> bool {
        let net = self.net.clone();
        let _net = lock(&net);
        let (a, todo) = {
            let mut g = lock(&self.s);
            let a = g.accounts.iter().find(|a| a.id == id).cloned();
            if a.is_none() {
                g.ops.retain(|o| o.account != id);
            }
            let now = util::now();
            let mut l = Vec::new();
            for o in g.ops.iter_mut().filter(|o| o.account == id && o.due <= now) {
                o.running = true;
                l.push(o.clone());
            }
            (a, l)
        };
        let Some(a) = a else { return true };
        let mut c = match self.connect(store, &a) {
            Ok(c) => c,
            Err(_) => {
                self.stop(id);
                return false;
            }
        };
        for o in &todo {
            match self.one(&mut c, store, o) {
                End::Done => self.done(store, o),
                End::Refused(e) => self.refused(o, e),
                End::Later => {
                    self.stop(id);
                    return false;
                }
            }
        }
        c.logout();
        true
    }

    fn connect(&self, store: &Store, a: &Account) -> Res<Imap> {
        let pass = store.password(&a.id)?;
        let mut c = Imap::connect(&a.host, a.port)?;
        c.login(a.login(), &pass)?;
        Ok(c)
    }

    fn stop(&self, id: &str) {
        for o in lock(&self.s).ops.iter_mut().filter(|o| o.account == id) {
            o.running = false;
        }
        (self.wake)();
    }

    fn one(&self, c: &mut Imap, store: &Store, o: &Op) -> End {
        let raw = |dir: &str| lock(&self.s).folders.get(&o.account).and_then(|l| l.iter().find(|f| f.dir == dir).map(|f| f.raw.clone()));
        let missing = || End::Refused(t("Den Ordner gibt es nicht mehr.", "The folder no longer exists.").into());
        let Some(from) = raw(&o.dir) else { return missing() };
        let r = (|| -> Res<Option<End>> {
            if c.select(&from)? != o.validity {
                return Ok(Some(End::Refused(t("Der Server hat den Ordner neu nummeriert. Zur Sicherheit wurde nichts geändert.", "The server has renumbered the folder. To be safe, nothing was changed.").into())));
            }
            match &o.what {
                What::Seen(v) => c.mark(&o.uids, "\\Seen", *v)?,
                What::Star(v) => c.mark(&o.uids, "\\Flagged", *v)?,
                What::Move(d) => match raw(d) {
                    Some(to) => c.shift(&o.uids, &to)?,
                    None => return Ok(Some(missing())),
                },
                What::Erase => c.erase(&o.uids)?,
                What::Strip(which, trash) => match raw(trash).filter(|t| *t != from) {
                    Some(to) => self.take_out(c, store, o, which, trash, (&from, &to))?,
                    None => return Ok(Some(missing())),
                },
            }
            Ok(None)
        })();
        match r {
            Ok(None) => End::Done,
            Ok(Some(e)) => e,
            // If the server still answers, it was a refusal.
            Err(e) if c.alive() => End::Refused(e),
            Err(_) => End::Later,
        }
    }

    /// Files a copy without the attachments, then moves the original to the
    /// trash. Whatever goes wrong in between, no message is lost.
    fn take_out(&self, c: &mut Imap, store: &Store, o: &Op, which: &[usize], trash: &str, (from, to): (&str, &str)) -> Res<()> {
        let Some(uid) = o.uids.first().copied() else { return Ok(()) };
        let mut raw = None;
        c.load(&[uid], false, |_, b| {
            raw = Some(b);
            Ok(())
        })?;
        // The message is gone, so there is nothing left to do.
        let Some(raw) = raw else { return Ok(()) };
        let new = crate::strip::remove(&raw, which)?;
        let (flags, date) = c.stamp(uid)?;
        let n = c.put(from, &flags, &date, &new)?;
        let at = (o.account.clone(), o.dir.clone());
        let ops = {
            let mut g = lock(&self.s);
            // From here on only the original has to go. If the connection
            // breaks now, no second copy is made.
            for x in g.ops.iter_mut().filter(|x| x.id == o.id) {
                x.what = What::Move(trash.to_owned());
            }
            let ops = g.ops.clone();
            if let Some(n) = n.filter(|n| store.save_mail(&at.0, &at.1, o.validity, *n, &new).is_ok()) {
                if let Some(i) = g.mails.get_mut(&at) {
                    let i = Arc::make_mut(i);
                    if let Some(mut e) = i.mails.get(&uid).cloned() {
                        let y = crate::message::entry(&new, "", e.sender.clone(), e.refused);
                        (e.files, e.size, e.text, e.preview) = (y.files, y.size, y.text, y.preview);
                        e.cut.clear();
                        e.gone = false;
                        i.mails.insert(n, e);
                    }
                    i.mails.remove(&uid);
                }
                if g.open.as_ref().is_some_and(|x| x.0 == (at.0.clone(), at.1.clone(), uid)) {
                    let k = (at.0.clone(), at.1.clone(), n);
                    g.open = Some((k.clone(), None));
                    let _ = self.read.send(k);
                }
            }
            ops
        };
        let _ = store.save_ops(&ops);
        (self.wake)();
        c.shift(&[uid], to)
    }

    fn done(&self, store: &Store, o: &Op) {
        let at = (o.account.clone(), o.dir.clone());
        {
            let mut g = lock(&self.s);
            g.ops.retain(|x| x.id != o.id);
            if o.what.waits() {
                if let Some(i) = g.mails.get_mut(&at) {
                    let i = Arc::make_mut(i);
                    i.mails.retain(|u, _| !o.uids.contains(u));
                }
                for u in &o.uids {
                    store.drop_mail(&at.0, &at.1, o.validity, *u);
                }
            }
        }
        let new = matches!(o.what, What::Strip(..));
        let _ = self.engine.send(Cmd::Save(at.clone()));
        if new {
            let i = lock(&self.s).mails.get(&at).cloned();
            if let Some(i) = i {
                let _ = store.save_words(&at.0, &at.1, &i);
            }
            let _ = self.engine.send(Cmd::Folder(at.0, at.1));
        }
        (self.wake)();
    }

    fn refused(&self, o: &Op, e: String) {
        {
            let mut g = lock(&self.s);
            g.ops.retain(|x| x.id != o.id);
            if o.what.waits() {
                restore(&mut g, o);
            }
            g.hint = Some(e);
        }
        let _ = self.engine.send(Cmd::Save((o.account.clone(), o.dir.clone())));
        (self.wake)();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::message::Entry;
    use crate::store::Index;

    fn shared() -> Shared {
        let mut s = Shared::default();
        let mails = (1..=5).map(|u| (u, Entry::default())).collect();
        s.mails.insert(("a".into(), "in".into()), Arc::new(Index { validity: 7, mails, ..Default::default() }));
        s
    }

    fn key(u: u32) -> (String, String, u32) {
        ("a".into(), "in".into(), u)
    }

    #[test]
    fn deleting_can_be_taken_back() {
        let mut s = shared();
        let (ids, at) = note(&mut s, &[key(1), key(2), key(99)], &What::Move("trash".into()));
        assert_eq!((ids.len(), at.len(), s.ops[0].uids.clone(), s.ops[0].validity), (1, 1, vec![1, 2], 7));
        let gone = |s: &Shared| s.mails[&("a".to_owned(), "in".to_owned())].mails.values().filter(|e| e.gone).count();
        assert_eq!(gone(&s), 2);
        // What is on its way cannot be moved a second time.
        assert!(note(&mut s, &[key(1)], &What::Erase).0.is_empty());
        assert_eq!(undo(&mut s, &ids).len(), 1);
        assert!(gone(&s) == 0 && s.ops.is_empty());
        let (ids, _) = note(&mut s, &[key(1)], &What::Move("trash".into()));
        s.ops[0].running = true;
        assert!(undo(&mut s, &ids).is_empty() && gone(&s) == 1);
        assert!(note(&mut s, &[key(3)], &What::Move("in".into())).0.is_empty());
    }

    #[test]
    fn newer_marks_replace_waiting_ones() {
        let mut s = shared();
        note(&mut s, &[key(1), key(2)], &What::Seen(true));
        note(&mut s, &[key(1)], &What::Seen(false));
        note(&mut s, &[key(1)], &What::Star(true));
        let l: Vec<_> = s.ops.iter().map(|o| (o.what.clone(), o.uids.clone())).collect();
        assert_eq!(l, vec![(What::Seen(true), vec![2]), (What::Seen(false), vec![1]), (What::Star(true), vec![1])]);
        s.settings.mark_server = false;
        s.ops.clear();
        assert!(note(&mut s, &[key(3)], &What::Seen(true)).0.is_empty() && s.ops.is_empty());
    }
}
