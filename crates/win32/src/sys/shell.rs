use std::path::{Path, PathBuf};

use pastegrab_i18n::RU;
use windows::Win32::Foundation::{GlobalFree, HANDLE, HGLOBAL, HINSTANCE, HWND};
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    SetClipboardData,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::CF_UNICODETEXT;
use windows::Win32::UI::Shell::{
    FILEOPENDIALOGOPTIONS, FOLDERID_Downloads, FOLDERID_Videos, FOS_FORCEFILESYSTEM,
    FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem, KF_FLAG_DEFAULT,
    SHCreateItemFromParsingName, SHGetKnownFolderPath, SIGDN_FILESYSPATH, ShellExecuteW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GetSystemMetrics, IDYES, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK, MB_YESNO,
    MESSAGEBOX_STYLE, MessageBoxW, SM_CYSCREEN, SW_SHOWNORMAL,
};
use windows::Win32::UI::WindowsAndMessaging::{
    HICON, IMAGE_ICON, LR_SHARED, LoadImageW, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON,
    SYSTEM_METRICS_INDEX,
};
use windows::core::{HSTRING, PCWSTR, PWSTR, w};

/// The exe icon's resource id, which `winres` gives it.
const ICON: PCWSTR = PCWSTR(std::ptr::without_provenance(1));

/// The exe icon at the system's icon size.
pub(super) fn icon() -> HICON {
    load_icon(SM_CXICON, SM_CYICON)
}

/// The exe icon at the size of title bars and the tray.
pub(super) fn small_icon() -> HICON {
    load_icon(SM_CXSMICON, SM_CYSMICON)
}

fn load_icon(width: SYSTEM_METRICS_INDEX, height: SYSTEM_METRICS_INDEX) -> HICON {
    // SAFETY: plain queries, and an icon the system shares and frees with the process.
    unsafe {
        let Ok(module) = GetModuleHandleW(None) else {
            return HICON::default();
        };
        let (width, height) = (GetSystemMetrics(width), GetSystemMetrics(height));
        LoadImageW(
            Some(HINSTANCE(module.0)),
            ICON,
            IMAGE_ICON,
            width,
            height,
            LR_SHARED,
        )
        .map_or_default(|handle| HICON(handle.0))
    }
}

/// The person's Videos folder.
#[must_use]
pub fn videos_folder() -> Option<PathBuf> {
    // SAFETY: the returned buffer is ours to free, which `owned` does.
    let path = unsafe { SHGetKnownFolderPath(&FOLDERID_Videos, KF_FLAG_DEFAULT, None) }.ok()?;
    Some(PathBuf::from(owned(path)))
}

/// The person's Downloads folder.
#[must_use]
pub fn downloads_folder() -> Option<PathBuf> {
    // SAFETY: the returned buffer is ours to free, which `owned` does.
    let path = unsafe { SHGetKnownFolderPath(&FOLDERID_Downloads, KF_FLAG_DEFAULT, None) }.ok()?;
    Some(PathBuf::from(owned(path)))
}

/// The height of the primary screen in pixels.
#[must_use]
pub fn screen_height() -> u32 {
    // SAFETY: a plain query without pointers.
    u32::try_from(unsafe { GetSystemMetrics(SM_CYSCREEN) }).unwrap_or(768)
}

/// A message box for a problem that leaves no window to show it in.
pub fn alert(text: &str) {
    message_box(None, RU.window_title, text, MB_OK | MB_ICONERROR);
}

/// A yes-or-no question in a message box of its own; `true` for yes.
#[must_use]
pub fn ask(title: &str, text: &str) -> bool {
    message_box(None, title, text, MB_YESNO | MB_ICONQUESTION) == IDYES.0
}

/// A yes-or-no question owned by `owner`; `true` for yes.
pub(super) fn ask_owned(owner: HWND, title: &str, text: &str) -> bool {
    message_box(Some(owner), title, text, MB_YESNO | MB_ICONQUESTION) == IDYES.0
}

/// News in a message box of its own.
pub fn inform(title: &str, text: &str) {
    message_box(None, title, text, MB_OK | MB_ICONINFORMATION);
}

/// News in a message box owned by `owner`.
pub(super) fn inform_owned(owner: HWND, title: &str, text: &str) {
    message_box(Some(owner), title, text, MB_OK | MB_ICONINFORMATION);
}

fn message_box(owner: Option<HWND>, title: &str, text: &str, style: MESSAGEBOX_STYLE) -> i32 {
    let (text, title) = (HSTRING::from(text), HSTRING::from(title));
    // SAFETY: both strings outlive the call.
    unsafe { MessageBoxW(owner, &text, &title, style) }.0
}

/// Opens a file or folder the way Explorer would.
pub(super) fn open(path: &Path) {
    let path = HSTRING::from(path);
    // SAFETY: the string outlives the call; Windows owns whatever starts.
    unsafe { ShellExecuteW(None, w!("open"), &path, None, None, SW_SHOWNORMAL) };
}

/// Shows `file` selected in an Explorer window of its folder.
pub(super) fn show_in_folder(file: &Path) {
    let select = HSTRING::from(format!("/select,\"{}\"", file.display()));
    // SAFETY: the strings outlive the call; Windows owns the Explorer it starts.
    unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            w!("explorer.exe"),
            &select,
            None,
            SW_SHOWNORMAL,
        )
    };
}

/// The clipboard's text, if it holds any.
pub(super) fn clipboard_text(owner: HWND) -> Option<String> {
    let format = u32::from(CF_UNICODETEXT.0);
    // SAFETY: the clipboard is opened and closed here, and the locked text is copied before the
    // lock is released.
    unsafe {
        IsClipboardFormatAvailable(format).ok()?;
        OpenClipboard(Some(owner)).ok()?;
        let text = GetClipboardData(format).ok().and_then(|data| {
            let memory = HGLOBAL(data.0);
            let units = GlobalLock(memory).cast::<u16>();
            if units.is_null() {
                return None;
            }
            let text = PCWSTR(units).to_string().ok();
            let _ = GlobalUnlock(memory);
            text
        });
        let _ = CloseClipboard();
        text
    }
}

/// Copies UTF-16 `text` into the Windows clipboard; returns `true` on success.
pub(super) fn set_clipboard_text(owner: HWND, text: &str) -> bool {
    let units: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let bytes = units.len().saturating_mul(size_of::<u16>());
    let format = u32::from(CF_UNICODETEXT.0);
    // SAFETY: allocates moveable global memory, copies `units`, hands ownership to Windows on
    // `SetClipboardData` success or frees it on error, and always closes the clipboard.
    unsafe {
        if OpenClipboard(Some(owner)).is_err() {
            return false;
        }
        let _ = EmptyClipboard();
        let Ok(mem) = GlobalAlloc(GMEM_MOVEABLE, bytes) else {
            let _ = CloseClipboard();
            return false;
        };
        let ptr = GlobalLock(mem).cast::<u16>();
        if ptr.is_null() {
            let _ = GlobalFree(Some(mem));
            let _ = CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(units.as_ptr(), ptr, units.len());
        let _ = GlobalUnlock(mem);
        let ok = SetClipboardData(format, Some(HANDLE(mem.0))).is_ok();
        if !ok {
            let _ = GlobalFree(Some(mem));
        }
        let _ = CloseClipboard();
        ok
    }
}

/// Asks for a folder, starting in `start`; `None` when the person cancels.
pub(super) fn pick_folder(owner: HWND, start: &Path) -> Option<PathBuf> {
    // SAFETY: COM is initialized on this thread before the window exists, and every interface
    // here is released when it drops.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        let options = dialog.GetOptions().unwrap_or(FILEOPENDIALOGOPTIONS(0));
        dialog
            .SetOptions(options | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)
            .ok()?;
        if let Ok(folder) =
            SHCreateItemFromParsingName::<_, _, IShellItem>(&HSTRING::from(start), None)
        {
            let _ = dialog.SetFolder(&folder);
        }
        dialog.Show(Some(owner)).ok()?;
        let path = dialog
            .GetResult()
            .ok()?
            .GetDisplayName(SIGDN_FILESYSPATH)
            .ok()?;
        Some(PathBuf::from(owned(path)))
    }
}

/// Copies a string the shell allocated and frees it.
fn owned(text: PWSTR) -> String {
    // SAFETY: the shell returned a NUL-terminated string that nobody else frees.
    unsafe {
        let copy = text.to_string().unwrap_or_default();
        CoTaskMemFree(Some(text.0.cast_const().cast()));
        copy
    }
}
