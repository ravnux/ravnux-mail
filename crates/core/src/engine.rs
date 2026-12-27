//! Runs in the background: loads messages, checks them and stores them.

use crate::book::{Book, Then};
use crate::auth::{Checker, Sender};
use crate::compose::Draft;
use crate::desk::{self, Desk, Job};
use crate::discover::{self, Found};
use crate::imap::{self, Imap};
use crate::oauth::{self, Key as Access, Tokens};
use crate::net::Security;
use crate::message::{self, Entry, View};
use crate::moves::{self, Mover, Op, What};
use crate::pgp::Keys;
use crate::safety::Risk;
use crate::store::{self, Account, Config, Folder, Index, Role, Settings, Store};
use crate::{notify, t, update, util, Res};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender as Tx};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

/// Raised whenever entries hold more than before, so old ones are rebuilt.
const BUILD: u32 = 2;

/// Account, directory of the folder, UID.
pub type Key = (String, String, u32);

pub enum Cmd {
    Unlock(Option<Zeroizing<String>>),
    Create(Option<Zeroizing<String>>),
    Find(String),
    Add { label: String, email: String, host: String, port: u16, user: String, smtp: Option<String>, name: String, pass: Zeroizing<String> },
    /// Signs in on the page of Microsoft: label, address, name, number, settings.
    Microsoft { label: String, email: String, name: String, number: String, found: Found },
    /// The same once more for an existing account.
    Renew(String),
    /// Answer of the browser, and whether the account is new.
    Signed(Box<Account>, bool, Res<Tokens>),
    /// Stops waiting for the browser.
    Leave,
    Remove(String),
    Sync,
    Folder(String, String),
    /// The server says that something has changed in this folder.
    News(String, String),
    Read(Key),
    Trust(Key, bool),
    Settings(Settings),
    /// Name that recipients see, for one account.
    Name(String, String),
    /// Label, name, answer address and signature of an account.
    Account(Box<Account>),
    Password(String, Zeroizing<String>),
    /// Signatures, templates, contacts and rules.
    Book(Box<Book>),
    Contacts(Vec<crate::book::Contact>),
    /// This account comes first and is used for new messages.
    First(String),
    /// Stores the list of a folder after a change.
    Save((String, String)),
    /// Look for a new version now.
    Update,
    /// Result of a look for a new version.
    Looked(update::State),
    /// Answers as soon as everything before it is done.
    Settled(Tx<()>),
    /// What decrypting has shown, for the list.
    Opened(Key, Box<Entry>),
}

/// What was asked for outside of the window: by the symbol in the panel, a
/// note on the desktop or a second start of the program.
pub enum Call {
    Show,
    Mail(Key),
    Write(Box<Draft>),
    Quit,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Setup {
    #[default]
    Idle,
    Busy(String),
    /// Result for this address.
    Found(String, Found),
    NotFound(String, String),
    Failed(String),
    Done,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Phase {
    Starting,
    /// First start. The value says whether the keyring can be used.
    New { keyring: bool },
    Password,
    Failed(String),
    Ready,
}

#[derive(Clone, Default)]
pub struct Status {
    pub busy: bool,
    pub error: Option<String>,
    pub checked: Option<i64>,
    pub security: Option<Security>,
}

pub struct Shared {
    pub phase: Phase,
    /// Progress of the start in percent and the current step.
    pub progress: (u8, String),
    pub busy: bool,
    pub hint: Option<String>,
    /// The browser shows the page for signing in.
    pub waiting: bool,
    pub keyring: bool,
    pub accounts: Vec<Account>,
    pub settings: Settings,
    pub book: Arc<Book>,
    /// Pictures of signatures, ready to be shown.
    pub pics: HashMap<String, Arc<crate::picture::Pic>>,
    /// Files that were chosen for a signature. True for pictures.
    pub loaded: Vec<(bool, crate::compose::Attached)>,
    /// Pictures for the text of a letter, with the number of the letter.
    pub placed: Vec<(String, crate::compose::Attached)>,
    pub folders: HashMap<String, Vec<Folder>>,
    pub mails: HashMap<(String, String), Arc<Index>>,
    pub status: HashMap<String, Status>,
    pub setup: Setup,
    pub open: Option<(Key, Option<Arc<View>>)>,
    pub drafts: Vec<Draft>,
    /// Changes that still have to reach the server.
    pub ops: Vec<Op>,
    /// Unread messages in folders that are not loaded.
    pub unseen: HashMap<(String, String), u32>,
    pub outbox: Vec<(String, desk::State)>,
    /// Number of messages sent since the start.
    pub sent: u32,
    pub keys: Arc<Keys>,
    /// A file with a protected key, and whether a wrong password was tried.
    pub locked: Option<(Arc<Zeroizing<Vec<u8>>>, bool)>,
    /// Addresses whose key was looked for, and whether that still runs.
    pub asked: std::collections::HashMap<String, bool>,
    pub tool: desk::Outcome,
    pub update: update::State,
    /// Last successful and next look for a new version.
    pub looked: i64,
    pub look_next: Option<i64>,
    pub calls: Vec<Call>,
}

impl Default for Shared {
    fn default() -> Self {
        Shared {
            phase: Phase::Starting,
            progress: (0, String::new()),
            busy: false,
            hint: None,
            waiting: false,
            keyring: false,
            accounts: Vec::new(),
            settings: Settings::default(),
            book: Arc::default(),
            pics: HashMap::new(),
            loaded: Vec::new(),
            placed: Vec::new(),
            folders: HashMap::new(),
            mails: HashMap::new(),
            status: HashMap::new(),
            setup: Setup::Idle,
            open: None,
            drafts: Vec::new(),
            ops: Vec::new(),
            unseen: HashMap::new(),
            outbox: Vec::new(),
            sent: 0,
            keys: Arc::default(),
            locked: None,
            asked: Default::default(),
            tool: Default::default(),
            update: Default::default(),
            looked: 0,
            look_next: None,
            calls: Vec::new(),
        }
    }
}

pub struct Engine {
    pub shared: Arc<Mutex<Shared>>,
    tx: Tx<Cmd>,
    read: Tx<Key>,
    desk: Tx<Job>,
    mover: Tx<bool>,
    wake: Wake,
}

pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub(crate) type Wake = Arc<dyn Fn() + Send + Sync>;

impl Engine {
    pub fn start(wake: impl Fn() + Send + Sync + 'static) -> Engine {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let wake: Wake = Arc::new(wake);
        let (tx, rx) = channel();
        let (read, read_rx) = channel();
        let (desk, desk_rx) = channel();
        let slot: Slot = Arc::new(Mutex::new(None));
        let net = Arc::new(Mutex::new(()));
        let (mover, mover_rx) = channel();
        {
            let m = Mover { s: shared.clone(), wake: wake.clone(), slot: slot.clone(), engine: tx.clone(), net: net.clone(), read: read.clone() };
            std::thread::spawn(move || m.run(mover_rx));
        }
        {
            let d = Desk { s: shared.clone(), wake: wake.clone(), slot: slot.clone(), me: desk.clone(), engine: tx.clone() };
            std::thread::spawn(move || d.run(desk_rx));
        }
        {
            let (s, w, k, d) = (shared.clone(), wake.clone(), slot.clone(), desk.clone());
            let (me, n) = (tx.clone(), net.clone());
            std::thread::spawn(move || Worker { me, net: n, s, wake: w, slot: k, desk: d, store: None, conf: Config::default(), dns: Checker::default(), looked: None, watch: Default::default(), stop: Default::default() }.run(rx));
        }
        {
            let (s, w, tx) = (shared.clone(), wake.clone(), tx.clone());
            std::thread::spawn(move || reader(s, w, slot, read_rx, tx));
        }
        Engine { shared, tx, read, desk, mover, wake }
    }

    pub fn call(&self, c: Call) {
        lock(&self.shared).calls.push(c);
        (self.wake)();
    }

    /// Unread messages in all inboxes.
    pub fn unread(&self) -> usize {
        let g = lock(&self.shared);
        let inbox = |a: &str, d: &str| g.folders.get(a).is_some_and(|l| l.iter().any(|f| f.dir == d && f.role == Role::Inbox));
        g.mails.iter().filter(|(k, _)| inbox(&k.0, &k.1)).flat_map(|(_, i)| i.mails.values()).filter(|e| !e.seen && !e.gone).count()
    }

    /// The window is gone. What it showed does not stay in memory.
    pub fn forget(&self) {
        let mut g = lock(&self.shared);
        (g.open, g.locked, g.tool, g.setup) = (None, None, Default::default(), Setup::Idle);
    }

    pub fn desk_sender(&self) -> Tx<Job> {
        self.desk.clone()
    }

    pub fn desk(&self, j: Job) {
        let _ = self.desk.send(j);
    }

    pub fn send(&self, c: Cmd) {
        if let Cmd::Read(k) = &c {
            lock(&self.shared).open = Some((k.clone(), None));
            let _ = self.read.send(k.clone());
            return;
        }
        let _ = self.tx.send(c);
    }

    /// Marks, moves or deletes messages. The lists change at once, the server
    /// follows. The result can be used to take it back.
    pub fn act(&self, keys: &[Key], what: What) -> Vec<String> {
        let (ids, at) = moves::note(&mut lock(&self.shared), keys, &what);
        self.changed(at);
        ids
    }

    /// Takes one attachment out of a message. Nothing if it is too late.
    pub fn strip(&self, k: &Key, which: usize, trash: &str) -> Option<String> {
        let id = moves::strip(&mut lock(&self.shared), k, which, trash);
        if id.is_some() {
            self.changed(vec![(k.0.clone(), k.1.clone())]);
        }
        id
    }

    /// False if it was too late.
    pub fn undo(&self, ids: &[String]) -> bool {
        let at = moves::undo(&mut lock(&self.shared), ids);
        let ok = !at.is_empty();
        self.changed(at);
        ok
    }

    /// Carries out everything that is waiting without delay.
    pub fn flush(&self) {
        let _ = self.mover.send(true);
    }

    /// Waits a moment until everything that was handed over is stored.
    pub fn settle(&self) {
        let (t, r) = channel::<()>();
        self.desk(Job::Settled(t.clone()));
        self.send(Cmd::Settled(t));
        let _ = r.recv_timeout(Duration::from_secs(4));
    }

    fn changed(&self, at: Vec<(String, String)>) {
        for a in at {
            let _ = self.tx.send(Cmd::Save(a));
        }
        let _ = self.mover.send(false);
    }
}

pub(crate) type Slot = Arc<Mutex<Option<Arc<Store>>>>;

/// Opens messages in its own thread, so reading never waits for the network.
fn reader(s: Arc<Mutex<Shared>>, wake: Wake, slot: Slot, rx: Receiver<Key>, tx: Tx<Cmd>) {
    while let Ok(mut k) = rx.recv() {
        while let Ok(n) = rx.try_recv() {
            k = n;
        }
        let Some(store) = lock(&slot).clone() else { continue };
        let (validity, keys, own, old, show) = {
            let g = lock(&s);
            let i = g.mails.get(&(k.0.clone(), k.1.clone()));
            (i.map(|i| i.validity).unwrap_or(0), g.settings.pgp.then(|| g.keys.clone()), g.accounts.iter().find(|a| a.id == k.0).map(|a| a.email.clone()).unwrap_or_default(), i.and_then(|i| i.mails.get(&k.2)).cloned().unwrap_or_default(), g.settings.pictures)
        };
        let pics = show && old.level() < Risk::Danger;
        let raw = store.mail(&k.0, &k.1, validity, k.2).map(Zeroizing::new);
        let v = raw.and_then(|r| match keys {
            Some(keys) => message::open(&r, &own, old.sender.clone(), old.refused, &keys, pics).map(|(v, e)| {
                if let Some(e) = e.filter(|_| !old.opened) {
                    let _ = tx.send(Cmd::Opened(k.clone(), Box::new(e)));
                }
                v
            }),
            None => message::view(&r, pics),
        }).unwrap_or_default();
        let mut g = lock(&s);
        if g.open.as_ref().is_some_and(|o| o.0 == k) {
            let v = Arc::new(v);
            g.open = Some((k, Some(v.clone())));
            drop(g);
            wake();
            // A virus scanner may take its time, so it comes afterwards.
            let (s, wake) = (s.clone(), wake.clone());
            std::thread::spawn(move || {
                for f in v.files.iter().take(40) {
                    let on = lock(&s).open.as_ref().is_some_and(|o| o.1.as_ref().is_some_and(|x| Arc::ptr_eq(x, &v)));
                    let Some(a) = on.then(|| crate::scan::clam(&f.data)).flatten() else { return };
                    let _ = f.virus.set(a);
                    wake();
                }
            });
            continue;
        }
        drop(g);
        wake();
    }
}

fn twice() -> String {
    t("Dieses Konto gibt es schon.", "This account already exists.").into()
}

fn blank(label: String, email: String, (host, port): (String, u16), user: String, smtp: Option<String>, name: &str) -> Account {
    Account { id: store::new_id(), label, email, host, port, user, smtp, name: util::cut(&util::clean(name), 80), reply_to: String::new(), signature: String::new(), sign_new_only: false, sign_new: String::new(), sign_answer: String::new(), microsoft: String::new() }
}

struct Worker {
    me: Tx<Cmd>,
    net: Arc<Mutex<()>>,
    s: Arc<Mutex<Shared>>,
    wake: Wake,
    slot: Slot,
    desk: Tx<Job>,
    store: Option<Arc<Store>>,
    conf: Config,
    dns: Checker,
    /// Last try to look for a new version since the start.
    looked: Option<Instant>,
    watch: crate::watch::Watch,
    /// Ends the wait for the browser.
    stop: Arc<AtomicBool>,
}

fn role(raw: &str, flags: &[String]) -> Role {
    if raw.eq_ignore_ascii_case("INBOX") {
        return Role::Inbox;
    }
    let f = |x: &str| flags.iter().any(|y| y == x);
    let last = imap::folder_name(raw).to_lowercase();
    let last = last.rsplit(['/', '.']).next().unwrap_or_default().to_owned();
    let n = |l: &[&str]| l.contains(&last.as_str());
    if f("\\sent") || n(&["sent", "gesendet", "sent items", "sent messages", "gesendete objekte", "gesendete elemente"]) {
        Role::Sent
    } else if f("\\drafts") || n(&["drafts", "entwürfe", "entwurf"]) {
        Role::Drafts
    } else if f("\\junk") || n(&["junk", "spam", "spamverdacht", "junk-e-mail", "junk mail"]) {
        Role::Junk
    } else if f("\\trash") || n(&["trash", "papierkorb", "gelöscht", "gelöschte objekte", "deleted items", "deleted messages"]) {
        Role::Trash
    } else if f("\\archive") || f("\\all") || n(&["archive", "archiv", "archives"]) {
        Role::Archive
    } else {
        Role::Other
    }
}

impl Worker {
    fn put(&self, f: impl FnOnce(&mut Shared)) {
        f(&mut lock(&self.s));
        (self.wake)();
    }

    fn step(&self, p: u8, text: &str) {
        self.put(|s| s.progress = (p, text.to_owned()));
    }

    fn run(mut self, rx: Receiver<Cmd>) {
        self.step(10, t("Suche den Schlüsselbund", "Looking for the keyring"));
        match store::state() {
            store::State::New => {
                let keyring = crate::secret::works();
                self.step(100, t("Bereit zum Einrichten", "Ready to set up"));
                self.put(|s| s.phase = Phase::New { keyring });
            }
            store::State::Password => {
                self.step(100, t("Bitte entsperren", "Please unlock"));
                self.put(|s| s.phase = Phase::Password);
            }
            store::State::Keyring => self.unlock(Store::open(None)),
        }
        let every = |w: &Worker| Duration::from_secs(u64::from(w.conf.settings.minutes.clamp(1, 1440)) * 60);
        let mut last = Instant::now();
        loop {
            if self.store.is_some() {
                self.watch.set(&self.conf.accounts, self.conf.settings.push, &self.s, &self.slot, &self.me);
            }
            let look = self.look_wait();
            let at = look.map(|w| util::now() + w.as_secs() as i64);
            if lock(&self.s).look_next.unwrap_or(0).abs_diff(at.unwrap_or(0)) > 1 {
                self.put(|s| s.look_next = at);
            }
            let next = last + every(&self);
            let wait = next.saturating_duration_since(Instant::now());
            match rx.recv_timeout(look.map_or(wait, |l| l.min(wait))) {
                Ok(c) => {
                    if matches!(c, Cmd::Sync) {
                        last = Instant::now();
                    }
                    self.handle(c);
                }
                Err(RecvTimeoutError::Timeout) if Instant::now() < next => self.look(),
                Err(RecvTimeoutError::Timeout) => {
                    last = Instant::now();
                    self.sync_all();
                }
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }

    fn handle(&mut self, c: Cmd) {
        match c {
            Cmd::Unlock(p) => {
                self.put(|s| (s.busy, s.hint) = (true, None));
                self.unlock(Store::open(p.as_ref().map(|p| p.as_str())));
            }
            Cmd::Create(p) => {
                self.put(|s| (s.busy, s.hint) = (true, None));
                self.unlock(Store::create(p.as_ref().map(|p| p.as_str())));
            }
            Cmd::Find(a) => {
                self.put(|s| s.setup = Setup::Busy(t("Suche den Server …", "Looking for the server …").into()));
                let r = discover::find(&a, &self.dns);
                self.put(|s| {
                    s.setup = match r {
                        Ok(f) => Setup::Found(a, f),
                        Err(e) => Setup::NotFound(a, e),
                    }
                });
            }
            Cmd::Add { label, email, host, port, user, smtp, name, pass } => {
                self.put(|s| s.setup = Setup::Busy(t("Melde mich an …", "Signing in …").into()));
                let r = self.add(blank(label, email, (host, port), user, smtp, &name), &Access::Password(pass.clone()), |s, a| s.save_password(&a.id, &a.email, &pass));
                self.added(r);
            }
            Cmd::Microsoft { label, email, name, number, found } => {
                if self.conf.accounts.iter().any(|x| x.email.eq_ignore_ascii_case(&email)) {
                    self.put(|s| s.setup = Setup::Failed(twice()));
                    return;
                }
                let mut a = blank(label, email, (found.host, found.port), String::new(), found.smtp, &name);
                a.microsoft = number;
                self.browser(a, true);
            }
            Cmd::Renew(id) => {
                if let Some(a) = self.conf.accounts.iter().find(|a| a.id == id && !a.microsoft.is_empty()).cloned() {
                    self.browser(a, false);
                }
            }
            Cmd::Leave => {
                self.stop.store(true, Ordering::Relaxed);
                self.put(|s| (s.setup, s.waiting) = (Setup::Idle, false));
            }
            Cmd::Signed(a, new, r) => {
                self.put(|s| s.waiting = false);
                match r {
                    // Given up on purpose.
                    Err(e) if e.is_empty() => {}
                    r if new => {
                        self.put(|s| s.setup = Setup::Busy(t("Melde mich an …", "Signing in …").into()));
                        let r = r.and_then(|k| self.add(*a, &k.key(), |s, a| oauth::keep(s, &a.id, &k)));
                        self.added(r);
                    }
                    r => {
                        let r = r.and_then(|k| {
                            oauth::enter_with(&a, &k.key())?.logout();
                            oauth::keep(self.store.as_deref().ok_or("store")?, &a.id, &k)
                        });
                        let ok = r.is_ok();
                        self.put(|s| s.hint = Some(r.err().unwrap_or_else(|| t("Du bist wieder angemeldet.", "You are signed in again.").into())));
                        if ok {
                            self.sync(&a.id);
                        }
                    }
                }
            }
            Cmd::Remove(id) => {
                let old = self.conf.accounts.clone();
                self.conf.accounts.retain(|a| a.id != id);
                if self.save_conf() {
                    if let Some(s) = &self.store {
                        s.drop_account(&id);
                    }
                    let l = self.conf.accounts.clone();
                    self.put(|s| {
                        s.accounts = l;
                        s.folders.remove(&id);
                        s.status.remove(&id);
                        s.mails.retain(|k, _| k.0 != id);
                        s.ops.retain(|o| o.account != id);
                        s.open = None;
                    });
                } else {
                    self.conf.accounts = old;
                }
            }
            Cmd::Sync => self.sync_all(),
            Cmd::Folder(a, dir) => {
                if let Some(s) = &self.store {
                    let i = Arc::new(s.index(&a, &dir));
                    self.put(|x| {
                        x.mails.entry((a.clone(), dir.clone())).or_insert(i);
                    });
                }
                self.sync_one(&a, Some(&dir));
            }
            Cmd::News(a, dir) => self.sync_one(&a, Some(&dir)),
            Cmd::Read(_) => {}
            Cmd::Settled(t) => drop(t),
            Cmd::Save(at) => self.save(&at),
            Cmd::Opened(k, n) => self.change(&k, |e| {
                e.reveal(&n);
                true
            }, true),
            Cmd::Trust(k, on) => self.change(&k, |e| std::mem::replace(&mut e.trusted, on) != on, false),
            Cmd::Name(id, name) => {
                if let Some(a) = self.conf.accounts.iter_mut().find(|a| a.id == id) {
                    a.name = util::cut(&util::clean(&name), 80);
                    self.save_conf();
                    let l = self.conf.accounts.clone();
                    self.put(|s| s.accounts = l);
                }
            }
            Cmd::Account(n) => {
                if let Some(a) = self.conf.accounts.iter_mut().find(|a| a.id == n.id) {
                    let label = util::cut(&util::clean(&n.label), 40);
                    a.label = if label.is_empty() { a.email.clone() } else { label };
                    a.name = util::cut(&util::clean(&n.name), 80);
                    a.reply_to = util::cut(&util::clean(&n.reply_to), 300);
                    (a.sign_new, a.sign_answer) = (n.sign_new.clone(), n.sign_answer.clone());
                    self.save_conf();
                    let l = self.conf.accounts.clone();
                    self.put(|s| s.accounts = l);
                }
            }
            Cmd::Book(b) => self.keep(*b),
            Cmd::Contacts(l) => {
                let mut b = self.conf.book.clone();
                let n = l.len();
                for c in l {
                    match b.contacts.iter_mut().find(|x| !c.email.is_empty() && x.email.eq_ignore_ascii_case(&c.email)) {
                        Some(x) => {
                            if !c.phone.is_empty() {
                                x.phone = c.phone;
                            }
                            if !c.name.is_empty() {
                                x.name = c.name;
                            }
                        }
                        None => b.contacts.push(c),
                    }
                }
                self.keep(b);
                self.put(|s| s.hint = Some(t("{} Kontakte übernommen", "{} contacts taken over").replace("{}", &n.to_string())));
            }
            Cmd::First(id) => {
                if let Some(i) = self.conf.accounts.iter().position(|a| a.id == id) {
                    let a = self.conf.accounts.remove(i);
                    self.conf.accounts.insert(0, a);
                    self.save_conf();
                    let l = self.conf.accounts.clone();
                    self.put(|s| s.accounts = l);
                }
            }
            Cmd::Password(id, pass) => {
                // The new password is stored only after the server accepts it.
                let r = (|| -> Res<()> {
                    let a = self.conf.accounts.iter().find(|a| a.id == id).ok_or("id")?;
                    oauth::enter_with(a, &Access::Password(pass.clone()))?.logout();
                    self.store.as_ref().ok_or("store")?.save_password(&a.id, &a.email, &pass)
                })();
                let ok = r.is_ok();
                self.put(|s| s.hint = Some(r.err().unwrap_or_else(|| t("Das neue Passwort ist gespeichert.", "The new password is stored.").into())));
                if ok {
                    self.sync(&id);
                }
            }
            Cmd::Settings(n) => {
                if !n.updates {
                    self.put(|s| s.update = update::State::Unknown);
                }
                self.conf.settings = n;
                self.save_conf();
                self.put(|s| s.settings = n);
            }
            Cmd::Update => self.look(),
            Cmd::Looked(r) => {
                if !matches!(r, update::State::Failed(_)) {
                    self.conf.looked = util::now();
                    self.save_conf();
                }
                let at = self.conf.looked;
                self.put(|s| {
                    s.looked = at;
                    s.update = r;
                });
            }
        }
    }

    /// Time until the next look for a new version.
    fn look_wait(&self) -> Option<Duration> {
        let c = &self.conf;
        if self.store.is_none() || !c.settings.updates {
            return None;
        }
        let now = util::now();
        let rest = if c.looked > now { 0 } else { (c.looked + c.settings.every() - now).max(0) } as u64;
        Some(Duration::from_secs(match self.looked.map(|l| l.elapsed().as_secs()) {
            None if c.settings.at_start => 0,
            None => rest,
            // After a failure it tries again soon, but never without a pause.
            Some(s) => rest.max(300u64.saturating_sub(s)),
        }))
    }

    fn look(&mut self) {
        self.looked = Some(Instant::now());
        self.put(|s| s.update = update::State::Busy);
        let me = self.me.clone();
        std::thread::spawn(move || {
            let _ = me.send(Cmd::Looked(update::check()));
        });
    }

    /// Stores signatures, contacts and rules, and drops files that no
    /// signature needs any more.
    fn keep(&mut self, b: Book) {
        let ids = |b: &Book| b.signs.iter().flat_map(|s| s.pics.iter().chain(&s.files)).map(|f| f.id.clone()).collect::<Vec<_>>();
        let new = ids(&b);
        let gone: Vec<String> = ids(&self.conf.book).into_iter().filter(|i| !new.contains(i)).collect();
        let old = std::mem::replace(&mut self.conf.book, b);
        if !self.save_conf() {
            self.conf.book = old;
            return;
        }
        let b = Arc::new(self.conf.book.clone());
        self.put(|s| s.book = b);
        if !gone.is_empty() {
            let _ = self.desk.send(Job::DropFiles(gone));
        }
    }

    /// Signatures of earlier versions become designed ones.
    fn renew_signs(&mut self) {
        let mut new = false;
        for a in &mut self.conf.accounts {
            let old = std::mem::take(&mut a.signature);
            if old.trim().is_empty() {
                continue;
            }
            let s = crate::sign::Sign { id: store::new_id(), name: a.label.clone(), html: crate::sign::Rich::plain(old.trim_end()).html(), ..Default::default() };
            a.sign_new.clone_from(&s.id);
            if !a.sign_new_only {
                a.sign_answer.clone_from(&s.id);
            }
            self.conf.book.signs.push(s);
            new = true;
        }
        if new {
            if let Some(Err(e)) = self.store.as_ref().map(|s| s.save_config(&self.conf)) {
                self.put(|s| s.hint = Some(e));
            }
        }
    }

    /// Applies the rules of the user to new messages.
    fn sort(&self, a: &Account, dir: &str, new: &[(u32, Entry)]) -> Vec<u32> {
        let mut moved = Vec::new();
        let mut g = lock(&self.s);
        let folders = g.folders.get(&a.id).cloned().unwrap_or_default();
        let with = |r: Role| folders.iter().find(|f| f.role == r).map(|f| f.dir.clone());
        for (u, e) in new {
            let k = [(a.id.clone(), dir.to_owned(), *u)];
            let mut todo = self.conf.book.sort(e);
            if todo.is_empty() && self.conf.settings.junk && e.level() == Risk::Danger {
                todo.push(Then::Junk);
            }
            for x in todo {
                let to = match &x {
                    Then::Read => {
                        moves::note(&mut g, &k, &What::Seen(true));
                        continue;
                    }
                    Then::Star => {
                        moves::note(&mut g, &k, &What::Star(true));
                        continue;
                    }
                    Then::Archive => with(Role::Archive),
                    Then::Junk => with(Role::Junk),
                    Then::Trash => with(Role::Trash),
                    Then::Folder(n) => folders.iter().find(|f| f.name == *n).map(|f| f.dir.clone()),
                };
                // The first rule that moves a message wins.
                if let Some(to) = to {
                    moves::note(&mut g, &k, &What::Move(to));
                    moved.push(*u);
                    break;
                }
            }
        }
        moved
    }

    fn save_conf(&self) -> bool {
        match self.store.as_ref().map(|s| s.save_config(&self.conf)) {
            Some(Err(e)) => {
                self.put(|s| s.hint = Some(e));
                false
            }
            _ => true,
        }
    }

    /// Changes what is stored on this computer, never the server.
    fn change(&self, k: &Key, f: impl FnOnce(&mut Entry) -> bool, words: bool) {
        let at = (k.0.clone(), k.1.clone());
        let hit = lock(&self.s).mails.get_mut(&at).is_some_and(|i| Arc::make_mut(i).mails.get_mut(&k.2).is_some_and(f));
        if hit {
            self.save(&at);
            if words {
                let i = lock(&self.s).mails.get(&at).cloned();
                if let (Some(st), Some(i)) = (&self.store, i) {
                    let _ = st.save_words(&at.0, &at.1, &i);
                }
            }
            (self.wake)();
        }
    }

    fn save(&self, at: &(String, String)) {
        let i = lock(&self.s).mails.get(at).cloned();
        if let (Some(st), Some(i)) = (&self.store, i) {
            if let Err(e) = st.save_index(&at.0, &at.1, &i) {
                self.put(|s| s.hint = Some(e));
            }
        }
    }

    /// Reads old entries again when this version knows more about messages.
    fn renew(&self, store: &Store, a: &Account, f: &Folder, idx: &mut Index) {
        if idx.build >= BUILD {
            return;
        }
        for (u, e) in &mut idx.mails {
            if e.header_only || e.outgoing != matches!(f.role, Role::Sent | Role::Drafts) {
                continue;
            }
            let Some(raw) = store.mail(&a.id, &f.dir, idx.validity, *u) else { continue };
            let old = std::mem::take(e);
            let mut n = message::entry(&raw, &a.email, old.sender.clone(), old.refused);
            if old.outgoing {
                n = n.own();
            }
            (n.seen, n.star, n.trusted, n.size) = (old.seen, old.star, old.trusted, old.size);
            if old.opened {
                n.reveal(&old);
            }
            *e = n;
        }
        idx.build = BUILD;
        let _ = store.save_index(&a.id, &f.dir, idx).and_then(|_| store.save_words(&a.id, &f.dir, idx));
    }

    fn unlock(&mut self, r: Res<Store>) {
        let store = match r {
            Ok(s) => Arc::new(s),
            Err(e) => {
                return self.put(|s| {
                    s.busy = false;
                    match s.phase {
                        Phase::Starting => s.phase = Phase::Failed(e),
                        _ => s.hint = Some(e),
                    }
                })
            }
        };
        self.step(40, t("Entschlüssele die Einstellungen", "Decrypting the settings"));
        self.conf = match store.config() {
            Ok(c) => c,
            Err(e) => return self.put(|s| s.phase = Phase::Failed(e)),
        };
        let keys = match store.keys() {
            Ok(k) => Arc::new(k),
            Err(e) => return self.put(|s| s.phase = Phase::Failed(e)),
        };
        let n = self.conf.accounts.len().max(1);
        for (i, a) in self.conf.accounts.iter().enumerate() {
            self.step((50 + 45 * i / n) as u8, &format!("{} {}", t("Lade Mails von", "Loading messages of"), a.label));
            let folders = store.folders(&a.id);
            let lists: Vec<_> = folders.iter().filter(|f| matches!(f.role, Role::Inbox | Role::Sent)).map(|f| {
                let mut i = store.index(&a.id, &f.dir);
                self.renew(&store, a, f, &mut i);
                (f.dir.clone(), Arc::new(i))
            }).collect();
            self.put(|s| {
                s.folders.insert(a.id.clone(), folders);
                for (d, i) in lists {
                    s.mails.insert((a.id.clone(), d), i);
                }
            });
        }
        let ops = store.ops();
        self.put(|s| s.ops = ops);
        *lock(&self.slot) = Some(store.clone());
        let (set, k, looked) = (self.conf.settings, store.keyring(), self.conf.looked);
        self.store = Some(store);
        self.renew_signs();
        lock(&self.s).book = Arc::new(self.conf.book.clone());
        let _ = self.desk.send(Job::Load);
        let l2 = self.conf.accounts.clone();
        let b = Arc::new(self.conf.book.clone());
        self.put(|s| {
            s.book = b;
            s.accounts = l2;
            s.keys = keys;
            s.settings = set;
            s.looked = looked;
            s.keyring = k;
            s.busy = false;
            s.progress = (100, t("Fertig", "Ready").into());
            s.phase = Phase::Ready;
        });
        self.sync_all();
    }

    /// Waits for the browser on the side, so mail keeps coming in meanwhile.
    fn browser(&mut self, a: Account, new: bool) {
        self.stop.store(true, Ordering::Relaxed);
        self.stop = Default::default();
        self.put(|s| {
            s.waiting = true;
            if new {
                s.setup = Setup::Busy(t("Warte auf die Anmeldung in deinem Browser …", "Waiting for the sign-in in your browser …").into());
            }
        });
        let (stop, me) = (self.stop.clone(), self.me.clone());
        std::thread::spawn(move || {
            let r = oauth::sign_in(&a.microsoft, &a.email, &stop);
            // A newer attempt or a cancelled one speaks for itself.
            if !stop.load(Ordering::Relaxed) {
                let _ = me.send(Cmd::Signed(Box::new(a), new, r));
            }
        });
    }

    fn added(&mut self, r: Res<String>) {
        match r {
            Ok(id) => {
                self.put(|s| s.setup = Setup::Done);
                self.sync(&id);
            }
            Err(e) => self.put(|s| s.setup = Setup::Failed(e)),
        }
    }

    fn add(&mut self, mut a: Account, key: &Access, keep: impl FnOnce(&Store, &Account) -> Res<()>) -> Res<String> {
        let store = self.store.clone().ok_or("store")?;
        if self.conf.accounts.iter().any(|x| x.email.eq_ignore_ascii_case(&a.email)) {
            return Err(twice());
        }
        oauth::enter_with(&a, key)?.logout();
        let id = a.id.clone();
        keep(&store, &a)?;
        a.label = if a.label.trim().is_empty() { a.email.clone() } else { util::cut(&util::clean(&a.label), 40) };
        self.conf.accounts.push(a);
        if let Err(e) = store.save_config(&self.conf) {
            self.conf.accounts.pop();
            store.drop_account(&id);
            return Err(e);
        }
        let l = self.conf.accounts.clone();
        self.put(|s| s.accounts = l);
        Ok(id)
    }

    fn sync_all(&mut self) {
        for a in self.conf.accounts.clone() {
            self.sync(&a.id);
        }
    }

    fn sync(&mut self, id: &str) {
        self.sync_one(id, None);
    }

    fn sync_one(&mut self, id: &str, dir: Option<&str>) {
        let Some(a) = self.conf.accounts.iter().find(|a| a.id == id).cloned() else { return };
        self.put(|s| s.status.entry(a.id.clone()).or_default().busy = true);
        let r = self.fetch(&a, dir);
        self.put(|s| {
            let st = s.status.entry(a.id.clone()).or_default();
            st.busy = false;
            match r {
                Ok(sec) => *st = Status { checked: Some(util::now()), security: Some(sec), ..Default::default() },
                Err(e) => st.error = Some(e),
            }
        });
    }

    fn fetch(&self, a: &Account, dir: Option<&str>) -> Res<Security> {
        let store = self.store.clone().ok_or("store")?;
        let mut c = oauth::enter(&store, a)?;
        let security = c.security.clone();
        self.put(|s| s.status.entry(a.id.clone()).or_default().security = Some(security.clone()));

        let old = store.folders(&a.id);
        let mut folders: Vec<Folder> = Vec::new();
        for r in c.folders()? {
            if r.flags.iter().any(|f| f == "\\noselect" || f == "\\nonexistent") {
                continue;
            }
            let dir = old.iter().find(|o| o.raw == r.raw).map(|o| o.dir.clone()).unwrap_or_else(store::new_id);
            folders.push(Folder { name: imap::folder_name(&r.raw), role: role(&r.raw, &r.flags), raw: r.raw, dir });
        }
        folders.sort_by_key(|f| (f.role, f.name.to_lowercase()));
        if folders != old {
            store.save_folders(&a.id, &folders)?;
            for o in old.iter().filter(|o| !folders.iter().any(|f| f.dir == o.dir)) {
                store.drop_folder(&a.id, &o.dir);
            }
            self.put(|s| {
                s.mails.retain(|k, _| k.0 != a.id || folders.iter().any(|f| f.dir == k.1));
                s.folders.insert(a.id.clone(), folders.clone());
            });
        }
        let mut new = Vec::new();
        for f in folders.iter().filter(|f| match dir {
            Some(d) => f.dir == d,
            None => matches!(f.role, Role::Inbox | Role::Sent),
        }) {
            new.extend(self.folder(&store, a, f, &mut c)?);
        }
        if !new.is_empty() && self.conf.settings.notify {
            let (s, wake) = (self.s.clone(), self.wake.clone());
            notify::show(new, self.conf.settings.notify_text, move |one| {
                let mut g = lock(&s);
                let key = one.and_then(|e| g.mails.iter().find_map(|(k, i)| i.mails.iter().find(|(_, x)| !x.gone && (x.date, &x.from_addr, &x.subject) == (e.date, &e.from_addr, &e.subject)).map(|(u, _)| (k.0.clone(), k.1.clone(), *u))));
                g.calls.push(key.map_or(Call::Show, Call::Mail));
                drop(g);
                wake();
            });
        }
        if dir.is_none() {
            let mut n = HashMap::new();
            for f in folders.iter().filter(|f| matches!(f.role, Role::Other | Role::Archive | Role::Junk)).take(40) {
                if let Ok(x) = c.unseen(&f.raw) {
                    n.insert((a.id.clone(), f.dir.clone()), x);
                }
            }
            self.put(|s| {
                s.unseen.retain(|k, _| k.0 != a.id);
                s.unseen.extend(n);
            });
        }
        c.logout();
        Ok(security)
    }

    fn folder(&self, store: &Store, a: &Account, f: &Folder, c: &mut Imap) -> Res<Vec<Entry>> {
        // Changes wait meanwhile, so an old answer never undoes a new mark.
        let _net = lock(&self.net);
        let at = (a.id.clone(), f.dir.clone());
        let (total, validity) = c.examine(&f.raw)?;
        let mut idx = lock(&self.s).mails.get(&at).map(|i| (**i).clone()).unwrap_or_else(|| store.index(&a.id, &f.dir));
        if idx.validity != validity {
            // The server numbers its messages anew, everything stored is void.
            store.drop_folder(&a.id, &f.dir);
            idx = Index { validity, build: BUILD, synced: true, ..Default::default() };
            self.put(|s| {
                s.mails.insert(at.clone(), Arc::new(idx.clone()));
                s.ops.retain(|o| o.account != at.0 || o.dir != at.1);
            });
        }
        let known = !idx.mails.is_empty();
        self.renew(store, a, f, &mut idx);
        let own = matches!(f.role, Role::Sent | Role::Drafts);
        if own {
            for e in idx.mails.values_mut().filter(|e| !e.outgoing) {
                *e = std::mem::take(e).own();
            }
        }
        let mut list = c.newest(total, self.conf.settings.keep.clamp(100, 5_000))?;
        list.retain(|m| !m.deleted);
        let mut late = Vec::new();
        {
            let mut g = lock(&self.s);
            let mark = g.settings.mark_server;
            if let Some(i) = g.mails.get(&at).filter(|i| i.validity == validity) {
                carry(i, &mut idx);
            }
            let open = |u: u32, k: fn(&What) -> bool| g.ops.iter().any(|o| o.account == at.0 && o.dir == at.1 && k(&o.what) && o.uids.contains(&u));
            idx.total = total;
            let gone: Vec<u32> = idx.mails.keys().filter(|u| !list.iter().any(|m| m.uid == **u)).copied().collect();
            for u in gone {
                idx.mails.remove(&u);
                store.drop_mail(&a.id, &f.dir, validity, u);
            }
            for m in &list {
                let Some(e) = idx.mails.get_mut(&m.uid) else { continue };
                if !idx.synced || !mark {
                    // Read here before this program could tell the server.
                    if mark && e.seen && !m.seen {
                        late.push((at.0.clone(), at.1.clone(), m.uid));
                    }
                    e.seen |= m.seen;
                } else if !open(m.uid, What::is_seen) {
                    e.seen = m.seen;
                }
                if !open(m.uid, What::is_star) {
                    e.star = m.star;
                }
                e.gone = open(m.uid, What::leaves);
                e.cut = g.ops.iter().filter(|o| o.account == at.0 && o.dir == at.1 && o.uids.contains(&m.uid)).find_map(|o| if let What::Strip(l, _) = &o.what { Some(l.clone()) } else { None }).unwrap_or_default();
            }
            idx.synced = true;
            if !late.is_empty() {
                let uids = late.iter().map(|k| k.2).collect();
                g.ops.push(Op { id: store::new_id(), account: at.0.clone(), dir: at.1.clone(), validity, uids, what: What::Seen(true), due: util::now(), running: false });
            }
            g.mails.insert(at.clone(), Arc::new(idx.clone()));
        }
        store.save_index(&at.0, &at.1, &idx)?;
        (self.wake)();
        let mut fresh = Vec::new();

        let mut new: Vec<_> = list.iter().filter(|m| !idx.mails.contains_key(&m.uid)).collect();
        new.sort_by_key(|m| std::cmp::Reverse(m.uid));
        let (small, big): (Vec<_>, Vec<_>) = new.into_iter().partition(|m| m.size <= imap::MAX_MAIL);
        let mut batches: Vec<(Vec<&imap::Meta>, bool)> = Vec::new();
        let mut sum = 0u64;
        for m in small {
            sum += m.size as u64;
            match batches.last_mut() {
                Some(b) if b.0.len() < 25 && sum < 20_000_000 => b.0.push(m),
                _ => {
                    sum = m.size as u64;
                    batches.push((vec![m], false));
                }
            }
        }
        batches.extend(big.chunks(25).map(|c| (c.to_vec(), true)));
        for (b, header) in batches {
            let uids: Vec<u32> = b.iter().map(|m| m.uid).collect();
            let mut got = Vec::new();
            c.load(&uids, header, |u, raw| {
                store.save_mail(&a.id, &f.dir, validity, u, &raw)?;
                got.push((u, Arc::new(raw)));
                Ok(())
            })?;
            let check = self.check(got.iter().map(|g| g.1.clone()).collect(), header || own);
            for ((u, raw), (sender, refused)) in got.into_iter().zip(check) {
                let mut e = message::entry(&raw, &a.email, sender, refused);
                if own {
                    e = e.own();
                }
                if let Some(m) = b.iter().find(|m| m.uid == u) {
                    (e.seen, e.star, e.size, e.header_only) = (m.seen, m.star, m.size, header);
                }
                if known && f.role == Role::Inbox && !e.seen {
                    fresh.push((u, e.clone()));
                }
                idx.mails.insert(u, e);
            }
            self.share(store, &at, &mut idx)?;
            store.save_words(&at.0, &at.1, &idx)?;
        }

        // Messages that arrived without a connection to the DNS are checked now.
        let open: Vec<u32> = idx.mails.iter().rev().filter(|(_, e)| e.sender == Sender::Unknown && !e.header_only && !e.outgoing).map(|(u, _)| *u).take(25).collect();
        let raws: Vec<_> = open.into_iter().filter_map(|u| Some((u, Arc::new(store.mail(&a.id, &f.dir, validity, u)?)))).collect();
        if self.conf.settings.check_sender && !raws.is_empty() {
            let check = self.check(raws.iter().map(|r| r.1.clone()).collect(), false);
            for ((u, raw), (sender, refused)) in raws.into_iter().zip(check) {
                if sender == Sender::Unknown {
                    continue;
                }
                if let Some(o) = idx.mails.get_mut(&u) {
                    let old = std::mem::replace(o, message::entry(&raw, &a.email, sender, refused));
                    (o.seen, o.star, o.trusted, o.size) = (old.seen, old.star, old.trusted, old.size);
                    if old.opened {
                        o.reveal(&old);
                    }
                }
            }
            self.share(store, &at, &mut idx)?;
        }
        let moved = self.sort(a, &f.dir, &fresh);
        if !moved.is_empty() {
            let _ = self.me.send(Cmd::Save(at));
        }
        // Nobody wants to hear about messages that a rule has put away.
        Ok(fresh.into_iter().filter(|x| !moved.contains(&x.0)).map(|x| Entry { text: String::new(), ..x.1 }).collect())
    }

    fn check(&self, raws: Vec<Arc<Vec<u8>>>, header: bool) -> Vec<(Sender, bool)> {
        if header || !self.conf.settings.check_sender {
            return vec![(Sender::Unknown, false); raws.len()];
        }
        self.dns.check(raws)
    }

    fn share(&self, store: &Store, at: &(String, String), idx: &mut Index) -> Res<()> {
        self.put(|s| {
            if let Some(i) = s.mails.get(at) {
                carry(i, idx);
            }
            s.mails.insert(at.clone(), Arc::new(idx.clone()));
        });
        store.save_index(&at.0, &at.1, idx)
    }
}

/// Takes over what was changed in the window in the meantime.
fn carry(from: &Index, to: &mut Index) {
    for (u, e) in &from.mails {
        if let Some(o) = to.mails.get_mut(u) {
            (o.seen, o.star, o.gone, o.trusted) = (e.seen, e.star, e.gone, e.trusted);
            o.cut.clone_from(&e.cut);
            if e.opened && !o.opened {
                o.reveal(e);
            }
        }
    }
}
