//! Drafts and sending. Drafts are stored encrypted. A message waits a few
//! seconds before it leaves, so it can be taken back.

use crate::compose::{self, Attached, Draft};
use crate::engine::{lock, Cmd, Shared, Slot, Wake};
use crate::imap::Imap;
use crate::store::{self, Account, Role, Store};
use crate::pgp::{self, Keys, Signed};
use crate::{discover, smtp, wkd, t, util, Res};
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender as Tx};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

pub enum Job {
    Load,
    Save(Draft),
    Attach(String, Vec<PathBuf>),
    AttachData(String, Vec<(String, Vec<u8>)>),
    Detach(String, String),
    Discard(String),
    /// Files for a signature. `true` for pictures that stand in the text.
    SignFiles(Vec<PathBuf>, bool),
    /// Pictures that stand in the text of a letter.
    LetterPics(String, Vec<PathBuf>),
    /// Makes stored pictures ready to be shown.
    ShowPics(Vec<String>),
    /// Files of signatures that are no longer needed.
    DropFiles(Vec<String>),
    /// Saves all messages of an account as files.
    Export(String),
    /// Files the messages of these files in the archive of an account.
    Import(String, Vec<PathBuf>),
    Contacts(PathBuf),
    Send(String),
    TakeBack(String),
    /// Sends everything that is waiting at once.
    Flush,
    /// Answers as soon as everything before it is done.
    Settled(Tx<()>),
    Done(String, Result<Option<String>, smtp::Fail>),
    /// New key pair: name and address.
    NewKey(String, String),
    /// Takes over keys from a file or text, with the password of the file.
    ReadKeys(Vec<u8>, Zeroizing<String>),
    ReadKeyFile(PathBuf),
    /// Looks for the keys of these addresses at their providers.
    FindKeys(Vec<String>),
    Found(String, Option<Box<pgp::Person>>),
    DropKey(String),
    CheckedKey(String, bool),
    Tool(Work),
}

/// A task for the tool that encrypts and decrypts texts and files.
pub struct Work {
    pub seal: bool,
    pub text: Zeroizing<String>,
    /// Files instead of the text.
    pub files: Vec<PathBuf>,
    pub ids: Vec<String>,
    pub pass: Zeroizing<String>,
    pub sign: Option<String>,
}

#[derive(Clone, Default)]
pub struct Outcome {
    pub busy: bool,
    pub error: Option<String>,
    pub text: Option<Arc<Zeroizing<String>>>,
    /// Files that were written.
    pub saved: Vec<String>,
    pub signed: Signed,
}

#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Waiting(Instant),
    Sending,
    Failed(String),
}

pub(crate) struct Desk {
    pub s: Arc<Mutex<Shared>>,
    pub wake: Wake,
    pub slot: Slot,
    pub me: Tx<Job>,
    pub engine: Tx<Cmd>,
}

impl Desk {
    fn put(&self, f: impl FnOnce(&mut Shared)) {
        f(&mut lock(&self.s));
        (self.wake)();
    }

    pub fn run(self, rx: Receiver<Job>) {
        loop {
            let next = lock(&self.s).outbox.iter().filter_map(|o| if let State::Waiting(t) = o.1 { Some(t) } else { None }).min();
            let job = match next {
                Some(at) => rx.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            match job {
                Ok(j) => {
                    let store = lock(&self.slot).clone();
                    if let Some(store) = store {
                        self.handle(&store, j);
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            self.leave();
        }
    }

    fn save(&self, store: &Store) {
        let all = lock(&self.s).drafts.clone();
        if let Err(e) = store.save_drafts(&all) {
            self.put(|s| s.hint = Some(e));
        }
        (self.wake)();
    }

    fn handle(&self, store: &Arc<Store>, j: Job) {
        match j {
            Job::Load => {
                let d = store.drafts();
                self.put(|s| s.drafts = d);
                let book = lock(&self.s).book.clone();
                for f in book.signs.iter().flat_map(|s| &s.pics) {
                    self.show_pic(store, &f.id);
                }
            }
            Job::Save(mut d) => {
                {
                    let mut s = lock(&self.s);
                    // Once a message is on its way, late changes are ignored.
                    if s.outbox.iter().any(|o| o.0 == d.id && !matches!(o.1, State::Failed(_))) {
                        return;
                    }
                    d.updated = util::now();
                    match s.drafts.iter_mut().find(|x| x.id == d.id) {
                        Some(x) => {
                            d.files = std::mem::take(&mut x.files);
                            // One that has just arrived may be unknown to the window.
                            for p in std::mem::take(&mut x.pics) {
                                if !d.pics.iter().any(|q| q.id == p.id) {
                                    d.pics.push(p);
                                }
                            }
                            *x = d;
                        }
                        None => s.drafts.push(d),
                    }
                }
                self.save(store);
            }
            Job::Attach(id, paths) => {
                let mut got = Vec::new();
                for p in paths {
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    let r = std::fs::metadata(&p).and_then(|m| {
                        if !m.is_file() {
                            return Err(std::io::Error::other(t("Ordner lassen sich nicht anhängen", "Folders cannot be attached")));
                        }
                        if m.len() > compose::MAX_FILES as u64 {
                            return Err(std::io::Error::other(t("Die Datei ist zu groß", "The file is too large")));
                        }
                        std::fs::read(&p)
                    });
                    match r {
                        Ok(d) => got.push((name, d)),
                        Err(e) => self.put(|s| s.hint = Some(format!("{name}: {e}"))),
                    }
                }
                self.attach(store, &id, got);
            }
            Job::AttachData(id, files) => self.attach(store, &id, files),
            Job::Detach(id, file) => {
                if let Some(d) = lock(&self.s).drafts.iter_mut().find(|d| d.id == id) {
                    d.files.retain(|f| f.id != file);
                }
                store.drop_file(&file);
                self.save(store);
            }
            Job::Discard(id) => self.remove(store, &id),
            Job::SignFiles(paths, pic) => {
                for p in paths {
                    match self.sign_file(store, &p, pic, 1_000) {
                        Ok(f) => self.put(|s| s.loaded.push((pic, f))),
                        Err(e) => self.put(|s| s.hint = Some(e)),
                    }
                }
            }
            Job::LetterPics(id, paths) => {
                for p in paths {
                    let r = self.sign_file(store, &p, true, 1_600).and_then(|f| {
                        if self.used(&id) + f.size > compose::MAX_FILES {
                            store.drop_file(&f.id);
                            return Err(format!("{}: {} {}", f.name, t("Zusammen sind höchstens möglich:", "Together at most:"), util::size(compose::MAX_FILES)));
                        }
                        Ok(f)
                    });
                    match r {
                        Ok(f) => {
                            let mut s = lock(&self.s);
                            match s.drafts.iter_mut().find(|d| d.id == id) {
                                Some(d) => {
                                    d.pics.push(f.clone());
                                    s.placed.push((id.clone(), f));
                                }
                                // The letter was thrown away in the meantime.
                                None => store.drop_file(&f.id),
                            }
                        }
                        Err(e) => self.put(|s| s.hint = Some(e)),
                    }
                }
                self.save(store);
            }
            Job::ShowPics(l) => {
                for f in l {
                    if !lock(&self.s).pics.contains_key(&f) {
                        self.show_pic(store, &f);
                    }
                }
            }
            Job::DropFiles(l) => {
                for f in l {
                    store.drop_file(&f);
                    lock(&self.s).pics.remove(&f);
                }
            }
            Job::Export(id) => {
                let (store, s, wake) = (store.clone(), self.s.clone(), self.wake.clone());
                std::thread::spawn(move || {
                    let r = export(&store, &s, &id);
                    lock(&s).hint = Some(r.unwrap_or_else(|e| e));
                    wake();
                });
            }
            Job::Import(id, paths) => {
                let (store, s, wake, engine) = (store.clone(), self.s.clone(), self.wake.clone(), self.engine.clone());
                std::thread::spawn(move || {
                    let r = import(&store, &s, &id, &paths, &engine);
                    lock(&s).hint = Some(r.unwrap_or_else(|e| e));
                    wake();
                });
            }
            Job::Contacts(p) => match small(&p, 50_000_000) {
                Ok(d) => {
                    let _ = self.engine.send(Cmd::Contacts(crate::book::from_vcf(&String::from_utf8_lossy(&d))));
                }
                Err(e) => self.put(|s| s.hint = Some(e)),
            },
            Job::Send(id) => self.put(|s| {
                if s.drafts.iter().any(|d| d.id == id) {
                    s.outbox.retain(|o| o.0 != id);
                    s.outbox.push((id, State::Waiting(Instant::now() + Duration::from_secs(s.settings.wait.clamp(5, 60).into()))));
                }
            }),
            Job::TakeBack(id) => self.put(|s| s.outbox.retain(|o| o.0 != id || o.1 == State::Sending)),
            Job::Settled(t) => drop(t),
            Job::Flush => self.put(|s| {
                for o in &mut s.outbox {
                    if matches!(o.1, State::Waiting(_)) {
                        o.1 = State::Waiting(Instant::now());
                    }
                }
            }),
            Job::NewKey(name, email) => match pgp::create(&name, &email) {
                Ok(o) => self.keys(store, |k| k.add(vec![o], vec![])),
                Err(e) => self.put(|s| s.hint = Some(e)),
            },
            Job::ReadKeys(d, pass) => self.read_keys(store, d, &pass),
            Job::FindKeys(l) => {
                for a in l {
                    if lock(&self.s).asked.insert(a.clone(), true).is_some() {
                        continue;
                    }
                    let me = self.me.clone();
                    std::thread::spawn(move || {
                        let r = wkd::find(&a);
                        let _ = me.send(Job::Found(a, r.map(Box::new)));
                    });
                }
            }
            Job::Found(a, p) => {
                if let Some(p) = p {
                    self.keys(store, |k| k.found(*p, &a));
                }
                self.put(|s| {
                    s.asked.insert(a, false);
                });
            }
            Job::ReadKeyFile(p) => match small(&p, 5_000_000) {
                Ok(d) => self.read_keys(store, d, ""),
                Err(e) => self.put(|s| s.hint = Some(e)),
            },
            Job::DropKey(id) => self.keys(store, |k| {
                k.own.retain(|o| o.info.id != id);
                k.people.retain(|p| p.info.id != id);
            }),
            Job::CheckedKey(id, on) => self.keys(store, |k| {
                if let Some(p) = k.people.iter_mut().find(|p| p.info.id == id) {
                    p.checked = on;
                }
            }),
            Job::Tool(w) => {
                self.put(|s| s.tool = Outcome { busy: true, ..Default::default() });
                let (keys, s, wake) = (lock(&self.s).keys.clone(), self.s.clone(), self.wake.clone());
                // Large files take a while, letters must not wait for them.
                std::thread::spawn(move || {
                    let r = work(&keys, w);
                    lock(&s).tool = r;
                    wake();
                });
            }
            Job::Done(id, r) => match r {
                Ok(note) => {
                    self.remove(store, &id);
                    self.put(|s| {
                        s.outbox.retain(|o| o.0 != id);
                        s.sent += 1;
                        if note.is_some() {
                            s.hint = note;
                        }
                    });
                }
                Err(f) => {
                    let text = if f.unsure { format!("{} {}", f.text, t("Ob die Mail angekommen ist, lässt sich nicht sagen. Schau zuerst im Ordner „Gesendet“ nach oder frag den Empfänger.", "It is not clear whether the message arrived. Look in the sent folder or ask the recipient first.")) } else { f.text };
                    self.put(|s| {
                        if let Some(o) = s.outbox.iter_mut().find(|o| o.0 == id) {
                            o.1 = State::Failed(text);
                        }
                    });
                }
            },
        }
    }

    fn keys(&self, store: &Store, f: impl FnOnce(&mut Keys)) {
        let mut k = (*lock(&self.s).keys).clone();
        f(&mut k);
        match store.save_keys(&k) {
            Ok(()) => self.put(|s| s.keys = Arc::new(k)),
            Err(e) => self.put(|s| s.hint = Some(e)),
        }
    }

    fn read_keys(&self, store: &Store, d: Vec<u8>, pass: &str) {
        match pgp::read(&d, pass) {
            Ok((o, p)) => {
                let n = o.len() + p.len();
                self.keys(store, |k| k.add(o, p));
                self.put(|s| {
                    s.locked = None;
                    s.hint.get_or_insert(t("Schlüssel übernommen: {}", "Keys added: {}").replace("{}", &n.to_string()));
                });
            }
            Err(pgp::Fault::Password) => self.put(|s| s.locked = Some((Arc::new(Zeroizing::new(d)), !pass.is_empty()))),
            Err(pgp::Fault::Text(e)) => self.put(|s| s.hint = Some(e)),
        }
    }

    fn show_pic(&self, store: &Store, id: &str) {
        if let Some(p) = store.file(id).and_then(|d| crate::picture::decode(&d, 1_200)) {
            self.put(|s| {
                s.pics.insert(id.to_owned(), Arc::new(p));
            });
        }
    }

    fn sign_file(&self, store: &Store, p: &std::path::Path, pic: bool, side: u32) -> Res<Attached> {
        let name = util::file_name(&p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
        let mut data = small(p, if pic { 25_000_000 } else { 3_000_000 })?;
        let mut kind = compose::kind_of(&name).to_owned();
        if pic {
            let not = || format!("{name}: {}", t("Das ist kein Bild, das sich verwenden lässt. Nimm PNG, JPG, GIF oder WebP.", "This is not a picture that can be used. Take PNG, JPG, GIF or WebP."));
            // Place, device and time never go along.
            let clean = compose::without_traces(&data);
            let small = clean.as_deref().unwrap_or(&data).len() < 150_000 && matches!(kind.as_str(), "image/png" | "image/jpeg" | "image/gif");
            crate::picture::decode(&data, 100).ok_or_else(not)?;
            if small {
                data = clean.unwrap_or(data);
            } else {
                let (d, k) = crate::picture::shrink(&data, side).ok_or_else(not)?;
                (data, kind) = (d, k.to_owned());
            }
        } else if let Some(d) = compose::without_traces(&data) {
            data = d;
        }
        let f = Attached { id: store::new_id(), kind, size: data.len(), name, cleaned: false };
        store.save_file(&f.id, &data)?;
        if pic {
            self.show_pic(store, &f.id);
        }
        Ok(f)
    }

    /// Size of everything that goes along with a letter.
    fn used(&self, id: &str) -> usize {
        lock(&self.s).drafts.iter().find(|d| d.id == id).map_or(0, |d| d.files.iter().chain(&d.pics).map(|f| f.size).sum())
    }

    fn attach(&self, store: &Store, id: &str, files: Vec<(String, Vec<u8>)>) {
        let strip = lock(&self.s).settings.strip_pictures;
        for (name, data) in files {
            if self.used(id) + data.len() > compose::MAX_FILES {
                self.put(|s| s.hint = Some(format!("{name}: {} {}", t("Zusammen sind höchstens möglich:", "Together at most:"), util::size(compose::MAX_FILES))));
                continue;
            }
            let clean = if strip { compose::without_traces(&data) } else { None };
            let cleaned = clean.is_some();
            let data = clean.unwrap_or(data);
            let name = util::file_name(&name);
            let f = Attached { id: store::new_id(), kind: compose::kind_of(&name).into(), size: data.len(), name, cleaned };
            if let Err(e) = store.save_file(&f.id, &data) {
                self.put(|s| s.hint = Some(e));
                continue;
            }
            if let Some(d) = lock(&self.s).drafts.iter_mut().find(|d| d.id == id) {
                d.files.push(f);
            }
        }
        self.save(store);
    }

    fn remove(&self, store: &Store, id: &str) {
        let mut gone = Vec::new();
        lock(&self.s).drafts.retain(|d| {
            if d.id == id {
                gone.extend(d.files.iter().chain(&d.pics).map(|f| f.id.clone()));
            }
            d.id != id
        });
        self.save(store);
        for f in gone {
            store.drop_file(&f);
            lock(&self.s).pics.remove(&f);
        }
        self.put(|s| {
            s.outbox.retain(|o| o.0 != id);
            s.placed.retain(|p| p.0 != id);
        });
    }

    /// Hands over all messages whose waiting time is over.
    fn leave(&self) {
        let now = Instant::now();
        let due: Vec<String> = lock(&self.s).outbox.iter_mut().filter_map(|o| match o.1 {
            State::Waiting(t) if t <= now => {
                o.1 = State::Sending;
                Some(o.0.clone())
            }
            _ => None,
        }).collect();
        for id in due {
            let (draft, account, sent) = {
                let s = lock(&self.s);
                let d = s.drafts.iter().find(|d| d.id == id).cloned();
                let a = d.as_ref().and_then(|d| s.accounts.iter().find(|a| a.id == d.account)).cloned();
                let f = a.as_ref().and_then(|a| s.folders.get(&a.id)).and_then(|l| l.iter().find(|f| f.role == Role::Sent)).map(|f| (f.raw.clone(), f.dir.clone()));
                (d, a, f)
            };
            let (store, me, engine) = (lock(&self.slot).clone(), self.me.clone(), self.engine.clone());
            let (keys, book) = { let s = lock(&self.s); (s.settings.pgp.then(|| s.keys.clone()), s.book.clone()) };
            std::thread::spawn(move || {
                let r = match (store, draft, account) {
                    (Some(s), Some(d), Some(a)) => {
                        let (raw, dir) = sent.unzip();
                        let r = post(&s, &d, &a, raw, keys.as_deref(), &book);
                        // The answer shows up in its conversation right away.
                        if let (Ok(None), Some(dir)) = (&r, dir) {
                            let _ = engine.send(Cmd::Folder(a.id.clone(), dir));
                        }
                        r
                    }
                    _ => Err(t("Das Konto zu dieser Mail gibt es nicht mehr.", "The account of this message no longer exists.").to_owned().into()),
                };
                let _ = me.send(Job::Done(id, r));
            });
            (self.wake)();
        }
    }
}

pub fn blind() -> &'static str {
    t("Blindkopien und Verschlüsselung passen nicht zusammen: Jeder Empfänger könnte sehen, für wen die Mail noch verschlüsselt ist.", "Blind copies and encryption do not go together: every recipient could see for whom else the message is encrypted.")
}

fn small(p: &std::path::Path, max: u64) -> Res<Vec<u8>> {
    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let m = std::fs::metadata(p).map_err(|e| format!("{name}: {e}"))?;
    if !m.is_file() || m.len() > max {
        return Err(format!("{name}: {}", t("Die Datei ist zu groß", "The file is too large")));
    }
    std::fs::read(p).map_err(|e| format!("{name}: {e}"))
}

/// Encrypts or decrypts a text or files. Files go to the downloads.
fn work(keys: &Keys, w: Work) -> Outcome {
    let mut out = Outcome::default();
    let pass = Some(w.pass.as_str()).filter(|p| !p.is_empty());
    let r = (|| -> Res<()> {
        if w.files.is_empty() {
            let r = if w.seal {
                Zeroizing::new(keys.encrypt(w.text.as_bytes().to_vec(), &w.ids, pass, w.sign.as_deref(), true)?)
            } else {
                let o = keys.open(pgp::block(&w.text, "MESSAGE").unwrap_or(&w.text).as_bytes(), pass)?;
                out.signed = o.signed;
                o.data
            };
            let s = std::str::from_utf8(&r).map_err(|_| t("Darin steckt kein Text, sondern eine Datei. Speichere die Nachricht als Datei und wähle sie unten aus.", "It contains a file, not text. Save the message as a file and choose it below.").to_owned())?;
            out.text = Some(Arc::new(Zeroizing::new(s.to_owned())));
            return Ok(());
        }
        for p in &w.files {
            let name = util::file_name(&p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
            let d = Zeroizing::new(small(p, 240_000_000)?);
            let (to, data) = if w.seal {
                (format!("{name}.pgp"), Zeroizing::new(keys.encrypt(d.to_vec(), &w.ids, pass, w.sign.as_deref(), false)?))
            } else {
                let o = keys.open(&d, pass).map_err(|e| format!("{name}: {e}"))?;
                out.signed = o.signed;
                let to = [".pgp", ".gpg", ".asc"].iter().find_map(|e| name.strip_suffix(e)).filter(|n| !n.is_empty()).map(str::to_owned).unwrap_or_else(|| format!("{name}.open"));
                (to, o.data)
            };
            let at = util::save_download(&to, &data).map_err(|e| format!("{to}: {e}"))?;
            out.saved.push(at.display().to_string());
        }
        Ok(())
    })();
    out.error = r.err();
    out
}

/// Writes what lies on this computer, one file for each folder.
fn export(store: &Store, s: &Mutex<Shared>, id: &str) -> Res<String> {
    use std::io::Write;
    let (a, folders) = {
        let g = lock(s);
        let a = g.accounts.iter().find(|a| a.id == id).cloned().ok_or("account")?;
        (a, g.folders.get(id).cloned().unwrap_or_default())
    };
    let (mut n, mut last) = (0, None);
    for f in folders {
        let i = store.index(id, &f.dir);
        let mut out: Option<(std::io::BufWriter<std::fs::File>, PathBuf)> = None;
        for (u, e) in &i.mails {
            let Some(raw) = store.mail(id, &f.dir, i.validity, *u).filter(|_| !e.header_only) else { continue };
            if out.is_none() {
                let (x, p) = util::new_download(&format!("{} {}.mbox", a.email, f.name.replace('/', " "))).map_err(|e| e.to_string())?;
                out = Some((std::io::BufWriter::new(x), p));
            }
            let mut b = Vec::new();
            crate::book::to_mbox(&raw, &mut b);
            if let Some((o, _)) = &mut out {
                o.write_all(&b).map_err(|e| e.to_string())?;
            }
            n += 1;
        }
        if let Some((mut o, p)) = out {
            o.flush().map_err(|e| e.to_string())?;
            last = p.parent().map(|p| p.display().to_string());
        }
    }
    match last {
        Some(p) => Ok(t("{} Mails gespeichert in {}", "{} messages saved in {}").replacen("{}", &n.to_string(), 1).replacen("{}", &p, 1)),
        None => Err(t("Hier ist nichts.", "There is nothing here.").into()),
    }
}

fn import(store: &Store, s: &Mutex<Shared>, id: &str, paths: &[PathBuf], engine: &Tx<Cmd>) -> Res<String> {
    let (a, to) = {
        let g = lock(s);
        let a = g.accounts.iter().find(|a| a.id == id).cloned().ok_or("account")?;
        let l = g.folders.get(id).cloned().unwrap_or_default();
        let f = l.iter().find(|f| f.role == Role::Archive).or(l.iter().find(|f| f.role == Role::Inbox)).cloned();
        (a, f.ok_or_else(|| t("Den Ordner gibt es nicht mehr.", "The folder no longer exists.").to_owned())?)
    };
    let mut all = Vec::new();
    for p in paths {
        all.extend(crate::book::from_file(&small(p, 1_000_000_000)?));
    }
    if all.is_empty() {
        return Err(t("In dieser Datei stehen keine Mails. Möglich sind EML und MBOX.", "This file contains no messages. EML and MBOX are possible.").into());
    }
    let pass = store.password(id)?;
    let mut c = Imap::connect(&a.host, a.port)?;
    c.login(a.login(), &pass)?;
    let mut n = 0;
    for m in &all {
        let date = crate::message::arrived(m);
        // Large or broken ones are skipped, the others still get in.
        if m.len() < 50_000_000 && c.put(&to.raw, &["\\Seen".to_owned()], &date, m).is_ok() {
            n += 1;
        } else if !c.alive() {
            break;
        }
    }
    c.logout();
    let _ = engine.send(Cmd::Folder(id.to_owned(), to.dir));
    Ok(t("{} von {} Mails übernommen", "{} of {} messages taken over").replacen("{}", &n.to_string(), 1).replacen("{}", &all.len().to_string(), 1))
}

/// The server for sending: stored, known, or the usual name.
pub fn sender_of(a: &Account) -> Option<(String, u16, bool)> {
    let s = a.smtp.clone().filter(|s| !s.trim().is_empty()).or_else(|| discover::smtp_for(&a.email, &a.host));
    smtp::server(&s?)
}

fn post(store: &Store, d: &Draft, a: &Account, sent: Option<String>, keys: Option<&Keys>, book: &crate::book::Book) -> Result<Option<String>, smtp::Fail> {
    let to: Vec<String> = d.recipients()?.into_iter().map(|r| r.1).collect();
    let mut d = d.clone();
    let sign = book.sign(&d.sign);
    if let Some(s) = sign {
        d.files.extend(s.files.iter().cloned());
    }
    let d = &d;
    let files = d.files.iter().map(|f| store.file(&f.id).ok_or_else(|| format!("{}: {}", f.name, t("Der Anhang fehlt.", "The attachment is missing.")))).collect::<Res<Vec<_>>>()?;
    // A picture that is missing must not vanish silently from the letter.
    let mut pics = Vec::new();
    for p in d.pics.iter().filter(|p| d.body.contains(crate::sign::PIC) && d.design.as_ref().is_some_and(|x| x.pics.iter().any(|q| q.0 == p.id))) {
        pics.push((p.clone(), store.file(&p.id).ok_or_else(|| format!("{}: {}", p.name, t("Der Anhang fehlt.", "The attachment is missing.")))?));
    }
    pics.extend(sign.iter().flat_map(|s| &s.pics).filter_map(|p| Some((p.clone(), store.file(&p.id)?))));
    let (id, mut raw) = compose::build_signed(d, a, files, sign, pics)?;
    if d.encrypt == Some(true) {
        // Whatever goes wrong here stops the message. It never goes out open.
        let k = keys.ok_or_else(|| t("Die Mail sollte verschlüsselt werden, aber OpenPGP ist ausgeschaltet.", "The message was meant to be encrypted, but OpenPGP is switched off.").to_owned())?;
        if !d.bcc.trim().is_empty() {
            return Err(blind().to_owned().into());
        }
        raw = compose::seal(&Zeroizing::new(raw), k, &a.email, &to)?;
        if raw.len() > 25_000_000 {
            return Err(t("Verschlüsselt ist die Mail zu groß. Nimm kleinere Anhänge.", "Once encrypted the message is too large. Use smaller attachments.").to_owned().into());
        }
    }
    if let Some(h) = keys.and_then(|k| k.autocrypt(&a.email)) {
        raw.splice(0..0, h.into_bytes());
    }
    let raw = Zeroizing::new(raw);
    let at = sender_of(a).ok_or_else(|| t("Der Server zum Senden ist nicht bekannt.", "The server for sending is not known.").to_owned())?;
    let pass = store.password(&a.id)?;
    smtp::deliver(&at, a.login(), &pass, &a.email, &to, &raw)?;
    // From here on the message is out. A missing copy is only a note.
    Ok(match file_copy(a, &pass, sent, &id, &raw) {
        Ok(()) => None,
        Err(e) => Some(format!("{} {e}", t("Gesendet, aber die Kopie im Ordner „Gesendet“ hat nicht geklappt:", "Sent, but filing the copy failed:"))),
    })
}

fn file_copy(a: &Account, pass: &str, sent: Option<String>, id: &str, raw: &[u8]) -> Res<()> {
    let folder = sent.ok_or_else(|| t("Es gibt keinen solchen Ordner.", "There is no such folder.").to_owned())?;
    let mut c = Imap::connect(&a.host, a.port)?;
    c.login(a.login(), pass)?;
    // Some providers file a copy themselves, usually within a moment.
    std::thread::sleep(Duration::from_secs(2));
    c.examine(&folder)?;
    if !c.holds(id)? {
        c.file(&folder, raw)?;
    }
    c.logout();
    Ok(())
}
