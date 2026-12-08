use crate::update::{Release, installed_by_homebrew, is_newer, parse_brew_cask_version, parse_release, zip_digest, zip_name};
#[cfg(unix)]
use crate::update::run_homebrew_update;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use std::path::{Path, PathBuf};

#[test]
fn newer_versions_compare_by_numbers_and_prereleases() {
    assert!(is_newer("0.8.0", "0.7.4"));
    assert!(is_newer("0.10.0", "0.9.9"), "numbers, not text");
    assert!(!is_newer("0.7.4", "0.8.0-alpha.1"), "the Tauri release is older than the GPUI alpha");
    assert!(is_newer("0.8.0", "0.8.0-alpha.1"), "a release beats its prerelease");
    assert!(is_newer("0.8.0-beta.1", "0.8.0-alpha.1"));
    assert!(is_newer("0.8.0-alpha.2", "0.8.0-alpha.1"));
    assert!(!is_newer("0.8.0-alpha.1", "0.8.0-alpha.1"));
    assert!(is_newer("v0.9.0", "0.8.0"), "a leading v is ignored");
}

#[test]
fn reads_the_latest_release() {
    let json = r###"{"tag_name":"v0.9.0","body":"## 変更\n- 速くなった","html_url":"https://github.com/nemooon/track/releases/tag/v0.9.0"}"###;
    assert_eq!(
        parse_release(json),
        Some(Release { version: "0.9.0".into(), notes: "## 変更\n- 速くなった".into(), url: "https://github.com/nemooon/track/releases/tag/v0.9.0".into(), ..Default::default() })
    );
    assert_eq!(parse_release(r#"{"message":"Not Found"}"#), None);
}

#[test]
fn parses_homebrew_cask_version() {
    assert_eq!(parse_brew_cask_version(b"track 0.4.0\n"), Some("0.4.0".into()));
    assert_eq!(parse_brew_cask_version(b""), None);
}

#[cfg(unix)]
fn script(dir: &Path, name: &str, body: &str) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}\n")).unwrap();
    let mut permissions = fs::metadata(&path).unwrap().permissions();
    permissions.set_mode(0o700);
    fs::set_permissions(&path, permissions).unwrap();
    path
}

#[cfg(unix)]
#[test]
fn runs_the_homebrew_upgrade_and_checks_the_version() {
    let dir = tempfile::tempdir().unwrap();
    let brew = script(
        dir.path(),
        "brew",
        r#"
d=$(dirname "$0")
if [ "$1" = "list" ]; then
  if [ -f "$d/updated" ]; then echo "track 0.9.0"; else echo "track 0.8.0"; fi
elif [ "$1" = "upgrade" ]; then
  printf '%s\n' "$*" > "$d/arguments"
  touch "$d/updated"
else
  exit 1
fi
"#,
    );
    let xattr = script(dir.path(), "xattr", r#"printf '%s\n' "$*" > "$(dirname "$0")/xattr-arguments""#);
    let app = dir.path().join("Track.app");
    run_homebrew_update(&brew, &xattr, &app, "0.9.0").unwrap();
    assert_eq!(fs::read_to_string(dir.path().join("arguments")).unwrap().trim(), "upgrade --cask --no-quit --no-ask nemooon/tap/track");
    assert_eq!(fs::read_to_string(dir.path().join("xattr-arguments")).unwrap().trim(), format!("-dr com.apple.quarantine {}", app.display()));
}

#[cfg(unix)]
#[test]
fn refuses_when_track_is_not_from_homebrew() {
    let dir = tempfile::tempdir().unwrap();
    let brew = script(dir.path(), "brew", "exit 1");
    let error = run_homebrew_update(&brew, &dir.path().join("xattr"), &dir.path().join("Track.app"), "0.9.0").unwrap_err();
    assert!(error.contains("Homebrewでインストールされていません"), "{error}");
}

#[cfg(unix)]
#[test]
fn reports_when_the_tap_has_not_caught_up() {
    let dir = tempfile::tempdir().unwrap();
    let brew = script(dir.path(), "brew", r#"if [ "$1" = "list" ]; then echo "track 0.8.0"; fi"#);
    let error = run_homebrew_update(&brew, &dir.path().join("xattr-must-not-run"), &dir.path().join("Track.app"), "0.9.0").unwrap_err();
    assert!(error.contains("まだバージョン0.9.0が反映されていません"), "{error}");
}

/// Homebrew keeps `Caskroom/track/<version>/Track.app` pointing at the app it put in place.
#[cfg(unix)]
#[test]
fn installed_by_homebrew_when_its_caskroom_points_at_this_app() {
    let d = tempfile::tempdir().unwrap();
    let apps = d.path().join("Applications");
    let app = apps.join("Track.app");
    fs::create_dir_all(&app).unwrap();
    let caskroom = d.path().join("Caskroom");
    fs::create_dir_all(caskroom.join("track/0.8.0")).unwrap();
    std::os::unix::fs::symlink(&app, caskroom.join("track/0.8.0/Track.app")).unwrap();
    assert!(installed_by_homebrew(&[caskroom.as_path()], &app));

    let elsewhere = d.path().join("Downloads/Track.app");
    fs::create_dir_all(&elsewhere).unwrap();
    assert!(!installed_by_homebrew(&[caskroom.as_path()], &elsewhere), "a copy from the DMG somewhere else");
}

#[test]
fn not_installed_by_homebrew_without_its_caskroom() {
    let d = tempfile::tempdir().unwrap();
    let app = d.path().join("Applications/Track.app");
    fs::create_dir_all(&app).unwrap();
    let missing = d.path().join("Caskroom");
    assert!(!installed_by_homebrew(&[missing.as_path()], &app), "no Homebrew");
    fs::create_dir_all(missing.join("other/1.0/Other.app")).unwrap();
    assert!(!installed_by_homebrew(&[missing.as_path()], &app), "Homebrew without Track");
}

#[test]
fn the_windows_installer_comes_from_the_release() {
    assert_eq!(crate::update::installer_url("0.9.0"), "https://github.com/nemooon/track/releases/download/v0.9.0/Track-0.9.0-setup.exe");
    assert!(crate::update::installer_download_path("0.9.0").ends_with("Track-0.9.0-setup.exe"));
    assert!(crate::update::INSTALLER_UPDATE_ARGS.contains(&"/relaunch=1"));
}

/// Only a Track the installer put in place (its uninstaller beside it) updates itself.
#[test]
fn installed_by_installer_looks_for_the_uninstaller() {
    let d = tempfile::tempdir().unwrap();
    let exe = d.path().join("Track.exe");
    fs::write(&exe, b"MZ").unwrap();
    assert!(!crate::update::installed_by_installer(&exe), "from the zip");
    fs::write(d.path().join("unins000.exe"), b"MZ").unwrap();
    assert!(crate::update::installed_by_installer(&exe));
}

/// An error page saved instead of the installer is refused (and removed).
#[test]
fn a_downloaded_installer_must_be_a_windows_program() {
    let d = tempfile::tempdir().unwrap();
    let page = d.path().join("page.exe");
    fs::write(&page, b"<html>Not Found</html>").unwrap();
    assert!(crate::update::check_installer(&page).is_err());
    assert!(!page.exists());
    let exe = d.path().join("ok.exe");
    let mut bytes = b"MZ".to_vec();
    bytes.resize(1_200_000, 0);
    fs::write(&exe, bytes).unwrap();
    assert!(crate::update::check_installer(&exe).is_ok());
}

#[test]
fn reads_the_assets_and_their_digests() {
    let json = r#"{"tag_name":"v0.9.0","assets":[{"name":"Track-0.9.0.zip","digest":"sha256:ABCD"},{"name":"Track.dmg"}]}"#;
    let release = parse_release(json).unwrap();
    assert_eq!(release.assets.len(), 2);
    assert_eq!(zip_digest(&release), Some("abcd"));

    let none = parse_release(r#"{"tag_name":"v0.9.0"}"#).unwrap();
    assert!(none.assets.is_empty());
    assert_eq!(zip_digest(&none), None);

    let other = parse_release(r#"{"tag_name":"v0.9.0","assets":[{"name":"Track-0.9.0.zip","digest":"md5:abcd"}]}"#).unwrap();
    assert_eq!(zip_digest(&other), None);
}

#[test]
fn the_zip_comes_from_the_release() {
    assert_eq!(zip_name("0.9.0"), "Track-0.9.0.zip");
    assert_eq!(crate::update::zip_url("0.9.0"), "https://github.com/nemooon/track/releases/download/v0.9.0/Track-0.9.0.zip");
}
