//! On Windows, embeds the icon and version information (packaging/windows/track.rc) in the exe.
fn main() {
    println!("cargo:rerun-if-changed=../../packaging/windows/track.rc");
    println!("cargo:rerun-if-changed=../../packaging/windows/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let v = |k: &str| std::env::var(k).unwrap();
    let macros = [
        format!("TRACK_VERSION_MAJOR={}", v("CARGO_PKG_VERSION_MAJOR")),
        format!("TRACK_VERSION_MINOR={}", v("CARGO_PKG_VERSION_MINOR")),
        format!("TRACK_VERSION_PATCH={}", v("CARGO_PKG_VERSION_PATCH")),
        format!("TRACK_VERSION_STRING=\"{}\"", v("CARGO_PKG_VERSION")),
    ];
    embed_resource::compile("../../packaging/windows/track.rc", &macros).manifest_optional().unwrap();
}
