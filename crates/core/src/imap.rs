//! A small IMAP client.
//!
//! Connections are always encrypted and certificates are always checked.
//! For reading, folders are opened with EXAMINE and messages are loaded with
//! BODY.PEEK, so loading alone changes nothing on the server. Marks, moving
//! and deleting only ever name single messages by their number, and nothing
//! is removed that the user did not choose. Every size is limited, because
//! the answers come from outside.

use crate::oauth::Key;
use crate::{t, Res};
use base64::prelude::*;
use crate::net::{self, net, unclear, Security, Stream};
use std::io::{BufRead, BufReader, Read, Write};
use std::time::Duration;
use zeroize::Zeroizing;

const MAX_LINE: usize = 256 * 1024;
const MAX_LITERAL: usize = 64 * 1024 * 1024;
const MAX_LINES: usize = 200_000;
/// Larger messages are listed, but only their header is loaded.
pub const MAX_MAIL: u32 = 25 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum Val {
    Nil,
    Atom(String),
    Str(Vec<u8>),
    List(Vec<Val>),
}

impl Val {
    fn text(&self) -> String {
        match self {
            Val::Atom(s) => s.clone(),
            Val::Str(b) => String::from_utf8_lossy(b).into_owned(),
            _ => String::new(),
        }
    }

    fn num(&self) -> Option<u32> {
        match self {
            Val::Atom(s) => s.parse().ok(),
            _ => None,
        }
    }
}

/// Splits one server answer into its values.
pub fn parse(b: &[u8]) -> Option<Vec<Val>> {
    let mut i = 0;
    let v = list(b, &mut i, 0)?;
    Some(v)
}

fn list(b: &[u8], i: &mut usize, depth: usize) -> Option<Vec<Val>> {
    if depth > 40 {
        return None;
    }
    let mut out = Vec::new();
    while let Some(&c) = b.get(*i) {
        match c {
            b' ' | b'\r' | b'\n' => *i += 1,
            b')' => {
                *i += 1;
                return (depth > 0).then_some(out);
            }
            b'(' => {
                *i += 1;
                out.push(Val::List(list(b, i, depth + 1)?));
            }
            b'"' => {
                let mut s = Vec::new();
                *i += 1;
                loop {
                    match *b.get(*i)? {
                        b'"' => break,
                        b'\\' => {
                            *i += 1;
                            s.push(*b.get(*i)?);
                        }
                        x => s.push(x),
                    }
                    *i += 1;
                }
                *i += 1;
                out.push(Val::Str(s));
            }
            b'{' => {
                let end = b[*i..].iter().position(|c| *c == b'}')? + *i;
                let n: usize = std::str::from_utf8(&b[*i + 1..end]).ok()?.trim_end_matches('+').parse().ok()?;
                let from = end + 3;
                out.push(Val::Str(b.get(from..from.checked_add(n)?)?.to_vec()));
                *i = from + n;
            }
            _ => {
                let from = *i;
                while b.get(*i).is_some_and(|c| !matches!(c, b' ' | b'(' | b')' | b'"' | b'\r' | b'\n')) {
                    *i += 1;
                }
                let s = String::from_utf8_lossy(&b[from..*i]).into_owned();
                out.push(if s.eq_ignore_ascii_case("NIL") { Val::Nil } else { Val::Atom(s) });
            }
        }
    }
    (depth == 0).then_some(out)
}

/// Reads one answer including the data blocks it announces.
fn read_answer(r: &mut impl BufRead) -> Res<Vec<u8>> {
    let mut buf = Vec::new();
    loop {
        let from = buf.len();
        let n = r.by_ref().take(MAX_LINE as u64).read_until(b'\n', &mut buf).map_err(net)?;
        if n == 0 {
            return Err(t("Der Server hat die Verbindung beendet.", "The server closed the connection.").into());
        }
        if buf.last() != Some(&b'\n') {
            return Err(unclear());
        }
        // Free text such as "* OK ..." never announces data.
        let head = String::from_utf8_lossy(&buf[..buf.len().min(16)]).to_ascii_uppercase();
        let status = head.split(' ').nth(1).unwrap_or_default().trim().to_owned();
        if head.starts_with('+') || matches!(status.as_str(), "OK" | "NO" | "BAD" | "BYE" | "PREAUTH") {
            return Ok(buf);
        }
        match announced(&buf[from..]) {
            None => return Ok(buf),
            Some(n) if n + buf.len() > MAX_LITERAL => return Err(unclear()),
            Some(n) => {
                let got = r.by_ref().take(n as u64).read_to_end(&mut buf).map_err(net)?;
                if got != n {
                    return Err(unclear());
                }
            }
        }
    }
}

fn announced(line: &[u8]) -> Option<usize> {
    let l = line.strip_suffix(b"\r\n")?.strip_suffix(b"}")?;
    let at = l.iter().rposition(|c| *c == b'{')?;
    std::str::from_utf8(&l[at + 1..]).ok()?.trim_end_matches('+').parse().ok()
}

pub struct Remote {
    pub flags: Vec<String>,
    pub raw: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Meta {
    pub uid: u32,
    pub seen: bool,
    pub star: bool,
    /// Marked for removal by some program.
    pub deleted: bool,
    pub size: u32,
}

pub struct Imap {
    r: BufReader<Stream>,
    host: String,
    tag: u32,
    /// Servers of NetEase only open folders for programs that say their name.
    named: bool,
    /// The server can move messages in one step.
    can_move: bool,
    /// The server can remove single messages.
    can_pick: bool,
    /// The server tells about new messages on its own.
    can_wait: bool,
    /// Text of the last confirmation.
    last: String,
    pub security: Security,
}

impl Imap {
    pub fn connect(host: &str, port: u16) -> Res<Imap> {
        let (stream, security) = net::secure(host, net::tcp(host, port)?)?;
        let mut c = Imap { r: BufReader::with_capacity(32 * 1024, stream), host: host.to_owned(), tag: 0, named: false, can_move: false, can_pick: false, can_wait: false, last: String::new(), security };
        let hello = read_answer(&mut c.r)?;
        if !hello.starts_with(b"* OK") {
            return Err(unclear());
        }
        c.named = String::from_utf8_lossy(&hello).contains("Coremail");
        Ok(c)
    }

    fn send(&mut self, line: &[u8]) -> Res<()> {
        let s = self.r.get_mut();
        s.write_all(line).and_then(|_| s.write_all(b"\r\n")).and_then(|_| s.flush()).map_err(net)
    }

    /// Collects the answers to the last command and hands each one over.
    fn finish(&mut self, tag: &str, mut each: impl FnMut(&[u8]) -> Res<()>) -> Res<()> {
        for _ in 0..MAX_LINES {
            let a = read_answer(&mut self.r)?;
            if let Some(x) = a.strip_prefix(b"* ") {
                if x.len() >= 3 && x[..3].eq_ignore_ascii_case(b"BYE") {
                    return Err(t("Der Server hat die Verbindung beendet.", "The server closed the connection.").into());
                }
                each(x)?;
            } else if a.starts_with(b"+") {
                // The server wants more input than we have to give.
                self.send(b"*")?;
            } else {
                let s = String::from_utf8_lossy(&a).into_owned();
                let rest = s.strip_prefix(tag).ok_or_else(unclear)?.trim();
                return match rest.split_once(' ') {
                    Some((k, x)) if k.eq_ignore_ascii_case("OK") => {
                        self.last = x.to_owned();
                        Ok(())
                    }
                    Some((_, why)) => Err(crate::util::cut(&crate::util::clean(why), 200)),
                    None => Err(unclear()),
                };
            }
        }
        Err(unclear())
    }

    fn run(&mut self, cmd: &str, each: impl FnMut(&[u8]) -> Res<()>) -> Res<()> {
        self.tag += 1;
        let tag = format!("R{}", self.tag);
        self.send(format!("{tag} {cmd}").as_bytes())?;
        self.finish(&tag, each)
    }

    pub fn login(&mut self, user: &str, key: &Key) -> Res<()> {
        match key {
            Key::Password(p) => self.sign_in(user, p)?,
            Key::Token(k) => self.show(user, k)?,
        }
        if self.named {
            // A refusal does no harm, the folders then tell what is wrong.
            let _ = self.run("ID (\"name\" \"RAVNUX Mail\")", |_| Ok(()));
        }
        let mut all = String::new();
        self.run("CAPABILITY", |a| {
            all.push_str(&String::from_utf8_lossy(a).to_ascii_uppercase());
            Ok(())
        })?;
        let has = |n: &str| all.split_whitespace().any(|w| w == n);
        (self.can_move, self.can_pick, self.can_wait) = (has("MOVE"), has("UIDPLUS"), has("IDLE"));
        Ok(())
    }

    /// Signs in with a permission instead of a password.
    fn show(&mut self, user: &str, token: &str) -> Res<()> {
        let proof = crate::oauth::proof(&self.host, user, token)?;
        self.tag += 1;
        let tag = format!("R{}", self.tag);
        self.send(format!("{tag} AUTHENTICATE XOAUTH2").as_bytes())?;
        loop {
            let a = read_answer(&mut self.r)?;
            if a.starts_with(b"+") {
                break;
            }
            if !a.starts_with(b"* ") {
                return Err(crate::oauth::refused(&crate::util::cut(&crate::util::clean(&String::from_utf8_lossy(&a)), 200)));
            }
        }
        self.send(proof.as_bytes())?;
        self.finish(&tag, |_| Ok(())).map_err(|e| crate::oauth::refused(&e))
    }

    fn sign_in(&mut self, user: &str, pass: &str) -> Res<()> {
        if user.contains('\0') || pass.contains('\0') {
            return Err("NUL".into());
        }
        let mut plain = false;
        self.run("CAPABILITY", |a| {
            plain |= String::from_utf8_lossy(a).to_ascii_uppercase().contains("AUTH=PLAIN");
            Ok(())
        })?;
        let wrong = |e: String| format!("{} ({e})", t("Anmeldung abgelehnt. Stimmen Adresse und Passwort?", "Login refused. Are address and password correct?"));
        if !plain {
            if user.chars().chain(pass.chars()).any(|c| c.is_control() || !c.is_ascii()) {
                return Err(t("Dieser Server kommt mit Sonderzeichen im Passwort nicht zurecht.", "This server cannot handle special characters in the password.").into());
            }
            let cmd = Zeroizing::new(format!("LOGIN {} {}", quote(user), quote(pass)));
            return self.run(&cmd, |_| Ok(())).map_err(wrong);
        }
        self.tag += 1;
        let tag = format!("R{}", self.tag);
        self.send(format!("{tag} AUTHENTICATE PLAIN").as_bytes())?;
        loop {
            let a = read_answer(&mut self.r)?;
            if a.starts_with(b"+") {
                break;
            }
            if !a.starts_with(b"* ") {
                return Err(wrong(crate::util::clean(&String::from_utf8_lossy(&a))));
            }
        }
        let secret = Zeroizing::new(BASE64_STANDARD.encode(Zeroizing::new(format!("\0{user}\0{pass}")).as_bytes()));
        self.send(secret.as_bytes())?;
        self.finish(&tag, |_| Ok(())).map_err(wrong)
    }

    pub fn folders(&mut self) -> Res<Vec<Remote>> {
        let mut out = Vec::new();
        self.run("LIST \"\" \"*\"", |a| {
            if let Some(v) = parse(a) {
                if let [Val::Atom(k), Val::List(f), _, name @ (Val::Atom(_) | Val::Str(_)), ..] = &v[..] {
                    let raw = name.text();
                    if k.eq_ignore_ascii_case("LIST") && !raw.contains(['\r', '\n', '\0']) && out.len() < 500 {
                        out.push(Remote { flags: f.iter().map(|x| x.text().to_ascii_lowercase()).collect(), raw });
                    }
                }
            }
            Ok(())
        })?;
        Ok(out)
    }

    /// Opens a folder read-only. Returns message count and UIDVALIDITY.
    pub fn examine(&mut self, raw: &str) -> Res<(u32, u32)> {
        self.enter("EXAMINE", raw)
    }

    /// Opens a folder for changes. Returns its UIDVALIDITY.
    pub fn select(&mut self, raw: &str) -> Res<u32> {
        self.enter("SELECT", raw).map(|x| x.1)
    }

    fn enter(&mut self, how: &str, raw: &str) -> Res<(u32, u32)> {
        let (mut exists, mut validity) = (0, 0);
        self.run(&format!("{how} {}", quote(raw)), |a| {
            let s = String::from_utf8_lossy(a).to_ascii_uppercase();
            if let Some(n) = s.trim().strip_suffix(" EXISTS") {
                exists = n.parse().unwrap_or(0);
            }
            if let Some((_, r)) = s.split_once("[UIDVALIDITY ") {
                validity = r.split(']').next().and_then(|n| n.trim().parse().ok()).unwrap_or(0);
            }
            Ok(())
        })?;
        Ok((exists, validity))
    }

    /// State and size of the newest messages in the open folder.
    pub fn newest(&mut self, exists: u32, count: u32) -> Res<Vec<Meta>> {
        let mut out = Vec::new();
        if exists == 0 {
            return Ok(out);
        }
        let from = exists.saturating_sub(count.saturating_sub(1)).max(1);
        self.run(&format!("FETCH {from}:{exists} (UID FLAGS RFC822.SIZE)"), |a| {
            if let Some(f) = fetched(a) {
                if let Some(uid) = f.uid {
                    out.push(Meta { uid, seen: f.seen, star: f.star, deleted: f.deleted, size: f.size });
                }
            }
            Ok(())
        })?;
        Ok(out)
    }

    /// Loads messages without marking them as read.
    pub fn load(&mut self, uids: &[u32], header_only: bool, mut each: impl FnMut(u32, Vec<u8>) -> Res<()>) -> Res<()> {
        if uids.is_empty() {
            return Ok(());
        }
        let set = set(uids);
        let part = if header_only { "HEADER" } else { "" };
        self.run(&format!("UID FETCH {set} (UID BODY.PEEK[{part}])"), |a| match fetched(a) {
            Some(Fetched { uid: Some(u), body: Some(b), .. }) if uids.contains(&u) => each(u, b),
            _ => Ok(()),
        })
    }

    /// Number of unread messages in a folder that is not open.
    pub fn unseen(&mut self, raw: &str) -> Res<u32> {
        let mut n = 0;
        self.run(&format!("STATUS {} (UNSEEN)", quote(raw)), |a| {
            if let Some([.., Val::List(l)]) = parse(a).as_deref() {
                n = l.windows(2).find(|w| w[0].text().eq_ignore_ascii_case("UNSEEN")).and_then(|w| w[1].num()).unwrap_or(0);
            }
            Ok(())
        })?;
        Ok(n)
    }

    /// Sets or removes a mark of messages in the open folder.
    pub fn mark(&mut self, uids: &[u32], flag: &str, on: bool) -> Res<()> {
        for l in uids.chunks(200) {
            self.run(&format!("UID STORE {} {}FLAGS.SILENT ({flag})", set(l), if on { '+' } else { '-' }), |_| Ok(()))?;
        }
        Ok(())
    }

    /// Moves messages from the open folder to another one. They are removed
    /// here only after the server has confirmed the copy.
    pub fn shift(&mut self, uids: &[u32], to: &str) -> Res<()> {
        for l in uids.chunks(200) {
            if self.can_move {
                self.run(&format!("UID MOVE {} {}", set(l), quote(to)), |_| Ok(()))?;
            } else {
                self.run(&format!("UID COPY {} {}", set(l), quote(to)), |_| Ok(()))?;
                self.erase(l)?;
            }
        }
        Ok(())
    }

    /// Removes messages from the open folder for good. Without the means to
    /// name single messages they are only marked, because a general clean-up
    /// would also remove what other programs have marked.
    pub fn erase(&mut self, uids: &[u32]) -> Res<()> {
        for l in uids.chunks(200) {
            self.mark(l, "\\Deleted", true)?;
            if self.can_pick {
                self.run(&format!("UID EXPUNGE {}", set(l)), |_| Ok(()))?;
            }
        }
        Ok(())
    }

    pub fn alive(&mut self) -> bool {
        self.run("NOOP", |_| Ok(())).is_ok()
    }

    /// Whether the open folder already holds a message with this ID. Some
    /// providers file sent messages on their own.
    pub fn holds(&mut self, message_id: &str) -> Res<bool> {
        let mut found = false;
        self.run(&format!("UID SEARCH HEADER Message-ID {}", quote(message_id)), |a| {
            let s = String::from_utf8_lossy(a).to_ascii_uppercase();
            found |= s.trim().strip_prefix("SEARCH ").is_some_and(|r| r.chars().any(|c| c.is_ascii_digit()));
            Ok(())
        })?;
        Ok(found)
    }

    /// Files a copy of a sent message, marked as read.
    pub fn file(&mut self, raw_folder: &str, mail: &[u8]) -> Res<()> {
        self.append(&format!("{} (\\Seen) ", quote(raw_folder)), mail)
    }

    fn append(&mut self, what: &str, mail: &[u8]) -> Res<()> {
        self.tag += 1;
        let tag = format!("R{}", self.tag);
        self.send(format!("{tag} APPEND {what}{{{}}}", mail.len()).as_bytes())?;
        loop {
            let a = read_answer(&mut self.r)?;
            if a.starts_with(b"+") {
                break;
            }
            if !a.starts_with(b"* ") {
                return Err(crate::util::cut(&crate::util::clean(&String::from_utf8_lossy(&a)), 200));
            }
        }
        self.send(mail)?;
        self.finish(&tag, |_| Ok(()))
    }

    pub fn can_wait(&self) -> bool {
        self.can_wait
    }

    /// Waits until something changes in the open folder. False if nothing
    /// happened within `max`.
    pub fn wait(&mut self, max: Duration, stop: impl Fn() -> bool) -> Res<bool> {
        self.tag += 1;
        let tag = format!("R{}", self.tag);
        self.send(format!("{tag} IDLE").as_bytes())?;
        let old = self.r.get_ref().sock.read_timeout().ok().flatten();
        let until = std::time::Instant::now() + max;
        let mut ready = false;
        let mut news = false;
        while !stop() && !(ready && news) && std::time::Instant::now() < until {
            let _ = self.r.get_ref().sock.set_read_timeout(Some(Duration::from_secs(3)));
            match self.r.fill_buf() {
                Ok([]) => return Err(t("Der Server hat die Verbindung beendet.", "The server closed the connection.").into()),
                Ok(_) => {}
                Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => continue,
                Err(e) => return Err(net(e)),
            }
            let _ = self.r.get_ref().sock.set_read_timeout(old);
            let a = read_answer(&mut self.r)?;
            if a.starts_with(b"+") {
                ready = true;
            } else if let Some(x) = a.strip_prefix(b"* ") {
                let x = String::from_utf8_lossy(x).to_ascii_uppercase();
                if x.starts_with("BYE") {
                    return Err(t("Der Server hat die Verbindung beendet.", "The server closed the connection.").into());
                }
                let what = x.split_whitespace().nth(1).unwrap_or_default().to_owned();
                news |= matches!(what.as_str(), "EXISTS" | "EXPUNGE" | "FETCH");
            } else {
                return Err(unclear());
            }
        }
        let _ = self.r.get_ref().sock.set_read_timeout(old);
        self.send(b"DONE")?;
        self.finish(&tag, |a| {
            news |= String::from_utf8_lossy(a).to_ascii_uppercase().contains(" EXISTS");
            Ok(())
        })?;
        Ok(news)
    }

    /// Marks and time of arrival of a message, ready to be used again.
    pub fn stamp(&mut self, uid: u32) -> Res<(Vec<String>, String)> {
        let (mut flags, mut date) = (Vec::new(), String::new());
        self.run(&format!("UID FETCH {uid} (UID FLAGS INTERNALDATE)"), |a| {
            let Some(mut v) = parse(a).filter(|v| v.len() > 2) else { return Ok(()) };
            let Val::List(l) = v.remove(2) else { return Ok(()) };
            if !l.windows(2).any(|w| w[0].text().eq_ignore_ascii_case("UID") && w[1].num() == Some(uid)) {
                return Ok(());
            }
            for w in l.windows(2) {
                match (w[0].text().to_ascii_uppercase().as_str(), &w[1]) {
                    ("FLAGS", Val::List(f)) => flags = f.iter().map(Val::text).filter(|f| flag(f)).collect(),
                    ("INTERNALDATE", x) => date = x.text(),
                    _ => {}
                }
            }
            Ok(())
        })?;
        if date.len() != 26 || !date.chars().all(|c| c.is_ascii_alphanumeric() || " -+:".contains(c)) {
            date.clear();
        }
        Ok((flags, date))
    }

    /// Files a message with these marks. Returns its number if the server
    /// tells it.
    pub fn put(&mut self, raw_folder: &str, flags: &[String], date: &str, mail: &[u8]) -> Res<Option<u32>> {
        let date = if date.is_empty() { String::new() } else { format!("{} ", quote(date)) };
        self.last.clear();
        self.append(&format!("{} ({}) {date}", quote(raw_folder), flags.join(" ")), mail)?;
        let up = self.last.to_ascii_uppercase();
        Ok(up.split_once("[APPENDUID ").and_then(|x| x.1.split(']').next()?.split_whitespace().nth(1)?.parse().ok()))
    }

    pub fn logout(mut self) {
        let _ = self.r.get_ref().sock.set_read_timeout(Some(Duration::from_secs(3)));
        let _ = self.run("LOGOUT", |_| Ok(()));
    }
}

#[derive(Default)]
struct Fetched {
    uid: Option<u32>,
    seen: bool,
    star: bool,
    deleted: bool,
    size: u32,
    body: Option<Vec<u8>>,
}

fn fetched(a: &[u8]) -> Option<Fetched> {
    let mut v = parse(a)?;
    if v.len() < 3 || !v[1].text().eq_ignore_ascii_case("FETCH") {
        return None;
    }
    let Val::List(items) = v.remove(2) else { return None };
    let mut f = Fetched::default();
    let mut it = items.into_iter();
    while let (Some(k), Some(x)) = (it.next(), it.next()) {
        match k.text().to_ascii_uppercase().as_str() {
            "UID" => f.uid = x.num(),
            "RFC822.SIZE" => f.size = x.num().unwrap_or(0),
            "FLAGS" => {
                if let Val::List(l) = x {
                    let has = |n: &str| l.iter().any(|v| v.text().eq_ignore_ascii_case(n));
                    (f.seen, f.star, f.deleted) = (has("\\Seen"), has("\\Flagged"), has("\\Deleted"));
                }
            }
            k if k.starts_with("BODY[") => {
                if let Val::Str(b) = x {
                    f.body = Some(b);
                }
            }
            _ => {}
        }
    }
    Some(f)
}

/// Marks that may be handed back to the server.
fn flag(f: &str) -> bool {
    let n = f.strip_prefix('\\').unwrap_or(f);
    !n.is_empty() && n.len() < 60 && n.chars().all(|c| c.is_ascii_alphanumeric() || "$_-.".contains(c)) && !n.eq_ignore_ascii_case("Recent") && !n.eq_ignore_ascii_case("Deleted")
}

fn set(uids: &[u32]) -> String {
    uids.iter().map(u32::to_string).collect::<Vec<_>>().join(",")
}

fn quote(s: &str) -> String {
    format!("\"{}\"", s.replace(['\r', '\n', '\0'], "").replace('\\', "\\\\").replace('"', "\\\""))
}

/// Folder names use their own variant of UTF-7.
pub fn folder_name(raw: &str) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some((a, b)) = rest.split_once('&') {
        out.push_str(a);
        let Some((code, tail)) = b.split_once('-') else {
            out.push('&');
            out.push_str(b);
            return crate::util::clean(&out);
        };
        if code.is_empty() {
            out.push('&');
        } else if let Ok(d) = BASE64_STANDARD_NO_PAD.decode(code.replace(',', "/")) {
            let u: Vec<u16> = d.as_chunks::<2>().0.iter().map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
            out.push_str(&String::from_utf16_lossy(&u));
        }
        rest = tail;
    }
    out.push_str(rest);
    crate::util::clean(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_with_data_blocks() {
        let raw = b"* 7 FETCH (UID 42 FLAGS (\\Seen \\Answered) RFC822.SIZE 11 BODY[] {11}\r\nHello)\r\n(x\" MODSEQ (5))\r\nR1 OK done\r\n";
        let mut r = BufReader::new(&raw[..]);
        let a = read_answer(&mut r).unwrap();
        let f = fetched(&a[2..]).unwrap();
        assert_eq!((f.uid, f.seen, f.size), (Some(42), true, 11));
        assert_eq!(f.body.unwrap(), b"Hello)\r\n(x\"");
        assert_eq!(read_answer(&mut r).unwrap(), b"R1 OK done\r\n");
    }

    #[test]
    fn hostile_answers_do_not_crash() {
        assert!(read_answer(&mut BufReader::new(&b"* 1 FETCH (BODY[] {99999999999}\r\n"[..])).is_err());
        assert!(read_answer(&mut BufReader::new(&b"* 1 FETCH (BODY[] {50}\r\nshort"[..])).is_err());
        assert!(parse(&b"(".repeat(100_000)).is_none());
        assert!(parse(b"\"open").is_none());
        assert!(parse(b"{5}").is_none());
        assert!(parse(b")").is_none());
        assert!(parse(b"{18446744073709551615}\r\n").is_none());
        // Random input: every result is fine except a crash.
        let mut x = 7u32;
        for _ in 0..20_000 {
            let v: Vec<u8> = (0..30).map(|_| { x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345); b"(){}\"\\ 0195[]AUID\r\n*+"[(x >> 16) as usize % 21] }).collect();
            let _ = parse(&v);
            let _ = fetched(&v);
            let _ = read_answer(&mut BufReader::new(&v[..]));
        }
    }

    #[test]
    fn names() {
        assert_eq!(folder_name("Entw&APw-rfe"), "Entwürfe");
        assert_eq!(folder_name("A &- B"), "A & B");
        assert_eq!(quote("a\"b\\c\r\nX DELETE"), "\"a\\\"b\\\\cX DELETE\"");
    }

    /// Needs tests/testserver.py and SSL_CERT_FILE.
    #[test]
    #[ignore]
    fn changes_on_the_test_server() {
        let to = "Vereine.Fu&AN8-ball";
        for fast in [true, false] {
            let mut c = Imap::connect("localhost", 9993).unwrap();
            c.login("ich@example.org", &Key::Password("test pass\"w\u{f6}rt 1".to_owned().into())).unwrap();
            assert!(c.can_move && c.can_pick);
            c.can_move = fast;
            let list = |c: &mut Imap, f: &str| {
                let n = c.examine(f).unwrap().0;
                c.newest(n, 500).unwrap()
            };
            let a = list(&mut c, "INBOX");
            let uids: Vec<u32> = a.iter().take(3).map(|m| m.uid).collect();
            c.select("INBOX").unwrap();
            c.mark(&uids[..1], "\\Seen", false).unwrap();
            c.mark(&uids[..2], "\\Flagged", true).unwrap();
            let b = list(&mut c, "INBOX");
            assert_eq!((b[0].seen, b[0].star, b[1].star, b[2].star), (false, true, true, false));
            let before = list(&mut c, to).len();
            assert!(c.unseen(to).is_ok());
            c.select("INBOX").unwrap();
            c.shift(&uids, to).unwrap();
            assert_eq!((list(&mut c, "INBOX").len(), list(&mut c, to).len()), (a.len() - 3, before + 3));
            let first = list(&mut c, to)[0].uid;
            c.select(to).unwrap();
            c.erase(&[first]).unwrap();
            assert_eq!(list(&mut c, to).len(), before + 2);
            c.select("INBOX").unwrap();
            assert!(c.shift(&[b[5].uid], "gibt es nicht").is_err() && c.alive());
            assert_eq!(list(&mut c, "INBOX").len(), a.len() - 3);
            // Without the means to name single messages nothing is removed.
            c.can_pick = false;
            c.select("INBOX").unwrap();
            c.erase(&[b[5].uid]).unwrap();
            let l = list(&mut c, "INBOX");
            assert!(l.len() == a.len() - 3 && l.iter().any(|m| m.uid == b[5].uid && m.deleted));
            c.select("INBOX").unwrap();
            c.mark(&[b[5].uid], "\\Deleted", false).unwrap();
            c.logout();
        }
    }

    /// Commands that act on a whole folder must never appear.
    #[test]
    fn changes_only_name_single_messages() {
        let s = include_str!("imap.rs").split("#[cfg(test)]").next().unwrap();
        for bad in ["EXPUNGE", "STORE", "COPY", "MOVE", "DELETE", "RENAME", "CLOSE", "CREATE"] {
            assert!(!s.contains(&format!("\"{bad} ")) && !s.contains(&format!("run(\"{bad}\"")), "{bad}");
        }
        assert_eq!(set(&[3, 9]), "3,9");
    }
}
