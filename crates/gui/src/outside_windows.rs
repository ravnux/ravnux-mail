//! The world outside of the window on Windows: the symbol in the taskbar,
//! notes about new mail and the door for a second start of the program. All
//! of it belongs to one hidden window with its own thread.

use super::{picture_of, stays, Bell, Cell, Start};
use ravnux_mail_core::compose::Draft;
use ravnux_mail_core::engine::{lock, Call, Cmd, Engine, Phase};
use ravnux_mail_core::notify::{self, Click};
use ravnux_mail_core::win::wide;
use ravnux_mail_core::{lang, t, Lang};
use std::ffi::c_void;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::{CreateMutexW, OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

/// The desktop itself never goes away here.
pub enum Bus {}

pub fn alive(b: &Bus) -> bool {
    match *b {}
}

const ONCE: PCWSTR = w!("Local\\RAVNUX-Mail");
const CLASS: PCWSTR = w!("RAVNUX-Mail-Door");
const SHOW: usize = 0x5256_0001;
const WRITE: usize = 0x5256_0002;
const QUIT: usize = 0x5256_0003;
const SYMBOL: u32 = WM_APP + 1;
const CHANGED: u32 = WM_APP + 2;
/// Like `NIN_SELECT`, but with the keyboard.
const KEYSELECT: u32 = NIN_SELECT | 1;

/// What the symbol shows, or nothing if there is none.
type Look = Option<(usize, Lang)>;
type Note = (String, String, Option<Click>);

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static LOOK: Mutex<Look> = Mutex::new(None);
static NOTES: Mutex<Vec<Note>> = Mutex::new(Vec::new());
static CELL: OnceLock<Cell> = OnceLock::new();

fn engine() -> Option<&'static Arc<Engine>> {
    CELL.get()?.get()
}

fn call(c: Call) {
    if let Some(e) = engine() {
        e.call(c);
    }
}

fn door() -> Option<HWND> {
    // SAFETY: the name ends with a zero.
    unsafe { FindWindowW(CLASS, None) }.ok()
}

fn tell(to: HWND, what: usize, text: &str) -> bool {
    let d = COPYDATASTRUCT { dwData: what, cbData: text.len() as u32, lpData: text.as_ptr() as *mut c_void };
    let mut r = 0;
    // SAFETY: the text lives until the other side has read it.
    unsafe {
        // Lets the other one come to the front.
        let mut pid = 0;
        GetWindowThreadProcessId(to, Some(&mut pid));
        let _ = AllowSetForegroundWindow(pid);
        SendMessageTimeoutW(to, WM_COPYDATA, WPARAM(0), LPARAM(&d as *const _ as isize), SMTO_ABORTIFHUNG, 5_000, Some(&mut r)).0 != 0 && r == 1
    }
}

pub fn start(link: Option<&str>, quiet: bool) -> Start {
    // SAFETY: the name ends with a zero. The handle stays open until the end
    // of the program on purpose.
    let other = unsafe { CreateMutexW(None, false, ONCE).is_ok() && GetLastError() == ERROR_ALREADY_EXISTS };
    if other {
        if quiet {
            return Start::Handed;
        }
        // It may just be starting.
        for _ in 0..30 {
            if door().is_some_and(|d| tell(d, if link.is_some() { WRITE } else { SHOW }, link.unwrap_or_default())) {
                return Start::Handed;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    let cell = Cell::default();
    let _ = CELL.set(cell.clone());
    std::thread::spawn(life);
    Start::First(None, cell)
}

/// Asks a running program to end, before its file is replaced. Returns
/// whether none is running any more.
pub fn ask_to_quit() -> bool {
    // SAFETY: the name ends with a zero and the handle is closed.
    let runs = || unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, ONCE) }.map(|h| unsafe { CloseHandle(h) }).is_ok();
    let begun = Instant::now();
    while runs() {
        if begun.elapsed() > Duration::from_secs(25) {
            return false;
        }
        if let Some(d) = door() {
            tell(d, QUIT, "");
        }
        std::thread::sleep(Duration::from_millis(400));
    }
    true
}

/// Keeps the symbol in the taskbar up to date.
pub fn panel(engine: Arc<Engine>, bell: Arc<Bell>) {
    let _ = notify::SHOW.set(|title, text, click| {
        let mut n = lock(&NOTES);
        if n.len() < 5 {
            n.push((title, text, click));
        }
        drop(n);
        wake();
    });
    std::thread::spawn(move || {
        let mut last = 0;
        loop {
            bell.wait(&mut last, Duration::from_secs(3600));
            // Notes need the symbol, so it is there in any case.
            let here = stays(&engine) || {
                let g = lock(&engine.shared);
                g.phase == Phase::Ready && !g.accounts.is_empty()
            };
            let new = here.then(|| (engine.unread(), lang()));
            let mut l = lock(&LOOK);
            if *l != new {
                *l = new;
                drop(l);
                wake();
            }
            // Many things ring at once while mail is being fetched.
            std::thread::sleep(Duration::from_millis(500));
        }
    });
}

fn wake() {
    let w = WINDOW.load(Ordering::Acquire);
    if w != 0 {
        // SAFETY: a message to a window that is gone does nothing.
        let _ = unsafe { PostMessageW(Some(HWND(w as *mut c_void)), CHANGED, WPARAM(0), LPARAM(0)) };
    }
}

/// What the hidden window has to remember. Only its thread uses it.
#[derive(Default)]
struct Mine {
    shown: Look,
    icon: Option<HICON>,
    click: Option<Click>,
    /// Sent by the taskbar when it starts again.
    again: u32,
}

thread_local! {
    static MINE: std::cell::RefCell<Mine> = std::cell::RefCell::default();
}

fn life() {
    // SAFETY: a plain window with its own loop, used by this thread only.
    unsafe {
        let Ok(me) = GetModuleHandleW(None) else { return };
        let c = WNDCLASSW { lpfnWndProc: Some(answer), hInstance: me.into(), lpszClassName: CLASS, ..Default::default() };
        if RegisterClassW(&c) == 0 {
            return;
        }
        MINE.with(|m| m.borrow_mut().again = RegisterWindowMessageW(w!("TaskbarCreated")));
        let Ok(w) = CreateWindowExW(WS_EX_TOOLWINDOW, CLASS, w!("RAVNUX Mail"), WS_POPUP, 0, 0, 0, 0, None, None, Some(me.into()), None) else { return };
        WINDOW.store(w.0 as isize, Ordering::Release);
        wake();
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&m);
            DispatchMessageW(&m);
        }
    }
}

fn fill<const N: usize>(s: &str) -> [u16; N] {
    let mut to = [0u16; N];
    // Never cuts a character in half, and the last place stays zero.
    let mut n = 0;
    for c in s.chars() {
        if n + c.len_utf16() >= N {
            break;
        }
        n += c.encode_utf16(&mut to[n..]).len();
    }
    to
}

/// A symbol of Windows from the picture of the program.
fn icon(side: i32, dot: bool) -> Option<HICON> {
    let p = picture_of(side as u32, dot)?;
    let color: Vec<u8> = p.rgba.as_chunks::<4>().0.iter().flat_map(|c| [c[2], c[1], c[0], c[3]]).collect();
    let mask = vec![0u8; p.w.div_ceil(16) * 2 * p.h];
    // SAFETY: both pictures have the size that is handed over.
    unsafe { CreateIcon(None, p.w as i32, p.h as i32, 1, 32, mask.as_ptr(), color.as_ptr()) }.ok()
}

fn data(w: HWND) -> NOTIFYICONDATAW {
    NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: w, uID: 1, ..Default::default() }
}

/// Brings the symbol and the notes to the state that is wanted.
unsafe fn refresh(w: HWND, again: bool) {
    let want = *lock(&LOOK);
    MINE.with(|m| {
        let mut m = m.borrow_mut();
        if again {
            m.shown = None;
        }
        if m.shown != want {
            let mut d = data(w);
            match want {
                None => {
                    let _ = Shell_NotifyIconW(NIM_DELETE, &d);
                }
                Some((unread, _)) => {
                    let new = icon(GetSystemMetrics(SM_CXSMICON).max(16), unread > 0);
                    d.uFlags = NIF_MESSAGE | NIF_TIP | NIF_SHOWTIP | NIF_ICON;
                    d.uCallbackMessage = SYMBOL;
                    d.hIcon = new.unwrap_or_default();
                    let tip = if unread > 0 { t("{} ungelesen", "{} unread").replace("{}", &unread.to_string()) } else { t("Nichts Ungelesenes", "Nothing unread").into() };
                    d.szTip = fill(&format!("RAVNUX Mail\n{tip}"));
                    let first = m.shown.is_none();
                    let ok = Shell_NotifyIconW(if first { NIM_ADD } else { NIM_MODIFY }, &d).as_bool();
                    if first {
                        d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
                        let _ = Shell_NotifyIconW(NIM_SETVERSION, &d);
                    }
                    if let Some(old) = std::mem::replace(&mut m.icon, new) {
                        let _ = DestroyIcon(old);
                    }
                    if !ok && first {
                        // The taskbar is not ready yet. It tells when it is.
                        return;
                    }
                }
            }
            m.shown = want;
        }
        if m.shown.is_none() {
            return;
        }
        for (title, text, click) in std::mem::take(&mut *lock(&NOTES)) {
            let mut d = data(w);
            d.uFlags = NIF_INFO;
            d.dwInfoFlags = NIIF_USER | NIIF_LARGE_ICON | NIIF_RESPECT_QUIET_TIME;
            d.hBalloonIcon = icon(GetSystemMetrics(SM_CXICON).max(32), false).unwrap_or_default();
            // A note without text would not be shown at all.
            let (title, text) = if text.is_empty() { ("RAVNUX Mail".to_owned(), title) } else { (title, text) };
            d.szInfoTitle = fill(&title);
            d.szInfo = fill(&text);
            let _ = Shell_NotifyIconW(NIM_MODIFY, &d);
            let _ = DestroyIcon(d.hBalloonIcon);
            m.click = click;
        }
    });
}

unsafe fn menu(w: HWND) {
    let Ok(m) = CreatePopupMenu() else { return };
    for (i, s) in [t("Öffnen", "Open"), t("Neue Mail", "New message"), t("Mails abrufen", "Check mail"), "", t("Beenden", "Quit")].iter().enumerate() {
        let s = wide(s);
        let _ = if s.len() == 1 { AppendMenuW(m, MF_SEPARATOR, 0, None) } else { AppendMenuW(m, MF_STRING, i + 1, PCWSTR(s.as_ptr())) };
    }
    let _ = SetMenuDefaultItem(m, 1, 0);
    let mut p = POINT::default();
    let _ = GetCursorPos(&mut p);
    // Otherwise the menu would stay open after a click beside it.
    let _ = SetForegroundWindow(w);
    let n = TrackPopupMenuEx(m, (TPM_RETURNCMD | TPM_NONOTIFY | TPM_RIGHTBUTTON).0, p.x, p.y, w, None);
    let _ = PostMessageW(Some(w), WM_NULL, WPARAM(0), LPARAM(0));
    let _ = DestroyMenu(m);
    match n.0 {
        1 => call(Call::Show),
        2 => call(Call::Write(Box::default())),
        3 => {
            if let Some(e) = engine() {
                e.send(Cmd::Sync);
            }
        }
        5 => call(Call::Quit),
        _ => {}
    }
}

/// Takes what another start of the program has handed over. Whoever it comes
/// from, it can only open the window, a letter, or end the program.
unsafe fn handed(l: LPARAM) -> LRESULT {
    let Some(d) = (l.0 as *const COPYDATASTRUCT).as_ref() else { return LRESULT(0) };
    let b = if d.lpData.is_null() || d.cbData > 30_000 { &[] } else { std::slice::from_raw_parts(d.lpData as *const u8, d.cbData as usize) };
    match d.dwData {
        SHOW => call(Call::Show),
        WRITE => call(Draft::from_link(&String::from_utf8_lossy(b)).map_or(Call::Show, |d| Call::Write(Box::new(d)))),
        QUIT => call(Call::Quit),
        _ => return LRESULT(0),
    }
    // Not ready yet, so ask again.
    LRESULT(engine().is_some().into())
}

unsafe extern "system" fn answer(w: HWND, m: u32, a: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        CHANGED => refresh(w, false),
        SYMBOL => match (l.0 as u32) & 0xffff {
            NIN_SELECT | KEYSELECT => call(Call::Show),
            WM_CONTEXTMENU => menu(w),
            NIN_BALLOONUSERCLICK => {
                if let Some(c) = MINE.with(|m| m.borrow_mut().click.take()) {
                    c();
                }
            }
            _ => {}
        },
        WM_COPYDATA => return handed(l),
        WM_QUERYENDSESSION => return LRESULT(1),
        WM_ENDSESSION => {
            if a.0 != 0 {
                if let Some(e) = engine() {
                    e.settle();
                }
            }
        }
        _ if m != 0 && m == MINE.with(|m| m.try_borrow().map_or(0, |m| m.again)) => refresh(w, true),
        _ => return DefWindowProcW(w, m, a, l),
    }
    LRESULT(0)
}

/// Removes the symbol at the end, otherwise it would stay until the mouse
/// moves over it.
pub fn leave() {
    let w = WINDOW.load(Ordering::Acquire);
    if w != 0 {
        // SAFETY: removing a symbol that is not there does nothing.
        let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &data(HWND(w as *mut c_void))) };
    }
}
