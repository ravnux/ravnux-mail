//! Asks once in a while whether there is a new version.
//!
//! Only the number is taken from the answer. The page to open is fixed here,
//! so a false answer can never lead anywhere else.

use crate::{net, t, util, web, Res, VERSION};

const HOST: &str = "api.github.com";
const PATH: &str = "/repos/ravnux/ravnux-mail/releases/latest";
pub const PAGE: &str = "https://github.com/ravnux/ravnux-mail/releases/latest";

#[derive(Clone, Debug, PartialEq, Default)]
pub enum State {
    #[default]
    Unknown,
    Busy,
    /// Nothing newer. Time of the check.
    Current(i64),
    New(String),
    Failed(String),
}

pub fn check() -> State {
    match ask() {
        Ok(Some(v)) if newer(&v, VERSION) => State::New(v),
        Ok(_) => State::Current(util::now()),
        Err(e) => State::Failed(e),
    }
}

fn ask() -> Res<Option<String>> {
    let (code, body) = web::get(HOST, PATH, 1_000_000)?;
    answer(code, &body)
}

fn answer(code: u16, body: &[u8]) -> Res<Option<String>> {
    match code {
        200 => {}
        // No version has been published yet.
        404 => return Ok(None),
        403 | 429 => return Err(t("Zu viele Anfragen, später wieder.", "Too many requests, try later.").into()),
        _ => return Err(net::unclear()),
    }
    let v: serde_json::Value = serde_json::from_slice(body).map_err(|_| net::unclear())?;
    let tag = v["tag_name"].as_str().unwrap_or_default().trim_start_matches(['v', 'V']);
    parts(tag).map(|_| Some(tag.to_owned())).ok_or_else(net::unclear)
}

fn parts(v: &str) -> Option<Vec<u32>> {
    (v.len() < 20).then(|| v.split('.').map(|p| p.parse().ok()).collect::<Option<Vec<u32>>>())?
}

fn newer(a: &str, b: &str) -> bool {
    matches!((parts(a), parts(b)), (Some(a), Some(b)) if a > b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions() {
        assert!(newer("0.10.0", "0.9.9") && newer("1.0", "0.9.9") && !newer("0.3.0", "0.3.0") && !newer("0.2.9", "0.3.0") && !newer("evil", "0.3.0"));
    }

    #[test]
    fn answers() {
        assert_eq!(answer(200, b"{\"tag_name\":\"v0.4.0\"}"), Ok(Some("0.4.0".into())));
        assert_eq!(answer(404, b"{}"), Ok(None));
        assert!(answer(200, b"").is_err() && answer(200, b"{\"tag_name\":\"<b>9\"}").is_err() && answer(500, b"").is_err());
    }
}
