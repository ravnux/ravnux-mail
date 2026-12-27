//! The ten languages of the program.
//!
//! German and English stand in the code. The other languages are tables in
//! `lang/`, with the English text as key.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    De,
    En,
    Fr,
    Es,
    It,
    Pt,
    Nl,
    Pl,
    Tr,
    Ru,
}

impl Lang {
    pub const ALL: [Lang; 10] = [Lang::De, Lang::En, Lang::Fr, Lang::Es, Lang::It, Lang::Pt, Lang::Nl, Lang::Pl, Lang::Tr, Lang::Ru];

    pub fn code(self) -> &'static str {
        ["de", "en", "fr", "es", "it", "pt", "nl", "pl", "tr", "ru"][self as usize]
    }

    /// The name of the language in the language itself.
    pub fn name(self) -> &'static str {
        ["Deutsch", "English", "Français", "Español", "Italiano", "Português", "Nederlands", "Polski", "Türkçe", "Русский"][self as usize]
    }

    pub fn from_code(s: &str) -> Option<Lang> {
        let s = s.to_ascii_lowercase();
        Lang::ALL.into_iter().find(|l| s.starts_with(l.code()))
    }

    /// The language of the desktop.
    #[cfg(windows)]
    pub fn system() -> Lang {
        crate::win::language().and_then(|v| Lang::from_code(&v)).unwrap_or(Lang::En)
    }

    /// The language of the desktop.
    #[cfg(unix)]
    pub fn system() -> Lang {
        ["LC_ALL", "LC_MESSAGES", "LANG"].iter().find_map(|k| std::env::var(k).ok().filter(|v| !v.is_empty())).and_then(|v| Lang::from_code(&v)).unwrap_or(Lang::En)
    }
}

static NOW: AtomicU8 = AtomicU8::new(Lang::En as u8);

pub fn set_lang(l: Lang) {
    NOW.store(l as u8, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    Lang::ALL[NOW.load(Ordering::Relaxed) as usize % 10]
}

const TABLES: [&str; 8] = [
    include_str!("../lang/fr.txt"),
    include_str!("../lang/es.txt"),
    include_str!("../lang/it.txt"),
    include_str!("../lang/pt.txt"),
    include_str!("../lang/nl.txt"),
    include_str!("../lang/pl.txt"),
    include_str!("../lang/tr.txt"),
    include_str!("../lang/ru.txt"),
];

type Table = HashMap<&'static str, &'static str>;

/// Each line holds the English text and the translation, separated by " = ".
fn tables() -> &'static Vec<Table> {
    static T: OnceLock<Vec<Table>> = OnceLock::new();
    T.get_or_init(|| TABLES.iter().map(|s| s.lines().filter_map(|l| l.split_once(" = ")).collect()).collect())
}

/// Picks the text for the current language.
pub fn t(de: &'static str, en: &'static str) -> &'static str {
    match lang() {
        Lang::De => de,
        Lang::En => en,
        l => tables()[l as usize - 2].get(en).copied().unwrap_or(en),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// All English texts in the source code.
    fn keys() -> Vec<String> {
        let mut out = Vec::new();
        let root = concat!(env!("CARGO_MANIFEST_DIR"), "/..");
        for d in ["core/src", "gui/src"] {
            for f in std::fs::read_dir(format!("{root}/{d}")).unwrap() {
                let s = std::fs::read_to_string(f.unwrap().path()).unwrap();
                let s = s.split("#[cfg(test)]").next().unwrap();
                for (i, _) in s.match_indices("t(\"") {
                    if s[..i].ends_with(|c: char| c.is_alphanumeric() || c == '_') {
                        continue;
                    }
                    let mut p = s[i + 3..].splitn(2, "\", \"");
                    let (Some(_), Some(r)) = (p.next(), p.next()) else { continue };
                    out.push(r[..r.find("\")").unwrap()].to_owned());
                }
            }
        }
        out.sort();
        out.dedup();
        out
    }

    #[test]
    fn every_text_is_translated() {
        let k = keys();
        assert!(k.len() > 60);
        let mut missing = Vec::new();
        for (i, t) in tables().iter().enumerate() {
            for e in &k {
                match t.get(e.as_str()) {
                    None => missing.push(format!("{}: {e}", Lang::ALL[i + 2].code())),
                    Some(x) => assert_eq!(x.matches("{}").count(), e.matches("{}").count(), "{e}"),
                }
            }
        }
        assert!(missing.is_empty(), "missing:\n{}", missing.join("\n"));
    }
}
