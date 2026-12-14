//! 「アップデートを確認…」: the newest release on GitHub and its files (the Mac disk image, the
//! Windows installer), downloaded with the system's curl; nothing of the user's data is sent.
//! Putting the Track.app from the disk image in place is `self_update`.
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

pub const LATEST_RELEASE_URL: &str = "https://api.github.com/repos/nemooon/track/releases/latest";
/// What someone who installed from the zip or DMG runs after replacing Track.app.
pub const QUARANTINE_COMMAND: &str = "xattr -dr com.apple.quarantine /Applications/Track.app";
/// The system's curl (Windows has shipped one since Windows 10 1803).
const CURL: &str = if cfg!(windows) { r"C:\Windows\System32\curl.exe" } else { "/usr/bin/curl" };

/// A file attached to a release.
#[derive(Debug, Clone, PartialEq)]
pub struct Asset {
    pub name: String,
    /// The SHA-256 GitHub reports for the file: lowercase hex, without the `sha256:` prefix.
    pub digest: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Release {
    /// Without the leading `v`.
    pub version: String,
    /// The release notes (Markdown).
    pub notes: String,
    pub url: String,
    pub assets: Vec<Asset>,
}

/// The release in a GitHub "latest release" response, if it names one.
pub fn parse_release(json: &str) -> Option<Release> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    let tag = v.get("tag_name")?.as_str()?;
    Some(Release {
        version: tag.trim_start_matches('v').to_string(),
        notes: v.get("body").and_then(|b| b.as_str()).unwrap_or_default().trim().to_string(),
        url: v.get("html_url").and_then(|u| u.as_str()).unwrap_or_default().to_string(),
        assets: v.get("assets").and_then(|a| a.as_array()).map(|a| a.iter().filter_map(parse_asset).collect()).unwrap_or_default(),
    })
}

fn parse_asset(v: &serde_json::Value) -> Option<Asset> {
    let name = v.get("name")?.as_str()?.to_string();
    let digest = v.get("digest").and_then(|d| d.as_str()).and_then(|d| d.strip_prefix("sha256:")).map(str::to_ascii_lowercase);
    Some(Asset { name, digest })
}

/// The release's disk image of the Mac app (the same name in every release, so
/// `releases/latest/download/Track.dmg` is always the newest).
pub const DMG_NAME: &str = "Track.dmg";

/// The release's Windows installer, named the same way.
pub const INSTALLER_NAME: &str = "Track-setup.exe";

/// The SHA-256 (lowercase hex) GitHub reports for the release's disk image, if it reports one.
pub fn dmg_digest(release: &Release) -> Option<&str> {
    release.assets.iter().find(|a| a.name == DMG_NAME)?.digest.as_deref()
}

/// Whether `candidate` is a later version than `current`: numbers compared as numbers, and a
/// prerelease (`0.8.0-alpha.1`) before its release (`0.8.0`).
pub fn is_newer(candidate: &str, current: &str) -> bool {
    fn split(v: &str) -> (Vec<u64>, Option<Vec<String>>) {
        let v = v.trim_start_matches('v');
        let (core, pre) = match v.split_once('-') {
            Some((c, p)) => (c, Some(p.split('.').map(str::to_string).collect())),
            None => (v, None),
        };
        (core.split('.').map(|p| p.parse().unwrap_or(0)).collect(), pre)
    }
    let ((a, ap), (b, bp)) = (split(candidate), split(current));
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (a.get(i).copied().unwrap_or(0), b.get(i).copied().unwrap_or(0));
        if x != y {
            return x > y;
        }
    }
    match (ap, bp) {
        (None, None) => false,
        (None, Some(_)) => true,
        (Some(_), None) => false,
        (Some(x), Some(y)) => {
            for (p, q) in x.iter().zip(y.iter()) {
                let ord = match (p.parse::<u64>(), q.parse::<u64>()) {
                    (Ok(m), Ok(n)) => m.cmp(&n),
                    _ => p.cmp(q),
                };
                if ord != std::cmp::Ordering::Equal {
                    return ord == std::cmp::Ordering::Greater;
                }
            }
            x.len() > y.len()
        }
    }
}

/// Reads the newest release from GitHub.
pub fn fetch_latest() -> Result<Release, String> {
    let output = crate::fsx::no_console(&mut Command::new(CURL))
        .args(["-fsSL", "--max-time", "15", "-H", "Accept: application/vnd.github+json"])
        .arg(latest_release_url())
        .output()
        .map_err(|e| format!("アップデートを確認できませんでした: {e}"))?;
    if !output.status.success() {
        return Err(format!("アップデートを確認できませんでした。\n\n{}", command_error(&output)));
    }
    parse_release(&String::from_utf8_lossy(&output.stdout)).ok_or_else(|| "リリースの情報を読めませんでした。".to_string())
}

pub(crate) fn command_error(output: &Output) -> String {
    let stderr = String::from_utf8_lossy(&output.stderr);
    let stdout = String::from_utf8_lossy(&output.stdout);
    let detail = if stderr.trim().is_empty() { stdout.trim() } else { stderr.trim() };
    if detail.is_empty() { format!("終了コード: {}", output.status) } else { detail.to_string() }
}

/// The `.app` this program runs from, if it runs from one.
pub fn current_app_bundle() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    exe.ancestors().find(|p| p.extension().and_then(|e| e.to_str()) == Some("app")).map(Path::to_path_buf)
}

// Windows: updating through the installer the release carries (packaging/windows/track.iss).

/// The release's Windows installer (attached by .github/workflows/windows-release.yml).
/// `TRACK_UPDATE_DOWNLOAD_BASE` (a folder URL, `file:///…` too) replaces GitHub, to try an
/// update with a locally built installer (docs/DEVELOPMENT.md).
pub fn installer_url(version: &str) -> String {
    release_file_url(version, INSTALLER_NAME)
}

/// The release's disk image of the Mac app; `TRACK_UPDATE_DOWNLOAD_BASE` replaces GitHub as above.
pub fn dmg_url(version: &str) -> String {
    release_file_url(version, DMG_NAME)
}

/// `file` in the release's download folder (or in `TRACK_UPDATE_DOWNLOAD_BASE`).
fn release_file_url(version: &str, file: &str) -> String {
    match std::env::var("TRACK_UPDATE_DOWNLOAD_BASE") {
        Ok(base) if !base.trim().is_empty() => format!("{}/{file}", base.trim().trim_end_matches('/')),
        _ => format!("https://github.com/nemooon/track/releases/download/v{version}/{file}"),
    }
}

/// Where this process downloads the disk image for `version`: in the temp folder, under a name
/// with the process id, so two Tracks updating to the same version at once (copies in different
/// folders) never share a download.
pub(crate) fn dmg_download_path(version: &str) -> PathBuf {
    std::env::temp_dir().join(format!("Track-{version}-{}.dmg", std::process::id()))
}

/// Downloads the disk image for `version` to the temp folder (`dmg_download_path`). What it
/// holds is not checked here.
pub fn download_dmg(version: &str) -> Result<PathBuf, String> {
    let path = dmg_download_path(version);
    let partial = path.with_extension("dmg.part");
    let _ = std::fs::remove_file(&partial);
    let output = crate::fsx::no_console(&mut Command::new(CURL))
        .args(["-fsSL", "--max-time", "600", "-o"])
        .arg(&partial)
        .arg(dmg_url(version))
        .output()
        .map_err(|e| format!("アップデートをダウンロードできませんでした: {e}"))?;
    if !output.status.success() {
        let _ = std::fs::remove_file(&partial);
        return Err(format!("バージョン{version}をダウンロードできませんでした。\n\n{}", command_error(&output)));
    }
    std::fs::rename(&partial, &path).map_err(|e| format!("ダウンロードしたファイルを保存できませんでした: {e}"))?;
    Ok(path)
}

/// GitHub's latest release, or `TRACK_UPDATE_LATEST_URL` (a release JSON, `file:///…` too) to
/// try an update without publishing one.
fn latest_release_url() -> String {
    std::env::var("TRACK_UPDATE_LATEST_URL").ok().filter(|u| !u.trim().is_empty()).unwrap_or_else(|| LATEST_RELEASE_URL.to_string())
}

/// Where the downloaded installer for `version` is kept until it runs.
pub fn installer_download_path(version: &str) -> PathBuf {
    std::env::temp_dir().join(format!("Track-{version}-setup.exe"))
}

/// Whether the installer put `exe` in place (its uninstaller sits beside it). A copy from the
/// zip is not, so it keeps the download page (an installer would add a second copy elsewhere).
pub fn installed_by_installer(exe: &Path) -> bool {
    exe.parent().is_some_and(|dir| dir.join("unins000.exe").is_file())
}

/// Downloads the installer for `version` to [`installer_download_path`] and checks it looks like
/// a Windows program (the release is reached over HTTPS from GitHub).
pub fn download_installer(version: &str) -> Result<PathBuf, String> {
    let path = installer_download_path(version);
    let partial = path.with_extension("exe.part");
    let _ = std::fs::remove_file(&partial);
    let output = crate::fsx::no_console(&mut Command::new(CURL))
        .args(["-fsSL", "--max-time", "600", "-o"])
        .arg(&partial)
        .arg(installer_url(version))
        .output()
        .map_err(|e| format!("インストーラーをダウンロードできませんでした: {e}"))?;
    if !output.status.success() {
        let _ = std::fs::remove_file(&partial);
        return Err(format!("バージョン{version}のインストーラーをダウンロードできませんでした。リリースの公開直後は、Windows版の用意に少し時間がかかります。\n\n{}", command_error(&output)));
    }
    check_installer(&partial)?;
    std::fs::rename(&partial, &path).map_err(|e| format!("インストーラーを保存できませんでした: {e}"))?;
    Ok(path)
}

/// A Windows program of a believable size (not an error page saved by mistake).
pub fn check_installer(path: &Path) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("インストーラーを読めませんでした: {e}"))?;
    if bytes.len() < 1_000_000 || !bytes.starts_with(b"MZ") {
        let _ = std::fs::remove_file(path);
        return Err("ダウンロードしたファイルがインストーラーではありませんでした。".into());
    }
    Ok(())
}

/// The installer's arguments for an update: a progress window only (no questions; a running
/// Track is closed), and Track opened again at the end (`/relaunch=1`, see track.iss).
pub const INSTALLER_UPDATE_ARGS: [&str; 4] = ["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/relaunch=1"];

/// Starts the downloaded installer and returns without waiting: Track quits right after, so the
/// installer can replace it.
pub fn start_installer(path: &Path) -> Result<(), String> {
    Command::new(path).args(INSTALLER_UPDATE_ARGS).spawn().map(drop).map_err(|e| format!("インストーラーを起動できませんでした: {e}"))
}
