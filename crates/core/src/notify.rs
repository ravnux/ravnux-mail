//! A note on the desktop when new mail arrives.

use crate::message::Entry;
use crate::safety::Risk;
use crate::{t, util};

/// Some desktops read tags in the text, so none may come from a message.
fn plain(s: &str, n: usize) -> String {
    let s = util::cut(&util::clean(s), n);
    if cfg!(windows) {
        return s;
    }
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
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

pub type Click = Box<dyn FnOnce() + Send>;

/// Shows a note on Windows: title, text and what a click does. The symbol in
/// the taskbar takes care of it.
#[cfg(windows)]
pub static SHOW: std::sync::OnceLock<fn(String, String, Option<Click>)> = std::sync::OnceLock::new();

#[cfg(windows)]
fn send(title: &str, text: &str, click: Option<Click>) -> Result<(), ()> {
    SHOW.get().ok_or(())?(title.into(), text.into(), click);
    Ok(())
}

#[cfg(unix)]
use linux::send;

#[cfg(unix)]
mod linux {
    use super::Click;
    use crate::t;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Notes that are being watched for a click.
    static OPEN: AtomicUsize = AtomicUsize::new(0);

    type Hints<'a> = HashMap<&'a str, zbus::zvariant::Value<'a>>;

    pub fn send(title: &str, text: &str, click: Option<Click>) -> zbus::Result<()> {
        const NAME: &str = "org.freedesktop.Notifications";
        let c = zbus::blocking::Connection::session()?;
        let p = zbus::blocking::Proxy::new(&c, NAME, "/org/freedesktop/Notifications", NAME)?;
        let click = click.filter(|_| OPEN.load(Ordering::Relaxed) < 20);
        // Listens before the note is shown, so that no click gets lost.
        let signals = click.is_some().then(|| p.receive_all_signals()).transpose()?;
        let hints: Hints = HashMap::from([("desktop-entry", "ravnux-mail".into()), ("category", "email.arrived".into())]);
        let what: Vec<&str> = if click.is_some() { vec!["default", t("Öffnen", "Open")] } else { Vec::new() };
        let id: u32 = p.call("Notify", &("RAVNUX Mail", 0u32, "ravnux-mail", title, text, what, hints, 8_000i32))?;
        let (Some(signals), Some(click)) = (signals, click) else { return Ok(()) };
        OPEN.fetch_add(1, Ordering::Relaxed);
        for m in signals {
            let name = m.header().member().map(|m| m.to_string()).unwrap_or_default();
            if name == "ActionInvoked" && m.body().deserialize::<(u32, String)>().is_ok_and(|x| x.0 == id) {
                click();
                break;
            }
            if name == "NotificationClosed" && m.body().deserialize::<(u32, u32)>().is_ok_and(|x| x.0 == id) {
                break;
            }
        }
        OPEN.fetch_sub(1, Ordering::Relaxed);
        Ok(())
    }
}

/// Tells about new mail. `click` gets the message, if there is only one.
pub fn show(new: Vec<Entry>, details: bool, click: impl FnOnce(Option<Entry>) + Send + 'static) {
    std::thread::spawn(move || {
        let (title, text) = words(&new, details);
        let one = if new.len() == 1 { new.into_iter().next() } else { None };
        let _ = send(&title, &text, Some(Box::new(move || click(one))));
    });
}

/// A short note about the program itself.
pub fn say(title: String, text: String, click: Option<Click>) {
    std::thread::spawn(move || {
        let _ = send(&title, &text, click);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_leaks_and_no_tags() {
        let e = Entry { from_name: "<b>Eve</b>".into(), subject: "a & <img src=x>".into(), ..Default::default() };
        assert!(words(std::slice::from_ref(&e), false).1.is_empty());
        #[cfg(unix)]
        assert_eq!(words(std::slice::from_ref(&e), true).1, "&lt;b&gt;Eve&lt;/b&gt;: a &amp; &lt;img src=x&gt;");
        let bad = Entry { risk: Risk::Danger, ..e };
        assert!(!words(&[bad], true).1.contains("Eve"));
    }
}
