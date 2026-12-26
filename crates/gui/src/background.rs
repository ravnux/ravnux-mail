//! Life without a window: the symbol in the panel, the door for a second
//! start of the program, and waiting until somebody wants the window back.

use eframe::egui;
use ksni::blocking::{Handle, TrayMethods};
use ksni::menu::{MenuItem, StandardItem};
use ravnux_mail_core::compose::Draft;
use ravnux_mail_core::desk::{Job, State};
use ravnux_mail_core::engine::{lock, Call, Cmd, Engine, Phase};
use ravnux_mail_core::{lang, notify, picture, t, update, Lang};
use std::collections::HashMap;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};
use zbus::blocking::Connection;
use zbus::zvariant::OwnedValue;

const NAME: &str = "io.github.ravnux.Mail";
const PLACE: &str = "/io/github/ravnux/Mail";
const DOOR: &str = "org.freedesktop.Application";

/// Rings whenever something has changed in the background.
#[derive(Default)]
pub struct Bell {
    count: Mutex<u64>,
    ring: Condvar,
    /// The window, as long as there is one.
    pub window: Mutex<Option<egui::Context>>,
}

impl Bell {
    pub fn ring(&self) {
        *lock(&self.count) += 1;
        self.ring.notify_all();
        let w = lock(&self.window).clone();
        if let Some(w) = w {
            w.request_repaint();
        }
    }

    /// Waits for the next ring after `last`, but not longer than `time`.
    fn wait(&self, last: &mut u64, time: Duration) {
        let g = lock(&self.count);
        let (g, _) = self.ring.wait_timeout_while(g, time, |n| *n == *last).unwrap_or_else(|e| e.into_inner());
        *last = *g;
    }
}

/// Asks the running program for its window, or lets a link be written.
struct Door(Arc<OnceLock<Arc<Engine>>>);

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

pub enum Start {
    /// Another one is running and has taken over.
    Handed,
    /// This is the only one. Without a desktop bus there is no connection.
    First(Option<Connection>, Arc<OnceLock<Arc<Engine>>>),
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

/// The symbol, with a dot if there is something unread.
fn icon(side: u32, dot: bool) -> Option<ksni::Icon> {
    let p = picture::decode(crate::ICON, side)?;
    let (w, h) = (p.w as f32, p.h as f32);
    let (x0, y0, r) = (w * 0.76, h * 0.76, w * 0.22);
    let mut data = Vec::with_capacity(p.rgba.len());
    for (i, c) in p.rgba.as_chunks::<4>().0.iter().enumerate() {
        let mut c = *c;
        if dot {
            let (x, y) = ((i % p.w) as f32 + 0.5, (i / p.w) as f32 + 0.5);
            let d = (x - x0).hypot(y - y0);
            // A gap around the dot keeps it apart from the picture.
            let gap = (r * 1.25 + 0.5 - d).clamp(0.0, 1.0);
            let ink = (r + 0.5 - d).clamp(0.0, 1.0);
            let a = f32::from(c[3]) * (1.0 - gap);
            let [r, g, b, _] = crate::theme::ACCENT.to_array();
            for (k, v) in [r, g, b].into_iter().enumerate() {
                c[k] = if ink > 0.0 { v } else { c[k] };
            }
            c[3] = a.max(255.0 * ink) as u8;
        }
        data.extend_from_slice(&[c[3], c[0], c[1], c[2]]);
    }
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

/// Whether the program keeps running without a window.
pub fn stays(e: &Engine) -> bool {
    let g = lock(&e.shared);
    g.phase == Phase::Ready && g.settings.background && !g.accounts.is_empty()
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

/// Letters that could not be sent.
fn failed(e: &Engine) -> Vec<String> {
    lock(&e.shared).outbox.iter().filter(|o| matches!(o.1, State::Failed(_))).map(|o| o.0.clone()).collect()
}

/// Waits without a window. Returns whether the window is wanted, otherwise
/// the program ends.
pub fn wait(engine: &Engine, bell: &Bell, bus: Option<&Connection>, told: &mut Option<String>, quiet: bool) -> bool {
    engine.forget();
    let begun = Instant::now();
    let (mut last, mut asked, mut explained) = (0, Instant::now(), quiet);
    // Those have been seen in the window already.
    let old = failed(engine);
    loop {
        if failed(engine).iter().any(|f| !old.contains(f)) {
            return true;
        }
        let (phase, set, new) = {
            let g = lock(&engine.shared);
            if g.calls.iter().any(|c| matches!(c, Call::Quit)) {
                return false;
            }
            if !g.calls.is_empty() {
                return true;
            }
            (g.phase.clone(), g.settings, if let update::State::New(v) = &g.update { Some(v.clone()) } else { None })
        };
        let mut time = Duration::from_secs(60);
        match phase {
            Phase::Ready => {
                if !stays(engine) {
                    return true;
                }
                if !set.told && !explained {
                    explained = true;
                    engine.send(Cmd::Settings(ravnux_mail_core::store::Settings { told: true, ..set }));
                    notify::say(t("RAVNUX Mail läuft weiter", "RAVNUX Mail keeps running").into(), t("So erfährst du sofort von neuen Mails. Beenden kannst du es in den Einstellungen unter „Benachrichtigungen“ oder über das Symbol in der Leiste.", "This way you hear about new mail at once. You can quit it in the settings under “Notifications” or with the symbol in the panel.").into(), None);
                }
                if new.is_some() && new != *told {
                    let v = new.clone().unwrap_or_default();
                    *told = new;
                    notify::say(t("RAVNUX Mail {} ist da", "RAVNUX Mail {} is available").replace("{}", &v), String::new(), Some(Box::new(|| {
                        ravnux_mail_core::util::open_link(update::PAGE);
                    })));
                }
            }
            Phase::Starting => {}
            // Right after the login the keyring may not be ready yet.
            Phase::Failed(_) if begun.elapsed() < Duration::from_secs(40) => {
                std::thread::sleep(Duration::from_secs(5));
                lock(&engine.shared).phase = Phase::Starting;
                engine.send(Cmd::Unlock(None));
                time = Duration::from_secs(5);
            }
            // Somebody has to type or read something.
            _ => return true,
        }
        bell.wait(&mut last, time);
        // The desktop is gone, so nobody could ever open the window again.
        if asked.elapsed() < Duration::from_secs(50) {
            continue;
        }
        asked = Instant::now();
        if bus.is_some_and(|b| b.call_method(Some("org.freedesktop.DBus"), "/org/freedesktop/DBus", Some("org.freedesktop.DBus"), "GetId", &()).is_err()) {
            return false;
        }
    }
}

/// Lets everything that is waiting reach the server before the end. Returns
/// whether that worked. Changes are kept for the next start, letters stay
/// among the drafts.
pub fn finish(engine: &Engine, bell: &Bell) -> bool {
    let old = failed(engine);
    engine.desk(Job::Flush);
    engine.flush();
    let begun = Instant::now();
    let mut last = 0;
    loop {
        {
            if failed(engine).iter().any(|f| !old.contains(f)) {
                return false;
            }
            let g = lock(&engine.shared);
            let time = begun.elapsed().as_secs();
            if g.outbox.iter().all(|o| old.contains(&o.0)) && (g.ops.is_empty() || time >= 6) || time >= 90 {
                break;
            }
        }
        bell.wait(&mut last, Duration::from_millis(500));
    }
    // Drafts that were closed a moment ago are written by now.
    engine.settle();
    true
}
