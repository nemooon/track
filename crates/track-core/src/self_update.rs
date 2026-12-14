//! Updating the Mac app by replacing Track.app itself: whether Track may do that where it is
//! installed, and copying Track.app out of the release's disk image into a staging folder beside
//! the app, verified, so
//! the swap that follows is only a rename. The staging folder is on the same volume as the
//! app because a rename cannot cross volumes. Nothing here launches the downloaded app.
use crate::update::{Release, command_error, dmg_digest, download_dmg};
use sha2::{Digest, Sha256};
use std::fs::{File, TryLockError as FileLockError};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard, TryLockError};

const DITTO: &str = "/usr/bin/ditto";
const HDIUTIL: &str = "/usr/bin/hdiutil";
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

/// The new Track.app, copied out of the disk image.
pub fn staged_app(app: &Path) -> PathBuf {
    staging_dir(app).join("Track.app")
}

/// Where the downloaded disk image is mounted while Track.app is copied out of it: inside the
/// staging folder, never under /Volumes, so it is cleaned up with the folder and never shows in
/// the Finder.
pub fn mount_point(app: &Path) -> PathBuf {
    staging_dir(app).join("mnt")
}

/// Whether a volume is mounted at `mount`: it lies on another device than the folder holding it.
#[cfg(unix)]
fn mounted(mount: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (mount.symlink_metadata(), mount.parent().map(Path::symlink_metadata)) {
        (Ok(m), Some(Ok(parent))) => m.is_dir() && m.dev() != parent.dev(),
        _ => false,
    }
}

/// Only the Mac mounts a disk image; elsewhere nothing is ever mounted in the staging folder.
#[cfg(not(unix))]
fn mounted(_: &Path) -> bool {
    false
}

/// Unmounts the disk image at `mount`, forcing it if a plain detach fails (something still has a
/// file open in it). What is left is for `clear_staging`, which never deletes into a mounted
/// volume.
fn detach(mount: &Path) {
    let plain = Command::new(HDIUTIL).args(["detach", "-quiet"]).arg(mount).output();
    if !plain.is_ok_and(|o| o.status.success()) {
        let _ = Command::new(HDIUTIL).args(["detach", "-quiet", "-force"]).arg(mount).output();
    }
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

/// Shown when another Track (`open -n`, or a copy under another name in the same folder) holds
/// the staging folder.
const OTHER_TRACK: &str = "別の Track がアップデートの準備をしています。そちらを終了してからもう一度お試しください。";

/// The update session: the staging folder opened and locked (`flock`, advisory, exclusive) by
/// the Track that prepares an update. It is kept from the start of the preparation until this
/// process exits, because the folder holds the prepared app until 「再起動」 and then the old
/// app this process still runs from. Another Track sees the lock and neither prepares nor
/// clears the folder. The lock is on the folder itself, so while it is held the folder is only
/// emptied, never removed and made again (a new folder would not be locked).
struct Session {
    staging: PathBuf,
    _lock: File,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

fn session() -> MutexGuard<'static, Option<Session>> {
    SESSION.lock().unwrap_or_else(|e| e.into_inner())
}

/// Opens `dir` anew and locks it without waiting: `None` while another open of it (another
/// Track, or this Track's own session) holds the lock.
fn lock_folder(dir: &Path) -> std::io::Result<Option<File>> {
    let file = File::open(dir)?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(FileLockError::WouldBlock) => Ok(None),
        Err(FileLockError::Error(e)) => Err(e),
    }
}

/// Whether the staging folder at `dir`, opened as `lock`, is this user's own real folder, closed
/// to everyone else from here on. A folder somebody else made (in a shared folder where anyone
/// can add things) could have its prepared app replaced after the check; a link could be pointed
/// elsewhere. `dir` must be the opened folder itself and not a link to it; that is checked before
/// anything is changed, so a link's target keeps its mode. Only the owner may change a folder's
/// mode, so that change, made on the open folder, is the test of ownership.
#[cfg(unix)]
fn own_folder(dir: &Path, lock: &File) -> bool {
    use std::os::unix::fs::{MetadataExt, PermissionsExt};
    let same = |lock: &File| match (lock.metadata(), dir.symlink_metadata()) {
        (Ok(held), Ok(at)) => at.is_dir() && held.dev() == at.dev() && held.ino() == at.ino(),
        _ => false,
    };
    same(lock) && lock.set_permissions(std::fs::Permissions::from_mode(0o700)).is_ok() && same(lock)
}

#[cfg(not(unix))]
fn own_folder(_: &Path, _: &File) -> bool {
    true
}

/// Takes the update session for `app`, or keeps the one this process already holds.
fn begin_session(app: &Path) -> Result<(), String> {
    let staging = staging_dir(app);
    let mut session = session();
    if let Some(held) = session.as_ref()
        && held.staging == staging
        && staging.is_dir()
    {
        return Ok(());
    }
    *session = None;
    // Another Track's clean-up may remove the folder between making it and locking it; a lock
    // on a removed folder protects nothing, so try again.
    for _ in 0..3 {
        std::fs::create_dir_all(&staging).map_err(|e| format!("作業用のフォルダを作れませんでした: {e}"))?;
        let lock = match lock_folder(&staging) {
            Ok(Some(lock)) => lock,
            Ok(None) => return Err(OTHER_TRACK.to_string()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(format!("作業用のフォルダを確保できませんでした: {e}")),
        };
        if !staging.is_dir() {
            continue;
        }
        if !own_folder(&staging, &lock) {
            return Err(format!("作業用のフォルダ {} が自分のものではないため、アップデートできません。このフォルダを消してからもう一度お試しください。", staging.display()));
        }
        *session = Some(Session { staging, _lock: lock });
        return Ok(());
    }
    Err("作業用のフォルダを確保できませんでした。".to_string())
}

fn holds_session(app: &Path) -> bool {
    session().as_ref().is_some_and(|held| held.staging == staging_dir(app))
}

/// Releases the update session (a failed preparation; tests, standing in for the process
/// exiting).
pub(crate) fn end_session() {
    *session() = None;
}

/// Moves every old app left in the staging folder back to its own place beside `app` when that
/// place is empty: after a swap that could neither finish nor undo itself, that old app is the
/// only Track there is. Call it holding the lock. Each copy of Track in the folder has its old
/// app under its own name, so one copy never takes another's. Fails, naming both places, when
/// one cannot go back; the caller then deletes nothing.
fn put_back_strays(app: &Path) -> Result<(), String> {
    let old = staging_dir(app).join("old");
    let entries = match std::fs::read_dir(&old) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("退避した古いアプリを確かめられませんでした（{}）: {e}", old.display())),
    };
    let parent = app.parent().unwrap_or_else(|| Path::new("/"));
    let mut errors = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("退避した古いアプリを確かめられませんでした（{}）: {e}", old.display()))?;
        let from = entry.path();
        if from.extension().is_none_or(|ext| ext != "app") {
            continue;
        }
        let to = parent.join(entry.file_name());
        let moved = match to.symlink_metadata() {
            Ok(_) => continue, // Its place is taken: a stale old copy.
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::rename(&from, &to),
            Err(e) => Err(e),
        };
        if let Err(e) = moved {
            errors.push(format!("古いアプリ {} を {} へ戻せませんでした。手作業で元の場所へ戻してください。\n\n{e}", from.display(), to.display()));
        }
    }
    if errors.is_empty() { Ok(()) } else { Err(errors.join("\n\n")) }
}

/// Empties the staging folder, keeping the folder. Call it holding the lock. Old apps whose
/// place beside `app` is empty go back there first; if one cannot, nothing is deleted. This is
/// the only way anything in the staging folder is deleted, apart from `swap_with` replacing an
/// old copy whose place is taken.
fn clear_staging(app: &Path) -> Result<(), String> {
    put_back_strays(app)?;
    // A disk image left mounted by a Track that quit while preparing: deleting into it would fail
    // (it is read-only) or, worse, recurse into another volume.
    let mount = mount_point(app);
    if mounted(&mount) {
        detach(&mount);
        if mounted(&mount) {
            return Err(format!("ダウンロードしたファイルを取り外せませんでした（{}）。", mount.display()));
        }
    }
    let staging = staging_dir(app);
    let entries = match std::fs::read_dir(&staging) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("作業用のフォルダを読めませんでした: {e}")),
    };
    for entry in entries {
        let path = entry.map_err(|e| format!("作業用のフォルダを読めませんでした: {e}"))?.path();
        let removed = if path.symlink_metadata().is_ok_and(|m| m.is_dir()) { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        removed.map_err(|e| format!("作業用のフォルダを空にできませんでした（{}）: {e}", path.display()))?;
    }
    Ok(())
}

/// Takes the update session and puts back an old app left by a failed swap, before anything is
/// downloaded or cleared. On failure the session is released.
fn begin(app: &Path) -> Result<(), String> {
    begin_session(app)?;
    put_back_strays(app).inspect_err(|_| end_session())
}

/// Verifies the disk image `dmg` against `digest`, copies its Track.app into the staging folder
/// beside `app`, and checks the bundle, holding the update session (taken here if not yet). The
/// disk image is always unmounted and deleted. On failure the staging folder is emptied and removed (except an old app that
/// cannot go back to its place) and the session released; while another Track holds the
/// folder, nothing in it is touched.
pub fn prepare(app: &Path, version: &str, digest: &str, dmg: &Path) -> Result<(), String> {
    let result = begin(app).and_then(|()| unpack(app, version, digest, dmg));
    if result.is_err() && holds_session(app) {
        if clear_staging(app).is_ok() {
            let _ = std::fs::remove_dir(staging_dir(app));
        }
        end_session();
    }
    let _ = std::fs::remove_file(dmg);
    result
}

fn unpack(app: &Path, version: &str, digest: &str, dmg: &Path) -> Result<(), String> {
    if !sha256_hex(dmg)?.eq_ignore_ascii_case(digest) {
        return Err("ダウンロードしたファイルが壊れています（ハッシュが合いません）。".to_string());
    }
    // Leftovers of an earlier attempt must not mix into this one.
    clear_staging(app)?;
    let mount = mount_point(app);
    std::fs::create_dir_all(&mount).map_err(|e| format!("作業用のフォルダを作れませんでした: {e}"))?;
    let output = Command::new(HDIUTIL)
        .args(["attach", "-quiet", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"])
        .arg(&mount)
        .arg(dmg)
        .output()
        .map_err(|e| format!("ダウンロードしたファイルを開けませんでした: {e}"))?;
    if !output.status.success() {
        let _ = std::fs::remove_dir(&mount);
        return Err(format!("ダウンロードしたファイルを開けませんでした。\n\n{}", command_error(&output)));
    }
    let copied = copy_app_out(&mount, &staged_app(app));
    detach(&mount);
    if !mounted(&mount) {
        let _ = std::fs::remove_dir(&mount);
    }
    copied?;
    check_bundle(&staged_app(app), version)
}

/// Copies the Track.app at the top of the mounted disk image to `to`.
fn copy_app_out(mount: &Path, to: &Path) -> Result<(), String> {
    let from = mount.join("Track.app");
    if !from.is_dir() {
        return Err("ダウンロードしたファイルに Track.app がありません。".to_string());
    }
    let output = Command::new(DITTO).arg(&from).arg(to).output().map_err(|e| format!("Track.app を写せませんでした: {e}"))?;
    if !output.status.success() {
        return Err(format!("Track.app を写せませんでした。\n\n{}", command_error(&output)));
    }
    Ok(())
}

/// Held while an update is prepared or swapped in, so the two never overlap whatever the window
/// does: a second preparation would share the download and the staging folder, and a swap during
/// one could put a half-unpacked app in place. Other Tracks are kept out by the session.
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

/// Downloads the release's disk image and prepares it beside `app`. Without a hash from GitHub there
/// is nothing to check the download against, so nothing is downloaded. While another preparation
/// runs, here or in another Track, it refuses at once rather than share its download and
/// staging folder.
pub fn download_and_prepare(release: &Release, app: &Path) -> Result<(), String> {
    let digest = dmg_digest(release).ok_or_else(|| "リリースにハッシュがないため、アップデートできません。".to_string())?;
    let _busy = busy().ok_or_else(|| "アップデートの準備中です。".to_string())?;
    begin(app)?;
    let dmg = download_dmg(&release.version).inspect_err(|_| end_session())?;
    prepare(app, &release.version, digest, &dmg)
}

/// Where the old app waits during the swap: inside the staging folder under its own name, so it
/// never clutters the folder holding Track.app and a copy under another name in the same folder
/// keeps its own.
pub fn retired_app(app: &Path) -> PathBuf {
    staging_dir(app).join("old").join(app.file_name().unwrap_or_default())
}

/// Replaces `app` with the app this Track prepared: only renames inside one folder, never a
/// copy. If it fails, Track.app is where it was (or the error says where the old one is). While
/// an update is being prepared it refuses at once (it runs on the main thread, so it never
/// waits) and changes nothing: the staging folder may hold a half-unpacked app. An app this
/// Track did not prepare (another Track's, or leftovers) is never put in place.
pub fn swap(app: &Path) -> Result<(), String> {
    let _busy = busy().ok_or_else(|| "アップデートの準備が終わってからもう一度お試しください。".to_string())?;
    if !holds_session(app) {
        return Err(NOTHING_PREPARED.to_string());
    }
    swap_with(app, &|from, to| std::fs::rename(from, to))
}

const NOTHING_PREPARED: &str = "入れ替える新しい Track.app が用意されていません。";

/// `swap` with the rename injected so tests can make a step fail; the caller holds the session.
/// Every early return leaves something openable at `app`, except when even the put-back fails
/// (the error then names the old app's place).
pub(crate) fn swap_with(app: &Path, rename: &dyn Fn(&Path, &Path) -> std::io::Result<()>) -> Result<(), String> {
    let staged = staged_app(app);
    if !staged.is_dir() {
        return Err(NOTHING_PREPARED.to_string());
    }
    // An old app that an earlier failed swap could not put back goes back first.
    put_back_strays(app)?;
    let retired = retired_app(app);
    // An old copy left by an interrupted update would make the first rename fail (a folder
    // cannot replace a non-empty one). Its place is taken (by `app`), so it is not needed.
    if app.symlink_metadata().is_ok() {
        let _ = std::fs::remove_dir_all(&retired);
    }
    if let Some(old) = retired.parent() {
        let _ = std::fs::create_dir_all(old);
    }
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

/// At startup: removes the staging folder (the old app, leftovers of an unpacked update), but
/// never while another Track holds it (it may be preparing, or running from the old app), and
/// never an old app whose place is empty: that one goes back to its place, or if it cannot,
/// stays with the folder. The folder is opened anew here, so this process's own session counts
/// as another Track too. Other failures are ignored: leftovers are harmless and the next update
/// clears them.
pub fn clean_up(app: &Path) {
    let staging = staging_dir(app);
    if !staging.is_dir() {
        return;
    }
    let Ok(Some(lock)) = lock_folder(&staging) else { return };
    // Somebody else's folder, or a link: nothing in it is ours to move or delete.
    if !own_folder(&staging, &lock) {
        return;
    }
    if clear_staging(app).is_ok() {
        let _ = std::fs::remove_dir(&staging);
    }
}
