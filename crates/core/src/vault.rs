//! Encryption of everything that is written to disk.
//!
//! XChaCha20-Poly1305 with a random 256-bit key. The key lives in the
//! desktop's keyring or is wrapped with a password through Argon2id.

use crate::{t, Res};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::{Zeroize, Zeroizing};

const MAGIC: &[u8; 4] = b"RVM1";

pub struct Vault {
    cipher: XChaCha20Poly1305,
}

pub fn random<const N: usize>() -> [u8; N] {
    let mut b = [0u8; N];
    getrandom::fill(&mut b).expect("the system provides no random numbers");
    b
}

impl Vault {
    pub fn new(key: &[u8; 32]) -> Self {
        Vault { cipher: XChaCha20Poly1305::new(key.into()) }
    }

    /// `place` binds the data to its file, so files cannot be swapped.
    pub fn seal(&self, place: &str, data: &[u8]) -> Vec<u8> {
        let nonce: [u8; 24] = random();
        let c = self.cipher.encrypt(XNonce::from_slice(&nonce), Payload { msg: data, aad: place.as_bytes() }).expect("data too large");
        [&MAGIC[..], &nonce, &c].concat()
    }

    pub fn open(&self, place: &str, data: &[u8]) -> Res<Vec<u8>> {
        let bad = || t("Eine gespeicherte Datei ist beschädigt oder wurde verändert.", "A stored file is damaged or was modified.").to_owned();
        let rest = data.strip_prefix(&MAGIC[..]).filter(|r| r.len() >= 40).ok_or_else(bad)?;
        self.cipher.decrypt(XNonce::from_slice(&rest[..24]), Payload { msg: &rest[24..], aad: place.as_bytes() }).map_err(|_| bad())
    }
}

/// Derives a key from a password. 64 MB and three passes make guessing slow.
fn derive(pass: &str, salt: &[u8]) -> Zeroizing<[u8; 32]> {
    let p = argon2::Params::new(64 * 1024, 3, 1, Some(32)).expect("valid parameters");
    let mut k = Zeroizing::new([0u8; 32]);
    argon2::Argon2::new(argon2::Algorithm::Argon2id, argon2::Version::V0x13, p).hash_password_into(pass.as_bytes(), salt, &mut k[..]).expect("valid lengths");
    k
}

pub fn wrap(pass: &str, key: &[u8; 32]) -> (Vec<u8>, Vec<u8>) {
    let salt: [u8; 16] = random();
    let k = derive(pass, &salt);
    (salt.to_vec(), Vault::new(&k).seal("key", key))
}

pub fn unwrap(pass: &str, salt: &[u8], wrapped: &[u8]) -> Res<Zeroizing<[u8; 32]>> {
    if salt.len() != 16 {
        return Err("salt".into());
    }
    let mut v = Vault::new(&derive(pass, salt)).open("key", wrapped).map_err(|_| t("Das Passwort stimmt nicht.", "The password is wrong.").to_owned())?;
    let mut k = Zeroizing::new([0u8; 32]);
    if v.len() == 32 {
        k.copy_from_slice(&v);
    }
    v.zeroize();
    Ok(k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_tampering() {
        let v = Vault::new(&random());
        let mut c = v.seal("a", b"hello");
        assert_eq!(v.open("a", &c).unwrap(), b"hello");
        assert!(v.open("b", &c).is_err());
        assert!(Vault::new(&random()).open("a", &c).is_err());
        let n = c.len() - 1;
        c[n] ^= 1;
        assert!(v.open("a", &c).is_err());
        assert!(v.open("a", b"RVM1").is_err());
    }

    #[test]
    fn password() {
        let key = random();
        let (salt, w) = wrap("correct horse", &key);
        assert_eq!(*unwrap("correct horse", &salt, &w).unwrap(), key);
        assert!(unwrap("wrong", &salt, &w).is_err());
    }
}
