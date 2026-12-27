//! Encrypted files below ~/.local/share/ravnux-mail, or below
//! %LOCALAPPDATA%\RAVNUX Mail on Windows.

use crate::compose::Draft;
use crate::message::Entry;
use crate::moves::Op;
use crate::pgp::Keys;
use crate::vault::{self, Vault};
use crate::{secret, t, util, Res};
use base64::prelude::*;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use zeroize::Zeroizing;

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Account {
    pub id: String,
    pub label: String,
    pub email: String,
    pub host: String,
    pub port: u16,
    /// Empty if the address is the login name.
    #[serde(default)]
    pub user: String,
    /// Server for sending, "host:port", with "+" for STARTTLS.
    #[serde(default)]
    pub smtp: Option<String>,
    /// Name that recipients see.
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub reply_to: String,
    #[serde(default)]
    /// Plain signature of earlier versions.
    pub signature: String,
    /// Leave the signature out of answers and forwarded messages.
    #[serde(default)]
    pub sign_new_only: bool,
    /// Number of the signature for new messages and for answers.
    #[serde(default)]
    pub sign_new: String,
    #[serde(default)]
    pub sign_answer: String,
    /// Number of the registration at Microsoft. Empty for accounts that sign
    /// in with a password.
    #[serde(default)]
    pub microsoft: String,
}

impl Account {
    pub fn login(&self) -> &str {
        if self.user.is_empty() {
            &self.email
        } else {
            &self.user
        }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(default)]
pub struct Settings {
    pub check_sender: bool,
    pub lock_links: bool,
    pub strip_links: bool,
    pub strip_pictures: bool,
    /// Everything about OpenPGP.
    pub pgp: bool,
    /// Look for new versions of this program.
    pub updates: bool,
    pub at_start: bool,
    /// How often: every `count` minutes, hours, days or weeks.
    pub count: u32,
    pub unit: Unit,
    /// Show messages that belong together as one conversation.
    pub threads: bool,
    /// Tell the server what has been read.
    pub mark_server: bool,
    pub mark: Mark,
    /// Show pictures that came with a message.
    pub pictures: bool,
    /// Size of the text of messages in percent.
    pub zoom: u32,
    /// Write answers below the quoted text.
    pub below: bool,
    pub quote: bool,
    /// Seconds to take a message back.
    pub wait: u32,
    /// Minutes between two looks for new mail.
    pub minutes: u32,
    /// Keep a connection open, so that new mail shows up at once.
    pub push: bool,
    pub notify: bool,
    /// Name sender and subject in the note on the desktop.
    pub notify_text: bool,
    /// Newest messages of a folder that are kept here.
    pub keep: u32,
    /// Messages that look like fraud go to the junk folder by themselves.
    pub junk: bool,
    /// Keep running without a window.
    pub background: bool,
    /// It was explained once that the program keeps running.
    pub told: bool,
}

/// When an opened message counts as read.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Mark {
    Now,
    Later,
    Never,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { check_sender: true, lock_links: true, strip_links: true, strip_pictures: true, pgp: false, updates: true, at_start: true, count: 1, unit: Unit::Hours, threads: true, mark_server: true, mark: Mark::Now, pictures: true, zoom: 100, below: false, quote: true, wait: 10, minutes: 5, push: true, notify: true, notify_text: false, keep: 300, junk: false, background: true, told: false }
    }
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
pub enum Unit {
    Minutes,
    Hours,
    Days,
    Weeks,
}

impl Unit {
    /// Smallest and largest number. GitHub answers sixty times an hour.
    pub fn range(self) -> (u32, u32) {
        match self {
            Unit::Minutes => (5, 59),
            Unit::Hours => (1, 23),
            Unit::Days => (1, 30),
            Unit::Weeks => (1, 8),
        }
    }
}

impl Settings {
    /// Time between two looks for a new version, in seconds.
    pub fn every(&self) -> i64 {
        let (a, b) = self.unit.range();
        let one = match self.unit {
            Unit::Minutes => 60,
            Unit::Hours => 3600,
            Unit::Days => 86_400,
            Unit::Weeks => 604_800,
        };
        i64::from(self.count.clamp(a, b)) * one
    }
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
pub struct Config {
    pub accounts: Vec<Account>,
    pub settings: Settings,
    pub book: crate::book::Book,
    /// Last successful look for a new version.
    pub looked: i64,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Role {
    Inbox,
    Drafts,
    Sent,
    Archive,
    Junk,
    Trash,
    Other,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Folder {
    /// Name exactly as the server uses it.
    pub raw: String,
    pub name: String,
    pub role: Role,
    /// Name of the directory with the messages.
    pub dir: String,
}

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Index {
    pub validity: u32,
    pub total: u32,
    pub mails: BTreeMap<u32, Entry>,
    /// Marks were compared with the server at least once.
    #[serde(default)]
    pub synced: bool,
    /// Version of the program part that built the entries.
    #[serde(default)]
    pub build: u32,
}

#[derive(Serialize, Deserialize)]
struct Lock {
    #[serde(default)]
    keyring: bool,
    #[serde(default)]
    salt: String,
    #[serde(default)]
    key: String,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    New,
    Keyring,
    Password,
}

pub struct Store {
    dir: PathBuf,
    vault: Vault,
    keyring: bool,
    _guard: std::fs::File,
}

#[cfg(windows)]
pub fn base() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| util::home().join("AppData\\Local")).join("RAVNUX Mail")
}

#[cfg(unix)]
pub fn base() -> PathBuf {
    std::env::var_os("XDG_DATA_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| util::home().join(".local/share")).join("ravnux-mail")
}

fn io(e: std::io::Error) -> String {
    format!("{} {e}", t("Speichern fehlgeschlagen:", "Could not save:"))
}

fn mkdir(p: &std::path::Path) -> Res<()> {
    #[allow(unused_mut)]
    let mut d = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut d, 0o700);
    d.recursive(true).create(p).map_err(io)
}

/// Writes to a new file first, so a crash never leaves half a file behind.
fn write(p: &std::path::Path, data: &[u8]) -> Res<()> {
    let tmp = p.with_extension("new");
    let mut f = util::private().write(true).create(true).truncate(true).open(&tmp).map_err(io)?;
    f.write_all(data).and_then(|_| f.sync_data()).map_err(io)?;
    drop(f);
    // Virus scanners on Windows hold new files for a moment.
    let mut tries = if cfg!(windows) { 20 } else { 0 };
    loop {
        match std::fs::rename(&tmp, p) {
            Err(e) if tries > 0 && e.kind() == std::io::ErrorKind::PermissionDenied => {
                tries -= 1;
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
            r => return r.map_err(io),
        }
    }
}

fn read_lock() -> Option<Lock> {
    serde_json::from_slice(&std::fs::read(base().join("vault.json")).ok()?).ok()
}

pub fn state() -> State {
    match read_lock() {
        Some(l) if l.keyring => State::Keyring,
        Some(_) => State::Password,
        None => State::New,
    }
}

pub fn running() -> &'static str {
    t("RAVNUX Mail läuft bereits.", "RAVNUX Mail is already running.")
}

fn guard() -> Res<std::fs::File> {
    let dir = base();
    mkdir(&dir)?;
    let f = util::private().write(true).create(true).truncate(false).open(dir.join("lock")).map_err(io)?;
    f.try_lock().map_err(|_| running())?;
    Ok(f)
}

impl Store {
    /// Creates a new vault. Without a password the key goes to the keyring.
    pub fn create(pass: Option<&str>) -> Res<Store> {
        let g = guard()?;
        if base().join("vault.json").exists() {
            return Err(t("Es gibt schon einen Speicher.", "A store already exists.").into());
        }
        let key = Zeroizing::new(vault::random::<32>());
        let lock = match pass {
            None => {
                secret::set("vault", "RAVNUX Mail", &key[..])?;
                Lock { keyring: true, salt: String::new(), key: String::new() }
            }
            Some(p) => {
                let (s, k) = vault::wrap(p, &key);
                Lock { keyring: false, salt: BASE64_STANDARD.encode(s), key: BASE64_STANDARD.encode(k) }
            }
        };
        write(&base().join("vault.json"), &serde_json::to_vec(&lock).unwrap_or_default())?;
        Ok(Store { dir: base(), vault: Vault::new(&key), keyring: pass.is_none(), _guard: g })
    }

    pub fn open(pass: Option<&str>) -> Res<Store> {
        let g = guard()?;
        let l = read_lock().ok_or("vault")?;
        let key = if l.keyring {
            let k = secret::get("vault")?.filter(|k| k.len() == 32).ok_or_else(|| t("Der Schlüssel fehlt im Schlüsselbund. Ohne ihn lassen sich die gespeicherten Mails nicht lesen.", "The key is missing from the keyring. Without it the stored messages cannot be read.").to_owned())?;
            let mut a = Zeroizing::new([0u8; 32]);
            a.copy_from_slice(&k);
            a
        } else {
            let d = |s: &str| BASE64_STANDARD.decode(s).unwrap_or_default();
            vault::unwrap(pass.unwrap_or_default(), &d(&l.salt), &d(&l.key))?
        };
        Ok(Store { dir: base(), vault: Vault::new(&key), keyring: l.keyring, _guard: g })
    }

    pub fn keyring(&self) -> bool {
        self.keyring
    }

    fn put(&self, place: &str, data: &[u8]) -> Res<()> {
        let p = self.dir.join(place);
        if let Some(d) = p.parent() {
            mkdir(d)?;
        }
        write(&p, &self.vault.seal(place, data))
    }

    fn take(&self, place: &str) -> Option<Vec<u8>> {
        self.vault.open(place, &std::fs::read(self.dir.join(place)).ok()?).ok()
    }

    fn json<T: DeserializeOwned>(&self, place: &str) -> Option<T> {
        serde_json::from_slice(&Zeroizing::new(self.take(place)?)).ok()
    }

    fn put_json(&self, place: &str, v: &impl Serialize) -> Res<()> {
        self.put(place, &Zeroizing::new(serde_json::to_vec(v).map_err(|e| e.to_string())?))
    }

    /// A settings file that exists but cannot be read is an error, so it is
    /// never silently replaced by an empty one.
    pub fn config(&self) -> Res<Config> {
        match std::fs::read(self.dir.join("config")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(io(e)),
            Ok(d) => serde_json::from_slice(&self.vault.open("config", &d)?).map_err(|e| e.to_string()),
        }
    }

    pub fn save_config(&self, c: &Config) -> Res<()> {
        self.put_json("config", c)
    }

    pub fn folders(&self, account: &str) -> Vec<Folder> {
        self.json(&format!("{account}/folders")).unwrap_or_default()
    }

    pub fn save_folders(&self, account: &str, f: &[Folder]) -> Res<()> {
        self.put_json(&format!("{account}/folders"), &f)
    }

    pub fn index(&self, account: &str, dir: &str) -> Index {
        let mut i: Index = self.json(&format!("{account}/{dir}/index")).unwrap_or_default();
        let words: BTreeMap<u32, String> = self.json(&format!("{account}/{dir}/words")).unwrap_or_default();
        for (u, w) in words {
            if let Some(e) = i.mails.get_mut(&u) {
                e.text = w;
            }
        }
        i
    }

    /// The text for the search lies in its own file, because it is large and
    /// changes only when messages arrive.
    pub fn save_words(&self, account: &str, dir: &str, i: &Index) -> Res<()> {
        let w: BTreeMap<u32, &str> = i.mails.iter().map(|(u, e)| (*u, e.text.as_str())).collect();
        self.put_json(&format!("{account}/{dir}/words"), &w)
    }

    /// Changes that still have to reach the server.
    pub fn ops(&self) -> Vec<Op> {
        self.json("changes").unwrap_or_default()
    }

    pub fn save_ops(&self, o: &[Op]) -> Res<()> {
        self.put_json("changes", &o)
    }

    pub fn save_index(&self, account: &str, dir: &str, i: &Index) -> Res<()> {
        self.put_json(&format!("{account}/{dir}/index"), i)
    }

    pub fn drafts(&self) -> Vec<Draft> {
        self.json("drafts").unwrap_or_default()
    }

    pub fn save_drafts(&self, d: &[Draft]) -> Res<()> {
        self.put_json("drafts", &d)
    }

    /// Like the settings, keys that cannot be read are never replaced.
    pub fn keys(&self) -> Res<Keys> {
        match std::fs::read(self.dir.join("keys")) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Keys::default()),
            Err(e) => Err(io(e)),
            Ok(d) => serde_json::from_slice(&Zeroizing::new(self.vault.open("keys", &d)?)).map(Keys::load).map_err(|e| e.to_string()),
        }
    }

    pub fn save_keys(&self, k: &Keys) -> Res<()> {
        self.put_json("keys", &k.store()?)
    }

    /// Attachments of drafts lie in files of their own.
    pub fn file(&self, id: &str) -> Option<Vec<u8>> {
        self.take(&format!("out/{id}"))
    }

    pub fn save_file(&self, id: &str, data: &[u8]) -> Res<()> {
        self.put(&format!("out/{id}"), data)
    }

    pub fn drop_file(&self, id: &str) {
        let _ = std::fs::remove_file(self.dir.join("out").join(id));
    }

    fn mail_place(account: &str, dir: &str, validity: u32, uid: u32) -> String {
        format!("{account}/{dir}/{validity}-{uid}")
    }

    pub fn mail(&self, account: &str, dir: &str, validity: u32, uid: u32) -> Option<Vec<u8>> {
        self.take(&Self::mail_place(account, dir, validity, uid))
    }

    pub fn save_mail(&self, account: &str, dir: &str, validity: u32, uid: u32, raw: &[u8]) -> Res<()> {
        self.put(&Self::mail_place(account, dir, validity, uid), raw)
    }

    pub fn drop_mail(&self, account: &str, dir: &str, validity: u32, uid: u32) {
        let _ = std::fs::remove_file(self.dir.join(Self::mail_place(account, dir, validity, uid)));
    }

    pub fn drop_folder(&self, account: &str, dir: &str) {
        let _ = std::fs::remove_dir_all(self.dir.join(account).join(dir));
    }

    pub fn drop_account(&self, account: &str) {
        let _ = std::fs::remove_dir_all(self.dir.join(account));
        if self.keyring {
            secret::delete(&format!("account-{account}"));
        }
    }

    pub fn password(&self, account: &str) -> Res<Zeroizing<String>> {
        let v = if self.keyring { secret::get(&format!("account-{account}"))? } else { self.take(&format!("{account}/login")).map(Zeroizing::new) };
        let v = v.ok_or_else(|| t("Das Passwort fehlt. Bitte das Konto neu hinzufügen.", "The password is missing. Please add the account again.").to_owned())?;
        String::from_utf8(v.to_vec()).map(Zeroizing::new).map_err(|_| "UTF-8".into())
    }

    /// The permission of Microsoft. It may be longer than the password store
    /// of Windows allows, so it is always in the encrypted files.
    pub fn token(&self, account: &str) -> Option<Zeroizing<String>> {
        let v = Zeroizing::new(self.take(&format!("{account}/token"))?);
        std::str::from_utf8(&v).ok().map(|s| Zeroizing::new(s.to_owned()))
    }

    pub fn save_token(&self, account: &str, token: &str) -> Res<()> {
        self.put(&format!("{account}/token"), token.as_bytes())
    }

    pub fn save_password(&self, account: &str, email: &str, pass: &str) -> Res<()> {
        if self.keyring {
            secret::set(&format!("account-{account}"), &format!("RAVNUX Mail: {email}"), pass.as_bytes())
        } else {
            self.put(&format!("{account}/login"), pass.as_bytes())
        }
    }
}

/// The language is needed before anything is unlocked, so it is a plain file.
pub fn saved_lang() -> Option<crate::Lang> {
    crate::Lang::from_code(std::fs::read_to_string(base().join("language")).ok()?.trim())
}

pub fn save_lang(l: crate::Lang) {
    if mkdir(&base()).is_ok() {
        let _ = write(&base().join("language"), l.code().as_bytes());
    }
}

#[cfg(windows)]
mod login {
    use crate::{win, Res};

    const RUN: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
    const NAME: &str = "RAVNUX Mail";

    pub fn at_login() -> bool {
        win::reg_read(RUN, NAME).is_some()
    }

    /// Starts `exe` whenever the user signs in.
    pub fn start_at_login(exe: &std::path::Path) -> Res<()> {
        win::reg_text(RUN, NAME, &format!("\"{}\" --background", exe.display()))
    }

    pub fn set_at_login(on: bool) -> Res<()> {
        if on {
            start_at_login(&std::env::current_exe().map_err(super::io)?)
        } else {
            win::reg_delete(RUN, NAME);
            Ok(())
        }
    }
}

#[cfg(windows)]
pub use login::{at_login, set_at_login, start_at_login};

#[cfg(unix)]
fn login_file() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| util::home().join(".config")).join("autostart/ravnux-mail.desktop")
}

/// Whether the program starts together with the desktop.
#[cfg(unix)]
pub fn at_login() -> bool {
    std::fs::read_to_string(login_file()).is_ok_and(|s| !s.lines().any(|l| l.trim() == "Hidden=true"))
}

/// A path the way it has to be written in a desktop file.
#[cfg(unix)]
fn exec(p: &str) -> String {
    let q: String = p.chars().flat_map(|c| match c {
        '"' | '`' | '$' | '\\' => vec!['\\', '\\', c],
        '%' => vec!['%', '%'],
        c => vec![c],
    }).collect();
    format!("\"{q}\"")
}

#[cfg(unix)]
pub fn set_at_login(on: bool) -> Res<()> {
    let f = login_file();
    if !on {
        return match std::fs::remove_file(&f) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(io(e)),
            _ => Ok(()),
        };
    }
    let me = std::env::current_exe().map_err(io)?;
    // After an update the system adds this to the name of the old file.
    let me = me.to_string_lossy().trim_end_matches(" (deleted)").to_owned();
    if me.contains(char::is_control) {
        return Err(io(std::io::ErrorKind::InvalidInput.into()));
    }
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d).map_err(io)?;
    }
    write(&f, format!("[Desktop Entry]\nType=Application\nName=RAVNUX Mail\nExec={} --background\nIcon=ravnux-mail\nTerminal=false\nX-GNOME-Autostart-enabled=true\n", exec(&me)).as_bytes())
}

/// Random name for directories, so file names reveal nothing.
pub fn new_id() -> String {
    vault::random::<8>().iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(all(test, unix))]
mod tests {
    #[test]
    fn paths_in_desktop_files() {
        assert_eq!(super::exec("/usr/bin/ravnux-mail"), "\"/usr/bin/ravnux-mail\"");
        assert_eq!(super::exec("/a b/$x\"%f`"), "\"/a b/\\\\$x\\\\\"%%f\\\\`\"");
    }
}
