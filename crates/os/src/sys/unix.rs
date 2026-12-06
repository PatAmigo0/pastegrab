#![allow(unsafe_code)]

use std::fs;
use std::io;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command};
use std::sync::{Arc, Mutex};

use pastegrab_app::ports::Exit;
use rustix::process::{Pid, Signal, WaitId, WaitIdOptions, kill_process_group, waitid};

use super::lock;

#[expect(clippy::unnecessary_wraps, reason = "matches the Windows version")]
pub(crate) const fn harden_dll_search() -> io::Result<()> {
    Ok(())
}

pub(crate) const fn quiet_child_errors() {}

pub(crate) fn configure(command: &mut Command, low_priority: bool) {
    command.process_group(0);
    #[cfg(target_os = "linux")]
    {
        let setup = move || -> io::Result<()> {
            // The child dies with the thread that started it, so it can't outlive pastegrab.
            rustix::process::set_parent_process_death_signal(Some(Signal::KILL))?;
            if low_priority {
                rustix::process::setpriority_process(None, 10)?;
            }
            Ok(())
        };
        // SAFETY: `setup` runs between fork and exec and only makes the prctl and setpriority
        // system calls, which neither allocate nor take locks.
        unsafe { command.pre_exec(setup) };
    }
    #[cfg(not(target_os = "linux"))]
    let _ = low_priority;
}

pub(crate) struct Contained {
    child: Child,
    group: Arc<Mutex<Option<Pid>>>,
}

impl Contained {
    #[expect(clippy::unnecessary_wraps, reason = "matches the Windows version")]
    pub(crate) fn new(child: Child) -> io::Result<Self> {
        let group = Arc::new(Mutex::new(Some(Pid::from_child(&child))));
        Ok(Self { child, group })
    }

    pub(crate) fn killer(&self) -> Killer {
        Killer(Arc::clone(&self.group))
    }

    pub(crate) fn wait(mut self) -> io::Result<Exit> {
        let pid = Pid::from_child(&self.child);
        // An exited but unreaped child keeps its group id from being reused until disarm.
        while let Err(rustix::io::Errno::INTR) = waitid(
            WaitId::Pid(pid),
            WaitIdOptions::EXITED | WaitIdOptions::NOWAIT,
        ) {}
        disarm(&self.group);
        let status = self.child.wait()?;
        Ok(Exit {
            code: status.code(),
        })
    }
}

impl Drop for Contained {
    fn drop(&mut self) {
        disarm(&self.group);
        let _ = self.child.wait();
    }
}

#[derive(Clone)]
pub(crate) struct Killer(Arc<Mutex<Option<Pid>>>);

impl Killer {
    pub(crate) fn kill(&self) {
        if let Some(pid) = *lock(&self.0) {
            let _ = kill_process_group(pid, Signal::KILL);
        }
    }
}

fn disarm(group: &Mutex<Option<Pid>>) {
    if let Some(pid) = lock(group).take() {
        let _ = kill_process_group(pid, Signal::KILL);
    }
}

/// A hard link fails when `to` exists, which makes it a rename that never replaces.
pub(crate) fn move_no_replace(from: &Path, to: &Path) -> io::Result<()> {
    use io::ErrorKind::{AlreadyExists, NotFound};
    match fs::hard_link(from, to) {
        Ok(()) => {
            // A leftover old name goes with the work folder.
            let _ = fs::remove_file(from);
            Ok(())
        }
        Err(e) if matches!(e.kind(), AlreadyExists | NotFound) => Err(e),
        // Volumes without hard links, such as FAT, get a check and a rename that a race can beat.
        Err(_) if to.symlink_metadata().is_ok() => Err(AlreadyExists.into()),
        Err(_) => fs::rename(from, to),
    }
}

pub(crate) const fn mark_downloaded(_file: &Path) {}

pub(crate) fn short_path(path: &Path) -> std::path::PathBuf {
    path.to_owned()
}

pub(crate) fn system_proxy() -> Option<pastegrab_domain::network::ProxyUrl> {
    for name in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        if let Ok(value) = std::env::var(name)
            && let Ok(url) = pastegrab_domain::network::ProxyUrl::parse(&value)
        {
            return Some(url);
        }
    }
    None
}

pub(crate) fn detected_browsers() -> Vec<pastegrab_domain::network::DetectedBrowser> {
    let Some(home) = std::env::home_dir() else {
        return Vec::new();
    };
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(std::path::PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".config"));
    let candidates = [
        (
            "firefox",
            "Firefox",
            "firefox",
            home.join(".mozilla/firefox"),
        ),
        (
            "chrome",
            "Google Chrome",
            "chrome",
            config.join("google-chrome"),
        ),
        ("chromium", "Chromium", "chromium", config.join("chromium")),
        (
            "brave",
            "Brave",
            "brave",
            config.join("BraveSoftware/Brave-Browser"),
        ),
        ("vivaldi", "Vivaldi", "vivaldi", config.join("vivaldi")),
        ("opera", "Opera", "opera", config.join("opera")),
    ];
    let mut found = Vec::new();
    for (id, label, arg, dir) in candidates {
        if dir.is_dir() {
            found.push(pastegrab_domain::network::DetectedBrowser {
                id: id.to_owned(),
                label: label.to_owned(),
                ytdlp_arg: arg.to_owned(),
                is_default: found.is_empty(),
            });
        }
    }
    found
}

pub(crate) const fn gpu_names() -> Vec<String> {
    Vec::new()
}

#[expect(clippy::unnecessary_wraps, reason = "matches the Windows version")]
pub(crate) const fn register_native_messaging(
    _host: &str,
    _chromium_manifest: &Path,
    _firefox_manifest: &Path,
) -> io::Result<()> {
    Ok(())
}

pub(crate) const fn unregister_native_messaging(_host: &str) {}
