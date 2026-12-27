//! The world outside of the window on Linux: the symbol in the panel and the
//! door for a second start of the program, both through the desktop bus.

use super::{picture_of, stays, Bell, Cell, Start};
use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::{MenuItem, StandardItem};
use ravnux_mail_core::compose::Draft;
use ravnux_mail_core::engine::{Call, Cmd, Engine};
use ravnux_mail_core::{lang, t, Lang};
use std::collections::HashMap;
use std::sync::{Arc, OnceLock};
use std::time::Duration;
use zbus::blocking::Connection;
use zbus::zvariant::OwnedValue;

pub type Bus = Connection;

const NAME: &str = "io.github.ravnux.Mail";
const PLACE: &str = "/io/github/ravnux/Mail";
const DOOR: &str = "org.freedesktop.Application";

/// Asks the running program for its window, or lets a link be written.
struct Door(Cell);

#[zbus::interface(name = "org.freedesktop.Application")]
impl Door {
    fn activate(&self, _data: HashMap<String, OwnedValue>) {
        if let Some(e) = self.0.get() {
            e.call(Call::Show);
        }
    }

    fn open(&self, uris: Vec<String>, _data: HashMap<String, OwnedValue>) {
        if let Some(e) = self.0.get() {
            e.call(uris.iter().find_map(|u| Draft::from_link(u)).map_or(Call::Show, |d| Call::Write(Box::new(d))));
        }
    }
}

pub fn start(link: Option<&str>, quiet: bool) -> Start {
    let cell = Arc::new(OnceLock::new());
    let Ok(c) = Connection::session() else { return Start::First(None, cell) };
    if c.object_server().at(PLACE, Door(cell.clone())).is_err() {
        return Start::First(None, cell);
    }
    if c.request_name_with_flags(NAME, zbus::fdo::RequestNameFlags::DoNotQueue.into()).is_ok() {
        return Start::First(Some(c), cell);
    }
    if quiet {
        return Start::Handed;
    }
    let none: HashMap<&str, zbus::zvariant::Value<'_>> = HashMap::new();
    let r = match link {
        Some(l) => c.call_method(Some(NAME), PLACE, Some(DOOR), "Open", &(vec![l], none)),
        None => c.call_method(Some(NAME), PLACE, Some(DOOR), "Activate", &(none,)),
    };
    match r {
        Ok(_) => Start::Handed,
        Err(_) => Start::First(None, cell),
    }
}

struct Panel {
    engine: Arc<Engine>,
    unread: usize,
    lang: Lang,
}

fn icon(side: u32, dot: bool) -> Option<ksni::Icon> {
    let p = picture_of(side, dot)?;
    let data = p.rgba.as_chunks::<4>().0.iter().flat_map(|c| [c[3], c[0], c[1], c[2]]).collect();
    Some(ksni::Icon { width: p.w as i32, height: p.h as i32, data })
}

impl Panel {
    fn item(&self, name: &str, icon: &str, act: impl Fn(&Engine) + Send + 'static) -> MenuItem<Panel> {
        StandardItem { label: name.into(), icon_name: icon.into(), activate: Box::new(move |p: &mut Panel| act(&p.engine)), ..Default::default() }.into()
    }
}

impl ksni::Tray for Panel {
    fn id(&self) -> String {
        "ravnux-mail".into()
    }

    fn category(&self) -> ksni::Category {
        ksni::Category::Communications
    }

    fn title(&self) -> String {
        "RAVNUX Mail".into()
    }

    fn icon_pixmap(&self) -> Vec<ksni::Icon> {
        [24, 48, 96].into_iter().filter_map(|s| icon(s, self.unread > 0)).collect()
    }

    fn tool_tip(&self) -> ksni::ToolTip {
        ksni::ToolTip { title: "RAVNUX Mail".into(), description: if self.unread > 0 { t("{} ungelesen", "{} unread").replace("{}", &self.unread.to_string()) } else { t("Nichts Ungelesenes", "Nothing unread").into() }, ..Default::default() }
    }

    fn activate(&mut self, _: i32, _: i32) {
        self.engine.call(Call::Show);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            self.item(t("Öffnen", "Open"), "ravnux-mail", |e| e.call(Call::Show)),
            self.item(t("Neue Mail", "New message"), "mail-message-new", |e| e.call(Call::Write(Box::default()))),
            self.item(t("Mails abrufen", "Check mail"), "mail-receive", |e| e.send(Cmd::Sync)),
            MenuItem::Separator,
            self.item(t("Beenden", "Quit"), "application-exit", |e| e.call(Call::Quit)),
        ]
    }

    /// The panel may start later than this program, or start again.
    fn watcher_offline(&self, _: ksni::OfflineReason) -> bool {
        true
    }
}

/// Keeps the symbol in the panel up to date.
pub fn panel(engine: Arc<Engine>, bell: Arc<Bell>) {
    std::thread::spawn(move || {
        let (mut last, mut now) = (0, None::<Handle<Panel>>);
        loop {
            bell.wait(&mut last, Duration::from_secs(3600));
            if !stays(&engine) {
                if let Some(h) = now.take() {
                    h.shutdown().wait();
                }
            } else {
                let (unread, lang) = (engine.unread(), lang());
                match &now {
                    Some(h) if !h.is_closed() => {
                        h.update(|p| (p.unread, p.lang) != (unread, lang)).filter(|x| *x).map(|_| h.update(|p| (p.unread, p.lang) = (unread, lang)));
                    }
                    _ => now = Panel { engine: engine.clone(), unread, lang }.assume_sni_available(true).spawn().ok(),
                }
            }
            // Many things ring at once while mail is being fetched.
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

/// Whether the desktop is still there.
pub fn alive(bus: &Bus) -> bool {
    bus.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetId", &()).is_ok()
}
