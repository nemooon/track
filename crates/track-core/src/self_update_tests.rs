use crate::self_update::{Blocked, blocked, busy, check_bundle, clean_up, download_and_prepare, end_session, mount_point, prepare, retired_app, sha256_hex, staged_app, staging_dir, swap, swap_with};
use crate::update::{Asset, DMG_NAME};
use crate::update::Release;
use std::cell::Cell;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Mutex, MutexGuard};

/// Tests that prepare, call `swap` or hold the update guard run one at a time: the guard and the
/// update session are process-wide, so a test holding either would change another test.
static SERIAL: Mutex<()> = Mutex::new(());

/// Runs one test at a time and ends the update session when the test ends (also on a panic), as
/// if the Track that prepared the update had quit.
struct Serial {
    _guard: MutexGuard<'static, ()>,
}

impl Drop for Serial {
    fn drop(&mut self) {
        end_session();
    }
}

fn serial() -> Serial {
    let guard = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    end_session();
    Serial { _guard: guard }
}

/// What another Track sees of the staging folder: its own open of the folder, locked.
fn lock_as_another_track(app: &Path) -> fs::File {
    let file = fs::File::open(staging_dir(app)).unwrap();
    file.try_lock().expect("the staging folder is free");
    file
}

const OTHER_TRACK: &str = "別の Track がアップデートの準備をしています。そちらを終了してからもう一度お試しください。";
const NOTHING_PREPARED: &str = "入れ替える新しい Track.app が用意されていません。";

/// A signed stand-in for Track.app: `true` as the executable, the given version and id.
fn fake_app(dir: &Path, name: &str, version: &str, id: &str) -> PathBuf {
    let app = dir.join(name);
    fs::create_dir_all(app.join("Contents/MacOS")).unwrap();
    fs::copy("/usr/bin/true", app.join("Contents/MacOS/track-gpui")).unwrap();
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>CFBundleExecutable</key><string>track-gpui</string>
<key>CFBundleIdentifier</key><string>{id}</string>
<key>CFBundleShortVersionString</key><string>{version}</string>
</dict></plist>"#
    );
    fs::write(app.join("Contents/Info.plist"), plist).unwrap();
    let output = Command::new("/usr/bin/codesign").args(["--force", "--deep", "--sign", "-"]).arg(&app).output().unwrap();
    assert!(output.status.success(), "codesign of the fake app: {}", String::from_utf8_lossy(&output.stderr));
    app
}

/// A disk image of `folder` the way scripts/package.sh makes Track.dmg.
fn dmg_of(folder: &Path, version: &str, dmg: &Path) {
    let output = Command::new("/usr/bin/hdiutil")
        .args(["create", "-quiet", "-volname", &format!("Track {version}"), "-format", "UDZO", "-srcfolder"])
        .arg(folder)
        .arg(dmg)
        .output()
        .unwrap();
    assert!(output.status.success(), "hdiutil create: {}", String::from_utf8_lossy(&output.stderr));
}

/// A Track.dmg holding a fake app named `name` at the top, plus its hash.
fn dmg_with(dir: &Path, name: &str, version: &str, id: &str) -> (PathBuf, String) {
    let src = dir.join(format!("src-{name}-{version}-{id}"));
    fake_app(&src, name, version, id);
    let dmg = dir.join(format!("Track-{name}-{version}-{id}.dmg"));
    dmg_of(&src, version, &dmg);
    let hash = sha256_hex(&dmg).unwrap();
    (dmg, hash)
}

/// A Track.dmg of a fake Track.app plus its hash.
fn release_dmg(dir: &Path, version: &str, id: &str) -> (PathBuf, String) {
    dmg_with(dir, "Track.app", version, id)
}

/// Nothing is mounted where the update mounts the disk image.
fn assert_not_mounted(app: &Path) {
    let info = Command::new("/usr/bin/hdiutil").arg("info").output().unwrap();
    let mount = mount_point(app);
    assert!(!String::from_utf8_lossy(&info.stdout).contains(&*mount.to_string_lossy()), "{} is still mounted", mount.display());
    assert!(!mount.exists(), "{} is left behind", mount.display());
}

/// Gives a folder its write permission back when dropped, so the temp dir can be removed
/// even if an assertion fails.
struct Restore(PathBuf);
impl Drop for Restore {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
    }
}

#[test]
fn blocked_reasons() {
    assert_eq!(blocked(None), Some(Blocked::NotAnApp));
    assert_eq!(blocked(Some(Path::new("/Volumes/Track 0.9.0/Track.app"))), Some(Blocked::RunFromElsewhere));
    assert_eq!(blocked(Some(Path::new("/private/var/folders/x/AppTranslocation/y/d/Track.app"))), Some(Blocked::RunFromElsewhere));

    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("Track.app");
    assert_eq!(blocked(Some(&app)), None);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 0, "the probe leaves nothing behind");

    let _restore = Restore(dir.path().to_path_buf());
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).unwrap();
    assert_eq!(blocked(Some(&app)), Some(Blocked::NotWritable));
}

#[test]
fn prepare_unpacks_a_good_dmg() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let apps = dir.path().join("apps");
    let app = fake_app(&apps, "Track.app", "8.0.0", "com.nemooon.track");
    let (dmg, hash) = release_dmg(dir.path(), "9.0.0", "com.nemooon.track");

    prepare(&app, "9.0.0", &hash, &dmg).unwrap();

    assert!(staged_app(&app).is_dir());
    check_bundle(&staged_app(&app), "9.0.0").unwrap();
    assert!(!dmg.exists(), "the disk image is removed once copied from");
    assert_not_mounted(&app);
    check_bundle(&app, "8.0.0").unwrap();
}

#[test]
fn prepare_refuses_a_wrong_hash() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let apps = dir.path().join("apps");
    let app = fake_app(&apps, "Track.app", "8.0.0", "com.nemooon.track");
    let (dmg, hash) = release_dmg(dir.path(), "9.0.0", "com.nemooon.track");
    let mut wrong = hash.clone();
    wrong.replace_range(0..1, if hash.starts_with('0') { "1" } else { "0" });

    let err = prepare(&app, "9.0.0", &wrong, &dmg).unwrap_err();

    assert!(err.contains("ハッシュ"), "{err}");
    assert!(!staging_dir(&app).exists());
    assert!(!dmg.exists());
}

#[test]
fn prepare_accepts_an_uppercase_digest() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = fake_app(&dir.path().join("apps"), "Track.app", "8.0.0", "com.nemooon.track");
    let (dmg, hash) = release_dmg(dir.path(), "9.0.0", "com.nemooon.track");
    prepare(&app, "9.0.0", &hash.to_uppercase(), &dmg).unwrap();
}

#[test]
fn prepare_refuses_another_version_or_id() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = fake_app(&dir.path().join("apps"), "Track.app", "8.0.0", "com.nemooon.track");

    let (dmg, hash) = release_dmg(dir.path(), "8.9.0", "com.nemooon.track");
    let err = prepare(&app, "9.0.0", &hash, &dmg).unwrap_err();
    assert!(err.contains("9.0.0") && err.contains("8.9.0"), "{err}");
    assert!(!staging_dir(&app).exists());
    assert!(!dmg.exists());

    let (dmg, hash) = release_dmg(dir.path(), "9.0.0", "com.example.other");
    let err = prepare(&app, "9.0.0", &hash, &dmg).unwrap_err();
    assert!(err.contains("com.example.other"), "{err}");
    assert!(!staging_dir(&app).exists());
    assert!(!dmg.exists());
}

#[test]
fn prepare_refuses_a_file_that_is_not_a_dmg() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = fake_app(&dir.path().join("apps"), "Track.app", "8.0.0", "com.nemooon.track");
    let dmg = dir.path().join("Track-9.0.0.dmg");
    fs::write(&dmg, "<html>Not Found</html>").unwrap();
    let hash = sha256_hex(&dmg).unwrap();

    let err = prepare(&app, "9.0.0", &hash, &dmg).unwrap_err();
    assert!(err.contains("開けません"), "{err}");
    assert!(!staging_dir(&app).exists());
    assert!(!dmg.exists());
}

#[test]
fn prepare_refuses_a_dmg_without_track_app() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = fake_app(&dir.path().join("apps"), "Track.app", "8.0.0", "com.nemooon.track");
    let (dmg, hash) = dmg_with(dir.path(), "Other.app", "9.0.0", "com.nemooon.track");

    let err = prepare(&app, "9.0.0", &hash, &dmg).unwrap_err();

    assert!(err.contains("Track.app がありません"), "{err}");
    assert!(!staged_app(&app).exists());
    assert_not_mounted(&app);
    assert!(!staging_dir(&app).exists());
}

#[test]
fn clean_up_detaches_a_leftover_mount() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = fake_app(&dir.path().join("apps"), "Track.app", "8.0.0", "com.nemooon.track");
    let (dmg, _) = release_dmg(dir.path(), "9.0.0", "com.nemooon.track");
    // A Track that quit while the disk image was mounted.
    let mount = mount_point(&app);
    fs::create_dir_all(&mount).unwrap();
    let output = Command::new("/usr/bin/hdiutil").args(["attach", "-quiet", "-nobrowse", "-readonly", "-noautoopen", "-mountpoint"]).arg(&mount).arg(&dmg).output().unwrap();
    assert!(output.status.success(), "hdiutil attach: {}", String::from_utf8_lossy(&output.stderr));
    assert!(mount.join("Track.app").is_dir());

    clean_up(&app);

    assert_not_mounted(&app);
    assert!(!staging_dir(&app).exists());
    check_bundle(&app, "8.0.0").unwrap();
}

#[test]
fn prepare_starts_over_from_leftovers() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let apps = dir.path().join("apps");
    let app = fake_app(&apps, "Track.app", "8.0.0", "com.nemooon.track");
    let stale = staging_dir(&app);
    fake_app(&stale, "Track.app", "7.0.0", "com.nemooon.track");
    fs::write(stale.join("junk.txt"), "x").unwrap();

    let (dmg, hash) = release_dmg(dir.path(), "9.0.0", "com.nemooon.track");
    prepare(&app, "9.0.0", &hash, &dmg).unwrap();
    assert!(!stale.join("junk.txt").exists());
    check_bundle(&staged_app(&app), "9.0.0").unwrap();
    assert_eq!(fs::read_dir(&stale).unwrap().count(), 1, "only the new Track.app");

    let (dmg, hash) = release_dmg(&dir.path().join("again"), "9.0.0", "com.nemooon.track");
    prepare(&app, "9.0.0", &hash, &dmg).unwrap();
    check_bundle(&staged_app(&app), "9.0.0").unwrap();
    assert_eq!(fs::read_dir(&stale).unwrap().count(), 1);
}

#[test]
fn no_digest_means_no_download() {
    let dir = tempfile::tempdir().unwrap();
    let app = fake_app(&dir.path().join("apps"), "Track.app", "8.0.0", "com.nemooon.track");
    let release = Release { version: "9.0.0".into(), ..Default::default() };

    let err = download_and_prepare(&release, &app).unwrap_err();

    assert_eq!(err, "リリースにハッシュがないため、アップデートできません。");
    assert!(!staging_dir(&app).exists());
}

/// An installed 8.0.0 app and a prepared 9.0.0 beside it.
fn app_with_prepared(dir: &Path, name: &str) -> PathBuf {
    let app = fake_app(&dir.join("apps"), name, "8.0.0", "com.nemooon.track");
    let (dmg, hash) = release_dmg(dir, "9.0.0", "com.nemooon.track");
    prepare(&app, "9.0.0", &hash, &dmg).unwrap();
    app
}

/// A rename that does the real thing except on the calls listed (1-based), which fail.
fn failing_on(calls: &'static [usize]) -> impl Fn(&Path, &Path) -> std::io::Result<()> {
    let n = Cell::new(0);
    move |from, to| {
        n.set(n.get() + 1);
        if calls.contains(&n.get()) { Err(std::io::Error::other("simulated")) } else { fs::rename(from, to) }
    }
}

#[test]
fn swap_puts_the_new_app_in_place() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = app_with_prepared(dir.path(), "Track.app");

    swap(&app).unwrap();

    check_bundle(&app, "9.0.0").unwrap();
    check_bundle(&retired_app(&app), "8.0.0").unwrap();
    assert!(!staged_app(&app).exists());
    end_session();
    clean_up(&app);
    assert!(!staging_dir(&app).exists());
    check_bundle(&app, "9.0.0").unwrap();
}

#[test]
fn swap_keeps_a_renamed_app_under_its_name() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = app_with_prepared(dir.path(), "Track 2.app");

    swap(&app).unwrap();

    check_bundle(&app, "9.0.0").unwrap();
    assert!(!app.with_file_name("Track.app").exists());
}

#[test]
fn swap_puts_the_old_app_back_when_it_fails() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = app_with_prepared(dir.path(), "Track.app");

    let err = swap_with(&app, &failing_on(&[2])).unwrap_err();

    assert!(err.contains("simulated"), "{err}");
    check_bundle(&app, "8.0.0").unwrap();
    check_bundle(&staged_app(&app), "9.0.0").unwrap();
    assert!(!retired_app(&app).exists());
}

#[test]
fn swap_reports_when_the_app_cannot_be_moved() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = app_with_prepared(dir.path(), "Track.app");

    let err = swap_with(&app, &failing_on(&[1])).unwrap_err();

    assert!(err.contains("入れ替えられませんでした") && err.contains("simulated"), "{err}");
    check_bundle(&app, "8.0.0").unwrap();
    assert!(staged_app(&app).exists());
    assert!(!retired_app(&app).exists());
}

#[test]
fn swap_says_where_the_old_app_is_when_it_cannot_be_put_back() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = app_with_prepared(dir.path(), "Track.app");

    let err = swap_with(&app, &failing_on(&[2, 3])).unwrap_err();

    assert!(err.contains(&retired_app(&app).display().to_string()), "{err}");
    check_bundle(&retired_app(&app), "8.0.0").unwrap();
}

#[test]
fn swap_clears_an_old_copy_left_by_an_interrupted_update() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = app_with_prepared(dir.path(), "Track.app");
    fake_app(retired_app(&app).parent().unwrap(), "Track.app", "7.0.0", "com.nemooon.track");

    swap(&app).unwrap();

    check_bundle(&app, "9.0.0").unwrap();
    check_bundle(&retired_app(&app), "8.0.0").unwrap();
}

#[test]
fn swap_without_a_prepared_app_changes_nothing() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = fake_app(&dir.path().join("apps"), "Track.app", "8.0.0", "com.nemooon.track");

    assert!(swap(&app).is_err());

    check_bundle(&app, "8.0.0").unwrap();
    assert!(!staging_dir(&app).exists());
}

#[test]
fn clean_up_removes_leftovers_only() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = fake_app(&dir.path().join("apps"), "Track.app", "8.0.0", "com.nemooon.track");
    clean_up(&app);
    check_bundle(&app, "8.0.0").unwrap();

    fake_app(&staging_dir(&app).join("old"), "Track.app", "7.0.0", "com.nemooon.track");
    fake_app(&staging_dir(&app), "Track.app", "9.0.0", "com.nemooon.track");
    let other = app.with_file_name("other.txt");
    fs::write(&other, "x").unwrap();

    clean_up(&app);

    assert!(!staging_dir(&app).exists());
    assert!(other.exists());
    check_bundle(&app, "8.0.0").unwrap();
}

/// While an update is being prepared, the swap refuses at once (it runs on the main thread and
/// must not wait) and changes nothing, and a second preparation refuses before downloading.
#[test]
fn nothing_overlaps_an_update_being_prepared() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = app_with_prepared(dir.path(), "Track.app");
    let held = busy().expect("the guard is free");

    let err = swap(&app).unwrap_err();
    assert_eq!(err, "アップデートの準備が終わってからもう一度お試しください。");
    check_bundle(&app, "8.0.0").unwrap();
    check_bundle(&staged_app(&app), "9.0.0").unwrap();
    assert!(!retired_app(&app).exists());

    let version = "9.0.71";
    let release = Release { version: version.into(), assets: vec![Asset { name: DMG_NAME.into(), digest: Some("0".repeat(64)) }], ..Default::default() };
    let dmg = crate::update::dmg_download_path(version);
    let other = fake_app(&dir.path().join("other"), "Track.app", "8.0.0", "com.nemooon.track");
    let err = download_and_prepare(&release, &other).unwrap_err();
    assert_eq!(err, "アップデートの準備中です。");
    assert!(!dmg.exists() && !dmg.with_extension("dmg.part").exists(), "nothing downloaded");
    assert!(!staging_dir(&other).exists(), "nothing unpacked");

    drop(held);
    swap(&app).unwrap();
    check_bundle(&app, "9.0.0").unwrap();
}

/// The installed 8.0.0 is moved aside, the prepared 9.0.0 cannot take its place, and the old
/// one cannot be put back either: nothing is left at `app`.
fn app_after_a_double_failure(dir: &Path, name: &str) -> PathBuf {
    let app = app_with_prepared(dir, name);
    swap_with(&app, &failing_on(&[2, 3])).unwrap_err();
    assert!(!app.exists());
    check_bundle(&retired_app(&app), "8.0.0").unwrap();
    app
}

#[test]
fn retired_app_is_kept_under_its_own_name() {
    let app = Path::new("/Applications/Track 2.app");
    assert_eq!(retired_app(app), Path::new("/Applications/.Track-update/old/Track 2.app"));
}

#[test]
fn a_new_preparation_puts_back_the_old_app_first() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = app_after_a_double_failure(dir.path(), "Track.app");

    let (dmg, hash) = release_dmg(&dir.path().join("again"), "9.0.0", "com.nemooon.track");
    prepare(&app, "9.0.0", &hash, &dmg).unwrap();

    check_bundle(&app, "8.0.0").unwrap();
    check_bundle(&staged_app(&app), "9.0.0").unwrap();
    assert!(!retired_app(&app).exists());

    swap(&app).unwrap();
    check_bundle(&app, "9.0.0").unwrap();
    check_bundle(&retired_app(&app), "8.0.0").unwrap();
}

#[test]
fn a_preparation_that_cannot_put_the_old_app_back_deletes_nothing() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = app_after_a_double_failure(dir.path(), "Track.app");
    let (dmg, hash) = release_dmg(&dir.path().join("again"), "9.0.0", "com.nemooon.track");
    // The folder holding Track.app takes nothing new, so the old app cannot go back.
    let apps = app.parent().unwrap().to_path_buf();
    let _restore = Restore(apps.clone());
    fs::set_permissions(&apps, fs::Permissions::from_mode(0o555)).unwrap();

    let err = prepare(&app, "9.0.0", &hash, &dmg).unwrap_err();

    assert!(err.contains(&retired_app(&app).display().to_string()) && err.contains(&app.display().to_string()), "{err}");
    check_bundle(&retired_app(&app), "8.0.0").unwrap();
    check_bundle(&staged_app(&app), "9.0.0").unwrap();
    assert!(!app.exists());
}

#[test]
fn a_failed_preparation_keeps_an_old_app_it_cannot_put_back() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = app_after_a_double_failure(dir.path(), "Track.app");
    let apps = app.parent().unwrap().to_path_buf();
    let _restore = Restore(apps.clone());
    fs::set_permissions(&apps, fs::Permissions::from_mode(0o555)).unwrap();

    let (dmg, hash) = release_dmg(&dir.path().join("again"), "9.0.0", "com.nemooon.track");
    let mut wrong = hash.clone();
    wrong.replace_range(0..1, if hash.starts_with('0') { "1" } else { "0" });
    prepare(&app, "9.0.0", &wrong, &dmg).unwrap_err();
    check_bundle(&retired_app(&app), "8.0.0").unwrap();

    let dmg = dir.path().join("Track-9.0.0.dmg");
    fs::write(&dmg, "<html>Not Found</html>").unwrap();
    let hash = sha256_hex(&dmg).unwrap();
    prepare(&app, "9.0.0", &hash, &dmg).unwrap_err();
    check_bundle(&retired_app(&app), "8.0.0").unwrap();
    assert!(!app.exists());
}

#[test]
fn clean_up_leaves_an_update_being_prepared_by_another_track() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = app_with_prepared(dir.path(), "Track.app");

    // `clean_up` opens the folder anew, as another Track starting up would.
    clean_up(&app);

    check_bundle(&staged_app(&app), "9.0.0").unwrap();
    check_bundle(&app, "8.0.0").unwrap();
}

#[test]
fn clean_up_waits_until_the_updating_track_has_quit() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = app_with_prepared(dir.path(), "Track.app");
    swap(&app).unwrap();

    clean_up(&app);
    check_bundle(&retired_app(&app), "8.0.0").unwrap();

    end_session();
    clean_up(&app);
    assert!(!staging_dir(&app).exists());
    check_bundle(&app, "9.0.0").unwrap();
}

#[test]
fn another_track_cannot_prepare_while_one_is_preparing() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = fake_app(&dir.path().join("apps"), "Track.app", "8.0.0", "com.nemooon.track");
    fake_app(&staging_dir(&app), "Track.app", "9.5.0", "com.nemooon.track");
    let held = lock_as_another_track(&app);

    let (dmg, hash) = release_dmg(dir.path(), "9.0.0", "com.nemooon.track");
    let err = prepare(&app, "9.0.0", &hash, &dmg).unwrap_err();
    assert_eq!(err, OTHER_TRACK);
    check_bundle(&staged_app(&app), "9.5.0").unwrap();
    assert_eq!(fs::read_dir(staging_dir(&app)).unwrap().count(), 1);

    let version = "9.0.72";
    let release = Release { version: version.into(), assets: vec![Asset { name: DMG_NAME.into(), digest: Some("0".repeat(64)) }], ..Default::default() };
    let dmg = crate::update::dmg_download_path(version);
    let err = download_and_prepare(&release, &app).unwrap_err();
    assert_eq!(err, OTHER_TRACK);
    assert!(!dmg.exists() && !dmg.with_extension("dmg.part").exists(), "nothing downloaded");
    check_bundle(&staged_app(&app), "9.5.0").unwrap();
    check_bundle(&app, "8.0.0").unwrap();
    drop(held);
}

#[test]
fn swap_needs_an_update_prepared_by_this_track() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = fake_app(&dir.path().join("apps"), "Track.app", "8.0.0", "com.nemooon.track");
    fake_app(&staging_dir(&app), "Track.app", "9.0.0", "com.nemooon.track");

    assert_eq!(swap(&app).unwrap_err(), NOTHING_PREPARED);

    check_bundle(&app, "8.0.0").unwrap();
    check_bundle(&staged_app(&app), "9.0.0").unwrap();
    assert!(!retired_app(&app).exists());
}

#[test]
fn clean_up_puts_back_an_old_app_whose_place_is_empty() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("apps/Track.app");
    fake_app(retired_app(&app).parent().unwrap(), "Track.app", "8.0.0", "com.nemooon.track");

    clean_up(&app);

    check_bundle(&app, "8.0.0").unwrap();
    assert!(!staging_dir(&app).exists());
}

#[test]
fn clean_up_deletes_an_old_app_whose_place_is_taken() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = fake_app(&dir.path().join("apps"), "Track.app", "9.0.0", "com.nemooon.track");
    fake_app(retired_app(&app).parent().unwrap(), "Track.app", "8.0.0", "com.nemooon.track");

    clean_up(&app);

    check_bundle(&app, "9.0.0").unwrap();
    assert!(!staging_dir(&app).exists());
}

#[test]
fn copies_with_other_names_keep_their_own_old_app() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let second = app_after_a_double_failure(dir.path(), "Track 2.app");
    assert!(retired_app(&second).ends_with(".Track-update/old/Track 2.app"));
    let first = fake_app(second.parent().unwrap(), "Track.app", "8.5.0", "com.nemooon.track");
    end_session();

    clean_up(&first);

    check_bundle(&second, "8.0.0").unwrap();
    check_bundle(&first, "8.5.0").unwrap();
    assert!(!staging_dir(&first).exists());
}

/// A staging folder that is a link (somebody could point it elsewhere after the check) is never
/// used: nothing is unpacked through it, and startup leaves what it points at alone.
#[test]
fn a_linked_staging_folder_is_refused() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = fake_app(&dir.path().join("apps"), "Track.app", "8.0.0", "com.nemooon.track");
    let (dmg, hash) = release_dmg(dir.path(), "9.0.0", "com.nemooon.track");
    let elsewhere = dir.path().join("elsewhere");
    fs::create_dir_all(elsewhere.join("kept")).unwrap();
    fs::set_permissions(&elsewhere, fs::Permissions::from_mode(0o755)).unwrap();
    std::os::unix::fs::symlink(&elsewhere, staging_dir(&app)).unwrap();

    let err = prepare(&app, "9.0.0", &hash, &dmg).unwrap_err();
    assert!(err.contains("自分のものではない"), "{err}");
    assert!(!elsewhere.join("Track.app").exists(), "nothing unpacked through the link");
    assert_eq!(swap(&app).unwrap_err(), NOTHING_PREPARED);

    clean_up(&app);
    assert!(elsewhere.join("kept").is_dir(), "what the link points at is left alone");
    assert_eq!(fs::metadata(&elsewhere).unwrap().permissions().mode() & 0o777, 0o755, "its mode too");
    check_bundle(&app, "8.0.0").unwrap();
}

/// The staging folder is closed to other users once this Track takes it.
#[test]
fn the_staging_folder_is_owner_only() {
    let _serial = serial();
    let dir = tempfile::tempdir().unwrap();
    let app = fake_app(&dir.path().join("apps"), "Track.app", "8.0.0", "com.nemooon.track");
    fs::create_dir_all(staging_dir(&app)).unwrap();
    fs::set_permissions(staging_dir(&app), fs::Permissions::from_mode(0o777)).unwrap();
    let (dmg, hash) = release_dmg(dir.path(), "9.0.0", "com.nemooon.track");

    prepare(&app, "9.0.0", &hash, &dmg).unwrap();

    assert_eq!(fs::metadata(staging_dir(&app)).unwrap().permissions().mode() & 0o777, 0o700);
    check_bundle(&staged_app(&app), "9.0.0").unwrap();
}
