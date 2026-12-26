//! From the raw message to what the window shows.

use crate::auth::Sender;
use crate::html::{self, Doc};
use crate::safety::{self, Facts, Reason, Risk};
use crate::picture::{self, Pic};
use crate::strip;
use crate::pgp::{self, Info, Keys, Signed};
use crate::scan::{self, Why};
use crate::util::{clean, cut, size};
use crate::Res;
use mail_parser::{MessageParser, PartKind};
use serde::{Deserialize, Serialize};

/// Everything the message list needs. Stored encrypted.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
#[serde(default)]
pub struct Entry {
    pub from_name: String,
    pub from_addr: String,
    pub to: String,
    pub subject: String,
    pub date: i64,
    pub preview: String,
    /// Lower-case text for the search. Stored in a file of its own.
    #[serde(skip_serializing)]
    pub text: String,
    pub seen: bool,
    pub size: u32,
    pub files: usize,
    pub encrypted: bool,
    /// Was decrypted here, so subject and text are those of the content.
    pub opened: bool,
    pub header_only: bool,
    pub sender: Sender,
    pub refused: bool,
    pub risk: Risk,
    pub reasons: Vec<Reason>,
    /// The reader said that this message is fine.
    pub trusted: bool,
    /// Written by the user, from the folders for sent mail and drafts.
    pub outgoing: bool,
    pub images: usize,
    pub trackers: usize,
    pub links: usize,
    /// Marked with a star.
    pub star: bool,
    /// On its way to another folder, no longer shown here.
    pub gone: bool,
    /// Number of this message and of those it answers.
    pub id: String,
    pub refs: Vec<String>,
    /// Attachments that are about to be deleted.
    pub cut: Vec<usize>,
}

impl Entry {
    pub fn name(&self) -> &str {
        if self.from_name.is_empty() {
            &self.from_addr
        } else {
            &self.from_name
        }
    }

    /// The fraud check is meant for mail from others, not for one's own.
    pub fn own(self) -> Entry {
        Entry { outgoing: true, risk: Risk::None, reasons: Vec::new(), refused: false, sender: Sender::Unknown, ..self }
    }

    /// Takes over what decrypting has brought to light.
    pub fn reveal(&mut self, o: &Entry) {
        self.opened = true;
        self.subject.clone_from(&o.subject);
        self.preview.clone_from(&o.preview);
        self.text.clone_from(&o.text);
        (self.files, self.images, self.trackers, self.links) = (o.files, o.images, o.trackers, o.links);
        if !self.outgoing {
            self.risk = self.risk.max(o.risk);
            for r in &o.reasons {
                if !self.reasons.contains(r) {
                    self.reasons.push(r.clone());
                }
            }
        }
    }

    pub fn level(&self) -> Risk {
        if self.trusted {
            Risk::None
        } else {
            self.risk
        }
    }

    pub fn matches(&self, q: &str) -> bool {
        q.split_whitespace().all(|w| self.text.contains(w) || self.from_name.to_lowercase().contains(w) || self.from_addr.contains(w) || self.to.to_lowercase().contains(w) || self.subject.to_lowercase().contains(w))
    }
}

pub struct File {
    /// A picture that belongs to the text.
    pub inside: bool,
    /// Name by which the text refers to it.
    pub cid: String,
    /// What a look into the file has shown, the worst first.
    pub found: Vec<Why>,
    /// Answer of a virus scanner, if there is one. Empty means clean.
    pub virus: std::sync::OnceLock<String>,
    pub name: String,
    pub kind: String,
    pub size: String,
    pub data: Vec<u8>,
}

/// An opened message.
#[derive(Default)]
pub struct View {
    /// Result of decrypting, if that was necessary and possible.
    pub open: Option<Res<()>>,
    pub signed: Signed,
    /// Public keys that came with the message.
    pub found: Vec<(Info, Vec<u8>)>,
    pub doc: Doc,
    pub files: Vec<File>,
    /// Pictures inside the text, by name.
    pub pics: Vec<(String, Pic)>,
    /// Small versions of attached pictures.
    pub small: Vec<Option<Pic>>,
    pub head: Head,
    /// Attachments can be taken out of this message.
    pub can_strip: bool,
}

/// What a reply needs to know.
#[derive(Default, Clone, Debug)]
pub struct Head {
    pub message_id: String,
    pub references: Vec<String>,
    pub reply_to: Vec<(String, String)>,
    pub to: Vec<(String, String)>,
    pub cc: Vec<(String, String)>,
}

struct Raw {
    entry: Entry,
    view: View,
    senders: usize,
    reply_to: Option<String>,
}

pub(crate) fn parser() -> MessageParser {
    MessageParser::new().max_depth(30).max_parts(1_000)
}

/// All attachments with name and kind, in the order that numbers them.
pub(crate) fn attached<'m>(m: &'m mail_parser::Message<'_>) -> Vec<(mail_parser::MessagePart<'m>, String, String)> {
    let mut out = Vec::new();
    for p in m.attachments().take(200) {
        if p.is_content_type(crate::strip::KIND.0, crate::strip::KIND.1) {
            continue;
        }
        let kind = p.content_type().map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or_default()).to_ascii_lowercase()).unwrap_or_else(|| "application/octet-stream".into());
        let name = crate::util::file_name(p.attachment_name().unwrap_or(match kind.as_str() {
            "message/rfc822" => "message.eml",
            "text/calendar" => "event.ics",
            "text/html" => "page.html",
            "image/png" => crate::t("Bild.png", "picture.png"),
            "image/jpeg" | "image/jpg" => crate::t("Bild.jpg", "picture.jpg"),
            "image/gif" => crate::t("Bild.gif", "picture.gif"),
            "image/webp" => crate::t("Bild.webp", "picture.webp"),
            _ => "attachment",
        }));
        out.push((p, name, kind));
    }
    out
}

/// The encrypted part of a message, and whether a whole message is inside.
fn cipher(m: &mail_parser::Message<'_>) -> Option<(Vec<u8>, bool)> {
    let head = b"-----BEGIN PGP MESSAGE";
    if m.root_part().is_content_type("multipart", "encrypted") || m.parts().any(|p| p.is_content_type("application", "pgp-encrypted")) {
        let p = m.parts().find(|p| !p.is_multipart() && (p.decoded().trim_ascii_start().starts_with(head) || p.is_content_type("application", "octet-stream")))?;
        return Some((p.decoded().into_owned(), true));
    }
    let t = m.text_bodies().next()?;
    t.trim_start().as_bytes().starts_with(head).then(|| (pgp::block(&t, "MESSAGE").unwrap_or(&t).as_bytes().to_vec(), false))
}

/// Checks the signature of a message that is signed but readable. Only the
/// plain form with exactly two parts counts, so nothing unsigned can hide.
fn check(m: &mail_parser::Message<'_>, keys: &Keys) -> Signed {
    let root = m.root_part();
    let parts: Vec<_> = root.children().take(3).collect();
    let (true, [a, b]) = (root.is_content_type("multipart", "signed"), &parts[..]) else { return Signed::No };
    if !b.is_content_type("application", "pgp-signature") {
        return Signed::No;
    }
    let (part, sig) = (a.raw(), b.decoded());
    // The signature covers lines that end the way they do on the wire.
    let mut wire = Vec::with_capacity(part.len());
    for (i, c) in part.iter().enumerate() {
        if *c == b'\n' && (i == 0 || part[i - 1] != b'\r') {
            wire.push(b'\r');
        }
        wire.push(*c);
    }
    let first = keys.check(&wire, &sig);
    if first != Signed::Bad {
        return first;
    }
    for x in [wire.strip_suffix(b"\r\n").map(<[u8]>::to_vec), Some([&wire[..], b"\r\n"].concat())].into_iter().flatten() {
        if let s @ Signed::Good { .. } = keys.check(&x, &sig) {
            return s;
        }
    }
    first
}

/// Public keys in the header or attached.
fn keys_in(m: &mail_parser::Message<'_>, from: &str, files: &[File], known: &Keys) -> Vec<(Info, Vec<u8>)> {
    use base64::prelude::*;
    let mut raw: Vec<(Vec<u8>, bool)> = Vec::new();
    let head = String::from_utf8_lossy(m.root_part().raw_headers()).replace("\r\n", "\n").replace("\n ", " ").replace("\n\t", " ");
    if let Some(h) = head.lines().find_map(|l| l.split_once(':').filter(|x| x.0.eq_ignore_ascii_case("autocrypt"))).map(|x| x.1) {
        let get = |k: &str| h.split(';').find_map(|p| p.split_once('=').filter(|(n, _)| n.trim().eq_ignore_ascii_case(k)).map(|x| x.1.split_whitespace().collect::<String>()));
        if get("addr").is_some_and(|a| a.eq_ignore_ascii_case(from)) {
            raw.extend(get("keydata").and_then(|d| BASE64_STANDARD.decode(d).ok()).map(|d| (d, true)));
        }
    }
    raw.extend(files.iter().filter(|f| f.data.len() < 200_000 && (f.kind == "application/pgp-keys" || f.data.trim_ascii_start().starts_with(b"-----BEGIN PGP PUBLIC KEY"))).take(5).map(|f| (f.data.clone(), false)));
    let mut out: Vec<(Info, Vec<u8>)> = Vec::new();
    for (d, own) in raw {
        // Secret keys never belong into a message and are not taken over.
        let Ok((_, people)) = pgp::read(&d, "") else { continue };
        for p in people.into_iter().take(5) {
            if !known.has(&p.info.id) && p.info.usable && (!own || p.info.has(from)) && !out.iter().any(|o| o.0.id == p.info.id) {
                out.push((p.info, d.clone()));
            }
        }
    }
    out
}

fn read(raw: &[u8], data: bool, keys: Option<&Keys>, inner: bool) -> Option<Raw> {
    let m = parser().parse(raw)?;
    let list = |l: Option<mail_parser::AddressList<'_>>| -> Vec<(String, String)> { l.into_iter().flat_map(|l| l.mailboxes().map(|b| (clean(b.name().unwrap_or_default()), clean(b.address().unwrap_or_default()))).collect::<Vec<_>>()).take(50).collect() };
    let from = list(m.from());
    let senders = from.len().max(m.all_from().count());
    let (from_name, from_addr) = from.into_iter().next().unwrap_or_default();
    let to = list(m.to()).into_iter().map(|(_, a)| a).filter(|a| !a.is_empty()).take(5).collect::<Vec<_>>().join(", ");

    let secret = cipher(&m);
    let encrypted = secret.is_some() || m.root_part().is_content_type("multipart", "encrypted");
    if let (Some((c, whole)), Some(k), false) = (&secret, keys, inner) {
        let r = match k.open(c, None) {
            Ok(o) if *whole => read(&o.data, data, keys, true).map(|mut r| {
                if o.signed != Signed::No {
                    r.view.signed = o.signed;
                }
                r
            }),
            Ok(o) => {
                let doc = html::plain(&String::from_utf8_lossy(&o.data));
                let text = words(&doc);
                let entry = Entry { preview: cut(&clean(&text), 160), text: cut(&clean(&text).to_lowercase(), 60_000), links: count(&doc), ..Default::default() };
                Some(Raw { entry, view: View { doc, signed: o.signed, ..Default::default() }, senders: 1, reply_to: None })
            }
            Err(e) => {
                let mut r = read(raw, data, None, true)?;
                r.view.open = Some(Err(e));
                return Some(r);
            }
        };
        // Sender, recipients and date stay those of the envelope.
        let (mut i, o) = (r?, read(raw, false, None, true)?);
        let subject = if i.entry.subject.is_empty() { o.entry.subject.clone() } else { std::mem::take(&mut i.entry.subject) };
        i.entry = Entry { subject, preview: i.entry.preview, text: i.entry.text, files: i.entry.files, images: i.entry.images, trackers: i.entry.trackers, links: i.entry.links, opened: true, ..o.entry };
        i.view.found = keys_in(&m, &i.entry.from_addr, &i.view.files, k);
        i.view.head = o.view.head;
        i.view.open = Some(Ok(()));
        return Some(Raw { senders: o.senders, reply_to: o.reply_to, ..i });
    }
    let mut doc = Doc::default();
    if !encrypted {
        // The HTML version is what a sender expects to be read, so this is
        // also what has to be checked.
        for p in m.html_body() {
            let d = match p.kind() {
                PartKind::Html => p.text().map(|t| html::read(&t)),
                _ => p.text().map(|t| html::plain(&t)),
            };
            if let Some(d) = d {
                join(&mut doc, d);
            }
        }
        if doc.blocks.is_empty() {
            for t in m.text_bodies().take(20) {
                join(&mut doc, html::plain(&t));
            }
        }
    }
    let mut files = Vec::new();
    for (p, name, kind) in attached(&m) {
        // Pictures that belong to the design of the text are not files.
        let cid = p.content_id().map(|c| c.trim_matches(['<', '>']).to_owned());
        let inside = kind.starts_with("image/") && cid.as_ref().is_some_and(|c| p.attachment_name().is_none() || doc.blocks.iter().any(|b| b.pic.as_deref() == Some(c.as_str())));
        let d = p.decoded();
        files.push(File { inside, cid: cid.unwrap_or_default(), found: scan::check(&name, &d), virus: Default::default(), size: size(d.len()), name, kind, data: if data { d.into_owned() } else { Vec::new() } });
    }
    if secret.as_ref().is_some_and(|s| s.1) {
        // The shell of an encrypted message is not an attachment.
        files.retain(|f| data && f.kind != "application/pgp-encrypted");
    }
    let text = words(&doc);
    let date = m.date().filter(|d| d.is_valid()).map(|d| d.to_timestamp()).unwrap_or(0);
    let entry = Entry {
        from_name,
        from_addr: from_addr.to_lowercase(),
        to,
        subject: cut(&clean(m.subject().unwrap_or_default()), 300),
        date,
        preview: cut(&clean(&text), 160),
        text: {
            let mut t = cut(&clean(&text).to_lowercase(), 60_000);
            for f in files.iter().filter(|f| !f.inside).take(20) {
                t.push(' ');
                t.push_str(&f.name.to_lowercase());
            }
            t
        },
        size: raw.len() as u32,
        files: files.iter().filter(|f| !f.inside).count(),
        encrypted,
        images: doc.images,
        trackers: doc.trackers,
        links: count(&doc),
        ..Default::default()
    };
    let mut entry = entry;
    let head = Head { message_id: m.message_id().unwrap_or_default().to_string(), references: m.references().into_iter().flat_map(|l| l.iter().map(|r| r.to_string()).collect::<Vec<_>>()).take(100).collect(), reply_to: list(m.reply_to()), to: list(m.to()), cc: list(m.cc()) };
    entry.id = cut(&head.message_id, 300);
    entry.refs = head.references.iter().rev().take(12).cloned().chain(m.in_reply_to().into_iter().flat_map(|l| l.iter().map(|r| r.to_string()).collect::<Vec<_>>()).take(2)).filter(|r| r.len() < 300).collect();
    let pics = if data { pictures(&m, &doc) } else { Vec::new() };
    let reply_to = head.reply_to.first().map(|(_, a)| a.to_lowercase());
    let signed = keys.map(|k| check(&m, k)).unwrap_or_default();
    let found = keys.map(|k| keys_in(&m, &entry.from_addr, &files, k)).unwrap_or_default();
    let can_strip = data && !encrypted && strip::possible(&m);
    Some(Raw { entry, view: View { can_strip, doc, files, pics, small: Vec::new(), head, signed, found, open: None }, senders, reply_to })
}

fn words(doc: &Doc) -> String {
    let mut text = String::new();
    for b in &doc.blocks {
        for s in &b.spans {
            text.push_str(&s.text);
        }
        text.push(' ');
        if text.len() > 70_000 {
            break;
        }
    }
    text
}

/// Pictures of the message that its text refers to.
fn pictures(m: &mail_parser::Message<'_>, doc: &Doc) -> Vec<(String, Pic)> {
    let mut out: Vec<(String, Pic)> = Vec::new();
    for n in doc.blocks.iter().filter_map(|b| b.pic.as_ref()).take(200) {
        if out.len() >= 40 || out.iter().any(|o| o.0 == *n) {
            continue;
        }
        let p = m.parts().find(|p| p.content_id().is_some_and(|c| c.trim_matches(['<', '>']) == n.as_str()));
        if let Some(x) = p.and_then(|p| picture::decode(&p.decoded(), 1_400)) {
            out.push((n.clone(), x));
        }
    }
    out
}

fn previews(v: &mut View) {
    v.small = v.files.iter().enumerate().map(|(i, f)| (i < 40 && !f.inside && f.kind.starts_with("image/")).then(|| picture::decode(&f.data, 900)).flatten()).collect();
}

fn count(doc: &Doc) -> usize {
    doc.links.iter().filter(|l| safety::target(&l.href).is_some()).count()
}

fn join(a: &mut Doc, b: Doc) {
    let off = a.links.len();
    a.blocks.extend(b.blocks.into_iter().map(|mut x| {
        for s in &mut x.spans {
            s.link = s.link.map(|l| l + off);
        }
        x
    }));
    a.links.extend(b.links);
    a.images += b.images;
    a.trackers += b.trackers;
}

/// A fault in one message must never stop the whole program.
fn guarded<T>(f: impl FnOnce() -> Option<T>) -> Option<T> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).ok().flatten()
}

fn judged(r: Raw, own: &str, sender: Sender, refused: bool) -> (Entry, View) {
    let found: Vec<(String, Why)> = r.view.files.iter().filter_map(|f| Some((f.name.clone(), f.found.first()?.clone()))).collect();
    let names: Vec<String> = r.view.files.iter().map(|f| f.name.clone()).collect();
    let e = r.entry;
    let (risk, reasons) = safety::judge(&Facts { from_name: &e.from_name, from_addr: &e.from_addr, senders: r.senders, reply_to: r.reply_to.as_deref(), own, subject: &e.subject, text: &e.text, links: &r.view.doc.links, files: &names, found: &found, sender: &sender, refused });
    (Entry { sender, refused, risk, reasons, ..e }, r.view)
}

/// Date of a message in the form that a mail server expects.
pub fn arrived(raw: &[u8]) -> String {
    guarded(|| {
        let m = parser().parse(raw)?;
        let d = m.date().filter(|d| d.is_valid())?;
        let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"].get(usize::from(d.month).checked_sub(1)?)?;
        Some(format!("{:02}-{month}-{:04} {:02}:{:02}:{:02} {}{:02}{:02}", d.day, d.year, d.hour, d.minute, d.second, if d.tz_before_gmt { '-' } else { '+' }, d.tz_hour, d.tz_minute))
    }).unwrap_or_default()
}

/// Builds the list entry including the fraud check.
pub fn entry(raw: &[u8], own: &str, sender: Sender, refused: bool) -> Entry {
    guarded(|| Some(judged(read(raw, false, None, false)?, own, sender, refused).0)).unwrap_or_else(|| Entry { subject: crate::t("Diese Mail ist beschädigt", "This message is damaged").into(), size: raw.len() as u32, ..Default::default() })
}

/// Messages that look like fraud are opened without decoding pictures.
pub fn view(raw: &[u8], pictures: bool) -> Option<View> {
    guarded(|| {
        read(raw, true, None, false).map(|r| {
            let mut v = r.view;
            if pictures {
                previews(&mut v);
            } else {
                v.pics.clear();
            }
            v
        })
    })
}

/// Opens a message with the keys of the reader. What was decrypted goes
/// through the fraud check like any other message.
pub fn open(raw: &[u8], own: &str, sender: Sender, refused: bool, keys: &Keys, pictures: bool) -> Option<(View, Option<Entry>)> {
    guarded(|| {
        let (e, mut v) = judged(read(raw, true, Some(keys), false)?, own, sender, refused);
        if pictures && e.level() < Risk::Danger {
            previews(&mut v);
        } else {
            v.pics.clear();
        }
        Some((v, e.opened.then_some(e)))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIL: &str = "From: =?utf-8?Q?J=C3=B6rg?= <Joerg@Example.com>\r\nTo: me@example.org\r\nSubject: Rechnung \u{202e}x\r\nDate: Fri, 25 Dec 2026 10:00:00 +0100\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\nContent-Type: multipart/alternative; boundary=c\r\n\r\n--c\r\nContent-Type: text/plain\r\n\r\nplain\r\n--c\r\nContent-Type: text/html; charset=utf-8\r\n\r\n<p>Hallo <a href=https://example.com>hier</a></p><img src=http://t.example.com/a width=1 height=1>\r\n--c--\r\n--b\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"../r.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\naGFsbG8=\r\n--b--\r\n";

    #[test]
    fn reads_a_mail() {
        let e = entry(MAIL.as_bytes(), "me@example.org", Sender::Verified, false);
        assert_eq!((e.name(), e.from_addr.as_str(), e.subject.as_str()), ("Jörg", "joerg@example.com", "Rechnung x"));
        assert_eq!((e.preview.as_str(), e.files, e.trackers, e.links, e.risk), ("Hallo hier", 1, 1, 1, Risk::None));
        assert_eq!(e.date, 1_798_189_200);
        assert!(e.matches("hallo jörg"));
        let v = view(MAIL.as_bytes(), true).unwrap();
        assert_eq!((v.files[0].name.as_str(), &v.files[0].data[..]), ("r.pdf", &b"hallo"[..]));
    }

    #[test]
    fn keys_that_come_along() {
        let a = pgp::create("Anna", "anna@example.org").unwrap();
        let mut k = Keys::default();
        k.add(vec![a.clone()], vec![]);
        let head = k.autocrypt("anna@example.org").unwrap();
        assert!(head.lines().all(|l| l.len() < 78));
        let none = Keys::default();
        let mail = format!("{head}From: Anna@example.org\r\nSubject: x\r\n\r\nHi");
        let v = open(mail.as_bytes(), "", Sender::Unknown, false, &none, true).unwrap().0;
        assert_eq!(v.found[0].0.id, a.info.id);
        assert!(open(mail.replace("From: Anna", "From: Eve").as_bytes(), "", Sender::Unknown, false, &none, true).unwrap().0.found.is_empty());
        assert!(open(mail.as_bytes(), "", Sender::Unknown, false, &k, true).unwrap().0.found.is_empty());
        let mail = format!("From: Anna@example.org\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=b\r\n\r\n--b\r\n\r\nHi\r\n--b\r\nContent-Type: application/pgp-keys; name=k.asc\r\nContent-Disposition: attachment\r\n\r\n{}\r\n--b--\r\n", a.public().unwrap());
        assert_eq!(open(mail.as_bytes(), "", Sender::Unknown, false, &none, true).unwrap().0.found.len(), 1);
    }

    #[test]
    fn broken_input() {
        for m in ["", "\r\n", "Content-Type: multipart/mixed; boundary=x\r\n\r\n--x\r\n--x\r\n", "From: \r\nSubject:\r\n\r\n"] {
            entry(m.as_bytes(), "", Sender::Unknown, false);
            view(m.as_bytes(), true);
        }
        // Damaged copies of a real message.
        let mut x = 9u32;
        for _ in 0..3_000 {
            let mut b = MAIL.as_bytes().to_vec();
            for _ in 0..6 {
                x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
                let i = (x >> 8) as usize % b.len();
                b[i] = (x >> 16) as u8;
            }
            assert!(read(&b, true, Some(&Keys::default()), false).is_some());
        }
    }

    #[test]
    fn encrypted_mail_is_recognised() {
        let e = entry(b"From: a@b.de\r\n\r\n-----BEGIN PGP MESSAGE-----\r\n\r\nabc\r\n", "", Sender::Unknown, false);
        assert!(e.encrypted && e.preview.is_empty());
    }
}

#[cfg(test)]
mod storm {
    use super::*;

    /// Thousands of damaged messages. None may stop the program or take long.
    #[test]
    #[ignore = "takes a minute"]
    fn damaged_messages() {
        let mut seeds: Vec<Vec<u8>> = std::env::var("MAILS").iter().flat_map(|d| std::fs::read_dir(d).unwrap()).map(|f| std::fs::read(f.unwrap().path()).unwrap()).collect();
        seeds.sort();
        assert!(!seeds.is_empty());
        let mut r = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = |n: usize| {
            r ^= r << 13;
            r ^= r >> 7;
            r ^= r << 17;
            (r % n.max(1) as u64) as usize
        };
        let end = std::time::Instant::now() + std::time::Duration::from_secs(60);
        let (mut n, mut slow) = (0, std::time::Duration::ZERO);
        while std::time::Instant::now() < end {
            let mut m = seeds[next(seeds.len())].clone();
            for _ in 0..1 + next(12) {
                let (a, b) = (next(m.len()), next(m.len().min(400)));
                match next(5) {
                    0 => m[a] = next(256) as u8,
                    1 => m[a] ^= 1 << next(8),
                    2 => drop(m.drain(a..(a + b).min(m.len()))),
                    3 => {
                        let c = m[a..(a + b).min(m.len())].to_vec();
                        let at = next(m.len());
                        m.splice(at..at, c);
                    }
                    _ => m.truncate(a.max(1)),
                }
                if m.is_empty() {
                    m.push(b'x');
                }
            }
            let t = std::time::Instant::now();
            // Without the safety net, so that every fault shows.
            let v = read(&m, true, None, false);
            for f in v.iter().flat_map(|v| &v.view.files) {
                let _ = scan::check(&f.name, &f.data);
            }
            let _ = strip::remove(&m, &[next(3)]);
            slow = slow.max(t.elapsed());
            n += 1;
        }
        println!("{n} messages, slowest {slow:?}");
        assert!(slow < std::time::Duration::from_secs(5));
    }
}
