use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use pastegrab_app::ports::{Phase, Progress, View, ViewUpdate};
use pastegrab_domain::job::JobId;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Tells the window that updates wait for it.
pub(super) const WM_CORE: u32 = WM_APP + 1;

/// The core's updates for the window. They queue up here, and the window drains them on its own
/// thread; one posted message stands for any number of them.
#[derive(Debug, Default)]
pub struct WinView {
    window: AtomicUsize,
    updates: Mutex<Vec<ViewUpdate>>,
    progress: Mutex<Vec<(JobId, Phase, Progress)>>,
    staged_update: Mutex<Option<String>>,
    links: Mutex<Vec<ToolbarLink>>,
    posted: AtomicBool,
}

/// A page a browser's toolbar button sent, with the extension session that sent it.
pub(super) type ToolbarLink = (String, Option<String>);

pub(super) type Drained = (
    Vec<ViewUpdate>,
    Vec<(JobId, Phase, Progress)>,
    Option<String>,
);

impl WinView {
    /// Announces that a newer version was staged in the background and is ready to restart into.
    pub fn notify_update_ready(&self, version: String) {
        *lock(&self.staged_update) = Some(version);
        self.wake();
    }

    /// Hands a page from a browser's toolbar button to the window, which downloads it through
    /// that browser.
    pub fn enqueue_from_bridge(&self, url: String, peer_id: Option<String>) {
        lock(&self.links).push((url, peer_id));
        self.wake();
    }

    pub(super) fn take_links(&self) -> Vec<ToolbarLink> {
        std::mem::take(&mut *lock(&self.links))
    }

    pub(super) fn attach(&self, window: HWND) {
        self.window.store(window.0.addr(), Ordering::Release);
        self.wake();
    }

    pub(super) fn drain(&self) -> Drained {
        self.posted.store(false, Ordering::Release);
        let updates = std::mem::take(&mut *lock(&self.updates));
        let progress = std::mem::take(&mut *lock(&self.progress));
        let staged = lock(&self.staged_update).take();
        (updates, progress, staged)
    }

    fn wake(&self) {
        let window = self.window.load(Ordering::Acquire);
        if window == 0 || self.posted.swap(true, Ordering::AcqRel) {
            return;
        }
        let hwnd = HWND(std::ptr::without_provenance_mut(window));
        // SAFETY: posting only queues a message; a window that is gone makes the call fail.
        let _ = unsafe { PostMessageW(Some(hwnd), WM_CORE, WPARAM(0), LPARAM(0)) };
    }
}

impl View for WinView {
    fn apply(&self, update: ViewUpdate) {
        lock(&self.updates).push(update);
        self.wake();
    }

    fn progress(&self, id: JobId, phase: Phase, progress: Progress) {
        {
            let mut latest = lock(&self.progress);
            match latest.iter_mut().find(|(job, ..)| *job == id) {
                Some(slot) => *slot = (id, phase, progress),
                None => latest.push((id, phase, progress)),
            }
        }
        self.wake();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
