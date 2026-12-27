//! Installs and removes the program on Windows, in the design of the program.
//!
//! The setup file is the program itself under another name. Everything goes
//! into folders of the user, so no administrator is needed.

use crate::icons;
use crate::splash::medal;
use crate::theme::*;
use crate::widgets::*;
use crate::{flag_button, picture, texture, FLAGS, ICON, MEDAL, WORDMARK};
use eframe::egui::{self, pos2, vec2, Align2, Rect, RichText, TextureHandle, Ui};
use ravnux_mail_core::win::{self, folder, reg_delete, reg_delete_tree, reg_number, reg_read, reg_text, Dir};
use ravnux_mail_core::{lang, set_lang, store, t, util, Lang, Res, VERSION};
use std::f32::consts::{PI, TAU};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Duration;

const EXE: &str = "ravnux-mail.exe";
const REMOVE: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\RAVNUX Mail";
const CLIENT: &str = "Software\\Clients\\Mail\\RAVNUX Mail";
const MAILTO: &str = "Software\\Classes\\RAVNUXMail.mailto";
const COPY: &str = "remove-ravnux-mail.exe";
const APPS: &str = "Software\\RegisteredApplications";
const TEXTS: [(&str, &str); 6] = [
    ("README.txt", include_str!("../../../packaging/README-windows.txt")),
    ("licenses\\Barlow-LICENSE.txt", include_str!("../../../assets/Barlow-LICENSE.txt")),
    ("licenses\\CinzelDecorative-LICENSE.txt", include_str!("../../../assets/CinzelDecorative-LICENSE.txt")),
    ("licenses\\NotoColorEmoji-LICENSE.txt", include_str!("../../../assets/NotoColorEmoji-LICENSE.txt")),
    ("licenses\\rust-packages-LICENSE.txt", include_str!("../../../assets/rust-packages-LICENSE.txt")),
    ("licenses\\providers.txt", include_str!("../../core/providers.txt")),
];

#[derive(Clone, Copy, PartialEq)]
enum What {
    Install,
    Remove,
}

#[derive(Clone)]
struct Plan {
    what: What,
    dir: PathBuf,
    desktop: bool,
    login: bool,
    /// Also remove messages, accounts and passwords.
    data: bool,
}

enum Step {
    Now(u8, String),
    Done(Res<()>),
}

/// Whether this start is about installing or removing. Returns the exit code
/// when everything is done.
pub fn run() -> Option<i32> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |a: &str| args.iter().any(|x| x == a);
    let me = std::env::current_exe().ok()?;
    let name = me.file_stem()?.to_string_lossy().to_lowercase();
    let what = if has("--uninstall") {
        What::Remove
    } else if name.contains("setup") || has("--install") {
        What::Install
    } else {
        return None;
    };
    let old = installed();
    let silent = has("--silent") || has("/S");
    if what == What::Remove {
        let Some(dir) = &old else {
            if !silent {
                win::complain(t("RAVNUX Mail ist nicht installiert.", "RAVNUX Mail is not installed."));
            }
            return Some(1);
        };
        // A running program cannot remove its own file, so a copy does it.
        if me.starts_with(dir) {
            return Some(i32::from(move_out(&me, silent).is_err()));
        }
    }
    let fresh = old.is_none();
    let dir = old.or_else(|| Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Programs\\RAVNUX Mail")))?;
    let desktop = fresh || desktop_link().is_some_and(|p| p.exists());
    let plan = Plan { what, dir, desktop, login: if fresh { false } else { store::at_login() }, data: false };
    if silent {
        let (tx, _rx) = channel();
        return Some(i32::from(work(&plan, &tx).is_err()));
    }
    let mut view = egui::ViewportBuilder::default().with_title("RAVNUX Mail").with_inner_size(vec2(940.0, 620.0)).with_resizable(false).with_maximize_button(false);
    if let Ok(i) = eframe::icon_data::from_png_bytes(ICON) {
        view = view.with_icon(i);
    }
    let r = crate::draw("RAVNUX Mail Setup", eframe::NativeOptions { viewport: view, centered: true, ..Default::default() }, |cc| Box::new(Window::new(cc, plan.clone(), fresh)));
    if let Err(e) = r {
        win::complain(&format!("{} {e}", t("Das Fenster ließ sich nicht öffnen:", "The window could not be opened:")));
        return Some(1);
    }
    Some(0)
}

/// The folder of an installed version.
fn installed() -> Option<PathBuf> {
    reg_read(REMOVE, "InstallLocation").map(PathBuf::from).filter(|p| p.is_absolute() && p.join(EXE).is_file())
}

/// Removes copies that earlier removals had to leave behind. The one that is
/// running right now stays, Windows does not let it go.
fn sweep() {
    for d in std::fs::read_dir(std::env::temp_dir()).into_iter().flatten().flatten() {
        if d.file_name().to_string_lossy().starts_with("RAVNUX-Mail-") && d.file_type().is_ok_and(|t| t.is_dir()) {
            let _ = std::fs::remove_file(d.path().join(COPY));
            let _ = std::fs::remove_dir(d.path());
        }
    }
}

fn move_out(me: &Path, silent: bool) -> std::io::Result<()> {
    let dir = std::env::temp_dir().join(format!("RAVNUX-Mail-{}", store::new_id()));
    std::fs::create_dir(&dir)?;
    let to = dir.join(COPY);
    std::fs::write(&to, std::fs::read(me)?)?;
    let mut c = std::process::Command::new(&to);
    c.arg("--uninstall").args(["--lang", lang().code()]).current_dir(&dir);
    if silent {
        c.arg("--silent");
    }
    c.spawn().map(|_| ())
}

fn menu_link() -> Option<PathBuf> {
    folder(Dir::Programs).map(|p| p.join("RAVNUX Mail.lnk"))
}

fn desktop_link() -> Option<PathBuf> {
    folder(Dir::Desktop).map(|p| p.join("RAVNUX Mail.lnk"))
}

fn work(p: &Plan, tx: &Sender<Step>) -> Res<()> {
    let say = |n: u8, s: &str| {
        let _ = tx.send(Step::Now(n, s.to_owned()));
    };
    let io = |e: std::io::Error| format!("{} {e}", t("Speichern fehlgeschlagen:", "Could not save:"));
    say(5, t("Beende das laufende Programm", "Closing the running program"));
    if !crate::background::ask_to_quit() {
        return Err(t("RAVNUX Mail läuft noch. Bitte beende es und versuche es noch einmal.", "RAVNUX Mail is still running. Please quit it and try again.").into());
    }
    sweep();
    let exe = p.dir.join(EXE);
    if p.what == What::Remove {
        return remove(p, &exe, &say);
    }
    say(20, t("Kopiere das Programm", "Copying the program"));
    let me = std::env::current_exe().and_then(std::fs::read).map_err(io)?;
    std::fs::create_dir_all(p.dir.join("licenses")).map_err(io)?;
    let new = p.dir.join("ravnux-mail.new");
    // Written anew and not copied, so that the mark for downloads stays on
    // the setup file that was just confirmed.
    std::fs::write(&new, &me).map_err(io)?;
    let mut tries = 0;
    while let Err(e) = std::fs::rename(&new, &exe) {
        tries += 1;
        if tries > 40 {
            let _ = std::fs::remove_file(&new);
            return Err(io(e));
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    for (n, s) in TEXTS {
        std::fs::write(p.dir.join(n), s.replace('\n', "\r\n")).map_err(io)?;
    }
    say(60, t("Lege die Symbole an", "Creating the symbols"));
    let link = |to: Option<PathBuf>| to.map_or(Ok(()), |to| shortcut(&to, &exe).map_err(|e| e.message()));
    link(menu_link())?;
    if p.desktop {
        link(desktop_link())?;
    } else if let Some(d) = desktop_link() {
        let _ = std::fs::remove_file(d);
    }
    say(80, t("Melde das Programm bei Windows an", "Registering the program with Windows"));
    register(&p.dir, &exe, me.len() + TEXTS.iter().map(|x| x.1.len()).sum::<usize>())?;
    if p.login {
        store::start_at_login(&exe)?;
    } else {
        store::set_at_login(false)?;
    }
    store::save_lang(lang());
    win::settings_changed();
    say(100, t("Fertig", "Done"));
    Ok(())
}

fn register(dir: &Path, exe: &Path, size: usize) -> Res<()> {
    let e = exe.display().to_string();
    for (n, v) in [
        ("DisplayName", "RAVNUX Mail".to_owned()),
        ("DisplayVersion", VERSION.to_owned()),
        ("Publisher", "RAVNUX".to_owned()),
        ("DisplayIcon", format!("{e},0")),
        ("InstallLocation", dir.display().to_string()),
        ("UninstallString", format!("\"{e}\" --uninstall")),
        ("QuietUninstallString", format!("\"{e}\" --uninstall --silent")),
        ("URLInfoAbout", "https://github.com/ravnux/ravnux-mail".to_owned()),
    ] {
        reg_text(REMOVE, n, &v)?;
    }
    reg_number(REMOVE, "EstimatedSize", (size / 1024) as u32)?;
    reg_number(REMOVE, "NoModify", 1)?;
    reg_number(REMOVE, "NoRepair", 1)?;
    // Makes it a choice for mail in the settings of Windows. Which program is
    // used stays the decision of the user.
    reg_text(MAILTO, "", "URL:mailto")?;
    reg_text(MAILTO, "URL Protocol", "")?;
    reg_text(&format!("{MAILTO}\\DefaultIcon"), "", &format!("{e},0"))?;
    reg_text(&format!("{MAILTO}\\shell\\open\\command"), "", &format!("\"{e}\" \"%1\""))?;
    let c = format!("{CLIENT}\\Capabilities");
    reg_text(CLIENT, "", "RAVNUX Mail")?;
    reg_text(&c, "ApplicationName", "RAVNUX Mail")?;
    reg_text(&c, "ApplicationIcon", &format!("{e},0"))?;
    reg_text(&c, "ApplicationDescription", t("Das Mailprogramm, bei dem Sicherheit zuerst kommt", "The mail program that puts safety first"))?;
    reg_text(&format!("{c}\\URLAssociations"), "mailto", "RAVNUXMail.mailto")?;
    reg_text(APPS, "RAVNUX Mail", &c)
}

/// Removes only what the installation has created, by name. A folder that
/// holds anything else stays.
fn remove(p: &Plan, exe: &Path, say: &dyn Fn(u8, &str)) -> Res<()> {
    say(25, t("Entferne das Programm", "Removing the program"));
    let mut tries = 0;
    while let Err(e) = std::fs::remove_file(exe) {
        tries += 1;
        if e.kind() == std::io::ErrorKind::NotFound {
            break;
        }
        if tries > 40 {
            return Err(e.to_string());
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    for (n, _) in TEXTS {
        let _ = std::fs::remove_file(p.dir.join(n));
    }
    let _ = std::fs::remove_dir(p.dir.join("licenses"));
    let _ = std::fs::remove_dir(&p.dir);
    for l in [menu_link(), desktop_link()].into_iter().flatten() {
        let _ = std::fs::remove_file(l);
    }
    say(60, t("Melde das Programm bei Windows ab", "Removing the program from Windows"));
    let _ = store::set_at_login(false);
    reg_delete_tree(REMOVE);
    reg_delete_tree(CLIENT);
    reg_delete_tree(MAILTO);
    reg_delete(APPS, "RAVNUX Mail");
    win::remove_cage();
    if p.data {
        say(85, t("Lösche Mails und Konten von diesem Computer", "Deleting messages and accounts from this computer"));
        // The key goes first: without it nobody can read what is left.
        win::secret_clear();
        match std::fs::remove_dir_all(store::base()) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.to_string()),
            _ => {}
        }
    }
    win::settings_changed();
    say(100, t("Fertig", "Done"));
    Ok(())
}

fn shortcut(to: &Path, exe: &Path) -> windows::core::Result<()> {
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::*;
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    // SAFETY: called in a thread that uses COM only here.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let r = (|| {
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            l.SetPath(&HSTRING::from(exe))?;
            l.SetIconLocation(&HSTRING::from(exe), 0)?;
            if let Some(d) = exe.parent() {
                l.SetWorkingDirectory(&HSTRING::from(d))?;
            }
            l.SetDescription(&HSTRING::from("RAVNUX Mail"))?;
            win::name_link(&l)?;
            l.cast::<IPersistFile>()?.Save(&HSTRING::from(to), true)
        })();
        CoUninitialize();
        r
    }
}

enum Page {
    Ask,
    Work(Receiver<Step>),
    Done(Res<()>),
}

struct Window {
    plan: Plan,
    /// Nothing was installed before.
    fresh: bool,
    page: Page,
    began: f64,
    /// Aim and what is shown, in percent.
    aim: f32,
    shown: f32,
    /// What is being done, with the percentage at which it is over.
    steps: Vec<(f32, String)>,
    medal: TextureHandle,
    wordmark: TextureHandle,
    flags: Vec<TextureHandle>,
    pick: Option<Receiver<PathBuf>>,
}

impl Window {
    fn new(cc: &eframe::CreationContext<'_>, plan: Plan, fresh: bool) -> Window {
        let ctx = &cc.egui_ctx;
        install(ctx);
        ctx.send_viewport_cmd(egui::ViewportCommand::SetTheme(egui::SystemTheme::Dark));
        Window { plan, fresh, page: Page::Ask, began: ctx.input(|i| i.time), aim: 0.0, shown: 0.0, steps: Vec::new(), medal: texture(ctx, "medal", MEDAL), wordmark: texture(ctx, "wordmark", WORDMARK), flags: FLAGS.iter().zip(Lang::ALL).map(|(f, l)| texture(ctx, l.code(), f)).collect(), pick: None }
    }

    fn go(&mut self, ctx: &egui::Context) {
        let (tx, rx) = channel();
        let (p, c) = (self.plan.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = work(&p, &tx);
            let _ = tx.send(Step::Done(r));
            c.request_repaint();
        });
        (self.aim, self.shown) = (0.0, 0.0);
        self.steps.clear();
        self.page = Page::Work(rx);
    }

    fn poll(&mut self, dt: f32) {
        if let Some(p) = self.pick.as_ref().and_then(|r| r.try_recv().ok()) {
            // Into a folder of its own, never between other files.
            self.plan.dir = if p.file_name().is_some_and(|n| n.eq_ignore_ascii_case("RAVNUX Mail")) { p } else { p.join("RAVNUX Mail") };
            self.pick = None;
        }
        let Page::Work(rx) = &self.page else { return };
        let mut done = None;
        while let Ok(s) = rx.try_recv() {
            match s {
                Step::Now(n, s) => {
                    self.aim = n.into();
                    self.steps.push((self.aim, s));
                }
                Step::Done(r) => done = Some(r),
            }
        }
        // Never faster than an eye can follow.
        self.shown = (self.shown + dt * 45.0).min(self.aim);
        match done {
            Some(Err(e)) => self.page = Page::Done(Err(e)),
            Some(Ok(())) => {
                self.aim = 100.0;
            }
            None if self.aim >= 100.0 && self.shown >= 100.0 => self.page = Page::Done(Ok(())),
            None => {}
        }
    }

    fn ask(&mut self, ui: &mut Ui) {
        let remove = self.plan.what == What::Remove;
        let name = if remove { t("RAVNUX Mail entfernen", "Remove RAVNUX Mail") } else if self.fresh { t("RAVNUX Mail installieren", "Install RAVNUX Mail") } else { t("RAVNUX Mail aktualisieren", "Update RAVNUX Mail") };
        title(ui, name, &format!("{} {VERSION}", t("Version", "Version")));
        if remove {
            ui.add_space(14.0);
            option(ui, t("Auch meine Mails und Konten löschen", "Also delete my messages and accounts"), t("Nur von diesem Computer. Bei deinem Anbieter bleiben sie erhalten.", "Only from this computer. They stay at your provider."), &mut self.plan.data);
            if self.plan.data {
                ui.add_space(8.0);
                ui.label(RichText::new(t("Entwürfe, Signaturen und OpenPGP-Schlüssel gehen dabei für immer verloren.", "Drafts, signatures and OpenPGP keys are lost forever.")).color(ACCENT_TEXT));
            }
            return;
        }
        let w = (ui.available_width() - 8.0) / 2.0;
        for pair in Lang::ALL.chunks(2) {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for l in pair {
                    if flag_button(ui, &self.flags[*l as usize], *l, *l == lang(), vec2(w, 42.0)).clicked() {
                        set_lang(*l);
                    }
                }
            });
        }
        ui.add_space(12.0);
        option(ui, t("Symbol auf dem Desktop", "Symbol on the desktop"), "", &mut self.plan.desktop);
        option(ui, t("Mit dem Computer starten", "Start with the computer"), t("Startet nach der Anmeldung leise im Hintergrund", "Starts quietly in the background after you sign in"), &mut self.plan.login);
        ui.add_space(8.0);
        ui.horizontal(|ui| {
            let g = line(ui, &self.plan.dir.display().to_string(), regular(14.0), MUTED, ui.available_width() - 130.0);
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width() - 130.0, 36.0), egui::Sense::hover());
            ui.painter().galley(pos2(r.left(), r.center().y - g.size().y / 2.0), g, MUTED);
            // An update stays where it is.
            if self.fresh && self.pick.is_none() && quiet(ui, icons::FOLDER, t("Ändern", "Change")).clicked() {
                let (tx, rx) = channel();
                let c = ui.ctx().clone();
                std::thread::spawn(move || {
                    if let Some(p) = rfd::FileDialog::new().pick_folder() {
                        let _ = tx.send(p);
                    }
                    c.request_repaint();
                });
                self.pick = Some(rx);
            }
            if self.pick.as_ref().is_some_and(|r| matches!(r.try_recv(), Err(std::sync::mpsc::TryRecvError::Disconnected))) {
                self.pick = None;
            }
        });
    }
}

fn option(ui: &mut Ui, name: &str, text: &str, on: &mut bool) {
    ui.horizontal(|ui| {
        ui.set_min_height(if text.is_empty() { 40.0 } else { 52.0 });
        ui.vertical(|ui| {
            ui.set_width(ui.available_width() - 70.0);
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add_space(if text.is_empty() { 9.0 } else { 6.0 });
            ui.label(RichText::new(name).font(bold(16.0)).color(TEXT));
            if !text.is_empty() {
                ui.label(RichText::new(text).font(regular(14.0)).color(MUTED));
            }
        });
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| switch(ui, name, on));
    });
    rule(ui);
}

impl eframe::App for Window {
    fn ui(&mut self, ui: &mut Ui, _: &mut eframe::Frame) {
        let (now, dt) = ui.input(|i| (i.time, i.stable_dt.min(0.1)));
        self.poll(dt);
        let all = ui.max_rect();
        ui.painter().rect_filled(all, 0.0, BG);
        // The turning medal on the left, as at the start of the program.
        let left = Rect::from_min_max(all.min, pos2(all.left() + 350.0, all.bottom()));
        ui.painter().rect_filled(left, 0.0, PANEL);
        let age = (now - self.began) as f32;
        medal(ui, self.medal.id(), pos2(left.center().x, left.top() + 235.0), 122.0, age / 6.0 * TAU + PI * 1.75);
        ui.scope_builder(egui::UiBuilder::new().max_rect(Rect::from_min_size(pos2(left.left() + 80.0, left.top() + 412.0), vec2(200.0, 50.0))), |ui| picture(ui, &self.wordmark, 42.0));
        ui.painter().text(pos2(left.center().x, left.top() + 482.0), Align2::CENTER_CENTER, t("Sicherheit zuerst", "Safety first"), regular(16.0), MUTED);
        ui.ctx().request_repaint();

        let right = Rect::from_min_max(pos2(left.right() + 36.0, all.top() + 26.0), pos2(all.right() - 36.0, all.bottom() - 26.0));
        let foot = Rect::from_min_max(pos2(right.left(), right.bottom() - 48.0), right.max);
        let body = Rect::from_min_max(right.min, pos2(right.right(), foot.top() - 8.0));
        ui.scope_builder(egui::UiBuilder::new().max_rect(body), |ui| match &self.page {
            Page::Ask => self.ask(ui),
            Page::Work(_) => {
                ui.add_space(150.0);
                title(ui, if self.plan.what == What::Remove { t("Wird entfernt …", "Removing …") } else { t("Wird installiert …", "Installing …") }, "");
                ui.add_space(18.0);
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 12.0), egui::Sense::hover());
                ui.painter().rect_filled(r, 0.0, LINE);
                let mut f = r;
                f.set_width(r.width() * self.shown / 100.0);
                if f.width() > 6.0 {
                    ui.painter().add(egui::Shape::convex_polygon(vec![f.left_top(), pos2(f.right() - 6.0, f.top()), f.right_bottom(), f.left_bottom()], ACCENT, egui::Stroke::NONE));
                }
                let step = self.steps.iter().find(|s| s.0 >= self.shown).or(self.steps.last()).map_or("", |s| &s.1);
                let pct = format!("{} %", self.shown.round() as u32);
                ui.painter().text(r.left_bottom() + vec2(0.0, 12.0), Align2::LEFT_TOP, step, regular(15.0), MUTED);
                ui.painter().text(r.right_bottom() + vec2(0.0, 8.0), Align2::RIGHT_TOP, &pct, medium(20.0), TEXT);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ProgressIndicator, true, format!("{pct} {step}")));
            }
            Page::Done(r) => {
                ui.add_space(150.0);
                match r {
                    Ok(()) if self.plan.what == What::Remove => title(ui, t("RAVNUX Mail ist entfernt", "RAVNUX Mail is removed"), if self.plan.data { t("Auch deine Mails und Konten sind von diesem Computer gelöscht.", "Your messages and accounts are deleted from this computer as well.") } else { t("Deine Mails und Konten liegen weiter verschlüsselt auf diesem Computer.", "Your messages and accounts are still on this computer, encrypted.") }),
                    Ok(()) => title(ui, t("RAVNUX Mail ist bereit", "RAVNUX Mail is ready"), t("Du findest es im Startmenü.", "You find it in the start menu.")),
                    Err(e) => title(ui, t("Das hat nicht geklappt", "That did not work"), e),
                }
            }
        });
        let mut act = 0;
        ui.scope_builder(egui::UiBuilder::new().max_rect(foot).layout(egui::Layout::right_to_left(egui::Align::Center)), |ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            match &self.page {
                Page::Ask => {
                    let (i, s) = match self.plan.what {
                        What::Remove => (icons::TRASH, t("Entfernen", "Remove")),
                        What::Install if self.fresh => (icons::SAVE, t("Installieren", "Install")),
                        What::Install => (icons::REFRESH, t("Aktualisieren", "Update")),
                    };
                    act = if primary(ui, i, s, true).clicked() { 1 } else { act };
                    act = if quiet(ui, icons::CLOSE, t("Abbrechen", "Cancel")).clicked() { 2 } else { act };
                }
                Page::Work(_) => {}
                Page::Done(r) => {
                    if r.is_ok() && self.plan.what == What::Install {
                        act = if primary(ui, icons::NEXT, t("Jetzt starten", "Start now"), true).clicked() { 3 } else { act };
                    }
                    act = if quiet(ui, icons::CLOSE, t("Schließen", "Close")).clicked() { 2 } else { act };
                }
            }
        });
        // Half an installation would be worse than waiting a moment.
        if matches!(self.page, Page::Work(_)) && ui.input(|i| i.viewport().close_requested()) {
            ui.ctx().send_viewport_cmd(egui::ViewportCommand::CancelClose);
        }
        match act {
            1 => self.go(ui.ctx()),
            2 => ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close),
            3 => {
                let _ = std::process::Command::new(self.plan.dir.join(EXE)).args(["--lang", lang().code()]).current_dir(util::home()).spawn();
                ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
            }
            _ => {}
        }
    }
}
