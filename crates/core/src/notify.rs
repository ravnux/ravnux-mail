//! A note on the desktop when new mail arrives.

use crate::message::Entry;
use crate::safety::Risk;
use crate::{t, util};
use std::collections::HashMap;

/// Some desktops read tags in the text, so none may come from a message.
fn plain(s: &str, n: usize) -> String {
    util::cut(&util::clean(s), n).replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

/// Title and text. Without `details` the note names neither sender nor
/// subject, because others may look at the screen.
fn words(new: &[Entry], details: bool) -> (String, String) {
    let title = if new.len() == 1 { t("Neue Mail", "New message").to_owned() } else { t("{} neue Mails", "{} new messages").replace("{}", &new.len().to_string()) };
    if !details {
        return (title, String::new());
    }
    let l: Vec<String> = new.iter().take(3).map(|e| if e.level() > Risk::None { t("Verdächtige Mail", "Suspicious message").to_owned() } else { format!("{}: {}", plain(e.name(), 40), plain(&e.subject, 80)) }).collect();
    (title, l.join("\n"))
}

pub fn show(new: Vec<Entry>, details: bool) {
    std::thread::spawn(move || {
        let (title, text) = words(&new, details);
        let Ok(c) = zbus::blocking::Connection::session() else { return };
        let hints: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::from([("desktop-entry", "ravnux-mail".into()), ("category", "email.arrived".into())]);
        let none: Vec<&str> = Vec::new();
        let _ = c.call_method(Some("org.freedesktop.Notifications"), "/org/freedesktop/Notifications", Some("org.freedesktop.Notifications"), "Notify", &("RAVNUX Mail", 0u32, "ravnux-mail", title.as_str(), text.as_str(), none, hints, 8_000i32));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_leaks_and_no_tags() {
        let e = Entry { from_name: "<b>Eve</b>".into(), subject: "a & <img src=x>".into(), ..Default::default() };
        assert!(words(std::slice::from_ref(&e), false).1.is_empty());
        assert_eq!(words(std::slice::from_ref(&e), true).1, "&lt;b&gt;Eve&lt;/b&gt;: a &amp; &lt;img src=x&gt;");
        let bad = Entry { risk: Risk::Danger, ..e };
        assert!(!words(&[bad], true).1.contains("Eve"));
    }
}
