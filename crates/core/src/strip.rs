//! Removes attachments from a message.
//!
//! A mail server cannot change a message. So a copy without the attachments
//! is built here and filed next to the original, which then goes to the
//! trash. A short note takes the place of each attachment, in the form that
//! Thunderbird uses too.

use crate::{t, util, Res};
use base64::prelude::*;
use mail_parser::Message;

pub const KIND: (&str, &str) = ("text", "x-moz-deleted");

/// Encrypted and signed messages would break, and a message that consists
/// of nothing but the file would be empty.
pub fn possible(m: &Message<'_>) -> bool {
    m.root_part().is_multipart() && !m.parts().any(|p| p.is_content_type("multipart", "signed") || p.is_content_type("multipart", "encrypted") || p.is_content_type("application", "pkcs7-mime") || p.is_content_type("application", "x-pkcs7-mime"))
}

fn note(name: &str) -> Vec<u8> {
    let day = util::long_date(util::now());
    let text = format!("{}\r\n{name}\r\n{day}\r\n", t("Dieser Anhang wurde gelöscht:", "This attachment was deleted:"));
    // Plain letters only, the exact name stands in the text.
    let plain: String = name.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' ') { c } else { '_' }).collect();
    let mut b = format!("Content-Type: text/x-moz-deleted; charset=utf-8;\r\n name=\"Deleted: {plain}\"\r\nContent-Transfer-Encoding: base64\r\nContent-Disposition: inline;\r\n filename=\"Deleted: {plain}\"\r\nX-Mozilla-Altered: AttachmentDeleted\r\n\r\n");
    for l in BASE64_STANDARD.encode(text).as_bytes().chunks(76) {
        b.push_str(&String::from_utf8_lossy(l));
        b.push_str("\r\n");
    }
    b.into_bytes()
}

/// Head of the message without the signatures of the sender's server. They
/// cover the old content and would only look like a forgery now.
fn unsigned(head: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(head.len());
    let mut skip = false;
    for l in head.split_inclusive(|c| *c == b'\n') {
        if !matches!(l.first(), Some(b' ' | b'\t')) {
            let low = l[..l.len().min(24)].to_ascii_lowercase();
            skip = low.starts_with(b"dkim-signature:") || low.starts_with(b"content-length:");
        }
        if !skip {
            out.extend(l);
        }
    }
    out
}

/// The message without the attachments with these numbers.
pub fn remove(raw: &[u8], which: &[usize]) -> Res<Vec<u8>> {
    let no = || t("Aus dieser Mail lässt sich der Anhang nicht entfernen.", "The attachment cannot be removed from this message.").to_owned();
    std::panic::catch_unwind(|| build(raw, which)).ok().flatten().ok_or_else(no)
}

fn build(raw: &[u8], which: &[usize]) -> Option<Vec<u8>> {
    let p = crate::message::parser();
    let m = p.parse(raw)?;
    if !possible(&m) || which.is_empty() {
        return None;
    }
    let old = crate::message::attached(&m);
    let mut cuts = Vec::new();
    for i in which {
        let f = old.get(*i)?;
        cuts.push((f.0.offset_header() as usize, f.0.offset_end() as usize, note(&f.1)));
    }
    cuts.sort_by_key(|c| c.0);
    let body = m.root_part().offset_body() as usize;
    let mut out = unsigned(raw.get(..body)?);
    let mut i = body;
    for (a, b, n) in cuts {
        // Parts never overlap. If they seem to, better change nothing.
        out.extend(raw.get(i..a)?);
        out.extend(n);
        i = b;
        if raw.get(i..)?.starts_with(b"--") {
            out.extend(b"\r\n");
        }
    }
    out.extend(raw.get(i..)?);
    // The server wants lines that end the same way everywhere.
    let mut wire = Vec::with_capacity(out.len() + 100);
    for (i, c) in out.iter().enumerate() {
        if *c == b'\n' && (i == 0 || out[i - 1] != b'\r') {
            wire.push(b'\r');
        }
        wire.push(*c);
    }
    // Read the result again. Everything else has to be the same as before.
    let n = p.parse(&wire)?;
    let new = crate::message::attached(&n);
    let rest: Vec<_> = old.iter().enumerate().filter(|(i, _)| !which.contains(i)).map(|x| x.1).collect();
    let same = |a: &[u8], b: &[u8]| a == b || a.iter().filter(|c| **c != b'\r').eq(b.iter().filter(|c| **c != b'\r'));
    let bodies = |m: &Message<'_>| m.text_bodies().map(|t| t.replace('\r', "").trim_end().to_owned()).collect::<Vec<_>>();
    let ok = new.len() == rest.len()
        && new.iter().zip(&rest).all(|(a, b)| a.1 == b.1 && same(&a.0.decoded(), &b.0.decoded()))
        && m.subject() == n.subject()
        && m.message_id() == n.message_id()
        && m.parts().count() == n.parts().count()
        && bodies(&m).iter().all(|t| bodies(&n).contains(t));
    ok.then_some(wire)
}

#[cfg(test)]
mod tests {
    use super::*;

    const MAIL: &str = "DKIM-Signature: v=1; a=b;\r\n c=d\r\nFrom: a@b.de\r\nSubject: Hallo\r\nMessage-ID: <1@b>\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=\"x\"\r\n\r\n--x\r\nContent-Type: multipart/related; boundary=y\r\n\r\n--y\r\nContent-Type: text/html\r\n\r\n<p>Text <img src=\"cid:p\"></p>\r\n--y\r\nContent-Type: image/png\r\nContent-ID: <p>\r\nContent-Transfer-Encoding: base64\r\n\r\niVBORw0=\r\n--y--\r\n--x\r\nContent-Type: application/pdf; name=\"Müller.pdf\"\r\nContent-Disposition: attachment; filename=\"Mueller.pdf\"\r\nContent-Transfer-Encoding: base64\r\n\r\naGFsbG8=\r\n--x\r\nContent-Type: text/plain; name=b.txt\r\nContent-Disposition: attachment; filename=b.txt\r\n\r\nzwei\r\n--x--\r\n";

    fn names(raw: &[u8]) -> Vec<String> {
        crate::message::attached(&crate::message::parser().parse(raw).unwrap()).into_iter().map(|a| a.1).collect()
    }

    #[test]
    fn only_the_chosen_ones_go() {
        for raw in [MAIL.as_bytes().to_vec(), MAIL.replace('\r', "").into_bytes()] {
            assert_eq!(names(&raw), ["picture.png", "Mueller.pdf", "b.txt"]);
            let n = remove(&raw, &[1]).unwrap();
            assert_eq!(names(&n), ["picture.png", "b.txt"]);
            let s = String::from_utf8_lossy(&n);
            assert!(!s.contains("DKIM") && !s.contains(" c=d") && !s.contains("aGFsbG8") && s.contains("Deleted: Mueller.pdf"));
            // Once more on the result, and everything at once.
            assert_eq!(names(&remove(&n, &[0, 1]).unwrap()), Vec::<String>::new());
            assert_eq!(names(&remove(&raw, &[2, 0]).unwrap()), ["Mueller.pdf"]);
            assert!(remove(&raw, &[7]).is_err());
        }
    }

    #[test]
    fn signed_mail_stays_as_it_is() {
        let s = MAIL.replace("multipart/mixed", "multipart/signed");
        assert!(remove(s.as_bytes(), &[1]).is_err());
        assert!(remove(b"Subject: x\r\nContent-Type: application/pdf\r\n\r\nabc", &[0]).is_err());
    }
}
