//! Windows: one Track per data folder (macOS does this itself for an app bundle).
//!
//! The running app holds `<data folder>\app.lock` open without sharing it, so a second launch
//! can't open it; the system lets go when the app exits or crashes, so nothing goes stale. The
//! development copy and the real app use different folders, so they don't stop each other.
use std::fs::File;
use std::path::Path;

pub const LOCK_FILE: &str = "app.lock";

pub enum Instance {
    /// This is the only Track for the folder; keep the lock for as long as the app runs.
    First(#[allow(dead_code)] File),
    /// Another Track has the folder.
    AlreadyRunning,
    /// The lock could not be made (for example the folder can't be written): run anyway.
    Unknown,
}

pub fn acquire(data_dir: &Path) -> Instance {
    if std::fs::create_dir_all(data_dir).is_err() {
        return Instance::Unknown;
    }
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(false);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // No sharing: any other open of the file fails while this handle lives.
        options.share_mode(0);
    }
    match options.open(data_dir.join(LOCK_FILE)) {
        Ok(file) => Instance::First(file),
        // ERROR_SHARING_VIOLATION
        Err(e) if e.raw_os_error() == Some(32) => Instance::AlreadyRunning,
        Err(_) => Instance::Unknown,
    }
}

/// Brings the running Track's main window forward (restored if minimised).
#[cfg(windows)]
pub fn bring_forward_running() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, IsIconic, SW_RESTORE, SetForegroundWindow, ShowWindow};
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    // gpui-pre-windows' window class, and the main window's title.
    let (class, title) = (wide("Zed::Window"), wide("Track"));
    // SAFETY: both strings are NUL-terminated UTF-16 that outlive the calls.
    unsafe {
        let hwnd = FindWindowW(class.as_ptr(), title.as_ptr());
        if hwnd.is_null() {
            return;
        }
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd);
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn a_second_track_for_the_same_folder_is_turned_away() {
        let dir = tempfile::tempdir().unwrap();
        let first = acquire(dir.path());
        assert!(matches!(first, Instance::First(_)));
        assert!(matches!(acquire(dir.path()), Instance::AlreadyRunning));
        let other = tempfile::tempdir().unwrap();
        assert!(matches!(acquire(other.path()), Instance::First(_)), "another folder (the dev copy) is independent");
        drop(first);
        assert!(matches!(acquire(dir.path()), Instance::First(_)), "free again once the first one is gone");
    }
}
