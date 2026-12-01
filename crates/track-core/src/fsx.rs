//! Small file-system helpers that differ between Unix and Windows: Unix file modes (Windows has
//! none; files there inherit the folder's access list) and what counts as an executable.
use std::fs::{DirBuilder, OpenOptions};
use std::path::Path;

/// Sets the Unix permission bits for a new file; does nothing on Windows.
pub fn with_mode(opts: &mut OpenOptions, mode: u32) -> &mut OpenOptions {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(mode);
    }
    #[cfg(not(unix))]
    let _ = mode;
    opts
}

/// Creates `dir` readable only by the user on Unix (0700); a plain directory on Windows.
pub fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        DirBuilder::new().mode(0o700).create(dir)
    }
    #[cfg(not(unix))]
    DirBuilder::new().create(dir)
}

/// On Windows, runs a console program without opening a console window (the app has none to
/// share); does nothing elsewhere.
pub fn no_console(command: &mut std::process::Command) -> &mut std::process::Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

/// Unix: a file with an execute bit. Windows: a file whose extension is in `PATHEXT`.
pub fn is_executable(p: &Path) -> bool {
    let Ok(m) = std::fs::metadata(p) else { return false };
    if !m.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        m.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let ext = p.extension().and_then(|e| e.to_str()).unwrap_or_default();
        !ext.is_empty() && executable_extensions().iter().any(|x| x.eq_ignore_ascii_case(ext))
    }
}

/// The extensions Windows runs without one being typed (`PATHEXT`, without dots, in order).
/// Empty on Unix, where a bare name is the file name.
pub fn executable_extensions() -> Vec<String> {
    if cfg!(windows) {
        let v = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        v.split(';').map(|s| s.trim().trim_start_matches('.').to_string()).filter(|s| !s.is_empty()).collect()
    } else {
        Vec::new()
    }
}
