//! What the user keeps: signatures, templates, contacts and rules. Also
//! moves mail and contacts in and out as ordinary files.

use crate::message::Entry;
use crate::sign::Sign;
use crate::util::{clean, cut, domain_of};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Book {
    pub signs: Vec<Sign>,
    pub templates: Vec<Template>,
    pub contacts: Vec<Contact>,
    pub rules: Vec<Rule>,
    /// Addresses or whole domains whose mail goes to the junk folder.
    pub blocked: Vec<String>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Template {
    pub id: String,
    pub name: String,
    pub subject: String,
    pub text: String,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Contact {
    pub id: String,
    pub name: String,
    pub email: String,
    pub phone: String,
    pub note: String,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub enum Field {
    #[default]
    From,
    To,
    Subject,
    Text,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
pub enum Then {
    #[default]
    Archive,
    Junk,
    Trash,
    /// Name of a folder.
    Folder(String),
    Read,
    Star,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Rule {
    pub id: String,
    pub off: bool,
    pub field: Field,
    pub word: String,
    pub then: Then,
}

impl Rule {
    pub fn hits(&self, e: &Entry) -> bool {
        let w = self.word.trim().to_lowercase();
        !self.off && !w.is_empty() && match self.field {
            Field::From => e.from_addr.to_lowercase().contains(&w) || e.from_name.to_lowercase().contains(&w),
            Field::To => e.to.to_lowercase().contains(&w),
            Field::Subject => e.subject.to_lowercase().contains(&w),
            Field::Text => e.text.contains(&w),
        }
    }
}

impl Book {
    /// What has to happen with a new message.
    pub fn sort(&self, e: &Entry) -> Vec<Then> {
        if self.blocks(&e.from_addr) {
            return vec![Then::Junk];
        }
        self.rules.iter().filter(|r| r.hits(e)).map(|r| r.then.clone()).collect()
    }

    pub fn blocks(&self, address: &str) -> bool {
        let a = address.trim().to_lowercase();
        let d = domain_of(&a);
        self.blocked.iter().any(|b| {
            let b = b.trim().trim_start_matches('@').to_lowercase();
            !b.is_empty() && (a == b || !b.contains('@') && (d == b || d.ends_with(&format!(".{b}"))))
        })
    }

    pub fn sign(&self, id: &str) -> Option<&Sign> {
        self.signs.iter().find(|s| s.id == id)
    }
}

/// One message in the form that other mail programs read (mboxrd).
pub fn to_mbox(raw: &[u8], out: &mut Vec<u8>) {
    out.extend(b"From - Thu Jan  1 00:00:00 1970\n");
    for l in raw.split_inclusive(|c| *c == b'\n') {
        let rest = l.iter().skip_while(|c| **c == b'>').copied().take(5).collect::<Vec<_>>();
        if rest == b"From " {
            out.push(b'>');
        }
        match l.strip_suffix(b"\r\n") {
            Some(x) => {
                out.extend(x);
                out.push(b'\n');
            }
            None => out.extend(l),
        }
    }
    if !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    out.push(b'\n');
}

/// Splits a file into its messages. A single message is fine too.
pub fn from_file(d: &[u8]) -> Vec<Vec<u8>> {
    let wire = |v: &[u8]| {
        let mut o = Vec::with_capacity(v.len() + v.len() / 30);
        for (i, c) in v.iter().enumerate() {
            if *c == b'\n' && (i == 0 || v[i - 1] != b'\r') {
                o.push(b'\r');
            }
            o.push(*c);
        }
        o
    };
    if !d.starts_with(b"From ") {
        return if looks_right(d) { vec![wire(d)] } else { Vec::new() };
    }
    let (mut out, mut now, mut empty) = (Vec::new(), Vec::new(), true);
    for l in d.split_inclusive(|c| *c == b'\n') {
        if empty && l.starts_with(b"From ") {
            if looks_right(&now) {
                out.push(wire(&now));
            }
            now = Vec::new();
            empty = false;
            continue;
        }
        let q = l.iter().take_while(|c| **c == b'>').count();
        now.extend(if q > 0 && l[q..].starts_with(b"From ") { &l[1..] } else { l });
        empty = l == b"\n" || l == b"\r\n";
    }
    if looks_right(&now) {
        out.push(wire(&now));
    }
    out
}

/// Has the head of a message, so that no other file ends up in a mailbox.
fn looks_right(d: &[u8]) -> bool {
    let head: Vec<Vec<u8>> = d.split(|c| *c == b'\n').take(500).take_while(|l| !l.trim_ascii().is_empty()).map(<[u8]>::to_ascii_lowercase).collect();
    let name = |l: &Vec<u8>| l.contains(&b':') && l.iter().take_while(|c| **c != b':').all(|c| c.is_ascii_alphanumeric() || *c == b'-');
    head.first().is_some_and(name) && head.iter().any(|l| [&b"from:"[..], b"subject:", b"date:", b"received:", b"message-id:"].iter().any(|n| l.starts_with(n)))
}

fn vcard_escape(s: &str) -> String {
    clean(s).replace('\\', "\\\\").replace(',', "\\,").replace(';', "\\;")
}

pub fn to_vcf(l: &[Contact]) -> String {
    l.iter().map(|c| {
        let mut s = format!("BEGIN:VCARD\r\nVERSION:3.0\r\nFN:{0}\r\nN:{0};;;;\r\n", vcard_escape(if c.name.is_empty() { &c.email } else { &c.name }));
        for (k, v) in [("EMAIL", &c.email), ("TEL", &c.phone), ("NOTE", &c.note)] {
            if !v.is_empty() {
                s += &format!("{k}:{}\r\n", vcard_escape(v));
            }
        }
        s + "END:VCARD\r\n"
    }).collect()
}

pub fn from_vcf(d: &str) -> Vec<Contact> {
    let d = d.replace("\r\n", "\n").replace("\n ", "").replace("\n\t", "");
    let mut out: Vec<Contact> = Vec::new();
    let mut now = Contact::default();
    for l in d.lines() {
        let Some((k, v)) = l.split_once(':') else { continue };
        let v = cut(&clean(&v.replace("\\n", " ").replace("\\,", ",").replace("\\;", ";").replace("\\\\", "\\")), 200);
        let k = k.split(';').next().unwrap_or_default().to_ascii_uppercase();
        match k.rsplit('.').next().unwrap_or_default() {
            "BEGIN" => now = Contact { id: crate::store::new_id(), ..Default::default() },
            "FN" => now.name = v,
            "EMAIL" if now.email.is_empty() => now.email = v.to_lowercase(),
            "TEL" if now.phone.is_empty() => now.phone = v,
            "NOTE" => now.note = v,
            "END" if (now.email.contains('@') || !now.phone.is_empty()) && out.len() < 20_000 => out.push(std::mem::take(&mut now)),
            _ => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rules_and_blocks() {
        let e = Entry { from_addr: "news@shop.example.com".into(), from_name: "Shop".into(), subject: "Angebot".into(), ..Default::default() };
        let mut b = Book { rules: vec![Rule { word: "angebot".into(), field: Field::Subject, then: Then::Archive, ..Default::default() }, Rule { word: " ".into(), then: Then::Trash, ..Default::default() }], ..Default::default() };
        assert_eq!(b.sort(&e), [Then::Archive]);
        b.blocked = vec!["example.com".into()];
        assert_eq!(b.sort(&e), [Then::Junk]);
        assert!(!b.blocks("a@myexample.com") && b.blocks("A@Example.com"));
        b.blocked = vec!["".into(), "news@shop.example.com".into()];
        assert!(b.blocks("news@shop.example.com") && !b.blocks("x@shop.example.com"));
    }

    #[test]
    fn mailboxes() {
        let a = b"Subject: a\r\n\r\nFrom here\r\n>From there\r\n";
        let b = b"Subject: b\r\n\r\nzwei\r\n";
        let mut f = Vec::new();
        to_mbox(a, &mut f);
        to_mbox(b, &mut f);
        assert_eq!(from_file(&f).iter().map(|m| m.trim_ascii_end().to_vec()).collect::<Vec<_>>(), [a.trim_ascii_end().to_vec(), b.trim_ascii_end().to_vec()]);
        assert_eq!(from_file(b), [b.to_vec()]);
        assert!(from_file(b"\x89PNG\r\n").is_empty() && from_file(b"").is_empty() && from_file(b"BEGIN:VCARD\nFN:x\n").is_empty());
    }

    #[test]
    fn contacts() {
        let c = Contact { name: "Müller, Lena".into(), email: "lena@a.de".into(), phone: "0851".into(), ..Default::default() };
        let r = from_vcf(&to_vcf(std::slice::from_ref(&c)));
        assert_eq!((r.len(), &r[0].name, &r[0].email, &r[0].phone), (1, &c.name, &c.email, &c.phone));
        assert_eq!(from_vcf("BEGIN:VCARD\nitem1.EMAIL;type=INTERNET:A@b.de\nEND:VCARD")[0].email, "a@b.de");
    }
}
