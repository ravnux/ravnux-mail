//! Checks who really sent a message, using its DKIM signature.
//!
//! The check runs on this computer. The only thing asked over the network is
//! the public key of the sender's domain, through the normal DNS resolver.

use crate::util::{domain_of, org};
use mail_auth::{AuthenticatedMessage, DkimResult, MessageAuthenticator};
use mail_parser::MessageParser;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub enum Sender {
    /// Not checked yet, for example because there was no connection.
    #[default]
    Unknown,
    /// The domain in the address signed this message.
    Verified,
    /// Signed, but by another domain.
    Other(String),
    /// There is a signature and it is wrong: the content was changed.
    Broken,
    /// The key is no longer published. Normal for older messages.
    Expired,
    Unsigned,
}

pub struct Checker {
    rt: tokio::runtime::Runtime,
    dns: Option<Arc<MessageAuthenticator>>,
    /// Domains that ask others to refuse unconfirmed mail.
    strict: Arc<Mutex<HashMap<String, bool>>>,
}

/// The DNS servers of this computer.
#[cfg(unix)]
fn resolver() -> Option<MessageAuthenticator> {
    MessageAuthenticator::new_system_conf().ok()
}

/// The DNS servers of all networks that are connected.
#[cfg(windows)]
fn resolver() -> Option<MessageAuthenticator> {
    use hickory_resolver::config::{NameServerConfig, ResolverConfig, ResolverOpts};
    let l: Vec<_> = crate::win::dns_servers().into_iter().map(NameServerConfig::udp_and_tcp).collect();
    if l.is_empty() {
        return None;
    }
    MessageAuthenticator::new(ResolverConfig::from_parts(None, Vec::new(), l), ResolverOpts::default()).ok()
}

impl Checker {
    pub fn new() -> Self {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().expect("runtime");
        let dns = rt.block_on(async { resolver().map(Arc::new) });
        Checker { rt, dns, strict: Default::default() }
    }

    /// Checks several messages at once. The second value says whether the
    /// domain wants unconfirmed mail to be refused.
    pub fn check(&self, mails: Vec<Arc<Vec<u8>>>) -> Vec<(Sender, bool)> {
        let mut out = vec![(Sender::Unknown, false); mails.len()];
        let Some(dns) = &self.dns else { return out };
        let set = tokio::task::LocalSet::new();
        set.block_on(&self.rt, async {
            let mut jobs = tokio::task::JoinSet::new();
            for (i, m) in mails.into_iter().enumerate() {
                let (dns, strict) = (dns.clone(), self.strict.clone());
                jobs.spawn_local(async move { (i, tokio::time::timeout(Duration::from_secs(12), one(&dns, &strict, &m)).await.unwrap_or_default()) });
            }
            while let Some(r) = jobs.join_next().await {
                if let Ok((i, r)) = r {
                    out[i] = r;
                }
            }
        });
        out
    }

    /// Mail servers of a domain, best first.
    pub fn mx(&self, domain: &str) -> Vec<String> {
        let Some(dns) = &self.dns else { return Vec::new() };
        self.rt.block_on(async {
            let q = dns.mx_lookup(domain, None::<&mail_auth::dns::NoCache>);
            match tokio::time::timeout(Duration::from_secs(8), q).await {
                Ok(Ok(l)) => l.records.iter().flat_map(|m| m.exchanges.iter()).map(|e| e.trim_end_matches('.').to_ascii_lowercase()).take(10).collect(),
                _ => Vec::new(),
            }
        })
    }
}

impl Default for Checker {
    fn default() -> Self {
        Self::new()
    }
}

/// The one address in the From field. Several senders are never trusted.
fn from(raw: &[u8]) -> Option<String> {
    let m = MessageParser::new().parse_headers(raw)?;
    if m.all_from().count() != 1 {
        return None;
    }
    let l = m.from()?;
    let mut it = l.mailboxes();
    let a = it.next()?.address()?.to_ascii_lowercase();
    it.next().is_none().then_some(a)
}

async fn one(dns: &MessageAuthenticator, strict: &Mutex<HashMap<String, bool>>, raw: &[u8]) -> (Sender, bool) {
    let Some(from) = from(raw) else { return (Sender::Unsigned, false) };
    let Some(m) = AuthenticatedMessage::parse(raw) else { return (Sender::Unsigned, false) };
    let r = dns.verify_dkim(&m).await;
    let s = judge(&from, r.iter().map(|o| {
        let signed = o.signature().map(|s| (s.d.clone(), s.l == 0 && s.h.iter().any(|h| h.eq_ignore_ascii_case("from"))));
        (o.result().clone(), signed)
    }));
    if !matches!(s, Sender::Other(_) | Sender::Broken | Sender::Unsigned) {
        return (s, false);
    }
    let d = org(domain_of(&from));
    let known = strict.lock().unwrap_or_else(|e| e.into_inner()).get(&d).copied();
    let refuse = match known {
        Some(k) => k,
        None => match dns.txt_raw_lookup(format!("_dmarc.{d}.")).await {
            Ok(t) => {
                let k = refuses(&String::from_utf8_lossy(&t));
                strict.lock().unwrap_or_else(|e| e.into_inner()).insert(d, k);
                k
            }
            Err(_) => false,
        },
    };
    (s, refuse)
}

fn refuses(record: &str) -> bool {
    let r = record.to_ascii_lowercase().replace(' ', "");
    r.starts_with("v=dmarc1") && r.split(';').any(|p| p == "p=reject" || p == "p=quarantine")
}

fn judge(from: &str, all: impl Iterator<Item = (DkimResult, Option<(String, bool)>)>) -> Sender {
    let d = org(domain_of(from));
    let (mut other, mut broken, mut gone, mut temp) = (None, false, false, false);
    for (r, signed) in all {
        match (r, signed) {
            (DkimResult::Pass, Some((s, true))) if org(&s) == d => return Sender::Verified,
            (DkimResult::Pass, Some((s, true))) => other = other.or(Some(org(&s))),
            (DkimResult::TempError(_), _) => temp = true,
            (DkimResult::PermError(_), _) => gone = true,
            (DkimResult::Fail(_) | DkimResult::Neutral(_), _) => broken = true,
            _ => {}
        }
    }
    if temp {
        Sender::Unknown
    } else if let Some(o) = other {
        Sender::Other(o)
    } else if gone {
        Sender::Expired
    } else if broken {
        Sender::Broken
    } else {
        Sender::Unsigned
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pass(d: &str, covers: bool) -> (DkimResult, Option<(String, bool)>) {
        (DkimResult::Pass, Some((d.into(), covers)))
    }

    #[test]
    fn only_the_own_domain_counts() {
        let f = "a@news.shop.example.com";
        assert_eq!(judge(f, [pass("example.com", true)].into_iter()), Sender::Verified);
        assert_eq!(judge(f, [pass("evil.org", true)].into_iter()), Sender::Other("evil.org".into()));
        // A signature that does not cover the sender proves nothing.
        assert_eq!(judge(f, [pass("example.com", false)].into_iter()), Sender::Unsigned);
        assert_eq!(judge(f, [].into_iter()), Sender::Unsigned);
    }

    #[test]
    fn several_senders_are_not_trusted() {
        assert_eq!(from(b"From: A <a@b.de>\r\n\r\nx").as_deref(), Some("a@b.de"));
        assert_eq!(from(b"From: a@b.de\r\nFrom: c@d.de\r\n\r\nx"), None);
        assert_eq!(from(b"From: a@b.de, c@d.de\r\n\r\nx"), None);
    }

    #[test]
    fn policy() {
        assert!(refuses("v=DMARC1; p=reject; rua=mailto:a@b"));
        assert!(!refuses("v=DMARC1; p=none; sp=reject"));
    }
}
