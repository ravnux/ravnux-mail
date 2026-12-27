//! RAVNUX Mail: a mail program for Linux and Windows that puts safety first.
//! Author: RAVNUX

#![cfg_attr(windows, windows_subsystem = "windows")]

mod background;
mod compose;
mod book;
mod editor;
mod files;
mod icons;
mod mailbox;
mod settings;
#[cfg(windows)]
mod setup;
mod pages;
mod pgp;
mod updates;
mod reader;
mod splash;
mod theme;
mod widgets;

use eframe::egui::{self, pos2, vec2, Align2, CornerRadius, Key as Press, RichText, Sense, TextureHandle, Ui};
use ravnux_mail_core::compose::Draft;
use ravnux_mail_core::desk::State;
use ravnux_mail_core::engine::{lock, Call, Cmd, Engine, Key, Phase, Status};
use ravnux_mail_core::message::View;
use ravnux_mail_core::safety::Risk;
use ravnux_mail_core::store::{self, Account, Folder, Index, Role, Settings};
use ravnux_mail_core::{lang, set_lang, t, update, util, Lang, VERSION};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use theme::*;
use widgets::*;

const ICON: &[u8] = include_bytes!("../../../assets/icon.png");
const WORDMARK: &[u8] = include_bytes!("../../../assets/wordmark.png");
const MEDAL: &[u8] = include_bytes!("../../../assets/medal.png");
const FLAGS: [&[u8]; 10] = [
    include_bytes!("../../../assets/flags/de.png"),
    include_bytes!("../../../assets/flags/en.png"),
    include_bytes!("../../../assets/flags/fr.png"),
    include_bytes!("../../../assets/flags/es.png"),
    include_bytes!("../../../assets/flags/it.png"),
    include_bytes!("../../../assets/flags/pt.png"),
    include_bytes!("../../../assets/flags/nl.png"),
    include_bytes!("../../../assets/flags/pl.png"),
    include_bytes!("../../../assets/flags/tr.png"),
    include_bytes!("../../../assets/flags/ru.png"),
];

#[derive(Clone, PartialEq)]
pub enum Place {
    Inbox,
    Unread,
    Suspicious,
    Starred,
    Folder(String, String),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Page {
    Mail,
    Safety,
    Account,
    Compose,
    Drafts,
    Pgp,
    Settings,
}

pub struct Pictures {
    icon: TextureHandle,
    wordmark: TextureHandle,
    medal: TextureHandle,
    pub flags: Vec<TextureHandle>,
}

/// What the window needs from the background, copied once per frame.
pub struct Snap {
    pub phase: Phase,
    pub progress: (u8, String),
    pub busy: bool,
    pub hint: Option<String>,
    pub waiting: bool,
    pub keyring: bool,
    pub accounts: Vec<Account>,
    pub settings: Settings,
    pub book: Arc<ravnux_mail_core::book::Book>,
    pub folders: HashMap<String, Vec<Folder>>,
    pub mails: HashMap<(String, String), Arc<Index>>,
    pub status: HashMap<String, Status>,
    pub setup: ravnux_mail_core::engine::Setup,
    pub open: Option<(Key, Option<Arc<View>>)>,
    pub drafts: Vec<Draft>,
    pub outbox: Vec<(String, State)>,
    pub ops: usize,
    pub unseen: HashMap<(String, String), u32>,
    pub sent: u32,
    pub looked: i64,
    pub look_next: Option<i64>,
    pub keys: Arc<ravnux_mail_core::pgp::Keys>,
    pub locked: Option<(Arc<zeroize::Zeroizing<Vec<u8>>>, bool)>,
    pub asked: std::collections::HashMap<String, bool>,
    pub tool: ravnux_mail_core::desk::Outcome,
    pub update: update::State,
}

pub struct App {
    pub engine: Arc<Engine>,
    pub page: Page,
    pub place: Place,
    search: String,
    pub pics: Pictures,
    splash: Option<splash::Splash>,
    pub form: pages::Form,
    pub letter: Option<compose::Letter>,
    pub pgp: pgp::Desk,
    /// The window with the settings for updates is open.
    pub updates: bool,
    /// Keys and switch with which the open message was read.
    read_with: Option<(bool, usize)>,
    keep: Arc<Keep>,
    sent: u32,
    pub link: Option<reader::Target>,
    pub ask_file: Option<usize>,
    /// Also list the small pictures of the text.
    pub inside: bool,
    pub viewer: Option<files::Viewer>,
    pub editor: Option<editor::Editor>,
    pub edit: book::Edit,
    pub sign_tex: HashMap<String, TextureHandle>,
    pub ask_remove: Option<String>,
    toast: Option<(String, f64)>,
    scroll_to: bool,
    /// Messages that were chosen together.
    pub marked: std::collections::BTreeSet<Key>,
    anchor: Option<Key>,
    /// The list as it was shown last, to find the next message.
    order: Vec<Key>,
    undo: Option<mailbox::Undo>,
    pub ask_erase: Option<Vec<Key>>,
    /// The open message counts as read at this time.
    read_at: Option<(Key, f64)>,
    /// Text and position of the quick search.
    palette: Option<(String, usize)>,
    pub prefs: settings::Prefs,
    /// Pictures of the open message, ready to be drawn.
    pub shown: reader::Shown,
}

/// What outlives the window.
#[derive(Default)]
struct Keep {
    /// The program is to end together with the window.
    quit: AtomicBool,
    /// Version whose notice was put aside.
    later: Mutex<Option<String>>,
}

struct Args {
    skip: bool,
    /// Start without a window.
    quiet: bool,
    link: Option<String>,
}

fn main() -> eframe::Result {
    util::harden();
    let own: Vec<String> = std::env::args().skip(1).collect();
    if own.first().is_some_and(|a| a == ravnux_mail_core::preview::FLAG) {
        std::process::exit(ravnux_mail_core::preview::child(&own[1..]));
    }
    set_lang(store::saved_lang().unwrap_or_else(Lang::system));
    #[cfg(windows)]
    if let Some(code) = {
        if let Some(l) = own.iter().position(|a| a == "--lang").and_then(|i| Lang::from_code(own.get(i + 1)?)) {
            set_lang(l);
        }
        setup::run()
    } {
        std::process::exit(code);
    }
    let Some(args) = parse_args() else { return Ok(()) };
    let (bus, cell) = match background::start(args.link.as_deref(), args.quiet) {
        background::Start::Handed => return Ok(()),
        background::Start::First(b, c) => (b, c),
    };
    let bell = Arc::new(background::Bell::default());
    let engine = Arc::new({
        let b = bell.clone();
        Engine::start(move || b.ring())
    });
    let _ = cell.set(engine.clone());
    background::panel(engine.clone(), bell.clone());
    if let Some(d) = args.link.as_deref().and_then(Draft::from_link) {
        engine.call(Call::Write(Box::new(d)));
    }
    let keep = Arc::new(Keep::default());
    let mut told = None;
    let mut show = !args.quiet || background::wait(&engine, &bell, bus.as_ref(), &mut told, true);
    let mut intro = !args.skip && !args.quiet;
    while show {
        let r = window(&engine, &bell, &keep, std::mem::take(&mut intro));
        *lock(&bell.window) = None;
        engine.forget();
        if let Err(e) = r {
            let s = format!("{} {e}", t("Das Fenster ließ sich nicht öffnen:", "The window could not be opened:"));
            eprintln!("{s}");
            #[cfg(windows)]
            ravnux_mail_core::win::complain(&format!("{s}\n\n{}", t("RAVNUX Mail braucht einen Grafiktreiber mit OpenGL 2.0 oder neuer.", "RAVNUX Mail needs a graphics driver with OpenGL 2.0 or newer.")));
            background::finish(&engine, &bell);
            return Err(e);
        }
        show = !keep.quit.load(Ordering::Relaxed) && background::stays(&engine) && background::wait(&engine, &bell, bus.as_ref(), &mut told, false);
        if !show && !background::finish(&engine, &bell) {
            // A letter did not get out. That must not happen in silence.
            lock(&engine.shared).calls.clear();
            keep.quit.store(false, Ordering::Relaxed);
            show = true;
        }
    }
    #[cfg(windows)]
    background::leave();
    Ok(())
}

/// Opens the window and returns when it is closed.
fn window(engine: &Arc<Engine>, bell: &Arc<background::Bell>, keep: &Arc<Keep>, intro: bool) -> eframe::Result {
    let mut view = egui::ViewportBuilder::default().with_app_id("ravnux-mail").with_title("RAVNUX Mail").with_inner_size(vec2(1360.0, 860.0)).with_min_inner_size(vec2(1000.0, 600.0));
    if let Ok(i) = eframe::icon_data::from_png_bytes(ICON) {
        view = view.with_icon(i);
    }
    let options = eframe::NativeOptions { viewport: view, ..Default::default() };
    draw("ravnux-mail", options, |cc| {
        *lock(&bell.window) = Some(cc.egui_ctx.clone());
        Box::new(App::new(cc, engine.clone(), keep.clone(), intro))
    })
}

/// Opens a window. Where OpenGL is missing on Windows, for example in a
/// virtual machine, it is drawn with DirectX.
fn draw<'a>(name: &str, options: eframe::NativeOptions, app: impl Fn(&eframe::CreationContext<'_>) -> Box<dyn eframe::App> + 'a) -> eframe::Result {
    #[cfg(windows)]
    {
        static DIRECTX: AtomicBool = AtomicBool::new(false);
        if !DIRECTX.load(Ordering::Relaxed) {
            let o = eframe::NativeOptions { renderer: eframe::Renderer::Glow, ..options.clone() };
            // An old OpenGL is noticed while the drawing is being prepared.
            let r = eframe::run_native(name, o, Box::new(|cc| Ok(app(cc))));
            if r.is_ok() {
                return r;
            }
            DIRECTX.store(true, Ordering::Relaxed);
        }
        eframe::run_native(name, eframe::NativeOptions { renderer: eframe::Renderer::Wgpu, ..options }, Box::new(|cc| Ok(app(cc))))
    }
    #[cfg(unix)]
    eframe::run_native(name, options, Box::new(|cc| Ok(app(cc))))
}

fn parse_args() -> Option<Args> {
    let mut a = Args { skip: false, quiet: false, link: None };
    let mut it = std::env::args().skip(1);
    while let Some(x) = it.next() {
        match x.as_str() {
            "--no-intro" => a.skip = true,
            "--background" => a.quiet = true,
            l if Draft::from_link(l).is_some() => a.link = Some(l.to_owned()),
            "--lang" => {
                if let Some(l) = it.next().and_then(|l| Lang::from_code(&l)) {
                    set_lang(l);
                }
            }
            "--version" | "-V" => {
                println!("RAVNUX Mail {VERSION}");
                return None;
            }
            _ => {
                println!("ravnux-mail [--no-intro] [--background] [--lang {}] [--version] [mailto:…]", Lang::ALL.map(Lang::code).join("|"));
                return None;
            }
        }
    }
    Some(a)
}

fn texture(ctx: &egui::Context, name: &str, png: &[u8]) -> TextureHandle {
    let img = eframe::icon_data::from_png_bytes(png).map(|i| egui::ColorImage::from_rgba_unmultiplied([i.width as usize, i.height as usize], &i.rgba)).unwrap_or_else(|_| egui::ColorImage::filled([1, 1], egui::Color32::TRANSPARENT));
    ctx.load_texture(name, img, egui::TextureOptions { mipmap_mode: Some(egui::TextureFilter::Linear), ..egui::TextureOptions::LINEAR })
}

const UV: egui::Rect = egui::Rect::from_min_max(egui::Pos2::ZERO, pos2(1.0, 1.0));

pub fn picture(ui: &mut Ui, tex: &TextureHandle, height: f32) {
    let s = tex.resolution_vec2();
    let (r, _) = ui.allocate_exact_size(vec2(height * s.x / s.y, height), Sense::hover());
    ui.painter().image(tex.id(), r, UV, egui::Color32::WHITE);
}

/// Button with a flag and the name of a language.
pub fn flag_button(ui: &mut Ui, flag: &TextureHandle, l: Lang, on: bool, size: egui::Vec2) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    resp.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, l.name()));
    if on || resp.hovered() {
        ui.painter().rect_filled(r, CornerRadius::same(10), if on { RAISED } else { EMPTY });
    }
    focus_ring(ui, &resp);
    let h = size.y - 12.0;
    let f = egui::Rect::from_min_size(pos2(r.left() + 8.0, r.top() + 6.0), vec2(h * 4.0 / 3.0, h));
    ui.painter().image(flag.id(), f, UV, egui::Color32::WHITE);
    ui.painter().text(pos2(f.right() + 10.0, r.center().y), Align2::LEFT_CENTER, l.name(), if on { bold(15.0) } else { regular(15.0) }, TEXT);
    resp
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>, engine: Arc<Engine>, keep: Arc<Keep>, intro: bool) -> Self {
        let ctx = &cc.egui_ctx;
        theme::install(ctx);
        #[cfg(windows)]
        ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(egui::SystemTheme::Dark));
        let sent = lock(&engine.shared).sent;
        App {
            page: Page::Mail,
            place: Place::Inbox,
            search: String::new(),
            pics: Pictures { icon: texture(ctx, "icon", ICON), wordmark: texture(ctx, "wordmark", WORDMARK), medal: texture(ctx, "medal", MEDAL), flags: FLAGS.iter().zip(Lang::ALL).map(|(f, l)| texture(ctx, l.code(), f)).collect() },
            splash: intro.then(|| splash::Splash::new(ctx.input(|i| i.time))),
            form: pages::Form::default(),
            letter: None,
            pgp: Default::default(),
            updates: false,
            read_with: None,
            sent,
            keep,
            link: None,
            ask_file: None,
            inside: false,
            viewer: None,
            editor: None,
            edit: Default::default(),
            sign_tex: HashMap::new(),
            ask_remove: None,
            toast: None,
            scroll_to: false,
            marked: Default::default(),
            anchor: None,
            order: Vec::new(),
            undo: None,
            ask_erase: None,
            read_at: None,
            palette: None,
            prefs: Default::default(),
            shown: Default::default(),
            engine,
        }
    }

    /// Ends the program, not only the window.
    pub fn quit(&mut self, ctx: &egui::Context) {
        self.leave_letter();
        self.keep.quit.store(true, Ordering::Relaxed);
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }

    /// Does what was asked for outside of the window.
    fn answer_calls(&mut self, ui: &Ui, s: &Snap) {
        let calls = std::mem::take(&mut lock(&self.engine.shared).calls);
        if calls.is_empty() {
            return;
        }
        let ctx = ui.ctx();
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        if !ui.input(|i| i.focused) {
            ctx.send_viewport_cmd(egui::ViewportCommand::RequestUserAttention(egui::UserAttentionType::Informational));
        }
        for c in calls {
            match c {
                Call::Mail(k) if mailbox::entry(s, &k).is_some() => {
                    self.go(Place::Inbox);
                    self.open(s, k, ui.input(|i| i.time));
                }
                Call::Write(d) => self.write_to(s, *d),
                _ => {}
            }
        }
    }

    pub fn say(&mut self, ui: &Ui, text: String) {
        self.toast = Some((text, ui.input(|i| i.time) + 5.0));
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(5));
    }

    pub fn download(&mut self, ui: &Ui) {
        if !util::open_link(update::PAGE) {
            self.say(ui, update::PAGE.into());
        }
    }

    pub fn snap(&self) -> Snap {
        let g = lock(&self.engine.shared);
        Snap { phase: g.phase.clone(), progress: g.progress.clone(), busy: g.busy, hint: g.hint.clone(), waiting: g.waiting, keyring: g.keyring, accounts: g.accounts.clone(), settings: g.settings, book: g.book.clone(), folders: g.folders.clone(), mails: g.mails.clone(), status: g.status.clone(), setup: g.setup.clone(), open: g.open.clone(), drafts: g.drafts.clone(), outbox: g.outbox.clone(), ops: g.ops.len(), unseen: g.unseen.clone(), sent: g.sent, looked: g.looked, look_next: g.look_next, keys: g.keys.clone(), locked: g.locked.clone(), asked: g.asked.clone(), tool: g.tool.clone(), update: g.update.clone() }
    }

    pub fn languages(&mut self, ui: &mut Ui, small: bool) {
        let now = lang();
        let resp = if small {
            let (r, resp) = ui.allocate_exact_size(vec2(40.0, 40.0), Sense::click());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, now.name()));
            if resp.hovered() {
                ui.painter().rect_filled(r, CornerRadius::same(10), RAISED);
            }
            focus_ring(ui, &resp);
            ui.painter().image(self.pics.flags[now as usize].id(), egui::Rect::from_center_size(r.center(), vec2(28.0, 21.0)), UV, egui::Color32::WHITE);
            resp.on_hover_text(now.name())
        } else {
            flag_button(ui, &self.pics.flags[now as usize], now, false, vec2(144.0, 40.0))
        };
        egui::Popup::menu(&resp).show(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            for l in Lang::ALL {
                if flag_button(ui, &self.pics.flags[l as usize], l, l == now, vec2(190.0, 40.0)).clicked() {
                    set_lang(l);
                    store::save_lang(l);
                    ui.close();
                }
            }
        });
    }

    /// Only shown until everything is set up and unlocked.
    fn top(&mut self, ui: &mut Ui) {
        ui.horizontal_centered(|ui| {
            picture(ui, &self.pics.icon, 40.0);
            picture(ui, &self.pics.wordmark, 32.0);
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| self.languages(ui, false));
        });
    }

    pub fn go(&mut self, p: Place) {
        self.leave_letter();
        if let Place::Folder(a, d) = &p {
            self.engine.send(Cmd::Folder(a.clone(), d.clone()));
        }
        self.marked.clear();
        self.place = p;
        self.page = Page::Mail;
    }

    fn turn(&mut self, p: Page) {
        self.leave_letter();
        self.page = p;
    }

    fn sidebar(&mut self, ui: &mut Ui, s: &Snap) {
        ui.spacing_mut().item_spacing.y = 1.0;
        let form = self.page == Page::Account || s.accounts.is_empty() && self.page == Page::Mail;
        let (page, place) = (self.page, self.place.clone());
        let on = |p: &Place| !form && page == Page::Mail && place == *p;
        let all = mailbox::select(s, &Place::Inbox, "");
        let unread = all.iter().filter(|m| !m.1.seen).count();
        let bad = all.iter().filter(|m| m.1.level() > Risk::None).count();
        let mut go = None;
        for (p, icon, name, n) in [(Place::Inbox, icons::INBOX, t("Posteingang", "Inbox"), unread), (Place::Unread, icons::UNREAD, t("Ungelesen", "Unread"), 0), (Place::Starred, icons::STAR, t("Markiert", "Starred"), 0), (Place::Suspicious, icons::WARN, t("Verdächtig", "Suspicious"), bad)] {
            if nav(ui, icon, name, n, on(&p)) {
                go = Some(p);
            }
        }
        if !s.drafts.is_empty() && nav(ui, icons::DRAFT, t("Entwürfe", "Drafts"), s.drafts.len(), self.page == Page::Drafts) {
            self.turn(Page::Drafts);
        }
        for a in &s.accounts {
            ui.add_space(16.0);
            let w = ui.available_width() - 24.0;
            let (r, resp) = ui.allocate_exact_size(vec2(w + 24.0, 26.0), Sense::hover());
            let g = line(ui, &a.label, medium(14.0), MUTED, w);
            ui.painter().galley(r.left_top() + vec2(12.0, 3.0), g, MUTED);
            resp.on_hover_text(&a.email);
            // With one account its inbox is already at the top.
            for f in s.folders.get(&a.id).into_iter().flatten().filter(|f| s.accounts.len() > 1 || f.role != Role::Inbox) {
                let p = Place::Folder(a.id.clone(), f.dir.clone());
                let at = (a.id.clone(), f.dir.clone());
                let n = match s.mails.get(&at) {
                    _ if matches!(f.role, Role::Trash | Role::Sent | Role::Drafts) => 0,
                    Some(i) => i.mails.values().filter(|e| !e.seen && !e.gone).count(),
                    None => s.unseen.get(&at).copied().unwrap_or(0) as usize,
                };
                if nav(ui, folder_icon(f.role), &folder(f), n, on(&p)) {
                    go = Some(p);
                }
            }
        }
        if let Some(p) = go {
            self.go(p);
        }
    }

    /// The small symbols below the folders.
    fn foot(&mut self, ui: &mut Ui, s: &Snap) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 1.0;
            let busy = s.status.values().any(|x| x.busy);
            let last = s.status.values().filter_map(|x| x.checked).max();
            let name = if busy { t("Rufe ab …", "Checking …").to_owned() } else { format!("{} (F5){}", t("Mails abrufen", "Check mail"), last.map(|l| format!("\n{} {}", t("Zuletzt", "Last"), util::short_date(l))).unwrap_or_default()) };
            if spin(ui, &name, busy).clicked() && !busy || !busy && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Press::F5)) {
                self.engine.send(Cmd::Sync);
            }
            if s.settings.pgp && tool(ui, icons::KEY, "OpenPGP", self.page == Page::Pgp).clicked() && self.page != Page::Pgp {
                self.turn(Page::Pgp);
            }
            if tool(ui, icons::SHIELD, t("Sicherheit", "Safety"), self.page == Page::Safety).clicked() {
                self.turn(Page::Safety);
            }
            if tool(ui, icons::GEAR, t("Einstellungen", "Settings"), self.page == Page::Settings).clicked() {
                self.turn(Page::Settings);
            }
            self.languages(ui, true);
        });
    }
}

pub fn risk_name(r: Risk) -> &'static str {
    match r {
        Risk::Danger => t("Gefahr", "Danger"),
        _ => t("Vorsicht", "Caution"),
    }
}

pub fn folder_icon(r: Role) -> icons::Icon {
    match r {
        Role::Inbox => icons::INBOX,
        Role::Drafts => icons::DRAFT,
        Role::Sent => icons::SENT,
        Role::Archive => icons::ARCHIVE,
        Role::Junk => icons::JUNK,
        Role::Trash => icons::TRASH,
        Role::Other => icons::FOLDER,
    }
}

pub fn folder(f: &Folder) -> String {
    match f.role {
        Role::Inbox => t("Posteingang", "Inbox").into(),
        Role::Drafts => t("Entwürfe", "Drafts").into(),
        Role::Sent => t("Gesendet", "Sent").into(),
        Role::Archive => t("Archiv", "Archive").into(),
        Role::Junk => t("Spam", "Spam").into(),
        Role::Trash => t("Papierkorb", "Trash").into(),
        Role::Other => f.name.clone(),
    }
}

impl eframe::App for App {
    /// Also called while the window is hidden.
    fn logic(&mut self, ctx: &egui::Context, _: &mut eframe::Frame) {
        let quit = {
            let mut g = lock(&self.engine.shared);
            let n = g.calls.len();
            g.calls.retain(|c| !matches!(c, Call::Quit));
            n != g.calls.len()
        };
        if quit {
            self.quit(ctx);
        }
    }

    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let s = self.snap();
        let frame = |c, x, y| egui::Frame::new().fill(c).inner_margin(egui::Margin::symmetric(x, y));
        if let Some(sp) = &mut self.splash {
            let mut end = false;
            egui::CentralPanel::default().frame(frame(BG, 0, 0)).show(ui, |ui| end = sp.show(ui, self.pics.medal.id(), s.progress.0, &s.progress.1));
            let failed = matches!(s.phase, Phase::Failed(_));
            if (end && s.phase != Phase::Starting) || failed {
                self.splash = None;
                ui.ctx().request_repaint();
            }
            return;
        }
        let which = self.page as u8;
        let page = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)| {
            egui::CentralPanel::default().frame(frame(BG, 0, 0)).show(ui, |ui| {
                egui::ScrollArea::vertical().id_salt(("page", which)).auto_shrink(false).show(ui, |ui| {
                    egui::Frame::new().inner_margin(egui::Margin::symmetric(40, 28)).show(ui, |ui| add(ui));
                });
            });
        };
        if s.phase != Phase::Ready {
            egui::Panel::top("top").exact_size(64.0).show_separator_line(false).frame(frame(BG, 20, 8)).show(ui, |ui| self.top(ui));
            page(ui, &mut |ui| pages::start(self, ui, &s));
            return self.over(ui, &s);
        }
        if let update::State::New(v) = &s.update {
            if lock(&self.keep.later).as_ref() != Some(v) {
                egui::Panel::top("update").frame(frame(EMPTY, 16, 2)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.set_min_height(46.0);
                        symbol(ui, icons::SAVE, 20.0, ACCENT_TEXT);
                        ui.label(RichText::new(t("RAVNUX Mail {} ist da", "RAVNUX Mail {} is available").replace("{}", v)).font(bold(15.0)));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if quiet(ui, "", t("Später", "Later")).clicked() {
                                *lock(&self.keep.later) = Some(v.clone());
                            }
                            if primary(ui, icons::OPEN, t("Herunterladen", "Download"), true).clicked() {
                                self.download(ui);
                            }
                        });
                    });
                });
            }
        }
        self.answer_calls(ui, &s);
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Press::Q)) {
            self.quit(ui.ctx());
        }
        let was = self.page;
        self.palette(ui, &s);
        egui::Panel::left("nav").exact_size(232.0).resizable(false).show_separator_line(false).frame(frame(BG, 12, 14)).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add_space(4.0);
                picture(ui, &self.pics.icon, 34.0);
                picture(ui, &self.pics.wordmark, 25.0);
            });
            ui.add_space(14.0);
            if !s.accounts.is_empty() && (wide(ui, icons::DRAFT, t("Neue Mail", "New message")).on_hover_text(t("Strg N", "Ctrl N")).clicked() || ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, Press::N))) {
                self.write(&s);
            }
            ui.add_space(8.0);
            egui::Panel::bottom("foot").exact_size(48.0).show_separator_line(false).frame(frame(BG, 0, 4)).show(ui, |ui| self.foot(ui, &s));
            egui::ScrollArea::vertical().id_salt("nav").auto_shrink(false).show(ui, |ui| self.sidebar(ui, &s));
        });
        let form = self.page == Page::Account || s.accounts.is_empty() && self.page == Page::Mail;
        match self.page {
            _ if form => page(ui, &mut |ui| pages::account(self, ui, &s)),
            Page::Compose => page(ui, &mut |ui| compose::show(self, ui, &s)),
            Page::Drafts => page(ui, &mut |ui| compose::drafts(self, ui, &s)),
            Page::Pgp => page(ui, &mut |ui| pgp::show(self, ui, &s)),
            Page::Settings => {
                egui::CentralPanel::default().frame(frame(BG, 24, 18)).show(ui, |ui| settings::show(self, ui, &s));
            }
            Page::Safety => page(ui, &mut |ui| pages::safety(self, ui, &s)),
            _ => {
                let mut mails = mailbox::select(&s, &self.place, &self.search);
                // An opened message stays in "Unread" until another place is chosen.
                if self.place == Place::Unread {
                    if let Some((k, _)) = &s.open {
                        if let Some(e) = mailbox::entry(&s, k).filter(|e| !e.gone && !mails.iter().any(|m| m.0 == *k)) {
                            mails.push((k.clone(), e));
                            mails.sort_by(|a, b| b.1.date.cmp(&a.1.date).then(b.0.cmp(&a.0)));
                        }
                    }
                }
                let items = mailbox::group(mails, s.settings.threads && self.search.trim().is_empty());
                egui::Panel::left("list").exact_size((ui.available_width() * 0.36).clamp(300.0, 440.0)).resizable(false).show_separator_line(false).frame(frame(BG, 0, 0)).show(ui, |ui| self.list(ui, &s, &items));
                egui::CentralPanel::default().frame(egui::Frame::new().fill(BG).inner_margin(egui::Margin { left: 0, right: 10, top: 10, bottom: 10 })).show(ui, |ui| {
                    egui::Frame::new().fill(PANEL).corner_radius(16).show(ui, |ui| {
                        ui.set_min_size(ui.available_size());
                        reader::bar(self, ui, &s);
                        let id = s.open.as_ref().map(|o| o.0.clone());
                        egui::ScrollArea::vertical().id_salt(id).auto_shrink(false).show(ui, |ui| {
                            egui::Frame::new().inner_margin(egui::Margin { left: 32, right: 32, top: 14, bottom: 40 }).show(ui, |ui| reader::show(self, ui, &s));
                        });
                    });
                });
                self.keys(ui, &s);
            }
        }
        let now = ui.input(|i| i.time);
        match &self.read_at {
            Some((k, at)) if s.open.as_ref().is_none_or(|o| o.0 != *k) || self.page != Page::Mail || *at <= now => {
                if *at <= now && s.open.as_ref().is_some_and(|o| o.0 == *k) {
                    self.engine.act(std::slice::from_ref(k), ravnux_mail_core::moves::What::Seen(true));
                }
                self.read_at = None;
            }
            Some((_, at)) => ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(at - now)),
            None => {}
        }
        if was == Page::Pgp && self.page != was {
            self.leave_pgp();
        }
        // New keys or the switch may open what was closed before.
        let with = (s.settings.pgp, Arc::as_ptr(&s.keys) as usize);
        if self.read_with.replace(with).is_some_and(|w| w != with) {
            if let Some((k, _)) = &s.open {
                self.engine.send(Cmd::Read(k.clone()));
            }
        }
        self.over(ui, &s);
    }

    fn clear_color(&self, _: &egui::Visuals) -> [f32; 4] {
        BG.to_normalized_gamma_f32()
    }
}

impl App {
    /// Dialogs and short messages above everything else.
    fn over(&mut self, ui: &mut Ui, s: &Snap) {
        reader::link_dialog(self, ui, s);
        compose::outbox(self, ui, s);
        if s.sent > self.sent {
            self.sent = s.sent;
            self.say(ui, t("Gesendet", "Sent").into());
        }
        if let Some(h) = s.hint.clone().filter(|_| s.phase == Phase::Ready) {
            lock(&self.engine.shared).hint = None;
            self.say(ui, h);
        }
        // What is still waiting is finished without the window.
        let now = ui.input(|i| i.time);
        if ui.input(|i| i.viewport().close_requested()) {
            self.leave_letter();
        }
        self.keep_book(ui, s, self.page != Page::Settings || ui.input(|i| i.viewport().close_requested()));
        editor::window(self, ui);
        files::viewer(self, ui);
        self.undo_bar(ui, s);
        self.erase_dialog(ui, s);
        pages::remove_dialog(self, ui, s);
        pgp::dialogs(self, ui, s);
        updates::window(self, ui, s);
        if self.toast.as_ref().is_some_and(|(_, until)| *until < now) {
            self.toast = None;
        }
        if let Some((msg, _)) = &self.toast {
            egui::Area::new(egui::Id::unique("toast")).anchor(Align2::CENTER_BOTTOM, vec2(0.0, -24.0)).show(ui.ctx(), |ui| {
                egui::Frame::new().fill(TEXT).corner_radius(12).inner_margin(egui::Margin::symmetric(18, 11)).show(ui, |ui| ui.label(RichText::new(msg).font(medium(15.0)).color(DARK)));
            });
        }
    }
}
