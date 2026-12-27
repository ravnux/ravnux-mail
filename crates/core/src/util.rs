//! Small helpers: safe text, dates, domains, files.

use crate::{lang, t, Lang};
use std::path::PathBuf;

/// Removes control characters and invisible or direction-changing characters
/// that are used to disguise names, links and file names.
pub fn clean(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\t' | '\n' | '\r' | '\u{a0}' | '\u{2007}' | '\u{202f}' => out.push(' '),
            c if hidden(c) => {}
            c => out.push(c),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn hidden(c: char) -> bool {
    c.is_control() || matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

pub fn cut(s: &str, chars: usize) -> String {
    match s.char_indices().nth(chars) {
        Some((i, _)) => format!("{}…", s[..i].trim_end()),
        None => s.to_owned(),
    }
}

/// Registrable part of a host name, for example `example.co.uk`.
pub fn org(host: &str) -> String {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    psl::domain_str(&h).map(str::to_owned).unwrap_or(h)
}

pub fn domain_of(address: &str) -> &str {
    address.rsplit_once('@').map(|(_, d)| d).unwrap_or_default()
}

pub fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

struct Local {
    year: i32,
    month: usize,
    day: i32,
    week: usize,
    hour: i32,
    min: i32,
    yday: i32,
}

#[cfg(windows)]
fn local(ts: i64) -> Local {
    let [year, month, day, week, hour, min] = crate::win::local(ts).unwrap_or([1970, 0, 1, 4, 0, 0]);
    let leap = i32::from(year % 4 == 0 && (year % 100 != 0 || year % 400 == 0) && month > 1);
    let month = month.clamp(0, 11) as usize;
    let yday = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334][month] + leap + day - 1;
    Local { year, month, day, week: week.clamp(0, 6) as usize, hour, min, yday }
}

#[cfg(unix)]
fn local(ts: i64) -> Local {
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    let time = ts as libc::time_t;
    // SAFETY: both pointers are valid for the duration of the call.
    unsafe { libc::localtime_r(&time, &mut tm) };
    Local { year: tm.tm_year + 1900, month: tm.tm_mon.clamp(0, 11) as usize, day: tm.tm_mday, week: tm.tm_wday.clamp(0, 6) as usize, hour: tm.tm_hour, min: tm.tm_min, yday: tm.tm_yday }
}

/// Short names of days and months, taken from the translations.
fn day(n: usize) -> &'static str {
    t("So Mo Di Mi Do Fr Sa", "Sun Mon Tue Wed Thu Fri Sat").split(' ').nth(n).unwrap_or_default()
}

fn month(n: usize) -> &'static str {
    t("Jan. Feb. März Apr. Mai Juni Juli Aug. Sept. Okt. Nov. Dez.", "Jan Feb Mar Apr May Jun Jul Aug Sep Oct Nov Dec").split(' ').nth(n).unwrap_or_default()
}

fn day_month(d: &Local) -> String {
    match lang() {
        Lang::De => format!("{}. {}", d.day, month(d.month)),
        _ => format!("{} {}", d.day, month(d.month)),
    }
}

/// Short date for the message list.
pub fn short_date(ts: i64) -> String {
    let (d, n) = (local(ts), local(now()));
    let age = (n.year - d.year) * 365 + n.yday - d.yday;
    match age {
        0 => format!("{:02}:{:02}", d.hour, d.min),
        1 => t("Gestern", "Yesterday").into(),
        2..=6 => day(d.week).into(),
        _ if d.year == n.year => day_month(&d),
        _ => format!("{:02}.{:02}.{}", d.day, d.month + 1, d.year),
    }
}

pub fn long_date(ts: i64) -> String {
    let d = local(ts);
    format!("{}, {} {}, {:02}:{:02}", day(d.week), day_month(&d), d.year, d.hour, d.min)
}

pub fn day_date(ts: i64) -> String {
    let d = local(ts);
    format!("{} {}", day_month(&d), d.year)
}

pub fn size(b: usize) -> String {
    let s = match b {
        0..=999 => return format!("{b} B"),
        1000..=999_999 => return format!("{} KB", b.div_ceil(1000)),
        _ => format!("{:.1} MB", b as f64 / 1e6),
    };
    if lang() == Lang::En {
        s
    } else {
        s.replace('.', ",")
    }
}

pub fn home() -> PathBuf {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| "/nonexistent".into())
}

/// The user's download folder as configured on the desktop.
#[cfg(windows)]
pub fn downloads() -> PathBuf {
    crate::win::folder(crate::win::Dir::Downloads).filter(|p| p.is_dir()).unwrap_or_else(home)
}

#[cfg(unix)]
pub fn downloads() -> PathBuf {
    let conf = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute()).unwrap_or_else(|| home().join(".config"));
    let set = std::fs::read_to_string(conf.join("user-dirs.dirs")).ok().and_then(|s| {
        let v = s.lines().find_map(|l| l.trim().strip_prefix("XDG_DOWNLOAD_DIR="))?.trim().trim_matches('"').to_owned();
        Some(match v.strip_prefix("$HOME") {
            Some(r) => home().join(r.trim_start_matches('/')),
            None => PathBuf::from(v),
        })
    });
    set.filter(|p| p.is_absolute() && p.is_dir()).or_else(|| Some(home().join("Downloads")).filter(|p| p.is_dir())).unwrap_or_else(home)
}

/// Turns a file name from a message into one that is safe to write.
pub fn file_name(raw: &str) -> String {
    let c = clean(raw);
    let base = c.rsplit(['/', '\\']).next().unwrap_or_default();
    let s: String = base.chars().map(|c| if matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|' | '$' | '`') { '_' } else { c }).collect();
    let s = s.trim_matches(|c: char| c == '.' || c == ' ' || c == '-').to_owned();
    if s.is_empty() {
        return "attachment".into();
    }
    // Names that Windows takes for devices.
    let stem = s.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let s = if matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$") || stem.len() == 4 && (stem.starts_with("COM") || stem.starts_with("LPT")) && stem.ends_with(|c: char| c.is_ascii_digit()) { format!("_{s}") } else { s };
    if s.chars().count() <= 120 {
        return s;
    }
    let ext: String = s.rsplit_once('.').map(|(_, e)| e.chars().take(10).collect()).unwrap_or_default();
    format!("{}.{ext}", s.chars().take(100).collect::<String>())
}

/// Saves an attachment without ever replacing an existing file. The file is
/// readable only by the user and never executable.
pub fn save_download(name: &str, data: &[u8]) -> std::io::Result<PathBuf> {
    use std::io::Write;
    let (mut f, p) = new_download(name)?;
    f.write_all(data)?;
    Ok(p)
}

/// New files belong to the user alone. On Windows the folders of the user
/// take care of that.
pub fn private() -> std::fs::OpenOptions {
    #[allow(unused_mut)]
    let mut o = std::fs::OpenOptions::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        o.mode(0o600).custom_flags(libc::O_NOFOLLOW);
    }
    o
}

/// An empty new file in the folder for downloads.
pub fn new_download(name: &str) -> std::io::Result<(std::fs::File, PathBuf)> {
    let dir = downloads();
    let name = file_name(name);
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s.to_owned(), format!(".{e}")),
        None => (name.clone(), String::new()),
    };
    for n in 1..1000 {
        let p = dir.join(if n == 1 { name.clone() } else { format!("{stem} ({n}){ext}") });
        match private().write(true).create_new(true).open(&p) {
            Ok(f) => {
                #[cfg(windows)]
                crate::win::from_internet(&p);
                return Ok((f, p));
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(std::io::Error::other("too many files with this name"))
}

/// Hands a checked web address to the desktop's browser.
pub fn open_link(url: &str) -> bool {
    let Ok(u) = url::Url::parse(url) else { return false };
    if !matches!(u.scheme(), "http" | "https") {
        return false;
    }
    #[cfg(windows)]
    return crate::win::open(u.as_str());
    #[cfg(unix)]
    match std::process::Command::new("xdg-open").arg(u.as_str()).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::null()).stderr(std::process::Stdio::null()).spawn() {
        Ok(mut c) => {
            std::thread::spawn(move || c.wait());
            true
        }
        Err(_) => false,
    }
}

/// Keeps passwords and keys out of crash dumps and away from other programs
/// of the same user.
pub fn harden() {
    #[cfg(windows)]
    crate::win::harden();
    #[cfg(unix)]
    // SAFETY: plain system calls without pointers to freed memory.
    unsafe {
        libc::prctl(libc::PR_SET_DUMPABLE, 0, 0, 0, 0);
        let z = libc::rlimit { rlim_cur: 0, rlim_max: 0 };
        libc::setrlimit(libc::RLIMIT_CORE, &z);
        libc::umask(0o077);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_safe() {
        assert_eq!(file_name("../../.bashrc"), "bashrc");
        assert_eq!(file_name("C:\\x\\Rechnung.pdf"), "Rechnung.pdf");
        // A direction mark that would display "exe.pdf" is removed.
        assert_eq!(file_name("bill\u{202e}fdp.exe"), "billfdp.exe");
        assert_eq!(file_name("..."), "attachment");
        assert_eq!((file_name("con.txt").as_str(), file_name("LPT1").as_str(), file_name("console.txt").as_str()), ("_con.txt", "_LPT1", "console.txt"));
        assert!(file_name(&"a".repeat(400)).len() < 130);
    }

    #[test]
    fn domains() {
        assert_eq!(org("mail.shop.example.co.uk"), "example.co.uk");
        assert_eq!(org("WWW.Example.com."), "example.com");
        assert_eq!(domain_of("a@b@c.de"), "c.de");
    }

    #[test]
    fn only_web_links_open() {
        assert!(!open_link("file:///etc/passwd"));
        assert!(!open_link("--help"));
        assert!(!open_link("javascript:alert(1)"));
    }
}
