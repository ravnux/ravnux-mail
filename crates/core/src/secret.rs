//! Access to the keyring of the desktop: GNOME Keyring, KWallet or KeePassXC,
//! and the Credential Manager on Windows.

#[cfg(unix)]
pub use linux::{delete, get, set};
#[cfg(windows)]
pub use windows::{delete, get, set};

#[cfg(windows)]
mod windows {
    use crate::{t, win, Res};
    use zeroize::Zeroizing;

    fn err(e: String) -> String {
        format!("{} {e}", t("Der Passwortspeicher von Windows antwortet nicht.", "The Windows password store does not respond."))
    }

    pub fn set(name: &str, _label: &str, value: &[u8]) -> Res<()> {
        win::secret_set(name, value).map_err(err)
    }

    pub fn get(name: &str) -> Res<Option<Zeroizing<Vec<u8>>>> {
        win::secret_get(name).map_err(err)
    }

    pub fn delete(name: &str) {
        win::secret_delete(name);
    }
}

#[cfg(unix)]
mod linux {
    use crate::{t, Res};
    use secret_service::blocking::SecretService;
    use secret_service::EncryptionType;
    use std::collections::HashMap;
    use zeroize::Zeroizing;

    const APP: (&str, &str) = ("application", "org.ravnux.mail");

    fn err(e: impl std::fmt::Display) -> String {
        format!("{} ({e})", t("Der Schlüsselbund antwortet nicht.", "The keyring does not respond."))
    }

    pub fn set(name: &str, label: &str, value: &[u8]) -> Res<()> {
        let s = SecretService::connect(EncryptionType::Dh).map_err(err)?;
        let c = s.get_default_collection().or_else(|_| s.get_any_collection()).map_err(err)?;
        c.ensure_unlocked().or_else(|_| c.unlock()).map_err(err)?;
        c.create_item(label, HashMap::from([APP, ("entry", name)]), value, true, "application/octet-stream").map_err(err)?;
        Ok(())
    }

    pub fn get(name: &str) -> Res<Option<Zeroizing<Vec<u8>>>> {
        let s = SecretService::connect(EncryptionType::Dh).map_err(err)?;
        let found = s.search_items(HashMap::from([APP, ("entry", name)])).map_err(err)?;
        let Some(i) = found.unlocked.first().or(found.locked.first()) else { return Ok(None) };
        if i.is_locked().map_err(err)? {
            i.unlock().map_err(err)?;
        }
        Ok(Some(Zeroizing::new(i.get_secret().map_err(err)?)))
    }

    pub fn delete(name: &str) {
        if let Ok(s) = SecretService::connect(EncryptionType::Dh) {
            if let Ok(f) = s.search_items(HashMap::from([APP, ("entry", name)])) {
                for i in f.unlocked.iter().chain(&f.locked) {
                    let _ = i.delete();
                }
            }
        }
    }
}

/// Stores and reads a random value once to see whether the keyring works.
pub fn works() -> bool {
    let v: [u8; 8] = crate::vault::random();
    let ok = set("probe", "RAVNUX Mail", &v).is_ok() && matches!(get("probe"), Ok(Some(x)) if x[..] == v);
    delete("probe");
    ok
}
