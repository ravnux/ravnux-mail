//! Everything that works differently on Windows.

use crate::Res;
use std::ffi::c_void;
use std::io::Read;
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::core::{w, HRESULT, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::*;
use windows::Win32::Security::Credentials::*;
use windows::Win32::Security::Isolation::*;
use windows::Win32::Security::*;
use windows::Win32::System::Antimalware::*;
use windows::Win32::System::Com::CoTaskMemFree;
use windows::Win32::System::Diagnostics::Debug::*;
use windows::Win32::System::ErrorReporting::*;
use windows::Win32::System::JobObjects::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::Time::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_ICONERROR, MB_OK, SW_SHOWNORMAL};
use zeroize::Zeroizing;

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().filter(|c| *c != 0).chain([0]).collect()
}

fn wide_path(p: &Path) -> Vec<u16> {
    use std::os::windows::ffi::OsStrExt;
    p.as_os_str().encode_wide().chain([0]).collect()
}

fn text(e: windows::core::Error) -> String {
    let m = e.message();
    format!("{} ({:#010x})", m.trim(), e.code().0)
}

/// Year, month from 0, day, day of the week from Sunday, hour and minute in
/// the time zone of the computer, with the summer time of that day.
pub fn local(ts: i64) -> Option<[i32; 6]> {
    let n = u64::try_from(ts.checked_add(11_644_473_600)?.checked_mul(10_000_000)?).ok()?;
    let f = FILETIME { dwLowDateTime: n as u32, dwHighDateTime: (n >> 32) as u32 };
    let (mut u, mut l) = (SYSTEMTIME::default(), SYSTEMTIME::default());
    // SAFETY: all pointers belong to values on the stack.
    unsafe {
        FileTimeToSystemTime(&f, &mut u).ok()?;
        SystemTimeToTzSpecificLocalTime(None, &u, &mut l).ok()?;
    }
    Some([l.wYear.into(), i32::from(l.wMonth) - 1, l.wDay.into(), l.wDayOfWeek.into(), l.wHour.into(), l.wMinute.into()])
}

/// The language that was chosen for Windows, such as "de-DE".
pub fn language() -> Option<String> {
    let mut b = [0u16; 85];
    // SAFETY: the buffer has the length that Windows asks for.
    let n = unsafe { windows::Win32::Globalization::GetUserDefaultLocaleName(&mut b) };
    (n > 1).then(|| String::from_utf16_lossy(&b[..n as usize - 1]))
}

pub enum Dir {
    Downloads,
    Desktop,
    Programs,
}

pub fn folder(d: Dir) -> Option<PathBuf> {
    let id = match d {
        Dir::Downloads => &FOLDERID_Downloads,
        Dir::Desktop => &FOLDERID_Desktop,
        Dir::Programs => &FOLDERID_Programs,
    };
    // SAFETY: Windows hands over a text that ends with a zero and is freed here.
    unsafe {
        let p = SHGetKnownFolderPath(id, KNOWN_FOLDER_FLAG(0), None).ok()?;
        let s = p.to_string().ok();
        CoTaskMemFree(Some(p.0 as *const c_void));
        s.map(PathBuf::from).filter(|p| p.is_absolute())
    }
}

/// Opens an address that was checked before.
pub fn open(url: &str) -> bool {
    let u = wide(url);
    // SAFETY: both texts end with a zero and live until the call returns.
    unsafe { ShellExecuteW(None, w!("open"), PCWSTR(u.as_ptr()), None, None, SW_SHOWNORMAL).0 as usize > 32 }
}

/// Tells Windows that a file came from the internet, so that it is careful
/// with it as well.
pub fn from_internet(p: &Path) {
    let mut s = p.as_os_str().to_owned();
    s.push(":Zone.Identifier");
    let _ = std::fs::write(PathBuf::from(s), "[ZoneTransfer]\r\nZoneId=3\r\n");
}

/// Shows an error when there is no window yet.
pub fn complain(s: &str) {
    let s = wide(s);
    // SAFETY: both texts end with a zero.
    unsafe { MessageBoxW(None, PCWSTR(s.as_ptr()), w!("RAVNUX Mail"), MB_OK | MB_ICONERROR) };
}

/// Keeps memory out of error reports and foreign code out of the process.
pub fn harden() {
    // SAFETY: plain settings of the own process.
    unsafe {
        let _ = SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32);
        let _ = SetDllDirectoryW(w!(""));
        SetErrorMode(SEM_FAILCRITICALERRORS | SEM_NOGPFAULTERRORBOX);
        let _ = WerSetFlags(WER_FAULT_REPORTING_FLAG_NOHEAP);
        let set = |k: PROCESS_MITIGATION_POLICY, v: u32| {
            let _ = SetProcessMitigationPolicy(k, &v as *const u32 as *const c_void, 4);
        };
        // No old extension points, no libraries from the network or from
        // places that anybody may write to.
        set(ProcessExtensionPointDisablePolicy, 1);
        set(ProcessImageLoadPolicy, 0b111);
        let _ = SetCurrentProcessExplicitAppUserModelID(w!("RAVNUX.Mail"));
    }
}

// Passwords

fn entry(name: &str) -> Vec<u16> {
    wide(&format!("RAVNUX Mail/{name}"))
}

pub fn secret_set(name: &str, value: &[u8]) -> Res<()> {
    let mut n = entry(name);
    let mut who = wide("RAVNUX Mail");
    let mut v = Zeroizing::new(value.to_vec());
    let c = CREDENTIALW { Type: CRED_TYPE_GENERIC, TargetName: PWSTR(n.as_mut_ptr()), CredentialBlobSize: v.len() as u32, CredentialBlob: v.as_mut_ptr(), Persist: CRED_PERSIST_LOCAL_MACHINE, UserName: PWSTR(who.as_mut_ptr()), ..Default::default() };
    // SAFETY: everything that `c` points to lives until the call returns.
    unsafe { CredWriteW(&c, 0) }.map_err(text)
}

pub fn secret_get(name: &str) -> Res<Option<Zeroizing<Vec<u8>>>> {
    let n = entry(name);
    let mut p: *mut CREDENTIALW = std::ptr::null_mut();
    // SAFETY: Windows returns a valid entry, which is wiped and freed here.
    unsafe {
        match CredReadW(PCWSTR(n.as_ptr()), CRED_TYPE_GENERIC, None, &mut p) {
            Ok(()) => {}
            Err(e) if e.code() == HRESULT::from_win32(ERROR_NOT_FOUND.0) => return Ok(None),
            Err(e) => return Err(text(e)),
        }
        let c = &*p;
        let mut v = Zeroizing::new(Vec::new());
        if !c.CredentialBlob.is_null() {
            let s = std::slice::from_raw_parts_mut(c.CredentialBlob, c.CredentialBlobSize as usize);
            v.extend_from_slice(s);
            zeroize::Zeroize::zeroize(s);
        }
        CredFree(p as *const c_void);
        Ok(Some(v))
    }
}

pub fn secret_delete(name: &str) {
    let n = entry(name);
    // SAFETY: the name ends with a zero.
    let _ = unsafe { CredDeleteW(PCWSTR(n.as_ptr()), CRED_TYPE_GENERIC, None) };
}

/// Removes every password that this program has stored.
pub fn secret_clear() {
    let (mut n, mut l) = (0u32, std::ptr::null_mut());
    // SAFETY: the list has `n` valid entries and is freed afterwards.
    unsafe {
        if CredEnumerateW(w!("RAVNUX Mail/*"), None, &mut n, &mut l).is_ok() {
            for c in std::slice::from_raw_parts(l, n as usize) {
                let c = std::ptr::read_unaligned(*c);
                let _ = CredDeleteW(PCWSTR(c.TargetName.0), CRED_TYPE_GENERIC, None);
            }
            CredFree(l as *const c_void);
        }
    }
}

/// The DNS servers of all networks that are connected. Addresses that only
/// work together with the name of a network card are left out.
pub fn dns_servers() -> Vec<std::net::IpAddr> {
    use std::net::IpAddr;
    let mut l: Vec<IpAddr> = Vec::new();
    for a in ipconfig::get_adapters().unwrap_or_default() {
        if a.oper_status() != ipconfig::OperStatus::IfOperStatusUp {
            continue;
        }
        for ip in a.dns_servers() {
            let local = matches!(ip, IpAddr::V6(v) if v.segments()[0] & 0xff80 == 0xfe80);
            if !local && !l.contains(ip) {
                l.push(*ip);
            }
        }
    }
    if l.is_empty() {
        l = simple_dns_servers().unwrap_or_default();
    }
    l
}

/// The older way to ask, which knows only IPv4.
fn simple_dns_servers() -> Option<Vec<std::net::IpAddr>> {
    use windows::Win32::NetworkManagement::IpHelper::*;
    let mut n = 0u32;
    let mut l = Vec::new();
    // SAFETY: the buffer is as large as Windows asked for and lives until the
    // end; the list inside of it ends with a null pointer.
    unsafe {
        let _ = GetNetworkParams(None, &mut n);
        let mut b = vec![0u64; (n as usize).div_ceil(8).max(size_of::<FIXED_INFO_W2KSP1>().div_ceil(8))];
        n = (b.len() * 8) as u32;
        let info = b.as_mut_ptr() as *mut FIXED_INFO_W2KSP1;
        if GetNetworkParams(Some(info), &mut n).0 != 0 {
            return None;
        }
        let mut p: *const IP_ADDR_STRING = &raw const (*info).DnsServerList;
        while !p.is_null() && l.len() < 16 {
            let t: String = (*p).IpAddress.String.iter().take_while(|c| **c != 0).map(|c| *c as u8 as char).collect();
            l.extend(t.parse::<std::net::IpAddr>().ok());
            p = (*p).Next;
        }
    }
    Some(l)
}

// Settings of Windows, only those of the user

pub fn reg_text(key: &str, name: &str, value: &str) -> Res<()> {
    let v = wide(value);
    reg(key, name, REG_SZ, v.as_ptr() as *const c_void, v.len() * 2)
}

pub fn reg_number(key: &str, name: &str, value: u32) -> Res<()> {
    reg(key, name, REG_DWORD, &value as *const u32 as *const c_void, 4)
}

fn reg(key: &str, name: &str, kind: REG_VALUE_TYPE, p: *const c_void, n: usize) -> Res<()> {
    let (k, m) = (wide(key), wide(name));
    // SAFETY: `p` points to `n` bytes that live until the call returns.
    unsafe { RegSetKeyValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(m.as_ptr()), kind.0, Some(p), n as u32) }.ok().map_err(text)
}

pub fn reg_read(key: &str, name: &str) -> Option<String> {
    let (k, m) = (wide(key), wide(name));
    let mut b = vec![0u16; 4_096];
    let mut n = (b.len() * 2) as u32;
    // SAFETY: the buffer has `n` bytes.
    unsafe { RegGetValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(m.as_ptr()), RRF_RT_REG_SZ, None, Some(b.as_mut_ptr() as *mut c_void), Some(&mut n)) }.ok().ok()?;
    b.truncate((n / 2).saturating_sub(1) as usize);
    Some(String::from_utf16_lossy(&b))
}

pub fn reg_delete(key: &str, name: &str) {
    let (k, m) = (wide(key), wide(name));
    // SAFETY: both texts end with a zero.
    let _ = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr()), PCWSTR(m.as_ptr())) };
}

/// Removes a key with everything below it.
pub fn reg_delete_tree(key: &str) {
    let k = wide(key);
    // SAFETY: the text ends with a zero.
    let _ = unsafe { RegDeleteTreeW(HKEY_CURRENT_USER, PCWSTR(k.as_ptr())) };
}

/// Tells Windows that programs and symbols have changed.
pub fn settings_changed() {
    // SAFETY: no pointers are handed over.
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// Gives a link the name under which the program appears in the taskbar.
pub fn name_link(l: &IShellLinkW) -> windows::core::Result<()> {
    use windows::core::Interface;
    use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
    let s: IPropertyStore = l.cast()?;
    // SAFETY: plain calls on a valid object.
    unsafe {
        s.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::from("RAVNUX.Mail"))?;
        s.Commit()
    }
}

// Virus scanner

/// Asks the virus scanner that Windows uses, for example the Defender. The
/// file stays in memory. Nothing if there is none.
pub fn scan(d: &[u8]) -> Option<String> {
    struct Amsi(HAMSICONTEXT);
    impl Drop for Amsi {
        fn drop(&mut self) {
            // SAFETY: the context was created below and is used only once more.
            unsafe { AmsiUninitialize(self.0) }
        }
    }
    let n = u32::try_from(d.len()).ok().filter(|n| *n > 0)?;
    // SAFETY: `d` has `n` bytes, the context is valid until it is dropped.
    unsafe {
        let a = Amsi(AmsiInitialize(w!("RAVNUX Mail")).ok()?);
        let r = AmsiScanBuffer(a.0, d.as_ptr() as *const c_void, n, w!("attachment"), None).ok()?;
        Some(if r.0 >= AMSI_RESULT_DETECTED.0 { "Windows".into() } else { String::new() })
    }
}

// The locked-in copy that looks at attached files

const CAGE: PCWSTR = w!("RAVNUX.Mail.Viewer");

struct Sid(PSID);

impl Drop for Sid {
    fn drop(&mut self) {
        // SAFETY: the value comes from Windows and is freed once.
        unsafe { FreeSid(self.0) };
    }
}

fn cage() -> windows::core::Result<Sid> {
    // SAFETY: all texts end with a zero.
    unsafe {
        match CreateAppContainerProfile(CAGE, w!("RAVNUX Mail Viewer"), w!("Shows attached files without any rights"), None) {
            Ok(s) => Ok(Sid(s)),
            Err(_) => DeriveAppContainerSidFromAppContainerName(CAGE).map(Sid),
        }
    }
}

pub fn remove_cage() {
    // SAFETY: the text ends with a zero.
    let _ = unsafe { DeleteAppContainerProfile(CAGE) };
}

/// Lets the locked-in copy read the file of the program, and only that one.
fn let_read(file: &Path, who: &Sid) -> windows::core::Result<()> {
    let p = wide_path(file);
    // SAFETY: the lists come from Windows and are freed after use.
    unsafe {
        let (mut old, mut sd, mut new) = (std::ptr::null_mut(), PSECURITY_DESCRIPTOR::default(), std::ptr::null_mut());
        GetNamedSecurityInfoW(PCWSTR(p.as_ptr()), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, None, None, Some(&mut old), None, &mut sd).ok()?;
        let e = EXPLICIT_ACCESS_W { grfAccessPermissions: 0x0012_00a9, grfAccessMode: GRANT_ACCESS, grfInheritance: NO_INHERITANCE, Trustee: TRUSTEE_W { TrusteeForm: TRUSTEE_IS_SID, TrusteeType: TRUSTEE_IS_WELL_KNOWN_GROUP, ptstrName: PWSTR(who.0 .0 as *mut u16), ..Default::default() } };
        let r = SetEntriesInAclW(Some(&[e]), Some(old), &mut new).ok().and_then(|_| SetNamedSecurityInfoW(PCWSTR(p.as_ptr()), SE_FILE_OBJECT, DACL_SECURITY_INFORMATION, None, None, Some(new), None).ok());
        let _ = LocalFree(Some(HLOCAL(new as *mut c_void)));
        let _ = LocalFree(Some(HLOCAL(sd.0)));
        r
    }
}

/// Runs a copy of this program that has no right to anything: no files, no
/// network, no further programs. It gets `input` and has to answer in time.
pub fn locked_copy(args: &[&str], input: &[u8], limit: u64, time: Duration) -> Result<Vec<u8>, String> {
    static READABLE: std::sync::Once = std::sync::Once::new();
    let why = |e: windows::core::Error| format!("{:08X}", e.code().0);
    let me = std::env::current_exe().map_err(|e| e.to_string())?;
    let sid = cage().map_err(why)?;
    // Not possible in a folder for all users, where reading is allowed anyway.
    READABLE.call_once(|| {
        let _ = let_read(&me, &sid);
    });
    start_locked(&me, &sid, args, input, limit, time).map_err(why)?
}

fn own(h: HANDLE) -> OwnedHandle {
    // SAFETY: only used for handles that were just created.
    unsafe { OwnedHandle::from_raw_handle(h.0) }
}

fn raw(h: &OwnedHandle) -> HANDLE {
    HANDLE(h.as_raw_handle())
}

fn start_locked(me: &Path, sid: &Sid, args: &[&str], input: &[u8], limit: u64, time: Duration) -> windows::core::Result<Result<Vec<u8>, String>> {
    use std::io::Write;
    // The arguments are fixed words and numbers of this program.
    let mut line = wide(&format!("\"{}\" {}", me.display(), args.join(" ")));
    let exe = wide_path(me);
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".into());
    let mut env: Vec<u16> = wide(&format!("SystemRoot={root}"));
    env.push(0);
    let dir = wide(&root);
    // SAFETY: every value that Windows gets a pointer to lives until the end
    // of this function, and all handles are owned.
    let (child, thread, job, to, from) = unsafe {
        let sa = SECURITY_ATTRIBUTES { nLength: size_of::<SECURITY_ATTRIBUTES>() as u32, bInheritHandle: true.into(), ..Default::default() };
        let pipe = || -> windows::core::Result<(OwnedHandle, OwnedHandle)> {
            let (mut r, mut w) = (HANDLE::default(), HANDLE::default());
            CreatePipe(&mut r, &mut w, Some(&sa), 0)?;
            Ok((own(r), own(w)))
        };
        let ((in_r, in_w), (out_r, out_w)) = (pipe()?, pipe()?);
        for h in [&in_w, &out_r] {
            SetHandleInformation(raw(h), HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0))?;
        }
        let job = own(CreateJobObjectW(None, None)?);
        let mut l = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        l.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS | JOB_OBJECT_LIMIT_PROCESS_MEMORY | JOB_OBJECT_LIMIT_PROCESS_TIME | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        l.BasicLimitInformation.ActiveProcessLimit = 1;
        l.BasicLimitInformation.PerProcessUserTimeLimit = 25 * 10_000_000;
        l.ProcessMemoryLimit = if cfg!(target_pointer_width = "64") { 2_500_000_000u64 as usize } else { 1_400_000_000 };
        SetInformationJobObject(raw(&job), JobObjectExtendedLimitInformation, &l as *const _ as *const c_void, size_of_val(&l) as u32)?;
        let u = JOBOBJECT_BASIC_UI_RESTRICTIONS { UIRestrictionsClass: JOB_OBJECT_UILIMIT(0xff) };
        SetInformationJobObject(raw(&job), JobObjectBasicUIRestrictions, &u as *const _ as *const c_void, size_of_val(&u) as u32)?;

        let mut need = 0;
        let _ = InitializeProcThreadAttributeList(None, 4, None, &mut need);
        let mut mem = vec![0usize; need.div_ceil(size_of::<usize>())];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(mem.as_mut_ptr() as *mut c_void);
        InitializeProcThreadAttributeList(Some(list), 4, None, &mut need)?;
        let put = |k: u32, p: *const c_void, n: usize| UpdateProcThreadAttribute(list, 0, k as usize, Some(p), n, None, None);
        let caps = SECURITY_CAPABILITIES { AppContainerSid: sid.0, ..Default::default() };
        let pass = [raw(&in_r), raw(&out_w)];
        // PROCESS_CREATION_CHILD_PROCESS_RESTRICTED
        let alone = 1u32;
        // No old extension points, no code made at run time, no foreign fonts,
        // no libraries from the network or from places anybody may write to.
        let strict: u64 = 1 << 32 | 1 << 36 | 1 << 48 | 1 << 52 | 1 << 56 | 1 << 60;
        put(PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, &caps as *const _ as *const c_void, size_of_val(&caps))?;
        put(PROC_THREAD_ATTRIBUTE_HANDLE_LIST, pass.as_ptr() as *const c_void, size_of_val(&pass))?;
        put(PROC_THREAD_ATTRIBUTE_CHILD_PROCESS_POLICY, &alone as *const _ as *const c_void, 4)?;
        put(PROC_THREAD_ATTRIBUTE_MITIGATION_POLICY, &strict as *const _ as *const c_void, 8)?;

        let mut si = STARTUPINFOEXW { lpAttributeList: list, ..Default::default() };
        si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
        si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
        si.StartupInfo.hStdInput = pass[0];
        si.StartupInfo.hStdOutput = pass[1];
        let mut pi = PROCESS_INFORMATION::default();
        let r = CreateProcessW(PCWSTR(exe.as_ptr()), Some(PWSTR(line.as_mut_ptr())), None, None, true, EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT | CREATE_SUSPENDED | CREATE_NO_WINDOW, Some(env.as_ptr() as *const c_void), PCWSTR(dir.as_ptr()), &si.StartupInfo, &mut pi);
        DeleteProcThreadAttributeList(list);
        r?;
        (own(pi.hProcess), own(pi.hThread), job, in_w, out_r)
    };
    // SAFETY: the handles are open.
    unsafe {
        // Inside of a foreign job Windows does not take limits for windows. The
        // copy has none, so the job is used without them there.
        let first = AssignProcessToJobObject(raw(&job), raw(&child));
        let second = first.or_else(|_| {
            let u = JOBOBJECT_BASIC_UI_RESTRICTIONS::default();
            SetInformationJobObject(raw(&job), JobObjectBasicUIRestrictions, &u as *const _ as *const c_void, size_of_val(&u) as u32)?;
            AssignProcessToJobObject(raw(&job), raw(&child))
        });
        if let Err(e) = second {
            let _ = TerminateProcess(raw(&child), 1);
            return Err(e);
        }
        ResumeThread(raw(&thread));
    }
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut b = Vec::new();
        let r = std::fs::File::from(from).take(limit).read_to_end(&mut b).is_ok();
        let _ = tx.send(r.then_some(b));
    });
    // The copy reads everything before it answers, so this cannot jam.
    let mut to = std::fs::File::from(to);
    let sent = to.write_all(input).is_ok();
    drop(to);
    let r = if sent { rx.recv_timeout(time).ok().flatten() } else { None };
    let mut code = 0;
    // SAFETY: ending the job ends the copy, whatever it is doing.
    unsafe {
        if r.as_ref().is_some_and(Vec::is_empty) {
            WaitForSingleObject(raw(&child), 2_000);
            let _ = GetExitCodeProcess(raw(&child), &mut code);
        }
        let _ = TerminateJobObject(raw(&job), 1);
    }
    Ok(match r {
        Some(b) if !b.is_empty() => Ok(b),
        // The copy did start, but there is nothing to see in this file.
        Some(_) if code == 1 => Ok(Vec::new()),
        _ => Err(format!("{code:X}")),
    })
}

/// Whether this process really is locked in. Nothing is taken on trust: if
/// Windows did not take the rights away, no file is looked at.
pub fn is_locked() -> bool {
    // SAFETY: the buffers have the sizes that are handed over.
    let caged = unsafe {
        let mut t = HANDLE::default();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t).is_err() {
            return false;
        }
        let t = own(t);
        let (mut yes, mut n) = (0u32, 0u32);
        if GetTokenInformation(raw(&t), TokenIsAppContainer, Some(&mut yes as *mut u32 as *mut c_void), 4, &mut n).is_err() || yes == 0 {
            return false;
        }
        // Without any extra right, so also without the one for the network.
        let mut b = vec![0u64; 1_024];
        GetTokenInformation(raw(&t), TokenCapabilities, Some(b.as_mut_ptr() as *mut c_void), 8_192, &mut n).is_ok() && *(b.as_ptr() as *const u32) == 0
    };
    // An address that belongs to nobody. Windows has to refuse at once; an
    // answer from the network or silence means that something got out.
    use std::io::ErrorKind::{HostUnreachable, NetworkDown, NetworkUnreachable, PermissionDenied};
    let mute = || std::net::TcpStream::connect_timeout(&([192, 0, 2, 1], 9).into(), Duration::from_millis(700)).is_err_and(|e| matches!(e.kind(), PermissionDenied | NetworkDown | NetworkUnreachable | HostUnreachable));
    caged && mute() && std::fs::read_dir("C:\\Users\\Public\\Documents").is_err()
}

#[cfg(test)]
mod tests {
    /// Prints what Windows says, to compare it with `ipconfig /all`.
    #[test]
    #[ignore = "needs a network"]
    fn dns_servers() {
        println!("{:?} {:?}", ipconfig::get_adapters().map(|l| l.iter().map(|a| (a.friendly_name().to_owned(), a.oper_status(), a.dns_servers().to_vec())).collect::<Vec<_>>()), super::simple_dns_servers());
        assert!(!super::dns_servers().is_empty());
    }
}
