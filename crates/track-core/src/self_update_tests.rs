use crate::self_update::{Blocked, blocked, check_bundle, download_and_prepare, prepare, sha256_hex, staged_app, staging_dir};
use crate::update::Release;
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

    assert!(prepare(&app, "9.0.0", &hash, &zip).is_err());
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
