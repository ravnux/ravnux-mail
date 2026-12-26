//! Looks for signs of fraud in a message.
//!
//! Every sign adds points. The reasons are shown to the reader, so each
//! warning can be understood and checked.

use crate::auth::Sender;
use crate::html::Link;
use crate::util::{domain_of, org};
use crate::scan::{Verdict, Why};
use crate::t;
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Default)]
pub enum Risk {
    #[default]
    None,
    Caution,
    Danger,
}

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub enum Reason {
    Brand(String, String),
    NameAddress(String, String),
    LinkElsewhere(String, String),
    LinkNumber(String),
    LinkDisguised(String),
    LinkForeign(String),
    ReplyElsewhere(String),
    Program(String),
    Macro(String),
    PageAttached(String),
    /// What a look into an attachment has shown.
    Harmful(String, Why),
    Broken,
    Refused(String),
    FromYourself,
    ManySenders,
    Pressure(String),
    Unconfirmed,
}

impl Reason {
    fn points(&self) -> u32 {
        match self {
            Reason::Program(_) => 4,
            Reason::Harmful(_, w) => match w.verdict() {
                Verdict::Danger => 4,
                Verdict::Careful => 2,
                _ => 1,
            },
            Reason::Brand(..) | Reason::NameAddress(..) | Reason::LinkElsewhere(..) | Reason::LinkNumber(_) | Reason::LinkDisguised(_) | Reason::FromYourself | Reason::ManySenders => 3,
            Reason::LinkForeign(_) | Reason::Macro(_) | Reason::PageAttached(_) | Reason::Refused(_) | Reason::Broken => 2,
            Reason::ReplyElsewhere(_) | Reason::Pressure(_) | Reason::Unconfirmed => 1,
        }
    }

    pub fn text(&self) -> String {
        let f = |s: &str, v: &[&str]| v.iter().fold(s.to_owned(), |s, v| s.replacen("{}", v, 1));
        match self {
            Reason::Brand(b, d) => f(t("Gibt sich als {} aus, kommt aber von {}", "Claims to be {} but comes from {}"), &[b, d]),
            Reason::NameAddress(n, d) => f(t("Im Namen steht {}, die Adresse gehört zu {}", "The name shows {}, the address belongs to {}"), &[n, d]),
            Reason::LinkElsewhere(a, b) => f(t("Ein Link zeigt {}, führt aber zu {}", "A link shows {} but leads to {}"), &[a, b]),
            Reason::LinkNumber(h) => f(t("Ein Link führt zu einer bloßen Nummer: {}", "A link leads to a bare number: {}"), &[h]),
            Reason::LinkDisguised(h) => f(t("Ein Link verschleiert sein Ziel: {}", "A link disguises its target: {}"), &[h]),
            Reason::LinkForeign(h) => f(t("Ein Link enthält Schriftzeichen, die leicht zu verwechseln sind: {}", "A link contains characters that are easy to confuse: {}"), &[h]),
            Reason::ReplyElsewhere(d) => f(t("Antworten würden an eine andere Adresse gehen: {}", "Replies would go to a different address: {}"), &[d]),
            Reason::Program(n) => f(t("Der Anhang kann Programme starten: {}", "The attachment can start programs: {}"), &[n]),
            Reason::Macro(n) => f(t("Der Anhang kann Makros enthalten: {}", "The attachment can contain macros: {}"), &[n]),
            Reason::PageAttached(n) => f(t("Der Anhang ist eine Webseite, oft ein gefälschtes Anmeldefenster: {}", "The attachment is a web page, often a fake login: {}"), &[n]),
            Reason::Harmful(n, w) => format!("{n}: {}", w.text()),
            Reason::Broken => t("Die Unterschrift passt nicht, der Inhalt wurde unterwegs verändert", "The signature does not match, the content was changed on the way").into(),
            Reason::Refused(d) => f(t("{} verlangt, dass solche unbestätigten Mails abgelehnt werden", "{} asks everyone to refuse unconfirmed mail like this"), &[d]),
            Reason::FromYourself => t("Als Absender steht deine eigene Adresse, bestätigt ist das nicht", "Your own address is shown as sender, but this is not confirmed").into(),
            Reason::ManySenders => t("Die Mail nennt mehrere Absender", "The message names several senders").into(),
            Reason::Pressure(p) => f(t("Der Text macht Druck: „{}“", "The text puts you under pressure: “{}”"), &[p]),
            Reason::Unconfirmed => t("Der Absender ist nicht bestätigt", "The sender is not confirmed").into(),
        }
    }
}

/// Names that are often abused, with the domains that really belong to them.
const BRANDS: &[(&str, &[&str])] = &[
    ("paypal", &["paypal.com", "paypal.de"]),
    ("amazon", &["amazon.de", "amazon.com", "amazon.co.uk", "amazon.at", "amazon.fr", "amazonaws.com", "amazonses.com", "aboutamazon.de"]),
    ("dhl", &["dhl.de", "dhl.com", "deutschepost.de", "dpdhl.com"]),
    ("deutsche post", &["deutschepost.de", "dhl.de", "dhl.com", "dpdhl.com"]),
    ("hermes", &["hermesworld.com", "myhermes.de", "hermes-europe.eu", "hermes.com"]),
    ("dpd", &["dpd.de", "dpd.com"]),
    ("sparkasse", &["sparkasse.de"]),
    ("volksbank", &["vr.de", "volksbank.de", "volksbank.at"]),
    ("commerzbank", &["commerzbank.de", "commerzbank.com"]),
    ("deutsche bank", &["deutsche-bank.de", "db.com"]),
    ("postbank", &["postbank.de"]),
    ("comdirect", &["comdirect.de"]),
    ("targobank", &["targobank.de"]),
    ("klarna", &["klarna.com", "klarna.de"]),
    ("netflix", &["netflix.com"]),
    ("spotify", &["spotify.com"]),
    ("microsoft", &["microsoft.com", "microsoftonline.com", "outlook.com", "live.com", "office.com", "office365.com"]),
    ("apple", &["apple.com", "icloud.com"]),
    ("icloud", &["apple.com", "icloud.com"]),
    ("google", &["google.com", "google.de", "youtube.com"]),
    ("facebook", &["facebook.com", "facebookmail.com", "meta.com"]),
    ("instagram", &["instagram.com", "facebookmail.com", "meta.com"]),
    ("whatsapp", &["whatsapp.com", "meta.com"]),
    ("telekom", &["telekom.de", "t-online.de", "telekom.com"]),
    ("vodafone", &["vodafone.de", "vodafone.com"]),
    ("ionos", &["ionos.de", "ionos.com", "1und1.de"]),
    ("elster", &["elster.de"]),
    ("binance", &["binance.com"]),
    ("coinbase", &["coinbase.com"]),
];

const PRESSURE: &[&str] = &[
    "konto wurde gesperrt", "konto gesperrt", "konto wird gesperrt", "konto eingeschränkt", "innerhalb von 24 stunden", "innerhalb von 48 stunden", "letzte mahnung", "sofort handeln", "umgehend bestätigen", "daten bestätigen", "identität bestätigen", "zahlungsdaten aktualisieren", "ungewöhnliche aktivität", "ihr paket wartet", "zollgebühr", "gebühr offen", "passwort läuft ab",
    "account has been suspended", "account suspended", "account is limited", "within 24 hours", "within 48 hours", "final notice", "act now", "verify your account", "confirm your identity", "update your payment", "unusual activity", "unusual sign-in", "your package is waiting", "password expires", "password will expire",
];

const PROGRAMS: &[&str] = &["exe", "scr", "com", "bat", "cmd", "ps1", "vbs", "vbe", "js", "jse", "wsf", "hta", "msi", "msix", "jar", "lnk", "url", "pif", "cpl", "reg", "iso", "img", "vhd", "vhdx", "sh", "run", "desktop", "appimage", "deb", "rpm", "flatpakref", "py", "chm", "one", "apk", "dmg", "pkg", "scpt"];
const MACROS: &[&str] = &["docm", "dotm", "xlsm", "xltm", "xlsb", "xlam", "pptm", "ppsm", "potm"];
const PAGES: &[&str] = &["html", "htm", "shtml", "xhtml", "mht", "mhtml", "svg"];

pub struct Facts<'a> {
    pub from_name: &'a str,
    pub from_addr: &'a str,
    pub senders: usize,
    pub reply_to: Option<&'a str>,
    pub own: &'a str,
    pub subject: &'a str,
    pub text: &'a str,
    pub links: &'a [Link],
    pub files: &'a [String],
    /// The worst finding for each file.
    pub found: &'a [(String, Why)],
    pub sender: &'a Sender,
    pub refused: bool,
}

/// The real target of a link, or nothing if it is not a web address.
pub fn target(href: &str) -> Option<url::Url> {
    url::Url::parse(href.trim()).ok().filter(|u| matches!(u.scheme(), "http" | "https") && u.host_str().is_some())
}

/// A host name that is written out in the text of a link.
pub fn shown_host(text: &str) -> Option<String> {
    let s = crate::util::clean(text);
    let s = s.trim();
    if s.contains(' ') || s.contains('@') || s.len() > 2_000 {
        return None;
    }
    let u = if s.contains("://") { url::Url::parse(s) } else { url::Url::parse(&format!("https://{s}")) }.ok()?;
    let h = u.host_str()?.to_ascii_lowercase();
    // Words like "Hello." are not addresses, only real endings count.
    let real = h.contains('.') && psl::suffix(h.as_bytes()).is_some_and(|x| x.is_known()) && psl::domain_str(&h).is_some();
    real.then_some(h)
}

pub fn extension(name: &str) -> String {
    name.trim_end_matches(['.', ' ']).rsplit_once('.').map(|(_, e)| e.trim().to_ascii_lowercase()).unwrap_or_default()
}

pub fn dangerous_file(name: &str) -> bool {
    PROGRAMS.contains(&extension(name).as_str())
}

fn word_in(hay: &str, word: &str) -> bool {
    hay.match_indices(word).any(|(i, _)| {
        let b = hay[..i].chars().next_back();
        let a = hay[i + word.len()..].chars().next();
        !b.is_some_and(char::is_alphanumeric) && !a.is_some_and(char::is_alphanumeric)
    })
}

pub fn judge(f: &Facts) -> (Risk, Vec<Reason>) {
    let mut r = Vec::new();
    let from = org(domain_of(f.from_addr));
    let confirmed = *f.sender == Sender::Verified;
    let name = f.from_name.to_lowercase();
    // Letters replaced by digits are a common trick.
    let plain_name: String = name.chars().map(|c| match c { '0' => 'o', '1' => 'l', '3' => 'e', '5' => 's', c => c }).collect();

    if let Some((b, own)) = BRANDS.iter().find(|(b, _)| word_in(&name, b) || word_in(&plain_name, b)) {
        let bank = matches!(*b, "sparkasse" | "volksbank") && (from.contains("sparkasse") || from.contains("volksbank") || from.contains("spk-") || from.contains("vb-") || from.contains("vr-")) && confirmed;
        if !own.contains(&from.as_str()) && !bank {
            r.push(Reason::Brand(f.from_name.to_owned(), from.clone()));
        }
    }
    for w in name.split(|c: char| c.is_whitespace() || matches!(c, '<' | '>' | '(' | ')' | '"' | ',' | '\'')) {
        if let Some((_, d)) = w.split_once('@') {
            if d.contains('.') && org(d) != from {
                r.push(Reason::NameAddress(w.to_owned(), from.clone()));
                break;
            }
        }
    }
    let mut seen = Vec::new();
    for l in f.links {
        let Some(u) = target(&l.href) else { continue };
        let host = u.host_str().unwrap_or_default().to_owned();
        let to = org(&host);
        if matches!(u.host(), Some(url::Host::Ipv4(_) | url::Host::Ipv6(_))) {
            seen.push(Reason::LinkNumber(host.clone()));
        } else if !u.username().is_empty() {
            seen.push(Reason::LinkDisguised(host.clone()));
        } else if host.split('.').any(|p| p.starts_with("xn--")) && to != from {
            seen.push(Reason::LinkForeign(host.clone()));
        }
        if let Some(s) = shown_host(&l.text) {
            // Confirmed senders may count clicks on their own links.
            if org(&s) != to && !(confirmed && (to == from || org(&s) == from)) {
                seen.push(Reason::LinkElsewhere(s, host));
            }
        }
    }
    for x in seen {
        // One reason per kind is enough.
        if !r.iter().any(|y| std::mem::discriminant(y) == std::mem::discriminant(&x)) {
            r.push(x);
        }
    }
    if let Some(a) = f.reply_to {
        if !a.is_empty() && org(domain_of(a)) != from {
            r.push(Reason::ReplyElsewhere(a.to_owned()));
        }
    }
    for n in f.files {
        let e = extension(n);
        if PROGRAMS.contains(&e.as_str()) {
            r.push(Reason::Program(n.clone()));
        } else if MACROS.contains(&e.as_str()) {
            r.push(Reason::Macro(n.clone()));
        } else if PAGES.contains(&e.as_str()) {
            r.push(Reason::PageAttached(n.clone()));
        }
    }
    for (n, w) in f.found {
        let named = r.iter().any(|x| matches!(x, Reason::Program(y) | Reason::Macro(y) | Reason::PageAttached(y) if y == n));
        if !named || w.verdict() == Verdict::Danger && *w != Why::Program && *w != Why::TwoEndings {
            r.push(Reason::Harmful(n.clone(), w.clone()));
        }
    }
    if f.senders > 1 {
        r.push(Reason::ManySenders);
    }
    if !f.own.is_empty() && f.from_addr.eq_ignore_ascii_case(f.own) && matches!(f.sender, Sender::Unsigned | Sender::Broken | Sender::Other(_)) {
        r.push(Reason::FromYourself);
    }
    if *f.sender == Sender::Broken {
        r.push(Reason::Broken);
    }
    if f.refused && !confirmed {
        r.push(Reason::Refused(from));
    }
    let low = format!("{}\n{}", f.subject, f.text).to_lowercase();
    if let Some(p) = PRESSURE.iter().find(|p| low.contains(**p)) {
        r.push(Reason::Pressure((*p).to_owned()));
    }
    if matches!(f.sender, Sender::Unsigned | Sender::Other(_)) {
        r.push(Reason::Unconfirmed);
    }
    r.sort_by_key(|x| std::cmp::Reverse(x.points()));
    let risk = match r.iter().map(Reason::points).sum::<u32>() {
        0..=1 => Risk::None,
        2..=3 => Risk::Caution,
        _ => Risk::Danger,
    };
    (risk, r)
}

const TRACKING: &[&str] = &["fbclid", "gclid", "dclid", "msclkid", "mc_cid", "mc_eid", "igshid", "yclid", "_hsenc", "_hsmi", "mkt_tok", "vero_id", "wickedid", "oly_enc_id", "oly_anon_id", "wt_mc", "wt_zmc", "ttclid", "twclid", "s_cid"];

/// Removes additions that only serve to recognise the reader.
pub fn strip(u: &url::Url) -> url::Url {
    let bad = |k: &str| k.starts_with("utm_") || TRACKING.contains(&k);
    if !u.query_pairs().any(|(k, _)| bad(&k)) {
        return u.clone();
    }
    let keep: Vec<&str> = u.query().unwrap_or_default().split('&').filter(|p| !bad(p.split('=').next().unwrap_or_default())).collect();
    let mut n = u.clone();
    n.set_query(if keep.is_empty() { None } else { Some(keep.join("&")) }.as_deref());
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts<'a>() -> Facts<'a> {
        Facts { from_name: "Lena", from_addr: "lena@example.com", senders: 1, reply_to: None, own: "me@example.org", subject: "Hi", text: "See you", links: &[], files: &[], found: &[], sender: &Sender::Verified, refused: false }
    }

    fn link(href: &str, text: &str) -> Link {
        Link { href: href.into(), text: text.into() }
    }

    #[test]
    fn normal_mail_is_quiet() {
        assert_eq!(judge(&facts()), (Risk::None, vec![]));
        assert_eq!(judge(&Facts { sender: &Sender::Unsigned, ..facts() }).0, Risk::None);
        assert_eq!(judge(&Facts { sender: &Sender::Expired, ..facts() }).0, Risk::None);
        let l = [link("https://click.example.com/abc", "www.partner.org"), link("https://example.com", "Hello."), link("https://example.com", "info@example.com")];
        assert_eq!(judge(&Facts { links: &l, ..facts() }).0, Risk::None);
        assert_eq!(judge(&Facts { from_name: "PayPal", from_addr: "service@mail.paypal.de", ..facts() }).0, Risk::None);
        // "Applegate" is a name, not a brand.
        assert_eq!(judge(&Facts { from_name: "Tom Applegate", ..facts() }).0, Risk::None);
    }

    #[test]
    fn fraud_is_found() {
        let l = [link("https://zahlung-jetzt.invalid/x", "paket-verfolgen.de")];
        let (r, why) = judge(&Facts { from_name: "DHL Paketdienst", from_addr: "x@zahlung-jetzt.invalid", subject: "Ihr Paket wartet", links: &l, sender: &Sender::Unsigned, ..facts() });
        assert_eq!(r, Risk::Danger);
        assert!(why.contains(&Reason::LinkElsewhere("paket-verfolgen.de".into(), "zahlung-jetzt.invalid".into())));
        for n in ["Rechnung.pdf.exe", "scan.js ", "x.LNK"] {
            assert_eq!(judge(&Facts { files: &[n.into()], ..facts() }).0, Risk::Danger, "{n}");
        }
        assert_eq!(judge(&Facts { from_name: "PayPa1", from_addr: "a@evil.org", subject: "Account suspended", ..facts() }).0, Risk::Danger);
        assert_eq!(judge(&Facts { from_name: "chef@firma.de", from_addr: "a@evil.org", sender: &Sender::Unsigned, ..facts() }).0, Risk::Danger);
        assert_eq!(judge(&Facts { links: &[link("http://192.168.7.1/a", "here")], ..facts() }).0, Risk::Caution);
        assert_eq!(judge(&Facts { links: &[link("https://bank.de@evil.org/", "here")], sender: &Sender::Unsigned, ..facts() }).0, Risk::Danger);
        assert_eq!(judge(&Facts { own: "lena@example.com", sender: &Sender::Unsigned, ..facts() }).0, Risk::Danger);
    }

    #[test]
    fn additions_are_removed() {
        let u = |s: &str| strip(&url::Url::parse(s).unwrap()).to_string();
        assert_eq!(u("https://a.de/x?id=5&utm_source=n&fbclid=1#top"), "https://a.de/x?id=5#top");
        assert_eq!(u("https://a.de/?utm_medium=mail"), "https://a.de/");
        assert_eq!(u("https://a.de/?q=a%26b"), "https://a.de/?q=a%26b");
    }
}
