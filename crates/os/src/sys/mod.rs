use std::sync::{Mutex, MutexGuard, PoisonError};

#[cfg(unix)]
mod unix;
#[cfg(windows)]
mod win;

#[cfg(unix)]
pub(crate) use unix::{
    Contained, configure, detected_browsers, gpu_names, harden_dll_search, mark_downloaded,
    move_no_replace, quiet_child_errors, register_native_messaging, short_path, system_proxy,
    unregister_native_messaging,
};
#[cfg(windows)]
pub(crate) use win::{
    Contained, configure, detected_browsers, gpu_names, harden_dll_search, mark_downloaded,
    move_no_replace, quiet_child_errors, register_native_messaging, short_path, system_proxy,
    unregister_native_messaging,
};

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
