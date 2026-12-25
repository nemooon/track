//! What only the browser demo needs: the web platform and its fonts.
use crate::ui::icons::AppAssets;
use gpui_web::{CanvasFontFallback, WebBackendPreference, WebPlatform};
use std::borrow::Cow;
use std::rc::Rc;

/// One canvas on one thread. Japanese text is drawn with the browser's own fonts, so no Japanese
/// font has to be downloaded.
pub fn application() -> gpui::Application {
    gpui_platform::web_init();
    let platform = WebPlatform::new_with_backend_and_font_fallback(false, WebBackendPreference::Auto, CanvasFontFallback::EmojiAndCjk);
    gpui::Application::with_platform(Rc::new(platform)).with_assets(AppAssets(gpui_kit_assets::Assets::new("")))
}

/// Notes when a step of the start was reached, for the browser's Performance panel.
pub fn mark(step: &str) {
    if let Some(p) = web_sys::window().and_then(|w| w.performance()) {
        let _ = p.mark(step);
    }
}

/// The platform starts without fonts: Latin letters and digits come from these.
pub fn add_fonts(cx: &gpui::App) {
    let fonts: [&'static [u8]; 2] = [include_bytes!("../../../web/fonts/InterVariable.ttf"), include_bytes!("../../../web/fonts/FiraMono-Medium.ttf")];
    if let Err(e) = cx.text_system().add_fonts(fonts.map(Cow::Borrowed).to_vec()) {
        web_sys::console::error_1(&format!("フォントを読み込めません: {e:#}").into());
    }
}
