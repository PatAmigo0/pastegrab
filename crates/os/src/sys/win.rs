#![allow(unsafe_code)]

use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
use std::os::windows::process::{ChildExt, CommandExt};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};

use pastegrab_app::ports::Exit;
use pastegrab_domain::network::{
    DetectedBrowser, ProxyUrl, browser_id_from_progid, parse_win_proxy_server,
};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Gdi::{
    DISPLAY_DEVICE_MIRRORING_DRIVER, DISPLAY_DEVICEW, EnumDisplayDevicesW,
};
use windows::Win32::Storage::FileSystem::{GetShortPathNameW, MOVEFILE_WRITE_THROUGH, MoveFileExW};
use windows::Win32::System::Diagnostics::Debug::{
    GetErrorMode, SEM_FAILCRITICALERRORS, SetErrorMode, THREAD_ERROR_MODE,
};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::LibraryLoader::{
    LOAD_LIBRARY_SEARCH_SYSTEM32, SetDefaultDllDirectories,
};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_READ, KEY_SET_VALUE, REG_DWORD,
    REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteKeyW,
    RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::Win32::System::Threading::{
    BELOW_NORMAL_PRIORITY_CLASS, CREATE_NO_WINDOW, CREATE_SUSPENDED, ResumeThread,
};
use windows::core::{HSTRING, PCWSTR, w};

use super::lock;

pub(crate) fn harden_dll_search() -> io::Result<()> {
    // SAFETY: a flag argument and no pointers.
    unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_SYSTEM32) }.map_err(io::Error::from)
}

/// Children inherit this, and a missing DLL then fails with an exit code instead of a dialog.
pub(crate) fn quiet_child_errors() {
    // SAFETY: flag arguments and no pointers.
    unsafe {
        let mode = THREAD_ERROR_MODE(GetErrorMode());
        SetErrorMode(mode | SEM_FAILCRITICALERRORS);
    }
}

/// The child starts suspended, so nothing it spawns runs before the job owns it.
pub(crate) fn configure(command: &mut Command, low_priority: bool) {
    let mut flags = CREATE_SUSPENDED | CREATE_NO_WINDOW;
    if low_priority {
        flags |= BELOW_NORMAL_PRIORITY_CLASS;
    }
    command.creation_flags(flags.0);
}

pub(crate) struct Contained {
    child: Child,
    job: Arc<Mutex<Option<OwnedHandle>>>,
}

impl Contained {
    pub(crate) fn new(mut child: Child) -> io::Result<Self> {
        match contain(&child) {
            Ok(job) => Ok(Self {
                child,
                job: Arc::new(Mutex::new(Some(job))),
            }),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                Err(e)
            }
        }
    }

    pub(crate) fn killer(&self) -> Killer {
        Killer(Arc::clone(&self.job))
    }

    pub(crate) fn wait(mut self) -> io::Result<Exit> {
        let status = self.child.wait()?;
        // Closing the job ends whatever the child left running.
        drop(lock(&self.job).take());
        Ok(Exit {
            code: status.code(),
        })
    }
}

impl Drop for Contained {
    fn drop(&mut self) {
        if let Some(job) = lock(&self.job).take() {
            terminate(&job);
        }
    }
}

#[derive(Clone)]
pub(crate) struct Killer(Arc<Mutex<Option<OwnedHandle>>>);

impl Killer {
    pub(crate) fn kill(&self) {
        if let Some(job) = &*lock(&self.0) {
            terminate(job);
        }
    }
}

fn contain(child: &Child) -> io::Result<OwnedHandle> {
    // SAFETY: the handle is new, and `OwnedHandle` closes it exactly once.
    let job = unsafe { OwnedHandle::from_raw_handle(CreateJobObjectW(None, PCWSTR::null())?.0) };
    let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
    limits.BasicLimitInformation.LimitFlags =
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
    let size = u32::try_from(size_of_val(&limits)).map_err(io::Error::other)?;
    // SAFETY: `limits` outlives the call and `size` is its size; both handles are open.
    unsafe {
        SetInformationJobObject(
            raw(&job),
            JobObjectExtendedLimitInformation,
            (&raw const limits).cast(),
            size,
        )?;
        AssignProcessToJobObject(raw(&job), HANDLE(child.as_raw_handle()))?;
    }
    // SAFETY: the main thread's handle stays open while `child` lives.
    if unsafe { ResumeThread(HANDLE(child.main_thread_handle().as_raw_handle())) } == u32::MAX {
        return Err(io::Error::last_os_error());
    }
    Ok(job)
}

fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

fn terminate(job: &OwnedHandle) {
    // SAFETY: the job's handle stays open while `job` is borrowed.
    let _ = unsafe { TerminateJobObject(raw(job), 1) };
}

/// Without `MOVEFILE_REPLACE_EXISTING` an existing target fails the move, and without
/// `MOVEFILE_COPY_ALLOWED` so does another volume.
pub(crate) fn move_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    let (from, to) = (HSTRING::from(from), HSTRING::from(to));
    // SAFETY: both strings are NUL-terminated and outlive the call.
    unsafe { MoveFileExW(&from, &to, MOVEFILE_WRITE_THROUGH) }.map_err(io::Error::from)
}

pub(crate) fn short_path(path: &Path) -> PathBuf {
    let long = HSTRING::from(path);
    // SAFETY: with no buffer the call only returns the length, terminator included.
    let needed = unsafe { GetShortPathNameW(&long, None) };
    let Ok(len) = usize::try_from(needed) else {
        return path.to_owned();
    };
    let mut buf = vec![0; len];
    // SAFETY: `buf` holds `len` units and outlives the call.
    let written = unsafe { GetShortPathNameW(&long, Some(&mut buf)) };
    match usize::try_from(written) {
        Ok(n) if n > 0 && n < buf.len() => PathBuf::from(OsString::from_wide(&buf[..n])),
        _ => path.to_owned(),
    }
}

pub(crate) fn mark_downloaded(file: &Path) {
    let mut stream = OsString::from(file);
    stream.push(":Zone.Identifier");
    // FAT volumes have no alternate streams, and the file works without the mark.
    let _ = fs::write(stream, "[ZoneTransfer]\r\nZoneId=3\r\n");
}

/// Reads the enabled `WinINET` proxy from HKCU, falling back to standard proxy env variables.
pub(crate) fn system_proxy() -> Option<ProxyUrl> {
    if let Some(proxy) = wininet_proxy() {
        return Some(proxy);
    }
    for name in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        if let Ok(value) = std::env::var(name)
            && let Ok(url) = ProxyUrl::parse(&value)
        {
            return Some(url);
        }
    }
    None
}

fn wininet_proxy() -> Option<ProxyUrl> {
    let mut key = HKEY::default();
    // SAFETY: `key` is closed before returning; the registry path is static.
    let opened = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Internet Settings"),
            Some(0),
            KEY_READ,
            &raw mut key,
        )
    };
    if opened.is_err() {
        return None;
    }
    let enabled = query_dword(key, w!("ProxyEnable")) == Some(1);
    let server = if enabled {
        query_string(key, w!("ProxyServer"))
    } else {
        None
    };
    // SAFETY: `key` was opened above and is closed once here.
    let _ = unsafe { RegCloseKey(key) };
    server.as_deref().and_then(parse_win_proxy_server)
}

fn query_dword(key: HKEY, name: PCWSTR) -> Option<u32> {
    let mut kind = REG_VALUE_TYPE::default();
    let mut value = 0_u32;
    let mut len = u32::try_from(size_of::<u32>()).ok()?;
    // SAFETY: `value` holds `len` writable bytes for this call.
    let status = unsafe {
        RegQueryValueExW(
            key,
            name,
            None,
            Some(&raw mut kind),
            Some((&raw mut value).cast::<u8>()),
            Some(&raw mut len),
        )
    };
    (status.is_ok() && kind == REG_DWORD).then_some(value)
}

fn query_string(key: HKEY, name: PCWSTR) -> Option<String> {
    let mut kind = REG_VALUE_TYPE::default();
    let mut len = 0_u32;
    // SAFETY: queries only the required byte length.
    let probe = unsafe {
        RegQueryValueExW(
            key,
            name,
            None,
            Some(&raw mut kind),
            None,
            Some(&raw mut len),
        )
    };
    if probe.is_err() || kind != REG_SZ || len == 0 || len > 16 * 1024 {
        return None;
    }
    let units = usize::try_from(len).ok()?.div_ceil(2);
    let mut buf = vec![0_u16; units];
    let mut byte_len = u32::try_from(units * 2).ok()?;
    // SAFETY: `buf` holds `byte_len` writable bytes for this call.
    let read = unsafe {
        RegQueryValueExW(
            key,
            name,
            None,
            Some(&raw mut kind),
            Some(buf.as_mut_ptr().cast::<u8>()),
            Some(&raw mut byte_len),
        )
    };
    if read.is_err() || kind != REG_SZ {
        return None;
    }
    let end = buf.iter().position(|&unit| unit == 0).unwrap_or(buf.len());
    Some(String::from_utf16_lossy(&buf[..end]))
}

/// Scans installed Windows browser profile folders and marks the OS default HTTP browser first.
pub(crate) fn detected_browsers() -> Vec<DetectedBrowser> {
    let default_id = default_browser_id();
    let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
    let roaming = std::env::var_os("APPDATA").map(PathBuf::from);
    let mut found = Vec::new();

    let mut check = |id: &str, label: &str, arg: String, dir: Option<PathBuf>| {
        if dir.is_some_and(|p| p.is_dir()) {
            found.push(DetectedBrowser {
                id: id.to_owned(),
                label: label.to_owned(),
                ytdlp_arg: arg,
                is_default: default_id == Some(id),
            });
        }
    };

    check(
        "chrome",
        "Google Chrome",
        "chrome".to_owned(),
        local.as_ref().map(|d| d.join(r"Google\Chrome\User Data")),
    );
    if let Some(yandex_root) = local
        .as_ref()
        .map(|d| d.join(r"Yandex\YandexBrowser\User Data"))
        .filter(|p| p.is_dir())
    {
        let profile = yandex_root.join("Default");
        let target = if profile.is_dir() {
            profile
        } else {
            yandex_root
        };
        check(
            "yandex",
            "Яндекс Браузер",
            format!("chromium:{}", target.display()),
            Some(target),
        );
    }
    check(
        "firefox",
        "Firefox",
        "firefox".to_owned(),
        roaming
            .as_ref()
            .map(|d| d.join(r"Mozilla\Firefox\Profiles")),
    );
    check(
        "edge",
        "Microsoft Edge",
        "edge".to_owned(),
        local.as_ref().map(|d| d.join(r"Microsoft\Edge\User Data")),
    );
    check(
        "opera",
        "Opera",
        "opera".to_owned(),
        roaming
            .as_ref()
            .map(|d| d.join(r"Opera Software\Opera Stable")),
    );
    check(
        "brave",
        "Brave",
        "brave".to_owned(),
        local
            .as_ref()
            .map(|d| d.join(r"BraveSoftware\Brave-Browser\User Data")),
    );
    check(
        "vivaldi",
        "Vivaldi",
        "vivaldi".to_owned(),
        local.as_ref().map(|d| d.join(r"Vivaldi\User Data")),
    );
    check(
        "chromium",
        "Chromium",
        "chromium".to_owned(),
        local.as_ref().map(|d| d.join(r"Chromium\User Data")),
    );

    found.sort_by_key(|b| !b.is_default);
    found
}

fn default_browser_id() -> Option<&'static str> {
    let mut key = HKEY::default();
    // SAFETY: `key` is closed before returning; the registry path is static.
    let opened = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\http\UserChoice"),
            Some(0),
            KEY_READ,
            &raw mut key,
        )
    };
    if opened.is_err() {
        return None;
    }
    let prog_id = query_string(key, w!("ProgId"));
    // SAFETY: `key` was opened above and is closed once here.
    let _ = unsafe { RegCloseKey(key) };
    prog_id.as_deref().and_then(browser_id_from_progid)
}

#[derive(Clone, Copy)]
enum HostFamily {
    Chromium,
    Firefox,
}

/// Where each browser looks for this user's native messaging hosts; Opera reads Chrome's key.
const NATIVE_HOST_KEYS: [(&str, HostFamily); 7] = [
    (
        r"Software\Google\Chrome\NativeMessagingHosts",
        HostFamily::Chromium,
    ),
    (
        r"Software\Microsoft\Edge\NativeMessagingHosts",
        HostFamily::Chromium,
    ),
    (
        r"Software\BraveSoftware\Brave-Browser\NativeMessagingHosts",
        HostFamily::Chromium,
    ),
    (
        r"Software\Yandex\YandexBrowser\NativeMessagingHosts",
        HostFamily::Chromium,
    ),
    (
        r"Software\Vivaldi\NativeMessagingHosts",
        HostFamily::Chromium,
    ),
    (
        r"Software\Chromium\NativeMessagingHosts",
        HostFamily::Chromium,
    ),
    (
        r"Software\Mozilla\NativeMessagingHosts",
        HostFamily::Firefox,
    ),
];

pub(crate) fn register_native_messaging(
    host: &str,
    chromium_manifest: &Path,
    firefox_manifest: &Path,
) -> io::Result<()> {
    let mut first_error = None;
    for (base, family) in NATIVE_HOST_KEYS {
        let manifest = match family {
            HostFamily::Chromium => chromium_manifest,
            HostFamily::Firefox => firefox_manifest,
        };
        if let Err(e) = set_default_value(&format!(r"{base}\{host}"), manifest) {
            first_error.get_or_insert(e);
        }
    }
    first_error.map_or(Ok(()), Err)
}

pub(crate) fn unregister_native_messaging(host: &str) {
    for (base, _) in NATIVE_HOST_KEYS {
        let subkey = HSTRING::from(format!(r"{base}\{host}"));
        // SAFETY: `subkey` outlives the call; a missing key only returns an error.
        let _ = unsafe { RegDeleteKeyW(HKEY_CURRENT_USER, &subkey) };
    }
}

/// Points the default value of `HKCU\<subkey>` at `path`, writing only when it differs.
fn set_default_value(subkey: &str, path: &Path) -> io::Result<()> {
    let subkey = HSTRING::from(subkey);
    let mut key = HKEY::default();
    // SAFETY: `key` is closed below; the strings outlive the call.
    unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            &subkey,
            Some(0),
            PCWSTR::null(),
            REG_OPTION_NON_VOLATILE,
            KEY_QUERY_VALUE | KEY_SET_VALUE,
            None,
            &raw mut key,
            None,
        )
    }
    .ok()
    .map_err(io::Error::from)?;
    let wanted = path.to_string_lossy();
    let result = if query_string(key, PCWSTR::null()).as_deref() == Some(wanted.as_ref()) {
        Ok(())
    } else {
        let bytes: Vec<u8> = path
            .as_os_str()
            .encode_wide()
            .chain(Some(0))
            .flat_map(u16::to_le_bytes)
            .collect();
        // SAFETY: `bytes` holds a NUL-terminated UTF-16 string for this call.
        unsafe { RegSetValueExW(key, PCWSTR::null(), Some(0), REG_SZ, Some(&bytes)) }
            .ok()
            .map_err(io::Error::from)
    };
    // SAFETY: `key` was created above and is closed once here.
    let _ = unsafe { RegCloseKey(key) };
    result
}

/// Lists deduplicated non-mirroring GPU adapter names from `EnumDisplayDevicesW`.
pub(crate) fn gpu_names() -> Vec<String> {
    let mut names = Vec::new();
    for idx in 0_u32..32 {
        let mut dev = DISPLAY_DEVICEW {
            cb: u32::try_from(size_of::<DISPLAY_DEVICEW>()).unwrap_or(u32::MAX),
            ..Default::default()
        };
        // SAFETY: `dev.cb` is set and `dev` outlives the query.
        let ok = unsafe { EnumDisplayDevicesW(None, idx, &raw mut dev, 0) }.as_bool();
        if !ok {
            break;
        }
        if dev.StateFlags.0 & DISPLAY_DEVICE_MIRRORING_DRIVER.0 != 0 {
            continue;
        }
        let end = dev
            .DeviceString
            .iter()
            .position(|&u| u == 0)
            .unwrap_or(dev.DeviceString.len());
        let name = String::from_utf16_lossy(&dev.DeviceString[..end])
            .trim()
            .to_owned();
        if !name.is_empty() && !names.contains(&name) {
            names.push(name);
        }
    }
    names
}
