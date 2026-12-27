//! Finds the mail server that belongs to an address.
//!
//! More than 150 providers are built in, so the settings appear while
//! the address is being typed. For own domains the public DNS entry tells who
//! runs the mail. No third party is asked, and the result is shown before the
//! password is sent anywhere.

use crate::auth::Checker;
use crate::imap::Imap;
use crate::util::domain_of;
use crate::{t, Res};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Note {
    None,
    /// IMAP must be switched on at the provider first.
    Enable,
    /// The normal password is refused, an app password is needed.
    AppPassword,
    /// Only a login in the browser is accepted.
    Browser,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub name: String,
    pub host: String,
    pub port: u16,
    pub pop: Option<String>,
    /// "host:port", a "+" at the end stands for STARTTLS.
    pub smtp: Option<String>,
    /// Only the part before the @ is the login name.
    pub local: bool,
    pub note: Note,
}

impl Found {
    pub fn user(&self, address: &str) -> String {
        match address.rsplit_once('@') {
            Some((l, _)) if self.local => l.to_owned(),
            _ => address.to_owned(),
        }
    }
}

struct Provider {
    domains: Vec<&'static str>,
    mx: Vec<&'static str>,
    found: Found,
}

fn list() -> &'static [Provider] {
    static L: OnceLock<Vec<Provider>> = OnceLock::new();
    L.get_or_init(|| include_str!("../providers.txt").lines().filter(|l| !l.starts_with('#')).filter_map(provider).collect())
}

fn provider(line: &'static str) -> Option<Provider> {
    let f: Vec<&str> = line.split(';').collect();
    let [name, domains, mx, imap, pop, smtp, user, note] = f[..] else { return None };
    let (host, port) = imap.split_once(':')?;
    let some = |s: &str| (s != "-").then(|| s.to_owned());
    let note = match note {
        "enable" => Note::Enable,
        "app" => Note::AppPassword,
        "oauth" => Note::Browser,
        _ => Note::None,
    };
    Some(Provider { domains: domains.split(' ').collect(), mx: mx.split_whitespace().collect(), found: Found { name: name.into(), host: host.into(), port: port.parse().ok()?, pop: some(pop), smtp: some(smtp), local: user == "local", note } })
}

/// Providers that this version cannot connect to.
const CLOSED: &[(&[&str], &[&str], &str)] = &[
    (&["proton.me", "protonmail.com", "protonmail.ch", "pm.me"], &["protonmail.ch"], "Proton"),
    (&["tuta.com", "tutanota.com", "tutanota.de", "tutamail.com", "tuta.io", "keemail.me"], &["tutanota.de"], "Tuta"),
];

fn below(host: &str, zone: &str) -> bool {
    host == zone || host.strip_suffix(zone).is_some_and(|h| h.ends_with('.'))
}

/// "*.example.org" in the list stands for all names below it.
fn listed(all: &[&str], domain: &str) -> bool {
    all.iter().any(|d| d.strip_prefix("*.").map_or(*d == domain, |z| below(domain, z)))
}

fn known(domain: &str, mx: &[String]) -> Option<Res<Found>> {
    let hit = |d: &[&str], m: &[&str]| listed(d, domain) || mx.iter().any(|h| m.iter().any(|z| below(h, z)));
    if let Some(c) = CLOSED.iter().find(|c| hit(c.0, c.1)) {
        return Some(Err(match c.2 {
            "Tuta" => t("Tuta lässt keine anderen Mailprogramme zu.", "Tuta does not allow other mail programs.").into(),
            n => later(n),
        }));
    }
    let p = list().iter().find(|p| hit(&p.domains, &p.mx))?;
    let smtp = p.found.smtp.as_deref().and_then(|s| s.split_once(':')).map(|s| s.0);
    if p.found.note == Note::Browser && !(crate::oauth::serves(&p.found.host) && smtp.is_some_and(crate::oauth::serves)) {
        return Some(Err(later(&p.found.name)));
    }
    Some(Ok(p.found.clone()))
}

fn later(name: &str) -> String {
    format!("{name}: {}", t("Dieser Anbieter wird noch nicht unterstützt. Das kommt in einer späteren Version.", "This provider is not supported yet. It will follow in a later version."))
}

fn domain(address: &str) -> Option<String> {
    let a = address.trim();
    let d = domain_of(a).to_lowercase();
    (d.contains('.') && !d.ends_with('.') && !a.contains(char::is_whitespace) && !a.starts_with('@')).then_some(d)
}

/// The settings of a built-in provider, without any network access.
pub fn instant(address: &str) -> Option<Res<Found>> {
    known(&domain(address)?, &[])
}

pub fn is_provider(domain: &str) -> bool {
    list().iter().any(|p| listed(&p.domains, domain)) || CLOSED.iter().any(|c| c.0.contains(&domain))
}

/// Server for sending that belongs to an address or to a known IMAP server.
pub fn smtp_for(address: &str, imap: &str) -> Option<String> {
    if let Some(Ok(f)) = instant(address) {
        return f.smtp;
    }
    if let Some(p) = list().iter().find(|p| p.found.host == imap) {
        return p.found.smtp.clone();
    }
    let host = imap.strip_prefix("imap.").map(|r| format!("smtp.{r}")).unwrap_or_else(|| imap.to_owned());
    Some(format!("{host}:465"))
}

/// Whether the address looks finished, so that a search makes sense.
pub fn complete(address: &str) -> bool {
    domain(address).is_some_and(|d| psl::suffix(d.as_bytes()).is_some_and(|s| s.is_known()) && psl::domain_str(&d).is_some())
}

pub fn find(address: &str, dns: &Checker) -> Res<Found> {
    let d = domain(address).ok_or_else(|| t("Bitte eine vollständige E-Mail-Adresse eingeben.", "Please enter a complete e-mail address.").to_owned())?;
    if let Some(r) = known(&d, &[]) {
        return r;
    }
    let mx = dns.mx(&d);
    if let Some(r) = known(&d, &mx) {
        return r;
    }
    // This host gives every customer a server name of their own.
    if let Some(h) = mx.iter().find(|h| below(h, "kasserver.com")) {
        return Ok(Found { name: "ALL-INKL".into(), host: h.clone(), port: 993, pop: Some(format!("{h}:995")), smtp: Some(format!("{h}:465")), local: false, note: Note::None });
    }
    // Usual names. A server only counts if its certificate is valid.
    let mut tries = vec![format!("imap.{d}"), format!("mail.{d}"), d.clone()];
    tries.extend(mx.into_iter().take(1));
    for host in tries {
        if let Ok(c) = Imap::connect(&host, 993) {
            c.logout();
            return Ok(Found { name: d, host, port: 993, pop: None, smtp: None, local: false, note: Note::None });
        }
    }
    Err(t("Kein passender Server gefunden. Bitte den IMAP-Server von Hand eintragen, er steht in der Hilfe deines Anbieters.", "No matching server found. Please enter the IMAP server by hand, your provider's help pages list it.").into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn providers() {
        assert_eq!(known("gmx.de", &[]).unwrap().unwrap().host, "imap.gmx.net");
        assert_eq!(known("own.example", &["mx00.ionos.de".into()]).unwrap().unwrap().host, "imap.ionos.de");
        assert!(known("own.example", &["evilionos.de".into()]).is_none());
        assert!(known("tuta.com", &[]).unwrap().is_err());
        assert_eq!(known("outlook.com", &[]).unwrap().unwrap().note, Note::Browser);
        assert!(known("own.example", &["own-example.mail.protection.outlook.com".into()]).unwrap().is_ok());
        assert!(known("mit.edu", &[]).unwrap().is_err());
    }

    #[test]
    fn the_list_is_sound() {
        assert!(list().len() > 100);
        let mut seen = std::collections::HashSet::new();
        for p in list() {
            assert!(p.found.host.contains('.') && p.found.port == 993, "{}", p.found.host);
            for s in p.found.pop.iter().chain(&p.found.smtp) {
                let (h, n) = s.trim_end_matches('+').split_once(':').unwrap();
                assert!(h.contains('.') && matches!(n, "995" | "465" | "587" | "25" | "2525" | "2465" | "993"), "{s}");
            }
            for d in &p.domains {
                assert!(seen.insert(*d), "twice: {d}");
            }
        }
    }

    #[test]
    fn settings_appear_while_typing() {
        let f = instant("eva.muster@web.de").unwrap().unwrap();
        assert_eq!((f.host.as_str(), f.pop.as_deref(), f.smtp.as_deref()), ("imap.web.de", Some("pop3.web.de:995"), Some("smtp.web.de:465")));
        assert_eq!(f.user("eva.muster@web.de"), "eva.muster");
        assert_eq!(instant("a@gmx.de").unwrap().unwrap().user("a@gmx.de"), "a@gmx.de");
        for (a, host, smtp) in [("a@nc.rr.com", "mail.twc.com", "mail.twc.com:587+"), ("a@cox.net", "imap.mail.yahoo.com", "smtp.mail.yahoo.com:465"), ("a@earthlink.net", "imap.earthlink.net", "smtpauth.earthlink.net:587+"), ("a@telus.net", "imap.gmail.com", "smtp.gmail.com:465"), ("a@Comcast.net", "imap.comcast.net", "smtp.comcast.net:465")] {
            let f = instant(a).unwrap().unwrap();
            assert_eq!((f.host.as_str(), f.smtp.as_deref()), (host, Some(smtp)), "{a}");
        }
        assert!(instant("a@evilrr.com").is_none());
        assert!(instant("a@gmx.d").is_none() && instant("@web.de").is_none());
        assert_eq!(smtp_for("a@eigene.example", "imap.ionos.de").as_deref(), Some("smtp.ionos.de:465"));
        assert_eq!(smtp_for("a@eigene.example", "imap.eigene.example").as_deref(), Some("smtp.eigene.example:465"));
        assert!(complete("a@firma.de") && !complete("a@firma.") && !complete("a@de") && !complete("a@firma.d"));
    }
}
