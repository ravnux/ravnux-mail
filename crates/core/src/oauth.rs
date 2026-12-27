//! Sign-in at Microsoft for Outlook, Hotmail and Microsoft 365.
//!
//! The password is typed on the page of Microsoft in the normal browser and
//! never reaches this program (RFC 8252). The browser hands back a code that
//! is worthless without a secret that never leaves this program (PKCE, RFC
//! 7636). What is stored is the permission to fetch mail. It is encrypted
//! like a password and can be withdrawn in the Microsoft account at any time.

use crate::imap::Imap;
use crate::store::{Account, Store};
use crate::{lang, net, t, util, vault, web, Lang, Res};
use base64::prelude::*;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use zeroize::Zeroizing;

const HOST: &str = "login.microsoftonline.com";
/// Only to receive and to send mail, nothing else of the account.
const SCOPE: &str = "https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send offline_access";
/// A permission is only ever shown to these servers.
const SERVERS: &[&str] = &["outlook.office365.com", "smtp.office365.com", "smtp-mail.outlook.com"];
const PATIENCE: Duration = Duration::from_secs(600);

/// How an account proves to a server who it is.
pub enum Key {
    Password(Zeroizing<String>),
    Token(Zeroizing<String>),
}

pub struct Tokens {
    access: Zeroizing<String>,
    /// Fetches the next ones without asking again.
    pub refresh: Zeroizing<String>,
    until: Instant,
}

/// Every program that signs in at Microsoft has a number there. The user
/// gets one from Microsoft and enters it. It is not a secret. Returns it in
/// its usual form if it is one.
pub fn number(s: &str) -> Option<String> {
    let s = s.trim().to_ascii_lowercase();
    let parts: Vec<&str> = s.split('-').collect();
    let good = parts.iter().map(|p| p.len()).eq([8, 4, 4, 4, 12]) && parts.iter().all(|p| p.bytes().all(|b| b.is_ascii_hexdigit()));
    good.then_some(s)
}

pub fn serves(host: &str) -> bool {
    SERVERS.contains(&host)
}

/// Text for the login (SASL XOAUTH2).
pub fn proof(host: &str, user: &str, token: &str) -> Res<Zeroizing<String>> {
    if !serves(host) || user.chars().chain(token.chars()).any(char::is_control) {
        return Err(refused(""));
    }
    Ok(Zeroizing::new(BASE64_STANDARD.encode(Zeroizing::new(format!("user={user}\x01auth=Bearer {token}\x01\x01")).as_bytes())))
}

pub fn refused(why: &str) -> String {
    let s = t("Microsoft lässt das Programm nicht an dieses Postfach. Hast du dich mit derselben Adresse angemeldet? Bei Outlook.com muss IMAP erlaubt sein: Einstellungen, E-Mail, Weiterleitung und IMAP.", "Microsoft does not let the program into this mailbox. Did you sign in with the same address? Outlook.com must allow IMAP: Settings, Mail, Forwarding and IMAP.");
    if why.is_empty() { s.to_owned() } else { format!("{s} ({why})") }
}

fn again() -> String {
    t("Die Anmeldung bei Microsoft gilt nicht mehr. Bitte melde dich unter Einstellungen, Konten neu an.", "The sign-in at Microsoft is no longer valid. Please sign in again under Settings, Accounts.").into()
}

type Cached = Arc<Mutex<Option<(Zeroizing<String>, Instant)>>>;

/// The permissions that are valid right now. They are only kept in memory.
fn cached(account: &str) -> Cached {
    static ALL: OnceLock<Mutex<HashMap<String, Cached>>> = OnceLock::new();
    crate::engine::lock(ALL.get_or_init(Default::default)).entry(account.to_owned()).or_default().clone()
}

/// Stores a fresh sign-in.
pub fn keep(store: &Store, id: &str, n: &Tokens) -> Res<()> {
    let c = cached(id);
    let mut c = crate::engine::lock(&c);
    store.save_token(id, &n.refresh)?;
    *c = Some((n.access.clone(), n.until));
    Ok(())
}

pub fn forget(id: &str) {
    *crate::engine::lock(&cached(id)) = None;
}

/// The password of an account, or a permission that is still valid.
pub fn key(store: &Store, a: &Account) -> Res<Key> {
    if a.microsoft.is_empty() {
        return store.password(&a.id).map(Key::Password);
    }
    let c = cached(&a.id);
    // Only one at a time: every renewal may replace the stored permission.
    let mut c = crate::engine::lock(&c);
    if let Some((k, _)) = c.as_ref().filter(|(_, until)| Instant::now() < *until) {
        return Ok(Key::Token(k.clone()));
    }
    let old = store.token(&a.id).ok_or_else(again)?;
    let n = ask(&a.microsoft, &[("grant_type", "refresh_token"), ("refresh_token", &old), ("scope", SCOPE)], Some(&old))?;
    if *n.refresh != *old {
        store.save_token(&a.id, &n.refresh)?;
    }
    *c = Some((n.access.clone(), n.until));
    Ok(Key::Token(n.access))
}

/// Connects and signs in.
pub fn enter(store: &Store, a: &Account) -> Res<Imap> {
    enter_with(a, &key(store, a)?)
}

pub fn enter_with(a: &Account, k: &Key) -> Res<Imap> {
    let mut c = Imap::connect(&a.host, a.port)?;
    c.login(a.login(), k).inspect_err(|_| forget(&a.id))?;
    Ok(c)
}

/// Shows the page of Microsoft and waits for the answer.
pub fn sign_in(id: &str, email: &str, stop: &AtomicBool) -> Res<Tokens> {
    let v4 = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).map_err(net::net)?;
    let port = v4.local_addr().map_err(net::net)?.port();
    let mut doors = vec![v4];
    // Some browsers try this one first.
    doors.extend(TcpListener::bind((Ipv6Addr::LOCALHOST, port)));
    for d in &doors {
        d.set_nonblocking(true).map_err(net::net)?;
    }
    let secret = Zeroizing::new(BASE64_URL_SAFE_NO_PAD.encode(Zeroizing::new(vault::random::<32>()).as_slice()));
    let state = BASE64_URL_SAFE_NO_PAD.encode(vault::random::<24>());
    let back = format!("http://localhost:{port}");
    let page = page(id, email, &back, &state, &secret);
    if !util::open_link(&page) {
        return Err(t("Der Browser ließ sich nicht öffnen.", "The browser could not be opened.").into());
    }
    let code = wait(&doors, &state, stop)?;
    drop(doors);
    ask(id, &[("grant_type", "authorization_code"), ("code", &code), ("redirect_uri", &back), ("code_verifier", &secret), ("scope", SCOPE)], None)
}

fn page(id: &str, email: &str, back: &str, state: &str, secret: &str) -> String {
    let proof = BASE64_URL_SAFE_NO_PAD.encode(Sha256::digest(secret.as_bytes()));
    let q = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([("client_id", id), ("response_type", "code"), ("response_mode", "query"), ("redirect_uri", back), ("scope", SCOPE), ("state", state), ("code_challenge", &proof), ("code_challenge_method", "S256"), ("login_hint", email)])
        .finish();
    format!("https://{HOST}/common/oauth2/v2.0/authorize?{q}")
}

fn wait(doors: &[TcpListener], state: &str, stop: &AtomicBool) -> Res<Zeroizing<String>> {
    let end = Instant::now() + PATIENCE;
    while Instant::now() < end {
        if stop.load(Ordering::Relaxed) {
            return Err(String::new());
        }
        for d in doors {
            if let Ok((s, from)) = d.accept() {
                if from.ip().is_loopback() {
                    if let Some(r) = visitor(s, state) {
                        return r;
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(80));
    }
    Err(t("Die Anmeldung hat zu lange gedauert. Bitte versuche es noch einmal.", "The sign-in took too long. Please try again.").into())
}

/// Answers one visit of the browser. Visits without the right number are
/// turned away and change nothing.
fn visitor(mut s: TcpStream, state: &str) -> Option<Res<Zeroizing<String>>> {
    s.set_nonblocking(false).ok()?;
    s.set_read_timeout(Some(Duration::from_secs(3))).ok()?;
    s.set_write_timeout(Some(Duration::from_secs(3))).ok()?;
    let mut got = Zeroizing::new(Vec::new());
    let mut part = [0u8; 2048];
    while !got.windows(4).any(|w| w == b"\r\n\r\n") && got.len() < 32_768 {
        match s.read(&mut part) {
            Ok(n) if n > 0 => got.extend_from_slice(&part[..n]),
            _ => break,
        }
    }
    let r = answer(&got, state);
    let (code, head, text) = match &r {
        Some(Ok(_)) => ("200 OK", t("Angemeldet", "Signed in"), t("Du kannst dieses Fenster schließen und zu RAVNUX Mail zurückkehren.", "You can close this window and go back to RAVNUX Mail.")),
        Some(Err(_)) => ("200 OK", t("Nicht angemeldet", "Not signed in"), t("Du kannst dieses Fenster schließen und zu RAVNUX Mail zurückkehren.", "You can close this window and go back to RAVNUX Mail.")),
        None => ("404 Not Found", "404", ""),
    };
    let html = format!("<!DOCTYPE html><html lang=\"{}\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width\"><title>RAVNUX Mail</title><style>body{{margin:0;min-height:100vh;display:grid;place-items:center;background:#0a0b0d;color:#f2f3f5;font:18px/1.5 system-ui,sans-serif;text-align:center}}h1{{font-size:34px;margin:0 0 8px}}p{{color:#a9adb5;margin:0;padding:0 24px}}b{{display:block;color:#ff5a30;letter-spacing:4px;margin-bottom:28px}}</style></head><body><main><b>RAVNUX MAIL</b><h1>{head}</h1><p>{text}</p></main></body></html>", if lang() == Lang::En { "en" } else { lang().code() });
    let _ = s.write_all(format!("HTTP/1.1 {code}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nContent-Security-Policy: default-src 'none'; style-src 'unsafe-inline'\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{html}", html.len()).as_bytes());
    let _ = s.shutdown(std::net::Shutdown::Write);
    r
}

fn answer(raw: &[u8], state: &str) -> Option<Res<Zeroizing<String>>> {
    let line = std::str::from_utf8(raw).ok()?.lines().next()?;
    let query = line.strip_prefix("GET /?")?.strip_suffix(" HTTP/1.1")?;
    let all: Vec<(String, Zeroizing<String>)> = url::form_urlencoded::parse(query.as_bytes()).map(|(k, v)| (k.into_owned(), Zeroizing::new(v.into_owned()))).collect();
    let one = |n: &str| all.iter().find(|x| x.0 == n).map(|x| &x.1);
    if one("state")?.as_str() != state {
        return None;
    }
    if let Some(c) = one("code").filter(|c| !c.is_empty()) {
        return Some(Ok(c.clone()));
    }
    Some(Err(match one("error").map(|e| e.as_str()) {
        Some("access_denied") => t("Du hast die Anmeldung abgebrochen, oder deine Firma erlaubt sie nicht.", "You cancelled the sign-in, or your company does not allow it.").into(),
        e => trouble(e.unwrap_or_default(), one("error_description").map(|d| d.as_str()).unwrap_or_default()),
    }))
}

fn trouble(code: &str, text: &str) -> String {
    let text = text.split(['\r', '\n']).next().unwrap_or_default();
    format!("{} {}", t("Microsoft meldet:", "Microsoft says:"), util::cut(&util::clean(&format!("{code} {text}")), 260).trim())
}

fn ask(id: &str, what: &[(&str, &str)], old: Option<&str>) -> Res<Tokens> {
    let body = Zeroizing::new(url::form_urlencoded::Serializer::new(String::new()).append_pair("client_id", id).extend_pairs(what).finish());
    let asked = Instant::now();
    let (code, d) = web::post(HOST, "/common/oauth2/v2.0/token", &body, 200_000)?;
    read(code, &Zeroizing::new(d), old, asked)
}

fn read(code: u16, d: &[u8], old: Option<&str>, asked: Instant) -> Res<Tokens> {
    #[derive(serde::Deserialize, Default)]
    #[serde(default)]
    struct Said {
        access_token: Zeroizing<String>,
        refresh_token: Zeroizing<String>,
        expires_in: u64,
        error: String,
        error_description: String,
    }
    let s: Said = serde_json::from_slice(d).map_err(|_| net::unclear())?;
    if code != 200 || s.access_token.is_empty() {
        return Err(match s.error.as_str() {
            "invalid_grant" | "interaction_required" | "consent_required" if old.is_some() => again(),
            e => trouble(e, &s.error_description),
        });
    }
    let refresh = if s.refresh_token.is_empty() { Zeroizing::new(old.ok_or_else(net::unclear)?.to_owned()) } else { s.refresh_token };
    // Renewed a little early, so it cannot run out on the way.
    let time = s.expires_in.clamp(60, 86_400) * 9 / 10;
    Ok(Tokens { access: s.access_token, refresh, until: asked + Duration::from_secs(time) })
}

impl Tokens {
    pub fn key(&self) -> Key {
        Key::Token(self.access.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_of_the_browser() {
        let a = |s: &str| answer(s.as_bytes(), "abc");
        assert_eq!(**a("GET /?code=x%2Fy&state=abc HTTP/1.1\r\nHost: localhost\r\n\r\n").unwrap().as_ref().unwrap(), "x/y");
        assert!(a("GET /?error=access_denied&state=abc HTTP/1.1\r\n\r\n").unwrap().is_err());
        assert!(a("GET /?error=a&error_description=%3Cb%3E%0D%0Ax&state=abc HTTP/1.1\r\n\r\n").unwrap().is_err_and(|e| !e.contains('\n')));
        for bad in ["", "GET /favicon.ico HTTP/1.1\r\n\r\n", "GET /?code=x HTTP/1.1\r\n\r\n", "GET /?code=x&state=abd HTTP/1.1\r\n\r\n", "POST /?code=x&state=abc HTTP/1.1\r\n\r\n", "GET /?state=x&state=abc&code=y HTTP/1.1\r\n\r\n"] {
            assert!(a(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn a_stranger_cannot_answer() {
        let l = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        l.set_nonblocking(true).unwrap();
        let at = l.local_addr().unwrap();
        let h = std::thread::spawn(move || {
            let go = |p: &str| {
                let mut s = TcpStream::connect(at).unwrap();
                s.write_all(format!("GET {p} HTTP/1.1\r\nHost: localhost\r\n\r\n").as_bytes()).unwrap();
                let mut r = String::new();
                let _ = s.read_to_string(&mut r);
                r
            };
            assert!(go("/?code=evil&state=guess").contains("404"));
            assert!(go("/?code=good&state=right").contains("200 OK"));
        });
        assert_eq!(*wait(&[l], "right", &AtomicBool::new(false)).unwrap(), "good");
        h.join().unwrap();
        assert!(wait(&[], "", &AtomicBool::new(true)).is_err_and(|e| e.is_empty()));
    }

    #[test]
    fn tokens() {
        let now = Instant::now();
        let ok = read(200, br#"{"access_token":"a","refresh_token":"r","expires_in":3600}"#, None, now).unwrap();
        assert!(*ok.refresh == "r" && ok.until > now + Duration::from_secs(3000) && ok.until < now + Duration::from_secs(3600));
        assert_eq!(*read(200, br#"{"access_token":"a","expires_in":3600}"#, Some("old"), now).unwrap().refresh, "old");
        assert!(read(200, br#"{"access_token":"a"}"#, None, now).is_err());
        assert!(read(400, br#"{"error":"invalid_grant","error_description":"AADSTS700082: x"}"#, Some("old"), now).is_err_and(|e| e == again()));
        assert!(read(400, br#"{"error":"invalid_client","error_description":"AADSTS1: x"}"#, None, now).is_err_and(|e| e.contains("AADSTS1")));
        assert!(read(200, b"<html>", None, now).is_err());
    }

    #[test]
    fn the_permission_goes_nowhere_else() {
        assert!(proof("imap.example.org", "a@b.de", "t").is_err());
        assert!(proof(SERVERS[0], "a\x01b", "t").is_err());
        assert_eq!(BASE64_STANDARD.decode(&*proof(SERVERS[0], "a@b.de", "t").unwrap()).unwrap(), b"user=a@b.de\x01auth=Bearer t\x01\x01");
    }

    #[test]
    fn numbers() {
        assert_eq!(number(" 0A1B2C3D-1234-5678-9abc-1234567890AB\n").as_deref(), Some("0a1b2c3d-1234-5678-9abc-1234567890ab"));
        for bad in ["", "a", "0a1b2c3d-1234-5678-9abc-1234567890ag", "0a1b2c3d123456789abc1234567890ab", "0a1b2c3d-1234-5678-9abc-1234567890ab-1"] {
            assert!(number(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn page_of_microsoft() {
        let p = page("n", "a+b@outlook.com", "http://localhost:5", "st", "dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk");
        // Example from RFC 7636.
        assert!(p.contains("code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&"));
        assert!(p.starts_with("https://login.microsoftonline.com/common/oauth2/v2.0/authorize?") && p.contains("login_hint=a%2Bb%40outlook.com") && p.contains("redirect_uri=http%3A%2F%2Flocalhost%3A5&"));
    }
}
