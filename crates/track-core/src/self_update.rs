//! Updating the Mac app by replacing Track.app itself: whether Track may do that where it is
//! installed, and fetching the release zip into a staging folder beside the app, verified, so
//! the swap that follows is only a rename. The staging folder is on the same volume as the
//! app because a rename cannot cross volumes. Nothing here launches the downloaded app.
use crate::update::{Release, command_error, download_zip, zip_digest};
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, TryLockError};

const DITTO: &str = "/usr/bin/ditto";
const CODESIGN: &str = "/usr/bin/codesign";
const PLUTIL: &str = "/usr/bin/plutil";
const BUNDLE_ID: &str = "com.nemooon.track";

/// Why Track cannot replace itself (the window then shows the manual steps instead, and never
/// asks for a password).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blocked {
    /// Not running from a Track.app (a development build).
    NotAnApp,
    /// Running from a mounted disk image or Gatekeeper's randomized read-only copy; replacing
    /// that would not replace the installed app.
    RunFromElsewhere,
    /// The folder holding Track.app is not writable by this user.
    NotWritable,
}

/// Why `app` cannot update itself, or `None` if it can.
pub fn blocked(app: Option<&Path>) -> Option<Blocked> {
    let Some(app) = app else { return Some(Blocked::NotAnApp) };
    let path = app.to_string_lossy();
    if path.starts_with("/Volumes/") || path.contains("/AppTranslocation/") {
        return Some(Blocked::RunFromElsewhere);
    }
    // Permission bits lie about ACLs and read-only volumes, so try making a file. The name
    // carries the pid so it can never be a real file.
    let Some(parent) = app.parent() else { return Some(Blocked::NotAnApp) };
    let probe = parent.join(format!(".track-write-test-{}", std::process::id()));
    match std::fs::File::create(&probe) {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            None
        }
        Err(_) => Some(Blocked::NotWritable),
    }
}

/// Where the new version is unpacked: a hidden folder beside `app`.
pub fn staging_dir(app: &Path) -> PathBuf {
    app.parent().unwrap_or_else(|| Path::new("/")).join(".Track-update")
}

/// The unpacked new Track.app.
pub fn staged_app(app: &Path) -> PathBuf {
    staging_dir(app).join("Track.app")
}

/// The SHA-256 of the file as lowercase hex.
pub fn sha256_hex(path: &Path) -> Result<String, String> {
    let mut file = std::fs::File::open(path).map_err(|e| format!("ダウンロードしたファイルを開けませんでした: {e}"))?;
    let mut hasher = Sha256::new();
    std::io::copy(&mut file, &mut hasher).map_err(|e| format!("ダウンロードしたファイルを読めませんでした: {e}"))?;
    Ok(format!("{:x}", hasher.finalize()))
}

/// A string value of the bundle's Info.plist.
fn plist_value(app: &Path, key: &str) -> Result<String, String> {
    let output = Command::new(PLUTIL)
        .args(["-extract", key, "raw", "-o", "-"])
        .arg(app.join("Contents/Info.plist"))
        .output()
        .map_err(|e| format!("Info.plist を読めませんでした: {e}"))?;
    if !output.status.success() {
        return Err(format!("Info.plist の{key}を読めませんでした。\n\n{}", command_error(&output)));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

/// Checks the unpacked bundle: signature intact, the version asked for, and our own id. The
/// bundle is only inspected, never run.
pub fn check_bundle(app: &Path, version: &str) -> Result<(), String> {
    let output = Command::new(CODESIGN)
        .args(["--verify", "--deep", "--strict"])
        .arg(app)
        .output()
        .map_err(|e| format!("署名を確かめられませんでした: {e}"))?;
    if !output.status.success() {
        return Err(format!("ダウンロードしたアプリの署名が正しくありません。\n\n{}", command_error(&output)));
    }
    let actual = plist_value(app, "CFBundleShortVersionString")?;
    if actual != version {
        return Err(format!("バージョンが合いません（期待: {version}、実際: {actual}）。"));
    }
    let id = plist_value(app, "CFBundleIdentifier")?;
    if id != BUNDLE_ID {
        return Err(format!("別のアプリのようです（ID: {id}）。"));
    }
    Ok(())
}

/// Verifies `zip` against `digest`, unpacks it into the staging folder beside `app`, and
/// checks the bundle. The zip is always deleted; on failure so is the staging folder.
pub fn prepare(app: &Path, version: &str, digest: &str, zip: &Path) -> Result<(), String> {
    let result = unpack(app, version, digest, zip);
    if result.is_err() {
        let _ = std::fs::remove_dir_all(staging_dir(app));
    }
    let _ = std::fs::remove_file(zip);
    result
}

fn unpack(app: &Path, version: &str, digest: &str, zip: &Path) -> Result<(), String> {
    if !sha256_hex(zip)?.eq_ignore_ascii_case(digest) {
        return Err("ダウンロードしたファイルが壊れています（ハッシュが合いません）。".to_string());
    }
    let staging = staging_dir(app);
    // Leftovers of an earlier attempt must not mix into this one.
    let _ = std::fs::remove_dir_all(&staging);
    std::fs::create_dir_all(&staging).map_err(|e| format!("作業用のフォルダを作れませんでした: {e}"))?;
    let output = Command::new(DITTO).args(["-x", "-k"]).arg(zip).arg(&staging).output().map_err(|e| format!("ダウンロードしたファイルを展開できませんでした: {e}"))?;
    if !output.status.success() {
        return Err(format!("ダウンロードしたファイルを展開できませんでした。\n\n{}", command_error(&output)));
    }
    check_bundle(&staged_app(app), version)
}

/// Held while an update is prepared or swapped in, so the two never overlap whatever the window
/// does: a second preparation would share the download and the staging folder, and a swap during
/// one could put a half-unpacked app in place.
static BUSY: Mutex<()> = Mutex::new(());

/// The guard, or `None` while another preparation or swap holds it. Never waits. A panic while
/// holding it leaves nothing to protect, so a poisoned lock is taken as free.
pub(crate) fn busy() -> Option<MutexGuard<'static, ()>> {
    match BUSY.try_lock() {
        Ok(guard) => Some(guard),
        Err(TryLockError::Poisoned(poisoned)) => Some(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}

/// Downloads the release's zip and prepares it beside `app`. Without a hash from GitHub there
/// is nothing to check the download against, so nothing is downloaded. While another preparation
/// runs, it refuses at once rather than share its download and staging folder.
pub fn download_and_prepare(release: &Release, app: &Path) -> Result<(), String> {
    let digest = zip_digest(release).ok_or_else(|| "リリースにハッシュがないため、アップデートできません。".to_string())?;
    let _busy = busy().ok_or_else(|| "アップデートの準備中です。".to_string())?;
    let zip = download_zip(&release.version)?;
    prepare(app, &release.version, digest, &zip)
}

/// Where the old app waits during the swap: inside the staging folder, so it never clutters
/// the folder holding Track.app.
pub fn retired_app(app: &Path) -> PathBuf {
    staging_dir(app).join("Track-old.app")
}

/// Replaces `app` with the prepared app: only renames inside one folder, never a copy. If it
/// fails, Track.app is where it was (or the error says where the old one is). While an update is
/// being prepared it refuses at once (it runs on the main thread, so it never waits) and changes
/// nothing: the staging folder may hold a half-unpacked app.
pub fn swap(app: &Path) -> Result<(), String> {
    let _busy = busy().ok_or_else(|| "アップデートの準備が終わってからもう一度お試しください。".to_string())?;
    swap_with(app, &|from, to| std::fs::rename(from, to))
}

/// `swap` with the rename injected so tests can make a step fail. Every early return leaves
/// something openable at `app`, except when even the put-back fails (the error then names the
/// old app's place).
pub(crate) fn swap_with(app: &Path, rename: &dyn Fn(&Path, &Path) -> std::io::Result<()>) -> Result<(), String> {
    let staged = staged_app(app);
    if !staged.is_dir() {
        return Err("入れ替える新しい Track.app が用意されていません。".to_string());
    }
    let retired = retired_app(app);
    // An old copy left by an interrupted update sits in our own staging folder and would make
    // the first rename fail (a folder cannot replace a non-empty one).
    let _ = std::fs::remove_dir_all(&retired);
    if let Err(e) = rename(app, &retired) {
        return Err(format!("Track.app を入れ替えられませんでした。今のアプリはそのままです。\n\n{e}"));
    }
    if let Err(e) = rename(&staged, app) {
        return match rename(&retired, app) {
            Ok(()) => Err(format!("Track.app を入れ替えられませんでした。今のアプリはそのままです。\n\n{e}")),
            Err(back) => Err(format!(
                "Track.app を入れ替えられませんでした。古いアプリは {} にあります。手作業で元の場所へ戻してください。\n\n{e}\n{back}",
                retired.display()
            )),
        };
    }
    Ok(())
}

/// Removes the staging folder (the old app, leftovers of an unpacked update). Failure is
/// ignored: leftovers are harmless and the next update clears them.
pub fn clean_up(app: &Path) {
    let _ = std::fs::remove_dir_all(staging_dir(app));
}
