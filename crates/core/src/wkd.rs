//! Finds the public key of an address at its own provider (Web Key Directory).
//!
//! Only the domain of the recipient is asked, over HTTPS. The answer counts
//! only for the address that was asked for.

use crate::pgp::{self, Person};
use crate::util::domain_of;
use crate::web;
use sha1::{Digest, Sha1};

fn name(local: &str) -> String {
    let h = Sha1::digest(local.to_ascii_lowercase().as_bytes());
    let abc = b"ybndrfg8ejkmcpqxot1uwisza345h769";
    let bit = |i: usize| (h[i / 8] >> (7 - i % 8)) & 1;
    (0..32).map(|c| abc[(0..5).fold(0u8, |v, b| v << 1 | bit(c * 5 + b)) as usize] as char).collect()
}

fn quoted(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

pub fn find(address: &str) -> Option<Person> {
    let domain = domain_of(address).to_lowercase();
    let local = address.rsplit_once('@')?.0;
    if !domain.contains('.') {
        return None;
    }
    let tail = format!("hu/{}?l={}", name(local), quoted(local));
    let places = [(format!("openpgpkey.{domain}"), format!("/.well-known/openpgpkey/{domain}/{tail}")), (domain.clone(), format!("/.well-known/openpgpkey/{tail}"))];
    let data = places.iter().find_map(|(h, p)| web::get(h, p, 300_000).ok().filter(|r| r.0 == 200 && !r.1.is_empty()).map(|r| r.1))?;
    let mut all = pgp::read(&data, "").ok()?.1;
    all.retain(|p| p.info.usable && p.info.has(address));
    all.into_iter().max_by_key(|p| p.info.created)
}

#[cfg(test)]
mod tests {
    #[test]
    fn names() {
        // Example from the specification.
        assert_eq!(super::name("Joe.Doe"), "iy9q119eutrkn8s1mk4r39qejnbu3n5q");
        assert_eq!(super::quoted("a+b"), "a%2Bb");
    }
}
