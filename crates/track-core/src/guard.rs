//! Development guard: everyday builds may only touch the copy DB (`~/.track-gpui` on macOS,
//! `%APPDATA%\Track-gpui` on Windows; see scripts/prepare-db.sh), so working on the app never
//! touches real data. The packaged app is built with the `real-data` feature (scripts/package.sh),
//! which turns the guard off.
use crate::error::{CoreError, Result};
use std::path::{Component, Path, PathBuf};

/// Whether this build is held to the copy DB (and its backups to the copy's folder).
pub const GUARDED: bool = !cfg!(feature = "real-data");

/// The real data folder: `~/.track` on macOS, `%APPDATA%\Track` on Windows.
pub fn default_data_dir() -> PathBuf {
    if cfg!(windows) {
        dirs::config_dir().unwrap_or_default().join("Track")
    } else {
        dirs::home_dir().unwrap_or_default().join(".track")
    }
}

/// The development copy: `~/.track-gpui` on macOS, `%APPDATA%\Track-gpui` on Windows.
pub fn dev_data_dir() -> PathBuf {
    if cfg!(windows) {
        dirs::config_dir().unwrap_or_default().join("Track-gpui")
    } else {
        dirs::home_dir().unwrap_or_default().join(".track-gpui")
    }
}

/// `TRACK_DEV_GUARD_ROOT` overrides the allowed directory (tests use a tempdir).
pub fn allowed_root() -> PathBuf {
    std::env::var_os("TRACK_DEV_GUARD_ROOT").map(PathBuf::from).unwrap_or_else(dev_data_dir)
}

pub fn dev_guard(data_dir: &Path) -> Result<()> {
    if !GUARDED {
        return Ok(());
    }
    let ok = data_dir.is_absolute()
        && !data_dir.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir))
        && data_dir == allowed_root();
    if ok {
        Ok(())
    } else {
        let hint = if cfg!(windows) { r#"$env:TRACK_DATA_DIR="$env:APPDATA\Track-gpui""# } else { "TRACK_DATA_DIR=\"$HOME/.track-gpui\"" };
        Err(CoreError::code_msg(
            "dev_guard",
            format!("開発版はコピー DB（{}）だけを扱います（指定: {}）。{hint} を指定してください。", allowed_root().display(), data_dir.display()),
        ))
    }
}

/// `TRACK_DATA_DIR`, else [`default_data_dir`].
pub fn data_dir_from_env() -> PathBuf {
    std::env::var_os("TRACK_DATA_DIR").map(PathBuf::from).unwrap_or_else(default_data_dir)
}

#[cfg(test)]
mod build_tests {
    use super::*;

    /// Everyday builds (and the tests) stay on the copy DB.
    #[cfg(not(feature = "real-data"))]
    #[test]
    fn everyday_builds_keep_the_guard() {
        const { assert!(GUARDED) };
        assert!(dev_guard(&default_data_dir()).is_err());
    }

    /// The alpha (`--features track-core/real-data`) opens the real folder and backs up anywhere.
    /// Only checks paths: nothing is opened or written.
    #[cfg(feature = "real-data")]
    #[test]
    fn the_alpha_build_opens_the_real_folder() {
        const { assert!(!GUARDED) };
        assert!(dev_guard(&default_data_dir()).is_ok());
        assert!(crate::config::dev_guard_dir(std::path::Path::new("/Users/x/Library/Mobile Documents/com~apple~CloudDocs/Track"), &allowed_root()).is_ok());
    }

    /// Windows keeps its data under `%APPDATA%`, the copy next to the real folder.
    #[cfg(windows)]
    #[test]
    fn windows_folders_are_under_appdata() {
        let appdata = dirs::config_dir().unwrap();
        assert_eq!(default_data_dir(), appdata.join("Track"));
        assert_eq!(dev_data_dir(), appdata.join("Track-gpui"));
    }
}
