use crate::self_update::{Blocked, blocked, check_bundle, clean_up, download_and_prepare, prepare, retired_app, sha256_hex, staged_app, staging_dir, swap, swap_with};
use crate::update::Release;
use std::cell::Cell;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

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

/// Zips `app` the way release.sh does.
fn zip_of(app: &Path, zip: &Path) {
    let status = Command::new("/usr/bin/ditto").args(["-c", "-k", "--sequesterRsrc", "--keepParent"]).arg(app).arg(zip).status().unwrap();
    assert!(status.success(), "ditto -c");
}

/// A zip of a fake Track.app (named `Track.app` inside) plus its hash.
fn release_zip(dir: &Path, version: &str, id: &str) -> (PathBuf, String) {
    let src = dir.join(format!("src-{version}-{id}"));
    let app = fake_app(&src, "Track.app", version, id);
    let zip = dir.join(format!("Track-{version}-{id}.zip"));
    zip_of(&app, &zip);
    let hash = sha256_hex(&zip).unwrap();
    (zip, hash)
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
fn prepare_unpacks_a_good_zip() {
    let dir = tempfile::tempdir().unwrap();
    let apps = dir.path().join("apps");
    let app = fake_app(&apps, "Track.app", "8.0.0", "com.nemooon.track");
    let (zip, hash) = release_zip(dir.path(), "9.0.0", "com.nemooon.track");

    prepare(&app, "9.0.0", &hash, &zip).unwrap();

    assert!(staged_app(&app).is_dir());
    check_bundle(&staged_app(&app), "9.0.0").unwrap();
    assert!(!zip.exists(), "the zip is removed once unpacked");
    check_bundle(&app, "8.0.0").unwrap();
}

#[test]
fn prepare_refuses_a_wrong_hash() {
    let dir = tempfile::tempdir().unwrap();
    let apps = dir.path().join("apps");
    let app = fake_app(&apps, "Track.app", "8.0.0", "com.nemooon.track");
    let (zip, hash) = release_zip(dir.path(), "9.0.0", "com.nemooon.track");
    let mut wrong = hash.clone();
    wrong.replace_range(0..1, if hash.starts_with('0') { "1" } else { "0" });

    let err = prepare(&app, "9.0.0", &wrong, &zip).unwrap_err();

    assert!(err.contains("ハッシュ"), "{err}");
    assert!(!staging_dir(&app).exists());
    assert!(!zip.exists());
}

#[test]
fn prepare_accepts_an_uppercase_digest() {
    let dir = tempfile::tempdir().unwrap();
    let app = fake_app(&dir.path().join("apps"), "Track.app", "8.0.0", "com.nemooon.track");
    let (zip, hash) = release_zip(dir.path(), "9.0.0", "com.nemooon.track");
    prepare(&app, "9.0.0", &hash.to_uppercase(), &zip).unwrap();
}

#[test]
fn prepare_refuses_another_version_or_id() {
    let dir = tempfile::tempdir().unwrap();
    let app = fake_app(&dir.path().join("apps"), "Track.app", "8.0.0", "com.nemooon.track");

    let (zip, hash) = release_zip(dir.path(), "8.9.0", "com.nemooon.track");
    let err = prepare(&app, "9.0.0", &hash, &zip).unwrap_err();
    assert!(err.contains("9.0.0") && err.contains("8.9.0"), "{err}");
    assert!(!staging_dir(&app).exists());
    assert!(!zip.exists());

    let (zip, hash) = release_zip(dir.path(), "9.0.0", "com.example.other");
    let err = prepare(&app, "9.0.0", &hash, &zip).unwrap_err();
    assert!(err.contains("com.example.other"), "{err}");
    assert!(!staging_dir(&app).exists());
    assert!(!zip.exists());
}

#[test]
fn prepare_refuses_a_file_that_is_not_a_zip() {
    let dir = tempfile::tempdir().unwrap();
    let app = fake_app(&dir.path().join("apps"), "Track.app", "8.0.0", "com.nemooon.track");
    let zip = dir.path().join("Track-9.0.0.zip");
    fs::write(&zip, "<html>Not Found</html>").unwrap();
    let hash = sha256_hex(&zip).unwrap();

    let err = prepare(&app, "9.0.0", &hash, &zip).unwrap_err();
    assert!(err.contains("展開"), "{err}");
    assert!(!staging_dir(&app).exists());
    assert!(!zip.exists());
}

#[test]
fn prepare_starts_over_from_leftovers() {
    let dir = tempfile::tempdir().unwrap();
    let apps = dir.path().join("apps");
    let app = fake_app(&apps, "Track.app", "8.0.0", "com.nemooon.track");
    let stale = staging_dir(&app);
    fake_app(&stale, "Track.app", "7.0.0", "com.nemooon.track");
    fs::write(stale.join("junk.txt"), "x").unwrap();

    let (zip, hash) = release_zip(dir.path(), "9.0.0", "com.nemooon.track");
    prepare(&app, "9.0.0", &hash, &zip).unwrap();
    assert!(!stale.join("junk.txt").exists());
    check_bundle(&staged_app(&app), "9.0.0").unwrap();
    assert_eq!(fs::read_dir(&stale).unwrap().count(), 1, "only the new Track.app");

    let (zip, hash) = release_zip(&dir.path().join("again"), "9.0.0", "com.nemooon.track");
    prepare(&app, "9.0.0", &hash, &zip).unwrap();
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
    let (zip, hash) = release_zip(dir, "9.0.0", "com.nemooon.track");
    prepare(&app, "9.0.0", &hash, &zip).unwrap();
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
    let dir = tempfile::tempdir().unwrap();
    let app = app_with_prepared(dir.path(), "Track.app");

    swap(&app).unwrap();

    check_bundle(&app, "9.0.0").unwrap();
    check_bundle(&retired_app(&app), "8.0.0").unwrap();
    assert!(!staged_app(&app).exists());
    clean_up(&app);
    assert!(!staging_dir(&app).exists());
    check_bundle(&app, "9.0.0").unwrap();
}

#[test]
fn swap_keeps_a_renamed_app_under_its_name() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_with_prepared(dir.path(), "Track 2.app");

    swap(&app).unwrap();

    check_bundle(&app, "9.0.0").unwrap();
    assert!(!app.with_file_name("Track.app").exists());
}

#[test]
fn swap_puts_the_old_app_back_when_it_fails() {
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
    let dir = tempfile::tempdir().unwrap();
    let app = app_with_prepared(dir.path(), "Track.app");

    let err = swap_with(&app, &failing_on(&[2, 3])).unwrap_err();

    assert!(err.contains(&retired_app(&app).display().to_string()), "{err}");
    check_bundle(&retired_app(&app), "8.0.0").unwrap();
}

#[test]
fn swap_clears_an_old_copy_left_by_an_interrupted_update() {
    let dir = tempfile::tempdir().unwrap();
    let app = app_with_prepared(dir.path(), "Track.app");
    fake_app(&staging_dir(&app), "Track-old.app", "7.0.0", "com.nemooon.track");

    swap(&app).unwrap();

    check_bundle(&app, "9.0.0").unwrap();
    check_bundle(&retired_app(&app), "8.0.0").unwrap();
}

#[test]
fn swap_without_a_prepared_app_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let app = fake_app(&dir.path().join("apps"), "Track.app", "8.0.0", "com.nemooon.track");

    assert!(swap(&app).is_err());

    check_bundle(&app, "8.0.0").unwrap();
    assert!(!staging_dir(&app).exists());
}

#[test]
fn clean_up_removes_leftovers_only() {
    let dir = tempfile::tempdir().unwrap();
    let app = fake_app(&dir.path().join("apps"), "Track.app", "8.0.0", "com.nemooon.track");
    clean_up(&app);
    check_bundle(&app, "8.0.0").unwrap();

    fake_app(&staging_dir(&app), "Track-old.app", "7.0.0", "com.nemooon.track");
    fake_app(&staging_dir(&app), "Track.app", "9.0.0", "com.nemooon.track");
    let other = app.with_file_name("other.txt");
    fs::write(&other, "x").unwrap();

    clean_up(&app);

    assert!(!staging_dir(&app).exists());
    assert!(other.exists());
    check_bundle(&app, "8.0.0").unwrap();
}
