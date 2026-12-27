//! Builds outgoing messages and looks for slips before they are sent.

use crate::pgp::Keys;
use crate::store::Account;
use crate::util::{clean, domain_of};
use crate::{t, Res};
use mail_builder::headers::address::Address;
use mail_builder::headers::message_id::MessageId;
use crate::sign::{self, Sign};
use mail_builder::mime::MimePart;
use mail_builder::MessageBuilder;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Draft {
    pub id: String,
    pub account: String,
    /// Name to send under, if the account has none yet.
    pub name: String,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    pub body: String,
    pub in_reply_to: String,
    pub references: Vec<String>,
    pub files: Vec<Attached>,
    pub updated: i64,
    /// Encrypt with OpenPGP. Empty as long as nobody decided.
    pub encrypt: Option<bool>,
    /// Number of the signature, empty for none.
    pub sign: String,
    /// Line that introduces the quoted message. The signature stands above
    /// it, unless this is empty.
    pub quote: String,
    /// Bold, colors, links and pictures. Nothing for a letter of mere text.
    pub design: Option<sign::Design>,
    /// Pictures that stand in the text.
    pub pics: Vec<Attached>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Attached {
    pub id: String,
    pub name: String,
    pub kind: String,
    pub size: usize,
    /// Place, device and time were removed from this picture.
    pub cleaned: bool,
}

/// All attachments of one message together. Most providers stop at 25 MB,
/// and the transport makes files a third larger.
pub const MAX_FILES: usize = 18_000_000;

impl Draft {
    pub fn empty(&self) -> bool {
        self.to.trim().is_empty() && self.cc.trim().is_empty() && self.bcc.trim().is_empty() && self.subject.trim().is_empty() && self.body.trim().is_empty() && self.files.is_empty()
    }

    /// Reads a link such as `mailto:a@b.de?subject=Hi`. Whoever wrote the page
    /// with the link decides what stands in it, so files and hidden
    /// recipients are left out.
    pub fn from_link(s: &str) -> Option<Draft> {
        // In these links a plus is a plus and not a space.
        let u = url::Url::parse(&s.get(..s.len().min(20_000)).unwrap_or_default().replace('+', "%2B")).ok().filter(|u| u.scheme() == "mailto")?;
        let part = |s: &str| url::form_urlencoded::parse(format!("x={}", s.replace('&', "%26")).as_bytes()).next().map(|p| p.1.into_owned()).unwrap_or_default();
        let mut d = Draft { id: crate::store::new_id(), to: clean(&part(u.path())), ..Default::default() };
        for (k, v) in u.query_pairs() {
            match k.to_ascii_lowercase().as_str() {
                "to" | "cc" => {
                    let l = if k.eq_ignore_ascii_case("to") { &mut d.to } else { &mut d.cc };
                    *l = clean(&format!("{l}{}{v}", if l.is_empty() { "" } else { ", " }));
                }
                "subject" => d.subject = crate::util::cut(&clean(&v), 500),
                "body" => d.body = v.replace("\r\n", "\n").chars().filter(|c| *c == '\n' || !c.is_control()).collect(),
                _ => {}
            }
        }
        Some(d)
    }

    pub fn recipients(&self) -> Res<Vec<(String, String)>> {
        let mut out: Vec<(String, String)> = Vec::new();
        for l in [&self.to, &self.cc, &self.bcc] {
            for a in addresses(l)? {
                if !out.iter().any(|o| o.1.eq_ignore_ascii_case(&a.1)) {
                    out.push(a);
                }
            }
        }
        Ok(out)
    }
}

/// Splits a line such as `"Hofer, Lena" <lena@example.com>, tom@example.org`.
pub fn addresses(line: &str) -> Res<Vec<(String, String)>> {
    let (mut parts, mut now, mut quoted) = (Vec::new(), String::new(), false);
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            ',' | ';' | '\n' if !quoted => parts.push(std::mem::take(&mut now)),
            c => now.push(c),
        }
    }
    parts.push(now);
    let mut out = Vec::new();
    for p in parts {
        let p = clean(&p);
        if p.is_empty() {
            continue;
        }
        let (name, a) = match p.rsplit_once('<') {
            Some((n, a)) => (n.trim().to_owned(), a.trim_end_matches('>').trim().to_owned()),
            None => (String::new(), p.clone()),
        };
        out.push((name, address(&a).ok_or_else(|| format!("{} {p}", t("Diese Adresse ist nicht vollständig:", "This address is not complete:")))?));
    }
    Ok(out)
}

/// Checks an address and brings its domain into the form used on the wire.
fn address(a: &str) -> Option<String> {
    let (local, domain) = a.rsplit_once('@')?;
    let fine = !local.is_empty() && local.len() <= 64 && local.chars().all(|c| c.is_ascii_alphanumeric() || "!#$%&'*+-/=?^_`{|}~.".contains(c)) && !local.starts_with('.') && !local.ends_with('.') && !local.contains("..");
    let host = match url::Host::parse(domain).ok()? {
        url::Host::Domain(d) => d,
        _ => return None,
    };
    let whole = host.contains('.') && !host.starts_with('.') && !host.ends_with('.') && !host.contains("..");
    (fine && whole).then(|| format!("{local}@{host}"))
}

/// Creates the message. Returns its ID and its content. Hidden recipients
/// appear nowhere in it, nor do the program or this computer.
pub fn build(d: &Draft, a: &Account, files: Vec<Vec<u8>>) -> Res<(String, Vec<u8>)> {
    build_signed(d, a, files, None, Vec::new())
}

/// Like `build`, with a signature and the content of all pictures in the text.
pub fn build_signed(d: &Draft, a: &Account, files: Vec<Vec<u8>>, sign: Option<&Sign>, pics: Vec<(Attached, Vec<u8>)>) -> Res<(String, Vec<u8>)> {
    let id = format!("{}{}@{}", crate::store::new_id(), crate::store::new_id(), address(&a.email).map(|x| domain_of(&x).to_owned()).ok_or_else(|| t("Die eigene Adresse ist ungültig.", "Your own address is not valid.").to_owned())?);
    let list = |l: &str| -> Res<Option<Address<'static>>> {
        let v = addresses(l)?;
        Ok((!v.is_empty()).then(|| Address::new_list(v.into_iter().map(|(n, a)| Address::new_address((!n.is_empty()).then_some(n), a)).collect())))
    };
    let name = clean(if d.name.trim().is_empty() { &a.name } else { &d.name });
    let mut m = MessageBuilder::new().from(Address::new_address((!name.is_empty()).then_some(name), a.email.clone())).subject(clean(&d.subject)).message_id(MessageId::new(id.clone())).date(crate::util::now());
    match list(&d.to)? {
        Some(x) => m = m.to(x),
        None => m = m.header("To", mail_builder::headers::raw::Raw::new("undisclosed-recipients:;")),
    }
    if let Some(x) = list(&a.reply_to)?.filter(|_| !a.reply_to.trim().eq_ignore_ascii_case(&a.email)) {
        m = m.reply_to(x);
    }
    if let Some(x) = list(&d.cc)? {
        m = m.cc(x);
    }
    let known = |s: &String| !s.is_empty() && s.len() < 900 && s.chars().all(|c| c.is_ascii_graphic() && !matches!(c, '<' | '>'));
    if known(&d.in_reply_to) {
        m = m.in_reply_to(MessageId::new(d.in_reply_to.clone()));
        let refs: Vec<String> = d.references.iter().filter(|r| known(r)).cloned().collect();
        let from = refs.len().saturating_sub(20);
        if !refs.is_empty() {
            m = m.references(MessageId::from(refs[from..].to_vec()));
        }
    }
    let body: String = d.body.replace("\r\n", "\n").chars().filter(|c| *c == '\n' || *c == '\t' || !c.is_control()).collect();
    let (text, html) = match (&d.design, sign) {
        (Some(x), s) => {
            let (t, h) = sign::letter(&sign::Rich::with(&d.body, Some(x)), &d.pics, s, &d.quote);
            (t, Some(h))
        }
        (None, Some(s)) => sign::join(&body, s, &d.quote),
        (None, None) => (body, None),
    };
    let wire = |s: String| s.replace('\n', "\r\n");
    let text = MimePart::new("text/plain", wire(text + "\n"));
    let mut main = match html {
        Some(h) => {
            let mut both = MimePart::new("multipart/alternative", vec![text, MimePart::new("text/html", wire(h.clone()))]);
            let used: Vec<_> = pics.into_iter().filter(|p| h.contains(&sign::cid(&p.0.id))).collect();
            if !used.is_empty() {
                let mut all = vec![both];
                all.extend(used.into_iter().map(|(f, d)| MimePart::new(f.kind, d).inline().cid(sign::cid(&f.id))));
                both = MimePart::new("multipart/related", all);
            }
            both
        }
        None => text,
    };
    if !d.files.is_empty() {
        let mut all = vec![main];
        all.extend(d.files.iter().zip(files).map(|(f, data)| MimePart::new(f.kind.clone(), data).attachment(f.name.clone())));
        main = MimePart::new("multipart/mixed", all);
    }
    m = m.body(main);
    Ok((id, m.write_to_vec().map_err(|e| e.to_string())?))
}

/// Puts a finished message into an encrypted one. The real subject travels
/// inside, outside there are only dots.
pub fn seal(raw: &[u8], keys: &Keys, from: &str, to: &[String]) -> Res<Vec<u8>> {
    let broken = || "MIME".to_owned();
    let cut = raw.windows(4).position(|w| w == b"\r\n\r\n").ok_or_else(broken)?;
    let head = std::str::from_utf8(&raw[..cut]).map_err(|_| broken())?;
    let mut lines: Vec<String> = Vec::new();
    for l in head.split("\r\n") {
        match lines.last_mut() {
            Some(x) if l.starts_with([' ', '\t']) => {
                x.push_str("\r\n");
                x.push_str(l);
            }
            _ => lines.push(l.to_owned()),
        }
    }
    let is = |l: &str, n: &str| l.split_once(':').is_some_and(|x| x.0.eq_ignore_ascii_case(n));
    let (mut out, mut inner) = (String::new(), String::new());
    for l in lines {
        if is(&l, "content-type") {
            inner += &format!("{};\r\n protected-headers=\"v1\"\r\n", l.trim_end_matches(';'));
        } else if l.to_ascii_lowercase().starts_with("content-") {
            inner += &format!("{l}\r\n");
        } else if is(&l, "subject") {
            inner += &format!("{l}\r\n");
            out += "Subject: ...\r\n";
        } else if !is(&l, "mime-version") {
            if is(&l, "from") || is(&l, "to") || is(&l, "cc") {
                inner += &format!("{l}\r\n");
            }
            out += &format!("{l}\r\n");
        }
    }
    let mut data = inner.into_bytes();
    data.extend_from_slice(b"\r\n");
    data.extend_from_slice(&raw[cut + 4..]);
    let c = keys.encrypt_mail(data, from, to)?.replace("\r\n", "\n").replace('\n', "\r\n");
    let b = format!("{}{}", crate::store::new_id(), crate::store::new_id());
    Ok(format!("{out}MIME-Version: 1.0\r\nContent-Type: multipart/encrypted; protocol=\"application/pgp-encrypted\";\r\n boundary=\"{b}\"\r\n\r\n--{b}\r\nContent-Type: application/pgp-encrypted\r\nContent-Description: PGP/MIME version identification\r\n\r\nVersion: 1\r\n\r\n--{b}\r\nContent-Type: application/octet-stream; name=\"encrypted.asc\"\r\nContent-Description: OpenPGP encrypted message\r\nContent-Disposition: inline; filename=\"encrypted.asc\"\r\n\r\n{}\r\n--{b}--\r\n", c.trim_end()).into_bytes())
}

pub fn kind_of(name: &str) -> &'static str {
    match crate::safety::extension(name).as_str() {
        "pdf" => "application/pdf",
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "webp" => "image/webp",
        "gif" => "image/gif",
        "heic" => "image/heic",
        "txt" | "log" | "md" => "text/plain",
        "csv" => "text/csv",
        "vcf" => "text/vcard",
        "ics" => "text/calendar",
        "zip" => "application/zip",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "asc" => "application/pgp-keys",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "odt" => "application/vnd.oasis.opendocument.text",
        "ods" => "application/vnd.oasis.opendocument.spreadsheet",
        _ => "application/octet-stream",
    }
}

/// Removes place, device and time from a picture. The picture itself is not
/// touched. Returns nothing if there was nothing to remove.
pub fn without_traces(data: &[u8]) -> Option<Vec<u8>> {
    let out = if data.starts_with(b"\xff\xd8\xff") {
        jpeg(data)?
    } else if data.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(data)?
    } else if data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        webp(data)?
    } else {
        return None;
    };
    (out.len() != data.len()).then_some(out)
}

fn jpeg(d: &[u8]) -> Option<Vec<u8>> {
    let mut out = d[..2].to_vec();
    let (mut i, mut turn) = (2, 1u8);
    let mut rest = Vec::new();
    loop {
        if *d.get(i)? != 0xff {
            return None;
        }
        let m = *d.get(i + 1)?;
        if m == 0xff {
            i += 1;
            continue;
        }
        if m == 0xda {
            break;
        }
        let n = u16::from_be_bytes([*d.get(i + 2)?, *d.get(i + 3)?]) as usize;
        let part = d.get(i..i + 2 + n).filter(|_| n >= 2)?;
        match m {
            0xe1 => turn = orientation(&part[4..]).unwrap_or(turn),
            // Comments and data of picture programs.
            0xed | 0xfe => {}
            _ => rest.extend_from_slice(part),
        }
        i += 2 + n;
    }
    if (2..=8).contains(&turn) {
        // Without this one value the picture would lie on its side.
        out.extend_from_slice(b"\xff\xe1\x00\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0");
        out.extend_from_slice(&[turn, 0, 0, 0, 0, 0, 0]);
    }
    out.extend(rest);
    out.extend_from_slice(&d[i..]);
    Some(out)
}

fn orientation(p: &[u8]) -> Option<u8> {
    let t = p.strip_prefix(b"Exif\0\0")?;
    let big = t.starts_with(b"MM");
    let u16_at = |i: usize| t.get(i..i.checked_add(2)?).map(|b| if big { u16::from_be_bytes([b[0], b[1]]) } else { u16::from_le_bytes([b[0], b[1]]) });
    let at = t.get(4..8).map(|b| if big { u32::from_be_bytes([b[0], b[1], b[2], b[3]]) } else { u32::from_le_bytes([b[0], b[1], b[2], b[3]]) })? as usize;
    let n = u16_at(at)? as usize;
    (0..n.min(200)).map(|k| at + 2 + 12 * k).find(|e| u16_at(*e) == Some(0x0112)).and_then(|e| u16_at(e + 8)).map(|v| v as u8)
}

fn png(d: &[u8]) -> Option<Vec<u8>> {
    let mut out = d[..8].to_vec();
    let mut i = 8;
    while i < d.len() {
        let n = u32::from_be_bytes(d.get(i..i + 4)?.try_into().ok()?) as usize;
        let c = d.get(i..i.checked_add(n)?.checked_add(12)?)?;
        if !matches!(&c[4..8], b"eXIf" | b"tEXt" | b"zTXt" | b"iTXt" | b"tIME") {
            out.extend_from_slice(c);
        }
        i += c.len();
    }
    Some(out)
}

fn webp(d: &[u8]) -> Option<Vec<u8>> {
    let mut out = d[..12].to_vec();
    let mut i = 12;
    while i < d.len() {
        let n = u32::from_le_bytes(d.get(i + 4..i + 8)?.try_into().ok()?) as usize;
        let c = d.get(i..i.checked_add(8)?.checked_add(n)?.checked_add(n & 1)?.min(d.len()))?;
        match &c[..4] {
            b"EXIF" | b"XMP " => {}
            b"VP8X" => {
                let at = out.len() + 8;
                out.extend_from_slice(c);
                *out.get_mut(at)? &= !0x0c;
            }
            _ => out.extend_from_slice(c),
        }
        i += c.len();
    }
    let n = (out.len() as u32 - 8).to_le_bytes();
    out[4..8].copy_from_slice(&n);
    Some(out)
}

/// Something the writer should look at once more.
#[derive(Clone, Debug, PartialEq)]
pub enum Slip {
    NoSubject,
    FileForgotten,
    Typo(String, String),
    ManySeeEachOther(usize),
    NobodyReads(String),
    NewRecipient(String),
}

impl Slip {
    /// New recipients are only a piece of information.
    pub fn serious(&self) -> bool {
        !matches!(self, Slip::NewRecipient(_))
    }

    pub fn text(&self) -> String {
        let f = |s: &str, v: &[&str]| v.iter().fold(s.to_owned(), |s, v| s.replacen("{}", v, 1));
        match self {
            Slip::NoSubject => t("Der Betreff fehlt", "The subject is missing").into(),
            Slip::FileForgotten => t("Du schreibst von einem Anhang, es ist aber keiner dabei", "You mention an attachment, but there is none").into(),
            Slip::Typo(a, b) => f(t("{}: Meintest du {}?", "{}: Did you mean {}?"), &[a, b]),
            Slip::ManySeeEachOther(n) => f(t("{} Empfänger sehen gegenseitig ihre Adressen. Nimm dafür besser die Blindkopie.", "{} recipients can see each other's addresses. Better use blind copy for this."), &[&n.to_string()]),
            Slip::NobodyReads(a) => f(t("Antworten an {} liest vermutlich niemand", "Probably nobody reads replies to {}"), &[a]),
            Slip::NewRecipient(a) => f(t("{} schreibst du zum ersten Mal", "You are writing to {} for the first time"), &[a]),
        }
    }
}

const FILE_WORDS: &[&str] = &["im anhang", "anbei", "angehängt", "beigefügt", "attached", "attachment", "enclosed", "ci-joint", "pièce jointe", "adjunto", "allegat", "em anexo", "bijlage", "bijgevoegd", "w załączniku", "załączam", "ekte ", "во вложении"];
const COMMON: &[&str] = &["gmail.com", "gmx.de", "gmx.net", "web.de", "t-online.de", "outlook.com", "outlook.de", "hotmail.com", "hotmail.de", "yahoo.com", "yahoo.de", "icloud.com", "freenet.de", "posteo.de", "googlemail.com", "vodafone.de", "live.de", "aol.com"];

/// Whether two words differ by one letter, or by two swapped letters.
fn close(a: &str, b: &str) -> bool {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let (x, y) = (&a[head..], &b[head..]);
    match x.len() as i32 - y.len() as i32 {
        0 => !x.is_empty() && (x[1..] == y[1..] || (x.len() > 1 && x[0] == y[1] && x[1] == y[0] && x[2..] == y[2..])),
        1 => x[1..] == *y,
        -1 => *x == y[1..],
        _ => false,
    }
}

pub fn slips(d: &Draft, seen: impl Fn(&str) -> bool) -> Vec<Slip> {
    let mut out = Vec::new();
    if d.subject.trim().is_empty() {
        out.push(Slip::NoSubject);
    }
    let own: String = d.body.lines().take_while(|l| !l.starts_with("-----")).filter(|l| !l.starts_with('>')).collect::<Vec<_>>().join("\n").to_lowercase();
    if d.files.is_empty() && FILE_WORDS.iter().any(|w| own.contains(w)) {
        out.push(Slip::FileForgotten);
    }
    let open = addresses(&d.to).unwrap_or_default().len() + addresses(&d.cc).unwrap_or_default().len();
    if open >= 8 {
        out.push(Slip::ManySeeEachOther(open));
    }
    for (_, a) in d.recipients().unwrap_or_default().into_iter().take(50) {
        let dom = domain_of(&a);
        let right = COMMON.iter().find(|c| close(dom, c));
        if let Some(r) = right.filter(|_| !COMMON.contains(&dom) && !crate::discover::is_provider(dom) && !seen(&a)) {
            out.push(Slip::Typo(a.clone(), a.replace(dom, r)));
        } else if ["noreply@", "no-reply@", "donotreply@", "do-not-reply@"].iter().any(|n| a.to_lowercase().starts_with(n)) {
            out.push(Slip::NobodyReads(a));
        } else if !seen(&a) {
            out.push(Slip::NewRecipient(a));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn account() -> Account {
        Account { id: "a".into(), label: "x".into(), email: "me@example.org".into(), host: "h".into(), port: 993, user: String::new(), smtp: None, name: "Jörg Test".into(), reply_to: "Büro <buero@example.org>".into(), signature: String::new(), sign_new_only: false, sign_new: String::new(), sign_answer: String::new(), microsoft: String::new() }
    }

    #[test]
    fn address_lines() {
        assert_eq!(addresses("\"Hofer, Lena\" <lena@example.com>; tom@Müller.de,").unwrap(), [("Hofer, Lena".to_owned(), "lena@example.com".to_owned()), (String::new(), "tom@xn--mller-kva.de".to_owned())]);
        for bad in ["lena", "lena@", "@x.de", "a b@x.de", "a@x", "a@x..de", "a@1.2.3.4", "a@x.de>\r\nBcc: z@z.de", "a..b@x.de"] {
            assert!(addresses(bad).is_err(), "{bad}");
        }
        assert!(addresses(" ,; ").unwrap().is_empty());
    }

    #[test]
    fn message_is_clean() {
        let d = Draft { to: "\"Hofer, Lena\" <lena@example.com>".into(), bcc: "secret@example.net".into(), subject: "Grüße\r\nX-Bad: 1".into(), body: "Hällo\n.\n> alt\nende".into(), in_reply_to: "abc@x.de".into(), references: vec!["1@x.de".into(), "abc@x.de".into()], files: vec![Attached { name: "Übersicht.pdf".into(), kind: "application/pdf".into(), ..Default::default() }], ..Default::default() };
        let (id, raw) = build(&d, &account(), vec![b"%PDF".to_vec()]).unwrap();
        let s = String::from_utf8(raw.clone()).unwrap();
        assert!(!s.contains("secret") && !s.contains("\r\nX-Bad") && !s.to_lowercase().contains("bcc:"), "{s}");
        assert!(!s.to_lowercase().contains("x-mailer") && !s.to_lowercase().contains("user-agent"));
        assert!(s.contains(&format!("<{id}>")) && id.ends_with("@example.org"));
        assert!(s.is_ascii() && s.lines().all(|l| l.len() < 998));
        let e = crate::message::entry(&raw, "", Default::default(), false);
        assert_eq!((e.from_name.as_str(), e.from_addr.as_str(), e.to.as_str(), e.files), ("Jörg Test", "me@example.org", "lena@example.com", 1));
        assert_eq!(e.subject, "Grüße X-Bad: 1");
        let v = crate::message::view(&raw, true).unwrap();
        assert_eq!((v.files[0].name.as_str(), &v.files[0].data[..]), ("Übersicht.pdf", &b"%PDF"[..]));
        assert_eq!(v.doc.blocks[0].text(), "Hällo\n.");
        assert_eq!((v.head.message_id, v.head.references), (id, vec!["1@x.de".to_owned(), "abc@x.de".to_owned()]));
    }

    #[test]
    fn designed_message() {
        let mut r = sign::Rich::plain("Hallo Lena");
        r.style(6, 10, |l| l.bold = true);
        r.picture(10, "p1", 100);
        let pic = Attached { id: "p1".into(), name: "a.png".into(), kind: "image/png".into(), ..Default::default() };
        let d = Draft { to: "l@example.com".into(), body: r.text.clone(), design: r.design(), pics: vec![pic.clone()], ..Default::default() };
        let raw = build_signed(&d, &account(), vec![], None, vec![(pic, b"\x89PNG".to_vec())]).unwrap().1;
        let s = String::from_utf8(raw.clone()).unwrap();
        assert!(s.contains("multipart/related") && s.contains("multipart/alternative") && s.contains("<p1@signature>") && !s.contains("a.png"), "{s}");
        assert!(crate::message::view(&raw, true).unwrap().doc.blocks[0].text().contains("Hallo Lena"));
        // Nothing of it is visible once it is sealed.
        let me = crate::pgp::create("Jo", "me@example.org").unwrap();
        let mut k = Keys::default();
        k.add(vec![me], vec![]);
        let c = seal(&raw, &k, "me@example.org", &["me@example.org".into()]).unwrap();
        let c2 = String::from_utf8(c.clone()).unwrap();
        assert!(!c2.contains("Hallo") && !c2.contains("image/png") && !c2.contains("multipart/related"));
        let (v, _) = crate::message::open(&c, "me@example.org", Default::default(), false, &k, true).unwrap();
        assert!(v.doc.blocks[0].text().contains("Hallo Lena"));
    }

    #[test]
    fn links_to_write() {
        let d = Draft::from_link("mailto:a+b@x.de,c@y.de?subject=Hallo%20Welt&cc=d@z.de&bcc=spy@z.de&attach=/etc/passwd&body=Eins%0D%0AZwei%00%26").unwrap();
        assert_eq!((d.to.as_str(), d.cc.as_str(), d.bcc.as_str(), d.subject.as_str(), d.body.as_str()), ("a+b@x.de,c@y.de", "d@z.de", "", "Hallo Welt", "Eins\nZwei&"));
        assert!(d.files.is_empty() && Draft::from_link("https://x.de").is_none() && Draft::from_link("").is_none());
        let d = Draft::from_link("mailto:?to=a@x.de&subject=x%0D%0ABcc:%20z@z.de").unwrap();
        assert!(d.to == "a@x.de" && !d.subject.contains('\n'));
        assert!(Draft::from_link(&format!("mailto:{}ü", "a".repeat(19_992))).is_none_or(|d| d.to.len() < 20_000));
    }

    #[test]
    fn only_hidden_recipients() {
        let d = Draft { bcc: "a@b.de".into(), ..Default::default() };
        let s = String::from_utf8(build(&d, &account(), vec![]).unwrap().1).unwrap();
        assert!(s.contains("undisclosed-recipients:;") && !s.contains("a@b.de"));
        assert_eq!(d.recipients().unwrap().len(), 1);
    }

    #[test]
    fn traces_are_removed() {
        let mut exif = b"Exif\0\0II\x2a\0\x08\0\0\0\x02\0".to_vec();
        exif.extend_from_slice(b"\x12\x01\x03\0\x01\0\0\0\x06\0\0\0");
        exif.extend_from_slice(b"\x25\x88\x04\0\x01\0\0\0\x30\0\0\0GPSGPS");
        let mut j = b"\xff\xd8\xff\xe0\0\x04ab\xff\xe1".to_vec();
        j.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
        j.extend_from_slice(&exif);
        j.extend_from_slice(b"\xff\xfe\0\x05cam\xff\xda\0\x02picture\xff\xd9");
        let o = without_traces(&j).unwrap();
        let has = |h: &[u8], n: &[u8]| h.windows(n.len()).any(|w| w == n);
        assert!(!has(&o, b"GPS") && !has(&o, b"cam") && has(&o, b"picture") && has(&o, b"ab"));
        assert_eq!(orientation(&o[6..]), Some(6));
        // The small block that keeps the orientation has the right length.
        assert_eq!(o[2 + 2 + 0x22..][..4], [0xff, 0xe0, 0, 4]);
        let mut p = b"\x89PNG\r\n\x1a\n".to_vec();
        for (k, v) in [(b"IHDR", &b"x"[..]), (b"tEXt", b"where"), (b"IEND", b"")] {
            p.extend_from_slice(&(v.len() as u32).to_be_bytes());
            p.extend_from_slice(k);
            p.extend_from_slice(v);
            p.extend_from_slice(&[0; 4]);
        }
        assert!(!has(&without_traces(&p).unwrap(), b"where"));
        assert!(without_traces(b"%PDF").is_none());
        for n in 0..j.len() {
            let _ = without_traces(&j[..n]);
        }
        for n in 0..p.len() {
            let _ = without_traces(&p[..n]);
        }
    }

    #[test]
    fn slips_are_found() {
        let d = Draft { to: "a@gmial.com, b@gmx.at, c@web.d.de".into(), body: "Hallo, im Anhang die Bilder".into(), ..Default::default() };
        let s = slips(&d, |_| false);
        assert_eq!(s[..3], [Slip::NoSubject, Slip::FileForgotten, Slip::Typo("a@gmial.com".into(), "a@gmail.com".into())]);
        assert_eq!(s.iter().filter(|x| x.serious()).count(), 3);
        let quoted = Draft { to: "a@b.de".into(), subject: "x".into(), body: "Danke!\n\n> im Anhang".into(), ..Default::default() };
        assert!(slips(&quoted, |_| true).is_empty());
        assert!(close("gmai.com", "gmail.com") && close("gmaill.com", "gmail.com") && !close("gmail.com", "gmail.com") && !close("example.com", "gmail.com"));
    }
}
