//! End-to-end encryption with OpenPGP.
//!
//! Keys use Curve25519 in the form that GnuPG, Thunderbird and most other
//! programs understand. Damaged or altered messages are never shown: the
//! whole content is checked before any of it is released.

use crate::{t, util, Res};
use ::pgp::composed::{ArmorOptions, DecryptionOptions, Deserializable, EncryptionCaps, KeyType, Message, MessageBuilder, PublicOrSecret, SecretKeyParamsBuilder, SignedPublicKey, SignedPublicSubKey, SignedSecretKey, DetachedSignature, SubkeyParamsBuilder, TheRing, VerificationResult};
use ::pgp::crypto::ecc_curve::ECCCurve;
use ::pgp::crypto::hash::HashAlgorithm;
use ::pgp::crypto::sym::SymmetricKeyAlgorithm;
use ::pgp::packet::{PublicSubkey, SignatureType};
use ::pgp::ser::Serialize as _;
use ::pgp::types::{KeyDetails, Password, StringToKey, Tag, VerifyingKey};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::time::{SystemTime, UNIX_EPOCH};
use zeroize::Zeroizing;

const MAX: u64 = 250_000_000;

/// What the window shows about a key.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Info {
    /// Fingerprint in hexadecimal digits. Identifies the key.
    pub id: String,
    pub name: String,
    pub emails: Vec<String>,
    pub created: i64,
    pub expires: Option<i64>,
    /// Messages can be encrypted with this key today.
    pub usable: bool,
}

impl Info {
    /// The fingerprint in groups of four, easier to compare.
    pub fn grouped(&self) -> String {
        self.id.as_bytes().chunks(4).map(|c| String::from_utf8_lossy(c).into_owned()).collect::<Vec<_>>().join(" ")
    }

    pub fn title(&self) -> String {
        match (self.name.is_empty(), self.emails.first()) {
            (false, _) => self.name.clone(),
            (true, Some(e)) => e.clone(),
            _ => self.id.clone(),
        }
    }

    pub fn has(&self, email: &str) -> bool {
        self.emails.iter().any(|e| e.eq_ignore_ascii_case(email))
    }
}

#[derive(Clone)]
pub struct Own {
    pub info: Info,
    key: SignedSecretKey,
    public: SignedPublicKey,
}

#[derive(Clone)]
pub struct Person {
    pub info: Info,
    /// The user compared the fingerprint with the owner.
    pub checked: bool,
    key: SignedPublicKey,
}

#[derive(Clone, Default)]
pub struct Keys {
    pub own: Vec<Own>,
    pub people: Vec<Person>,
}

/// Form in which the keys are stored, inside the encrypted store.
#[derive(Serialize, Deserialize, Default)]
pub struct Stored {
    own: Vec<Zeroizing<Vec<u8>>>,
    people: Vec<(Vec<u8>, bool)>,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub enum Signed {
    #[default]
    No,
    /// Key, its owner, and whether the fingerprint was compared.
    Good { who: Info, checked: bool, own: bool },
    /// Signed with a key that is not known here.
    Unknown(String),
    Bad,
}

pub struct Open {
    pub data: Zeroizing<Vec<u8>>,
    pub signed: Signed,
}

fn err(e: impl std::fmt::Display) -> String {
    format!("OpenPGP: {}", util::cut(&util::clean(&e.to_string()), 200))
}

fn secs(t: impl Into<SystemTime>) -> i64 {
    t.into().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// Keeps only what the owner of the key has signed. Foreign signatures and
/// anything damaged is dropped, so nobody can smuggle in names or subkeys.
fn tidy(mut k: SignedPublicKey) -> Option<SignedPublicKey> {
    let p = k.primary_key.clone();
    for u in &mut k.details.users {
        let id = u.id.clone();
        u.signatures.retain(|s| s.verify_certification(&p, Tag::UserId, &id).is_ok());
    }
    k.details.users.retain(|u| u.signatures.iter().any(|s| s.typ() != Some(SignatureType::CertRevocation)));
    k.details.user_attributes.clear();
    k.details.direct_signatures.retain(|s| s.verify_key(&p).is_ok());
    k.details.revocation_signatures.retain(|s| s.verify_key(&p).is_ok());
    for s in &mut k.public_subkeys {
        let one = s.clone();
        s.signatures.retain(|x| SignedPublicSubKey { key: one.key.clone(), signatures: vec![x.clone()] }.verify_bindings(&p).is_ok());
    }
    k.public_subkeys.retain(|s| !s.signatures.is_empty());
    k.verify_bindings().ok()?;
    Some(k)
}

/// End of validity of the main key, if there is one.
fn expiry(k: &SignedPublicKey) -> Option<i64> {
    let sigs = k.details.users.iter().flat_map(|u| &u.signatures).chain(&k.details.direct_signatures);
    let newest = sigs.filter(|s| s.typ() != Some(SignatureType::CertRevocation)).max_by_key(|s| s.created().map(secs))?;
    newest.key_expiration_time().and_then(|d| d.as_secs()).map(|d| d as i64).map(|d| secs(k.primary_key.created_at()) + d)
}

fn alive(k: &SignedPublicKey) -> bool {
    k.details.revocation_signatures.is_empty() && expiry(k).is_none_or(|e| e > util::now())
}

/// The subkey to encrypt to: the newest one that is valid for this purpose.
fn target(k: &SignedPublicKey) -> Option<&SignedPublicSubKey> {
    if !alive(k) {
        return None;
    }
    k.public_subkeys.iter().filter(|s| {
        if s.signatures.iter().any(|x| x.typ() == Some(SignatureType::SubkeyRevocation)) || !s.key.algorithm().can_encrypt() {
            return false;
        }
        let Some(b) = s.signatures.iter().filter(|x| x.typ() == Some(SignatureType::SubkeyBinding)).max_by_key(|x| x.created().map(secs)) else { return false };
        let end = b.key_expiration_time().and_then(|d| d.as_secs()).map(|d| d as i64).map(|d| secs(s.key.created_at()) + d);
        let f = b.key_flags();
        (f.encrypt_comms() || f.encrypt_storage()) && end.is_none_or(|e| e > util::now())
    }).max_by_key(|s| secs(s.key.created_at()))
}

fn info(k: &SignedPublicKey) -> Info {
    let mut out = Info { id: hex(k.fingerprint().as_bytes()), created: secs(k.created_at()), expires: expiry(k), usable: target(k).is_some(), ..Default::default() };
    for u in &k.details.users {
        let id = util::clean(&String::from_utf8_lossy(u.id.id()));
        let (name, mail) = match id.rsplit_once('<') {
            Some((n, m)) => (n.trim().to_owned(), m.trim_end_matches('>').trim().to_lowercase()),
            None if id.contains('@') => (String::new(), id.to_lowercase()),
            None => (id.clone(), String::new()),
        };
        if out.name.is_empty() {
            out.name = util::cut(&name, 80);
        }
        if mail.contains('@') && !out.emails.contains(&mail) && out.emails.len() < 20 {
            out.emails.push(mail);
        }
    }
    out
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|b| format!("{b:02X}")).collect()
}

fn own(key: SignedSecretKey) -> Option<Own> {
    let public = tidy(key.to_public_key())?;
    Some(Own { info: info(&public), key, public })
}

#[derive(Debug)]
pub enum Fault {
    /// A secret key is protected and the password is missing or wrong.
    Password,
    Text(String),
}

/// Reads all keys from a file or a text. Protected secret keys need their
/// password and are stored without it, inside the encrypted store.
pub fn read(data: &[u8], pass: &str) -> Result<(Vec<Own>, Vec<Person>), Fault> {
    if data.len() > 5_000_000 {
        return Err(Fault::Text(t("Die Datei ist zu groß", "The file is too large").into()));
    }
    let none = || t("Darin steckt kein OpenPGP-Schlüssel.", "There is no OpenPGP key in it.").to_owned();
    let none = || Fault::Text(none());
    let (mut a, mut b) = (Vec::new(), Vec::new());
    let (keys, _) = PublicOrSecret::from_reader_many(data).map_err(|_| none())?;
    for k in keys.take(200).flatten() {
        match k {
            PublicOrSecret::Public(k) => b.extend(tidy(k).map(|key| Person { info: info(&key), checked: false, key })),
            PublicOrSecret::Secret(mut k) => {
                let p = Password::from(pass);
                let open = k.primary_key.remove_password(&p).is_ok() && k.secret_subkeys.iter_mut().all(|s| s.key.remove_password(&p).is_ok());
                if !open {
                    return Err(Fault::Password);
                }
                a.extend(own(k));
            }
        }
    }
    if a.is_empty() && b.is_empty() {
        return Err(none());
    }
    Ok((a, b))
}

pub fn create(name: &str, email: &str) -> Res<Own> {
    let name = util::clean(name).replace(['<', '>', '(', ')'], "");
    let id = if name.is_empty() { format!("<{email}>") } else { format!("{name} <{email}>") };
    let sub = SubkeyParamsBuilder::default().key_type(KeyType::ECDH(ECCCurve::Curve25519Legacy)).can_encrypt(EncryptionCaps::All).build().map_err(err)?;
    let key = SecretKeyParamsBuilder::default().key_type(KeyType::Ed25519Legacy).can_certify(true).can_sign(true).can_encrypt(EncryptionCaps::None).preferred_symmetric_algorithms([SymmetricKeyAlgorithm::AES256, SymmetricKeyAlgorithm::AES128].into_iter().collect()).preferred_hash_algorithms([HashAlgorithm::Sha512, HashAlgorithm::Sha384, HashAlgorithm::Sha256].into_iter().collect()).primary_user_id(id).subkeys(vec![sub]).build().map_err(err)?.generate(&mut rand::rng()).map_err(err)?;
    own(key).ok_or_else(|| err("self-test"))
}

impl Own {
    pub fn public(&self) -> Res<String> {
        self.public.to_armored_string(ArmorOptions::default()).map_err(err)
    }

    pub fn public_bytes(&self) -> Vec<u8> {
        self.public.to_bytes().unwrap_or_default()
    }

    /// The secret key, protected with a password, for safekeeping.
    pub fn backup(&self, pass: &str) -> Res<String> {
        let mut k = self.key.clone();
        let (p, mut r) = (Password::from(pass), rand::rng());
        k.primary_key.set_password(&mut r, &p).map_err(err)?;
        for s in &mut k.secret_subkeys {
            s.key.set_password(&mut r, &p).map_err(err)?;
        }
        k.to_armored_string(ArmorOptions::default()).map_err(err)
    }
}

impl Keys {
    pub fn load(s: Stored) -> Keys {
        Keys {
            own: s.own.iter().filter_map(|b| own(SignedSecretKey::from_bytes(&b[..]).ok()?)).collect(),
            people: s.people.iter().filter_map(|(b, c)| tidy(SignedPublicKey::from_bytes(&b[..]).ok()?).map(|key| Person { info: info(&key), checked: *c, key })).collect(),
        }
    }

    pub fn store(&self) -> Res<Stored> {
        Ok(Stored { own: self.own.iter().map(|o| o.key.to_bytes().map(Zeroizing::new)).collect::<Result<_, _>>().map_err(err)?, people: self.people.iter().map(|p| p.key.to_bytes().map(|b| (b, p.checked))).collect::<Result<_, _>>().map_err(err)? })
    }

    /// Adds keys. A newer copy of a known key replaces it, the note that its
    /// fingerprint was compared stays.
    pub fn add(&mut self, o: Vec<Own>, p: Vec<Person>) {
        for x in o {
            self.own.retain(|y| y.info.id != x.info.id);
            self.own.push(x);
        }
        for mut x in p {
            if self.own.iter().any(|y| y.info.id == x.info.id) {
                continue;
            }
            if let Some(i) = self.people.iter().position(|y| y.info.id == x.info.id) {
                x.checked = self.people.remove(i).checked;
            }
            self.people.push(x);
        }
    }

    /// Adds a key found automatically. A key that is known already stays, so
    /// nobody can exchange it behind the user's back.
    pub fn found(&mut self, p: Person, email: &str) {
        if !self.knows(email) && !self.has(&p.info.id) {
            self.people.push(p);
        }
    }

    /// The own key for an address.
    pub fn mine(&self, email: &str) -> Option<&Own> {
        self.own.iter().rev().find(|o| o.info.has(email) && o.info.usable)
    }

    /// The key of a recipient. Compared keys come first, then newer ones.
    fn of(&self, email: &str) -> Option<&SignedPublicKey> {
        if let Some(o) = self.mine(email) {
            return Some(&o.public);
        }
        self.people.iter().filter(|p| p.info.has(email) && p.info.usable).max_by_key(|p| (p.checked, p.info.created)).map(|p| &p.key)
    }

    pub fn person(&self, email: &str) -> Option<&Person> {
        self.people.iter().filter(|p| p.info.has(email) && p.info.usable).max_by_key(|p| (p.checked, p.info.created))
    }

    /// Header that tells other programs the key of the writer.
    pub fn autocrypt(&self, email: &str) -> Option<String> {
        use base64::prelude::*;
        let k = BASE64_STANDARD.encode(self.mine(email)?.public_bytes());
        let lines: Vec<&str> = k.as_bytes().chunks(74).map(|c| std::str::from_utf8(c).unwrap_or_default()).collect();
        Some(format!("Autocrypt: addr={email}; prefer-encrypt=mutual; keydata=\r\n {}\r\n", lines.join("\r\n ")))
    }

    pub fn knows(&self, email: &str) -> bool {
        self.of(email).is_some()
    }

    pub fn has(&self, id: &str) -> bool {
        self.own.iter().map(|o| &o.info.id).chain(self.people.iter().map(|p| &p.info.id)).any(|x| x == id)
    }

    fn by_id(&self, id: &str) -> Option<&SignedPublicKey> {
        self.own.iter().find(|o| o.info.id == id).map(|o| &o.public).or_else(|| self.people.iter().find(|p| p.info.id == id).map(|p| &p.key))
    }

    /// Encrypts a message for addresses, and for the writer, who wants to be
    /// able to read it later as well.
    pub fn encrypt_mail(&self, data: Vec<u8>, from: &str, to: &[String]) -> Res<String> {
        let me = self.mine(from).ok_or_else(|| t("Für deine Adresse gibt es noch keinen Schlüssel.", "There is no key for your address yet.").to_owned())?;
        let mut keys = vec![&me.public];
        for a in to {
            let k = self.of(a).ok_or_else(|| format!("{} {a}", t("Es fehlt der Schlüssel von", "Missing key of")))?;
            if !keys.iter().any(|x| x.fingerprint() == k.fingerprint()) {
                keys.push(k);
            }
        }
        String::from_utf8(seal(data, &keys, Some(me), None, true)?).map_err(err)
    }

    /// Encrypts a text or a file for chosen keys or with a password.
    pub fn encrypt(&self, data: Vec<u8>, ids: &[String], pass: Option<&str>, sign: Option<&str>, armor: bool) -> Res<Vec<u8>> {
        let keys = ids.iter().map(|i| self.by_id(i).ok_or_else(|| err("key"))).collect::<Res<Vec<_>>>()?;
        if keys.is_empty() && pass.is_none_or(str::is_empty) {
            return Err(t("Wähle einen Empfänger oder ein Passwort.", "Choose a recipient or a password.").into());
        }
        let me = sign.and_then(|s| self.own.iter().find(|o| o.info.id == s));
        seal(data, &keys, me, pass.filter(|p| !p.is_empty()), armor)
    }

    /// Decrypts and checks the signature. Text and binary form both work.
    pub fn open(&self, data: &[u8], pass: Option<&str>) -> Res<Open> {
        let fail = |e: ::pgp::errors::Error| match e {
            ::pgp::errors::Error::MissingKey => {
                if pass.is_some_and(|p| !p.is_empty()) {
                    t("Weder dein Schlüssel noch das Passwort passen.", "Neither your key nor the password fits.").to_owned()
                } else {
                    t("Keiner deiner Schlüssel passt zu dieser Nachricht.", "None of your keys fits this message.").to_owned()
                }
            }
            _ => t("Die Nachricht ist beschädigt, verändert oder kein OpenPGP.", "The message is damaged, altered or not OpenPGP.").to_owned(),
        };
        let mut m = Message::from_reader(data).map_err(fail)?.0;
        let word = pass.filter(|p| !p.is_empty()).map(Password::from);
        let none = Password::empty();
        for _ in 0..8 {
            if m.is_encrypted() {
                let ring = TheRing { secret_keys: self.own.iter().map(|o| &o.key).collect(), key_passwords: vec![&none], message_password: word.iter().collect(), session_keys: vec![], decrypt_options: DecryptionOptions::new().enable_gnupg_aead() };
                m = m.decrypt_the_ring(ring, true).map_err(fail)?.0;
            } else if m.is_compressed() {
                m = m.decompress().map_err(fail)?;
            } else {
                break;
            }
        }
        if m.is_encrypted() || m.is_compressed() {
            return Err(err("nesting"));
        }
        let mut out = Zeroizing::new(Vec::new());
        // The limit stops small messages that unpack to something enormous.
        (&mut m).take(MAX + 1).read_to_end(&mut out).map_err(|e| fail(e.into()))?;
        if out.len() as u64 > MAX {
            return Err(t("Die Nachricht ist zu groß.", "The message is too large.").into());
        }
        let signed = self.judge(&m);
        Ok(Open { data: out, signed })
    }

    fn judge(&self, m: &Message<'_>) -> Signed {
        let Message::Signed { reader, .. } = m else { return Signed::No };
        let ids = (0..reader.num_signatures().unwrap_or(0).min(20)).filter_map(|i| reader.signature(i).ok().flatten()).flat_map(issuers).collect();
        self.find(ids, &|k, sub| m.verify_nested(&[sub.map_or(&k.primary_key as &dyn VerifyingKey, |s| s)]).is_ok_and(|r| r.iter().any(|x| matches!(x, VerificationResult::Valid(_)))))
    }

    /// Checks a signature that lies beside its content.
    pub fn check(&self, data: &[u8], sig: &[u8]) -> Signed {
        let Ok((all, _)) = DetachedSignature::from_reader_many(sig) else { return Signed::Bad };
        let all: Vec<_> = all.take(20).flatten().collect();
        if all.is_empty() {
            return Signed::Bad;
        }
        let ids = all.iter().flat_map(|s| issuers(&s.signature)).collect();
        self.find(ids, &|k, sub| all.iter().any(|s| sub.map_or_else(|| s.signature.verify(&k.primary_key, data), |x| s.signature.verify(x, data)).is_ok()))
    }

    /// Looks for the key that made a signature.
    fn find(&self, ids: Vec<Vec<u8>>, fits: &dyn Fn(&SignedPublicKey, Option<&PublicSubkey>) -> bool) -> Signed {
        let all = self.own.iter().map(|o| (&o.public, &o.info, true, true)).chain(self.people.iter().map(|p| (&p.key, &p.info, p.checked, false)));
        let mut known = false;
        for (k, i, checked, own) in all {
            let subs = k.public_subkeys.iter().filter(|s| s.signatures.iter().any(|x| x.key_flags().sign()) && !s.signatures.iter().any(|x| x.typ() == Some(SignatureType::SubkeyRevocation)));
            let list: Vec<(Option<&PublicSubkey>, Vec<u8>)> = std::iter::once((None, k.primary_key.legacy_key_id().as_ref().to_vec())).chain(subs.map(|s| (Some(&s.key), s.key.legacy_key_id().as_ref().to_vec()))).collect();
            known |= list.iter().any(|l| ids.contains(&l.1));
            if list.iter().any(|l| fits(k, l.0)) {
                // A revoked key proves nothing any more.
                if !k.details.revocation_signatures.is_empty() {
                    return Signed::Bad;
                }
                return Signed::Good { who: i.clone(), checked, own };
            }
        }
        if known {
            Signed::Bad
        } else {
            Signed::Unknown(ids.first().map(|i| hex(i)).unwrap_or_default())
        }
    }
}

/// Short numbers of the keys that a signature names.
fn issuers(s: &::pgp::packet::Signature) -> Vec<Vec<u8>> {
    let mut v: Vec<Vec<u8>> = s.issuer_key_id().into_iter().map(|k| k.as_ref().to_vec()).collect();
    v.extend(s.issuer_fingerprint().into_iter().map(|f| f.as_bytes()[f.as_bytes().len().saturating_sub(8)..].to_vec()));
    v
}

fn seal(data: Vec<u8>, keys: &[&SignedPublicKey], me: Option<&Own>, pass: Option<&str>, armor: bool) -> Res<Vec<u8>> {
    let mut r = rand::rng();
    let mut b = MessageBuilder::from_bytes("", data).seipd_v1(&mut r, SymmetricKeyAlgorithm::AES256);
    for k in keys {
        let s = target(k).ok_or_else(|| format!("{} {}", t("Dieser Schlüssel ist abgelaufen oder ungültig:", "This key has expired or is not valid:"), info(k).title()))?;
        b.encrypt_to_key(&mut r, &s).map_err(err)?;
    }
    if let Some(p) = pass {
        let s2k = StringToKey::new_iterated(&mut r, HashAlgorithm::Sha256, 255);
        b.encrypt_with_password(s2k, &Password::from(p)).map_err(err)?;
    }
    if let Some(o) = me {
        b.sign(&o.key.primary_key, Password::empty(), HashAlgorithm::Sha512);
    }
    if armor {
        b.to_armored_string(&mut r, ArmorOptions::default()).map(String::into_bytes).map_err(err)
    } else {
        b.to_vec(&mut r).map_err(err)
    }
}

/// Finds a block such as `-----BEGIN PGP MESSAGE-----` in a text.
pub fn block<'a>(text: &'a str, what: &str) -> Option<&'a str> {
    let a = text.find(&format!("-----BEGIN PGP {what}-----"))?;
    let end = format!("-----END PGP {what}-----");
    let b = text[a..].find(&end)? + a + end.len();
    Some(&text[a..b])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn keys(o: &[&Own], p: &[&Own]) -> Keys {
        Keys { own: o.iter().map(|x| (*x).clone()).collect(), people: p.iter().map(|x| Person { info: x.info.clone(), checked: false, key: x.public.clone() }).collect() }
    }

    #[test]
    fn mail_between_two_people() {
        let (a, b, c) = (create("Anna <x>", "anna@example.org").unwrap(), create("", "ben@example.org").unwrap(), create("C", "c@example.org").unwrap());
        assert_eq!((a.info.name.as_str(), a.info.emails[0].as_str(), a.info.usable, a.info.id.len()), ("Anna x", "anna@example.org", true, 40));
        let m = keys(&[&a], &[&b]).encrypt_mail(b"secret".to_vec(), "Anna@example.org", &["ben@example.org".into()]).unwrap();
        assert!(m.starts_with("-----BEGIN PGP MESSAGE-----"));
        let o = keys(&[&b], &[&a]).open(m.as_bytes(), None).unwrap();
        assert_eq!(&o.data[..], b"secret");
        assert!(matches!(o.signed, Signed::Good { who, checked: false, own: false } if who.id == a.info.id));
        assert!(matches!(keys(&[&b], &[]).open(m.as_bytes(), None).unwrap().signed, Signed::Unknown(_)));
        assert!(matches!(keys(&[&a], &[]).open(m.as_bytes(), None).unwrap().signed, Signed::Good { own: true, .. }));
        assert!(keys(&[&c], &[&a, &b]).open(m.as_bytes(), None).is_err());
        // Missing keys must stop the message, never weaken it.
        assert!(keys(&[&a], &[&b]).encrypt_mail(vec![], "anna@example.org", &["ben@example.org".into(), "c@example.org".into()]).is_err());
        assert!(keys(&[], &[&b]).encrypt_mail(vec![], "anna@example.org", &["ben@example.org".into()]).is_err());
    }

    #[test]
    fn altered_messages_are_refused() {
        let a = create("A", "a@example.org").unwrap();
        let k = keys(&[&a], &[]);
        let m = k.encrypt(b"x".repeat(500), &[a.info.id.clone()], None, None, false).unwrap();
        assert_eq!(k.open(&m, None).unwrap().signed, Signed::No);
        for i in (0..m.len()).step_by(7) {
            let mut n = m.clone();
            n[i] ^= 4;
            if let Ok(o) = k.open(&n, None) {
                assert_eq!(&o.data[..], &b"x".repeat(500)[..], "{i}");
            }
        }
        for n in 0..m.len() {
            assert!(k.open(&m[..n], None).is_err());
        }
        assert!(k.open(b"", None).is_err() && k.open(b"hello", None).is_err());
    }

    #[test]
    fn passwords_and_backups() {
        let a = create("A", "a@example.org").unwrap();
        let k = Keys::default();
        let m = k.encrypt(b"hi".to_vec(), &[], Some("long password"), None, true).unwrap();
        assert_eq!(&k.open(&m, Some("long password")).unwrap().data[..], b"hi");
        assert!(k.open(&m, Some("wrong")).is_err() && k.open(&m, None).is_err());
        assert!(k.encrypt(vec![], &[], None, None, true).is_err());
        let b = a.backup("backup password").unwrap();
        assert!(read(b.as_bytes(), "wrong").is_err());
        let (o, p) = read(b.as_bytes(), "backup password").unwrap();
        assert!(o[0].info == a.info && p.is_empty());
        let (o, p) = read(a.public().unwrap().as_bytes(), "").unwrap();
        assert!(o.is_empty() && p[0].info == a.info);
        assert!(read(b"nothing", "").is_err());
        let mut all = keys(&[&a], &[]);
        all.add(vec![], p);
        assert!(all.people.is_empty());
        let again = Keys::load(all.store().unwrap());
        assert_eq!(again.own[0].info, a.info);
    }
}
