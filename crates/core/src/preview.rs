//! Shows attached files without opening them in other programs.
//!
//! The work is done by a second copy of this program that is locked in: it
//! gets the file through a pipe, and before it looks at a single byte the
//! system takes away its right to open files, start programs or use the
//! network. A hostile file can at most spoil its own picture.

use crate::picture::{self, Pic};
use crate::safety::extension;
use crate::scan::{self, Real};
use crate::{t, util, zip, Res};
use std::io::{Read, Write};
#[cfg(unix)]
use std::process::{Command, Stdio};
use std::time::Duration;

/// First argument of the locked-in copy.
pub const FLAG: &str = "--show-file";
/// Pages of a PDF file that are drawn at once.
pub const PAGES: usize = 6;
const MAX_FILE: usize = 40_000_000;
const MAX_ANSWER: u64 = 400_000_000;

pub enum Shown {
    /// Pictures, number of the first one, and how many there are in total.
    Pages(Vec<Pic>, usize, usize),
    Text(String),
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Way {
    Picture,
    Pdf,
    Text,
    Page,
    Office,
    List,
}

const TEXTS: &[&str] = &["txt", "csv", "tsv", "log", "md", "json", "xml", "ini", "conf", "cfg", "yml", "yaml", "toml", "ics", "vcf", "eml", "srt", "tex", "asc", "sig", "diff", "patch", "css", "sql", "c", "h", "cpp", "rs", "go", "java"];

fn way(name: &str, kind: &str, d: &[u8]) -> Option<Way> {
    let e = extension(name);
    match scan::real(d) {
        Real::Picture => Some(Way::Picture),
        Real::Pdf => Some(Way::Pdf),
        Real::Page => Some(Way::Page),
        Real::Zip if ["docx", "docm", "xlsx", "xlsm", "pptx", "pptm", "odt", "ods", "odp"].contains(&e.as_str()) => Some(Way::Office),
        Real::Zip => Some(Way::List),
        Real::Other if TEXTS.contains(&e.as_str()) || kind.starts_with("text/") || kind == "message/rfc822" => Some(Way::Text),
        _ => None,
    }
}

/// Whether there is a view for this file.
pub fn possible(name: &str, kind: &str, d: &[u8]) -> bool {
    d.len() <= MAX_FILE && way(name, kind, d).is_some()
}

/// Draws a file in the locked-in copy. `from` is the first page.
pub fn show(name: &str, kind: &str, d: &[u8], from: usize) -> Res<Shown> {
    let no = || t("Diese Datei lässt sich nicht anzeigen.", "This file cannot be shown.").to_owned();
    let way = way(name, kind, d).filter(|_| d.len() <= MAX_FILE).ok_or_else(no)?;
    let (way, from) = (format!("{way:?}"), from.to_string());
    let b = run(&[FLAG, &way, &from], d).map_err(|e| t("Der abgeschottete Betrachter antwortet nicht ({}). Zu deiner Sicherheit bleibt die Datei geschlossen.", "The locked-in viewer does not answer ({}). For your safety the file stays closed.").replace("{}", &e))?;
    unpack(&b).ok_or_else(no)
}

/// Runs the locked-in copy and returns its answer.
#[cfg(windows)]
fn run(args: &[&str], d: &[u8]) -> Result<Vec<u8>, String> {
    crate::win::locked_copy(args, d, MAX_ANSWER, Duration::from_secs(30))
}

#[cfg(unix)]
fn run(args: &[&str], d: &[u8]) -> Result<Vec<u8>, String> {
    // Without an answer there is nothing to show in this file.
    Ok(copy(args, d).unwrap_or_default())
}

#[cfg(unix)]
fn copy(args: &[&str], d: &[u8]) -> Option<Vec<u8>> {
    let mut c = Command::new("/proc/self/exe").args(args).env_clear().current_dir("/").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
    let (mut i, o) = (c.stdin.take()?, c.stdout.take()?);
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut b = Vec::new();
        let r = o.take(MAX_ANSWER).read_to_end(&mut b).map(|_| b);
        let _ = tx.send(r);
    });
    // The copy reads everything before it answers, so this cannot jam.
    let sent = i.write_all(d);
    drop(i);
    let r = if sent.is_ok() { rx.recv_timeout(Duration::from_secs(30)).ok().and_then(Result::ok) } else { None };
    let _ = c.kill();
    let ok = c.wait().is_ok();
    r.filter(|_| ok)
}

fn pack(s: &Shown) -> Vec<u8> {
    match s {
        Shown::Text(t) => [b"T", t.as_bytes(), b"."].concat(),
        Shown::Pages(p, from, all) => {
            let mut b = vec![b'P'];
            for n in [*from, *all, p.len()] {
                b.extend((n as u32).to_le_bytes());
            }
            for x in p {
                b.extend((x.w as u32).to_le_bytes());
                b.extend((x.h as u32).to_le_bytes());
                b.extend(&x.rgba);
            }
            b.push(b'.');
            b
        }
    }
}

/// Reads the answer with care, it may come from a copy that was taken over.
fn unpack(b: &[u8]) -> Option<Shown> {
    let b = b.strip_suffix(b".")?;
    let (kind, mut b) = b.split_first()?;
    if *kind == b'T' {
        let s = String::from_utf8_lossy(b);
        return Some(Shown::Text(tidy(&s)));
    }
    let num = |b: &mut &[u8]| {
        let (n, r) = b.split_first_chunk::<4>()?;
        *b = r;
        Some(u32::from_le_bytes(*n) as usize)
    };
    let (from, all, n) = (num(&mut b)?, num(&mut b)?, num(&mut b)?);
    if *kind != b'P' || n > PAGES || all > 100_000 || from > all {
        return None;
    }
    let mut out = Vec::new();
    for _ in 0..n {
        let (w, h) = (num(&mut b)?, num(&mut b)?);
        if w == 0 || h == 0 || w > 4_096 || h > 8_192 {
            return None;
        }
        let (p, r) = b.split_at_checked(w * h * 4)?;
        b = r;
        out.push(Pic { w, h, rgba: p.to_vec() });
    }
    Some(Shown::Pages(out, from, all))
}

/// Text for the window: no control characters, no marks that turn around
/// the direction of writing, and not endless.
fn tidy(s: &str) -> String {
    let mut out: String = s.chars().filter(|c| matches!(c, '\n' | '\t') || !c.is_control() && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).take(400_000).collect();
    if out.len() < s.len() && out.chars().count() == 400_000 {
        out.push_str("\n…");
    }
    out
}

/// Main program of the locked-in copy. Returns its exit code.
pub fn child(args: &[String]) -> i32 {
    let mut d = Vec::new();
    if std::io::stdin().lock().take(MAX_FILE as u64 + 1).read_to_end(&mut d).is_err() || d.len() > MAX_FILE {
        return 2;
    }
    if !lock_in() {
        return 3;
    }
    let from = args.get(1).and_then(|n| n.parse().ok()).unwrap_or(0);
    let r = match args.first().map(String::as_str) {
        Some("Picture") => picture::decode(&d, 2_400).map(|p| Shown::Pages(vec![p], 0, 1)),
        Some("Pdf") => pdf(d, from),
        Some("Text") => Some(Shown::Text(text(&d))),
        Some("Page") => Some(Shown::Text(page(&d))),
        Some("Office") => office(&d).map(Shown::Text),
        Some("List") => list(&d).map(Shown::Text),
        _ => None,
    };
    let Some(r) = r else { return 1 };
    let mut o = std::io::stdout().lock();
    i32::from(o.write_all(&pack(&r)).and_then(|_| o.flush()).is_err())
}

/// Gives up every right that is not needed for calculating and answering.
#[cfg(all(unix, target_arch = "x86_64"))]
fn lock_in() -> bool {
    use libc::*;
    const ARCH: u32 = 0xc000_003e;
    let allowed = [SYS_read, SYS_write, SYS_writev, SYS_close, SYS_mmap, SYS_munmap, SYS_mremap, SYS_mprotect, SYS_madvise, SYS_brk, SYS_futex, SYS_sigaltstack, SYS_rt_sigaction, SYS_rt_sigprocmask, SYS_rt_sigreturn, SYS_clock_gettime, SYS_getrandom, SYS_sched_yield, SYS_sched_getaffinity, SYS_gettid, SYS_getpid, SYS_exit, SYS_exit_group];
    let st = |code: u32, k: u32| sock_filter { code: code as u16, jt: 0, jf: 0, k };
    let jump = |k: u32, jt: u8, jf: u8| sock_filter { code: (BPF_JMP | BPF_JEQ | BPF_K) as u16, jt, jf, k };
    let mut f = vec![st(BPF_LD | BPF_W | BPF_ABS, 4), jump(ARCH, 1, 0), st(BPF_RET | BPF_K, SECCOMP_RET_KILL_PROCESS), st(BPF_LD | BPF_W | BPF_ABS, 0)];
    for (i, n) in allowed.iter().enumerate() {
        f.push(jump(*n as u32, (allowed.len() - i) as u8, 0));
    }
    // Everything else is refused, whatever it is.
    f.push(st(BPF_RET | BPF_K, SECCOMP_RET_ERRNO | EPERM as u32));
    f.push(st(BPF_RET | BPF_K, SECCOMP_RET_ALLOW));
    let p = sock_fprog { len: f.len() as u16, filter: f.as_mut_ptr() };
    let limit = |what, n| {
        let l = rlimit { rlim_cur: n, rlim_max: n };
        // SAFETY: `l` lives until the call returns.
        unsafe { setrlimit(what, &l) == 0 }
    };
    limit(RLIMIT_AS, 2_500_000_000) && limit(RLIMIT_CPU, 25) && limit(RLIMIT_NOFILE, 0) && limit(RLIMIT_FSIZE, 0)
        // SAFETY: the filter lives until the calls return, the kernel copies it.
        && unsafe { prctl(PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) == 0 && prctl(PR_SET_SECCOMP, SECCOMP_MODE_FILTER as c_ulong, &p as *const sock_fprog) == 0 }
}

#[cfg(all(unix, not(target_arch = "x86_64")))]
fn lock_in() -> bool {
    false
}

/// Windows has taken the rights away before the copy started, so there is
/// only a check that this is true.
#[cfg(windows)]
fn lock_in() -> bool {
    crate::win::is_locked()
}

fn pdf(d: Vec<u8>, from: usize) -> Option<Shown> {
    use hayro::hayro_interpret::InterpreterSettings;
    use hayro::hayro_syntax::Pdf;
    use hayro::vello_cpu::color::palette::css::WHITE;
    let f = Pdf::new(d).ok()?;
    let cache = hayro::RenderCache::new();
    let all = f.pages().len();
    let mut out = Vec::new();
    for p in f.pages().iter().skip(from).take(PAGES) {
        let (w, h) = p.render_dimensions();
        if !(w.is_finite() && h.is_finite()) || w < 1.0 || h < 1.0 {
            continue;
        }
        let k = (1_300.0 / w).min(4_000.0 / h);
        let s = hayro::PixmapSettings { x_scale: k, y_scale: k, bg_color: WHITE };
        let x = hayro::render(p, &cache, &InterpreterSettings::default(), &hayro::RenderSettings::default(), &s);
        let (w, h) = (x.width() as usize, x.height() as usize);
        // The background is solid, so the values need no conversion.
        out.push(Pic { w, h, rgba: x.data_as_u8_slice().to_vec() });
    }
    (!out.is_empty()).then_some(Shown::Pages(out, from, all))
}

fn text(d: &[u8]) -> String {
    let wide = |f: fn([u8; 2]) -> u16| String::from_utf16_lossy(&d[2..].as_chunks::<2>().0.iter().map(|c| f([c[0], c[1]])).collect::<Vec<_>>());
    let s = match d {
        [0xff, 0xfe, ..] => wide(u16::from_le_bytes),
        [0xfe, 0xff, ..] => wide(u16::from_be_bytes),
        _ => std::str::from_utf8(d).map(str::to_owned).unwrap_or_else(|_| d.iter().map(|c| *c as char).collect()),
    };
    tidy(&s.replace("\r\n", "\n").replace('\r', "\n").replace('\u{feff}', ""))
}

fn page(d: &[u8]) -> String {
    let doc = crate::html::read(&text(d));
    let l: Vec<String> = doc.blocks.iter().map(|b| b.spans.iter().map(|s| s.text.as_str()).collect::<String>()).collect();
    tidy(&l.join("\n\n"))
}

fn list(d: &[u8]) -> Option<String> {
    let l = zip::list(d)?;
    Some(tidy(&l.iter().filter(|x| !x.name.ends_with('/')).map(|x| format!("{}    {}", x.name, util::size(x.size as usize))).collect::<Vec<_>>().join("\n")))
}

/// Walks over XML and hands over names of tags and pieces of text.
fn walk(x: &str, mut tag: impl FnMut(&str, &str, &mut String)) -> String {
    let mut out = String::new();
    let mut rest = x;
    while let Some(a) = rest.find('<') {
        let piece = &rest[..a];
        if !piece.is_empty() {
            tag("", piece, &mut out);
        }
        let Some(b) = rest[a..].find('>') else { break };
        let inner = &rest[a + 1..a + b];
        let name = inner.split(|c: char| c.is_whitespace()).next().unwrap_or_default().trim_end_matches('/');
        tag(name, inner, &mut out);
        rest = &rest[a + b + 1..];
        if out.len() > 2_000_000 {
            break;
        }
    }
    out
}

fn plain(s: &str) -> String {
    s.replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&apos;", "'").replace("&amp;", "&")
}

fn office(d: &[u8]) -> Option<String> {
    let l = zip::list(d)?;
    let part = |n: &str| l.iter().find(|x| x.name == n).and_then(|x| zip::get(d, x, 30_000_000)).map(|b| String::from_utf8_lossy(&b).into_owned());
    if let Some(x) = part("word/document.xml") {
        let mut on = false;
        return Some(tidy(&walk(&x, |n, s, o| match n {
            "w:t" => on = !s.ends_with('/'),
            "/w:t" => on = false,
            "" if on => o.push_str(&plain(s)),
            "/w:p" | "w:br" | "w:br/" => o.push('\n'),
            "w:tab" | "/w:tc" => o.push('\t'),
            _ => {}
        })));
    }
    if let Some(x) = part("content.xml") {
        let mut on = 0i32;
        return Some(tidy(&walk(&x, |n, s, o| match n {
            "text:p" | "text:h" if !s.ends_with('/') => on += 1,
            "/text:p" | "/text:h" => {
                on -= 1;
                o.push('\n');
            }
            "" if on > 0 => o.push_str(&plain(s)),
            "text:s" => o.push(' '),
            "text:tab" | "/table:table-cell" => {
                // Cells stand side by side.
                if n.starts_with("/table") && o.ends_with('\n') {
                    o.pop();
                }
                o.push('\t');
            }
            "/table:table-row" => o.push('\n'),
            _ => {}
        })));
    }
    let mut out = String::new();
    let shared: Vec<String> = part("xl/sharedStrings.xml").map(|x| {
        let mut on = false;
        walk(&x, |n, s, o| match n {
            "t" => on = !s.ends_with('/'),
            "/t" => on = false,
            "" if on => o.push_str(&plain(s).replace(['\n', '\u{1}'], " ")),
            "/si" => o.push('\u{1}'),
            _ => {}
        })
    }).unwrap_or_default().split('\u{1}').map(str::to_owned).collect();
    let nums = |p: &str| {
        let mut v: Vec<(u32, &str)> = l.iter().filter_map(|x| Some((x.name.strip_prefix(p)?.strip_suffix(".xml")?.parse().ok()?, x.name.as_str()))).collect();
        v.sort();
        v.truncate(60);
        v
    };
    for (i, n) in nums("xl/worksheets/sheet") {
        let Some(x) = part(n) else { continue };
        let (mut kind, mut on) = (String::new(), false);
        let s = walk(&x, |n, s, o| match n {
            "c" => {
                kind = s.split_once(" t=\"").and_then(|x| x.1.split('"').next()).unwrap_or_default().to_owned();
                if !o.is_empty() && !o.ends_with('\n') {
                    o.push('\t');
                }
            }
            "v" | "t" => on = !s.ends_with('/'),
            "/v" | "/t" => on = false,
            "" if on && kind == "s" => o.push_str(s.trim().parse::<usize>().ok().and_then(|i| shared.get(i)).map(String::as_str).unwrap_or_default()),
            "" if on => o.push_str(&plain(s)),
            "/row" => o.push('\n'),
            _ => {}
        });
        out.push_str(&format!("[{i}]\n{s}\n"));
    }
    for (i, n) in nums("ppt/slides/slide") {
        let Some(x) = part(n) else { continue };
        let mut on = false;
        let s = walk(&x, |n, s, o| match n {
            "a:t" => on = !s.ends_with('/'),
            "/a:t" => on = false,
            "" if on => o.push_str(&plain(s)),
            "/a:p" => o.push('\n'),
            _ => {}
        });
        out.push_str(&format!("[{i}]\n{s}\n"));
    }
    (!out.is_empty()).then(|| tidy(&out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn answers_are_checked() {
        let p = Shown::Pages(vec![Pic { w: 2, h: 1, rgba: vec![7; 8] }], 6, 9);
        let b = pack(&p);
        assert!(matches!(unpack(&b), Some(Shown::Pages(p, 6, 9)) if p[0].rgba == [7; 8]));
        for i in 0..b.len() {
            assert!(unpack(&b[..i]).is_none());
            let mut x = b.clone();
            x[i] = 0xff;
            let _ = unpack(&x);
        }
        assert!(matches!(unpack(b"Ta\x1b\xe2\x80\xaeb."), Some(Shown::Text(s)) if s == "ab"));
    }

    /// Runs in a copy of the test program, see below.
    #[test]
    #[cfg(unix)]
    #[ignore = "started by locked_in"]
    fn locked_in_copy() {
        assert!(lock_in());
        let done = match std::env::var("TRY").as_deref() {
            Ok("open") => std::fs::File::open("/etc/passwd").is_ok(),
            Ok("net") => std::net::UdpSocket::bind("127.0.0.1:0").is_ok(),
            Ok("run") => Command::new("/bin/true").status().is_ok(),
            Ok("delete") => std::fs::remove_file(std::env::var("VICTIM").unwrap()).is_ok(),
            _ => false,
        };
        // Without the usual end of the test program, which needs more rights.
        unsafe { libc::_exit(if done { 8 } else { 7 }) };
    }

    #[test]
    #[cfg(windows)]
    fn locked_in() {
        let dir = std::env::temp_dir();
        let victim = dir.join(format!("victim-{}", std::process::id()));
        std::fs::write(&victim, "x").unwrap();
        let v = victim.display().to_string();
        for what in ["nothing", "open", "net", "listen", "run", "delete", "write", "registry"] {
            let b = crate::win::locked_copy(&["preview::tests::locked_in_copy", "--exact", "--ignored", "--nocapture", "--test-threads=1"], format!("{what}\n{v}").as_bytes(), 100_000, Duration::from_secs(30)).unwrap();
            let s = String::from_utf8_lossy(&b).into_owned();
            assert!(s.contains("LOCKED") && s.contains("REFUSED") && !s.contains("DONE"), "{what}: {s}");
        }
        assert!(victim.exists());
        std::fs::remove_file(victim).unwrap();
    }

    #[test]
    #[ignore = "started by locked_in"]
    #[cfg(windows)]
    fn locked_in_copy() {
        let mut s = String::new();
        std::io::stdin().read_to_string(&mut s).unwrap();
        let (what, victim) = s.split_once('\n').unwrap();
        println!("{}", if lock_in() { "LOCKED" } else { "OPEN" });
        let done = match what {
            "open" => std::fs::read(victim).is_ok(),
            "net" => std::net::TcpStream::connect_timeout(&"1.1.1.1:443".parse().unwrap(), Duration::from_secs(4)).is_ok(),
            "listen" => std::net::TcpListener::bind("0.0.0.0:0").is_ok(),
            "run" => std::process::Command::new("cmd.exe").arg("/c").arg("exit").status().is_ok(),
            "delete" => std::fs::remove_file(victim).is_ok(),
            "write" => std::fs::write(format!("{victim}.new"), "x").is_ok(),
            "registry" => crate::win::reg_text("Software\\RAVNUX Test", "x", "y").is_ok(),
            _ => false,
        };
        println!("{}", if done { "DONE" } else { "REFUSED" });
    }

    #[test]
    #[cfg(unix)]
    fn locked_in() {
        let victim = std::env::temp_dir().join(format!("victim-{}", std::process::id()));
        std::fs::write(&victim, "x").unwrap();
        for what in ["nothing", "open", "net", "run", "delete"] {
            let r = Command::new(std::env::current_exe().unwrap()).args(["preview::tests::locked_in_copy", "--exact", "--ignored", "--nocapture", "--test-threads=1"]).env("TRY", what).env("VICTIM", &victim).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap();
            assert_eq!(r.code(), Some(7), "{what}");
        }
        assert!(victim.exists());
        std::fs::remove_file(victim).unwrap();
    }

    #[test]
    fn office_files() {
        let f = |v: &[(&str, &[u8])]| office(&zip::make(v)).unwrap();
        assert_eq!(f(&[("word/document.xml", b"<w:p><w:r><w:t>Hallo</w:t></w:r><w:r><w:t xml:space=\"preserve\"> A &amp; B</w:t></w:r></w:p><w:p><w:t>zwei</w:t></w:p>")]), "Hallo A & B\nzwei\n");
        assert_eq!(f(&[("content.xml", b"<office:x>no</office:x><text:h>Titel</text:h><text:p>a<text:span>b</text:span></text:p>")]), "Titel\nab\n");
        assert_eq!(f(&[("xl/sharedStrings.xml", b"<sst><si><t>Name</t></si><si><t>Preis</t></si></sst>"), ("xl/worksheets/sheet1.xml", b"<row><c r=\"A1\" t=\"s\"><v>0</v></c><c r=\"B1\" t=\"s\"><v>1</v></c></row><row><c><v>4.5</v></c></row>")]), "[1]\nName\tPreis\n4.5\n\n");
    }

    #[test]
    fn kinds() {
        assert!(possible("a.pdf", "application/pdf", b"%PDF-1.4"));
        assert!(possible("a.txt", "application/octet-stream", b"hi"));
        assert!(!possible("a.pdf", "application/pdf", b"MZ") && !possible("a.exe", "application/octet-stream", b"xx"));
        assert_eq!(text(b"Gr\xfc\xdfe"), "Grüße");
    }
}
