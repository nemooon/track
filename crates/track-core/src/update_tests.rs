use crate::update::{DMG_NAME, Release, dmg_digest, is_newer, parse_release};
use std::fs;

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
fn the_windows_installer_comes_from_the_release() {
    assert_eq!(crate::update::installer_url("0.9.0"), "https://github.com/nemooon/track/releases/download/v0.9.0/Track-setup.exe");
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
    let json = r#"{"tag_name":"v0.9.0","assets":[{"name":"Track.dmg","digest":"sha256:ABCD"},{"name":"Track-0.9.0.zip","digest":"sha256:EF01"}]}"#;
    let release = parse_release(json).unwrap();
    assert_eq!(release.assets.len(), 2);
    assert_eq!(dmg_digest(&release), Some("abcd"));

    let zip_only = parse_release(r#"{"tag_name":"v0.9.0","assets":[{"name":"Track-0.9.0.zip","digest":"sha256:EF01"}]}"#).unwrap();
    assert_eq!(dmg_digest(&zip_only), None, "only Track.dmg counts");

    let undigested = parse_release(r#"{"tag_name":"v0.9.0","assets":[{"name":"Track.dmg"}]}"#).unwrap();
    assert_eq!(dmg_digest(&undigested), None);

    let none = parse_release(r#"{"tag_name":"v0.9.0"}"#).unwrap();
    assert!(none.assets.is_empty());
    assert_eq!(dmg_digest(&none), None);

    let other = parse_release(r#"{"tag_name":"v0.9.0","assets":[{"name":"Track.dmg","digest":"md5:abcd"}]}"#).unwrap();
    assert_eq!(dmg_digest(&other), None);
}

#[test]
fn the_dmg_comes_from_the_release() {
    assert_eq!(DMG_NAME, "Track.dmg");
    assert_eq!(crate::update::dmg_url("0.9.0"), "https://github.com/nemooon/track/releases/download/v0.9.0/Track.dmg");
}
