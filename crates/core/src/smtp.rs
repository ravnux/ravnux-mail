//! Sends messages. Without encryption nothing is handed over, and the name
//! of this computer is not revealed.

use crate::net::{self, net, unclear, Stream};
use crate::oauth::Key;
use crate::util::{clean, cut};
use crate::{t, Res};
use base64::prelude::*;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use zeroize::Zeroizing;

pub struct Fail {
    pub text: String,
    /// The connection broke at the last moment. The message may have been
    /// accepted, so it must not simply be sent again.
    pub unsure: bool,
}

impl From<String> for Fail {
    fn from(text: String) -> Self {
        Fail { text, unsure: false }
    }
}

/// Server for sending: name, port, and whether TLS starts with STARTTLS.
pub fn server(s: &str) -> Option<(String, u16, bool)> {
    let s = s.trim().to_lowercase();
    let plus = s.ends_with('+');
    let s = s.trim_end_matches('+');
    let (host, port) = match s.split_once(':') {
        Some((h, p)) => (h, p.parse().ok().filter(|p| *p > 0)?),
        None => (s, 465),
    };
    let ok = !host.is_empty() && host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
    ok.then(|| (host.to_owned(), port, plus || matches!(port, 25 | 587)))
}

/// Reads one answer, which may have several lines.
fn answer(r: &mut impl BufRead) -> Res<(u16, String)> {
    let mut all = String::new();
    for _ in 0..100 {
        let mut l = Vec::new();
        let n = r.by_ref().take(4096).read_until(b'\n', &mut l).map_err(net)?;
        if n == 0 {
            return Err(t("Der Server hat die Verbindung beendet.", "The server closed the connection.").into());
        }
        let s = String::from_utf8_lossy(&l).into_owned();
        let code = s.get(..3).and_then(|c| c.parse().ok()).ok_or_else(unclear)?;
        all.push_str(s.get(4..).unwrap_or_default());
        if s.as_bytes().get(3) != Some(&b'-') {
            return Ok((code, all));
        }
    }
    Err(unclear())
}

fn put(w: &mut impl Write, line: &str) -> Res<()> {
    debug_assert!(!line.contains(['\r', '\n']));
    w.write_all(line.as_bytes()).and_then(|_| w.write_all(b"\r\n")).and_then(|_| w.flush()).map_err(net)
}

fn refused(text: &str) -> String {
    format!("{} {}", t("Der Server lehnt ab:", "The server refuses:"), cut(&clean(text), 250))
}

struct Smtp {
    r: BufReader<Stream>,
}

impl Smtp {
    fn ask(&mut self, line: &str, want: u16) -> Res<String> {
        put(self.r.get_mut(), line)?;
        match answer(&mut self.r)? {
            (c, s) if c == want || (want == 250 && c == 251) => Ok(s),
            (_, s) => Err(refused(&s)),
        }
    }

    fn open(host: &str, port: u16, starttls: bool) -> Res<Smtp> {
        let mut sock = net::tcp(host, port)?;
        if starttls {
            plain_part(&mut sock)?;
        }
        let (s, _) = net::secure(host, sock)?;
        let mut c = Smtp { r: BufReader::new(s) };
        if !starttls {
            let (code, text) = answer(&mut c.r)?;
            if code != 220 {
                return Err(refused(&text));
            }
        }
        Ok(c)
    }
}

/// The few lines before STARTTLS. They are read byte by byte, so nothing that
/// was slipped in before the encryption can be taken for an answer after it.
fn plain_part(sock: &mut TcpStream) -> Res<()> {
    let mut one = BufReader::with_capacity(1, sock.try_clone().map_err(net)?);
    let mut step = |line: Option<&str>, want: u16| -> Res<()> {
        if let Some(l) = line {
            put(sock, l)?;
        }
        match answer(&mut one)? {
            (c, _) if c == want => Ok(()),
            _ => Err(t("Der Server bietet keine Verschlüsselung an. Es wurde nichts gesendet.", "The server offers no encryption. Nothing was sent.").into()),
        }
    };
    step(None, 220)?;
    step(Some("EHLO [127.0.0.1]"), 250)?;
    step(Some("STARTTLS"), 220)
}

/// Line ends as the protocol wants them, and dots at the start doubled.
fn stuffed(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() + 1024);
    for l in raw.split_inclusive(|c| *c == b'\n') {
        let l = l.strip_suffix(b"\n").unwrap_or(l);
        let l = l.strip_suffix(b"\r").unwrap_or(l);
        if l.starts_with(b".") {
            out.push(b'.');
        }
        out.extend(l.iter().filter(|c| **c != b'\r'));
        out.extend_from_slice(b"\r\n");
    }
    out
}

/// Signs in with a permission instead of a password.
fn show(c: &mut Smtp, host: &str, user: &str, token: &str) -> Res<()> {
    let line = Zeroizing::new(format!("AUTH XOAUTH2 {}", *crate::oauth::proof(host, user, token)?));
    put(c.r.get_mut(), &line)?;
    let (mut code, mut text) = answer(&mut c.r)?;
    if code == 334 {
        // Details of a refusal. An empty line asks for the final answer.
        put(c.r.get_mut(), "")?;
        (code, text) = answer(&mut c.r)?;
    }
    if code == 235 {
        return Ok(());
    }
    let why = cut(&clean(&text), 200);
    Err(if text.contains("5.7.139") {
        format!("{} ({why})", t("Deine Firma oder Schule erlaubt anderen Programmen das Senden nicht. Der Administrator kann „Authentifiziertes SMTP“ für dein Postfach einschalten.", "Your company or school does not allow other programs to send. The administrator can switch on “Authenticated SMTP” for your mailbox."))
    } else {
        crate::oauth::refused(&why)
    })
}

pub fn deliver(at: &(String, u16, bool), user: &str, key: &Key, from: &str, to: &[String], raw: &[u8]) -> Result<(), Fail> {
    if to.is_empty() || to.iter().map(String::as_str).chain([from]).any(|a| a.contains(['<', '>', '\r', '\n', ' ', '\0'])) {
        return Err(t("Eine Adresse ist ungültig.", "An address is not valid.").to_owned().into());
    }
    let mut c = Smtp::open(&at.0, at.1, at.2)?;
    let caps = c.ask("EHLO [127.0.0.1]", 250)?.to_ascii_uppercase();
    let limit = caps.lines().find_map(|l| l.trim().strip_prefix("SIZE ")).and_then(|n| n.trim().parse::<usize>().ok()).filter(|n| *n > 0);
    if limit.is_some_and(|n| raw.len() > n) {
        return Err(format!("{} {}", t("Die Mail ist zu groß. Dein Anbieter erlaubt höchstens", "The message is too large. Your provider allows at most"), crate::util::size(limit.unwrap_or(0))).into());
    }
    let wrong = |e: String| format!("{} ({e})", t("Anmeldung abgelehnt. Stimmen Adresse und Passwort?", "Login refused. Are address and password correct?"));
    let auth = caps.lines().find(|l| l.trim_start().starts_with("AUTH")).unwrap_or_default().to_owned();
    let pass = match key {
        Key::Token(k) => {
            show(&mut c, &at.0, user, k)?;
            None
        }
        Key::Password(p) => Some(p.as_str()),
    };
    if let Some(pass) = pass.filter(|_| auth.contains("LOGIN") && !auth.contains("PLAIN")) {
        c.ask("AUTH LOGIN", 334)?;
        c.ask(&BASE64_STANDARD.encode(user), 334).map_err(wrong)?;
        c.ask(&Zeroizing::new(BASE64_STANDARD.encode(pass)), 235).map_err(wrong)?;
    } else if let Some(pass) = pass {
        let secret = Zeroizing::new(BASE64_STANDARD.encode(Zeroizing::new(format!("\0{user}\0{pass}")).as_bytes()));
        c.ask(&Zeroizing::new(format!("AUTH PLAIN {}", *secret)), 235).map_err(wrong)?;
    }
    c.ask(&format!("MAIL FROM:<{from}>"), 250)?;
    for a in to {
        // One refused address stops everything, so nobody is left out unnoticed.
        c.ask(&format!("RCPT TO:<{a}>"), 250).map_err(|e| format!("{a}: {e}"))?;
    }
    c.ask("DATA", 354)?;
    let body = stuffed(raw);
    let w = c.r.get_mut();
    w.write_all(&body).and_then(|_| w.flush()).map_err(net)?;
    let last = |text: String| Fail { text, unsure: true };
    put(c.r.get_mut(), ".").map_err(last)?;
    match answer(&mut c.r) {
        Ok((250, _)) => {
            let _ = c.ask("QUIT", 221);
            Ok(())
        }
        Ok((_, s)) => Err(refused(&s).into()),
        Err(e) => Err(last(e)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(p: &str) -> Key {
        Key::Password(p.to_owned().into())
    }

    #[test]
    fn servers() {
        assert_eq!(server("Mail.gmx.net:465"), Some(("mail.gmx.net".into(), 465, false)));
        assert_eq!(server("smtp.mail.me.com:587+"), Some(("smtp.mail.me.com".into(), 587, true)));
        assert_eq!(server("smtp.a.de"), Some(("smtp.a.de".into(), 465, false)));
        assert_eq!(server("smtp.a.de:587"), Some(("smtp.a.de".into(), 587, true)));
        assert!(server("").is_none() && server("a b:1").is_none() && server("a:0").is_none());
    }

    #[test]
    fn dots_and_line_ends() {
        assert_eq!(stuffed(b"a\n.\n..b\r\nc"), b"a\r\n..\r\n...b\r\nc\r\n");
        assert_eq!(stuffed(b"x\r\r\n"), b"x\r\n");
    }

    #[test]
    fn answers() {
        assert_eq!(answer(&mut &b"250-a\r\n250 SIZE 5\r\n"[..]).unwrap(), (250, "a\r\nSIZE 5\r\n".into()));
        assert!(answer(&mut &b"hello\r\n"[..]).is_err());
        assert!(answer(&mut &b""[..]).is_err());
        assert!(answer(&mut &b"250-x\r\n".repeat(500)[..]).is_err());
        assert!(answer(&mut "ää\r\n".as_bytes()).is_err());
    }

    #[test]
    fn injection_is_refused() {
        let at = ("127.0.0.1".to_owned(), 1, false);
        assert!(deliver(&at, "u", &key("p"), "a@b.de", &["x@y.de>\r\nRCPT TO:<z@z.de".into()], b"").is_err_and(|f| f.text.contains("valid")));
    }

    /// Needs tests/testserver.py and SSL_CERT_FILE=DIR/ca.pem.
    #[test]
    #[ignore]
    fn against_the_test_server() {
        let (me, pw) = ("ich@example.org", "test pass\"wört 1");
        for (port, starttls) in [(9465, false), (9587, true)] {
            let at = ("localhost".to_owned(), port, starttls);
            let to = vec!["a@example.com".to_owned()];
            assert!(deliver(&at, me, &key(pw), me, &to, b"Subject: x\r\n\r\n.dot\r\n").is_ok(), "{port}");
            assert!(deliver(&at, me, &key("wrong"), me, &to, b"x").is_err_and(|f| !f.unsure));
            let e = deliver(&at, me, &key(pw), me, &[to[0].clone(), "weg@example.com".into()], b"x").err().unwrap();
            assert!(e.text.contains("weg@example.com") && !e.unsure);
        }
        // Without encryption nothing may happen, whatever the port says.
        assert!(deliver(&("localhost".to_owned(), 9587, false), me, &key(pw), me, &["a@example.com".into()], b"x").is_err());
        assert!(deliver(&("127.0.0.1".to_owned(), 9465, false), me, &key(pw), me, &["a@example.com".into()], b"x").is_err());
    }
}
