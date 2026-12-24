//! Windows caption buttons (minimise, maximise/restore, close) drawn in our own title bars.
//! macOS draws its traffic lights itself, so nothing is shown there.
//!
//! The buttons only mark their areas (`window_control_area`); gpui-pre-windows turns those into
//! `HTMINBUTTON`・`HTMAXBUTTON`・`HTCLOSE`, so Windows presses them itself (and offers snap layouts
//! on the maximise button). The bar around them is `Drag` (`HTCAPTION`): see [`drag_area`].
use crate::ui::theme::palette;
use gpui::{AnyElement, App, InteractiveElement, IntoElement, ParentElement, Pixels, StatefulInteractiveElement, Styled, Window, WindowControlArea, div, prelude::FluentBuilder, px};
use gpui_component::{Icon, IconName, Sizable};

/// Brings a window forward once `App::open_window` has opened it (opening is asynchronous).
pub fn activate_when_opened(opened: gpui::Task<gpui::Result<gpui::WindowHandle<gpui_component::Root>>>, cx: &mut App) {
    cx.spawn(async move |cx| {
        if let Ok(handle) = opened.await {
            let _ = handle.update(cx, |_, window, _| window.activate_window());
        }
    })
    .detach();
}

/// Whether this platform needs our caption buttons.
pub const SHOWN: bool = !cfg!(any(target_os = "macos", target_family = "wasm"));
/// As wide as Windows' own caption buttons.
pub const BUTTON_WIDTH: Pixels = px(46.);

/// Which buttons a window has (close is always there).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Buttons {
    pub minimize: bool,
    pub maximize: bool,
}

impl Buttons {
    pub const ALL: Buttons = Buttons { minimize: true, maximize: true };
}

/// The buttons, as tall as their parent; an empty element where they aren't shown.
pub fn buttons(which: Buttons, window: &Window, cx: &App) -> AnyElement {
    if !SHOWN {
        return div().into_any_element();
    }
    let p = palette(cx);
    let button = |id: &'static str, icon: IconName, area: WindowControlArea| {
        div()
            .id(id)
            .debug_selector(move || id.into())
            .flex()
            .flex_shrink_0()
            .items_center()
            .justify_center()
            .w(BUTTON_WIDTH)
            .h_full()
            .text_color(p.text_muted)
            // Keep the bar's drag area from also answering for the button.
            .occlude()
            .window_control_area(area)
            .child(Icon::new(icon).small())
    };
    let max_icon = if window.is_maximized() { IconName::WindowRestore } else { IconName::WindowMaximize };
    div()
        .flex()
        .flex_shrink_0()
        .h_full()
        .when(which.minimize, |d| d.child(button("caption-minimize", IconName::WindowMinimize, WindowControlArea::Min).hover(move |s| s.bg(p.hover).text_color(p.text))))
        .when(which.maximize, |d| d.child(button("caption-maximize", max_icon, WindowControlArea::Max).hover(move |s| s.bg(p.hover).text_color(p.text))))
        .child(
            button("caption-close", IconName::WindowClose, WindowControlArea::Close)
                .hover(move |s| s.bg(p.caption_close).text_color(p.caption_close_text))
                .active(move |s| s.bg(p.caption_close_active).text_color(p.caption_close_text)),
        )
        .into_any_element()
}

/// Makes `bar` move the window when dragged on Windows (and maximise on a double click), like a
/// system title bar. Controls inside it must `.occlude()` to stay clickable.
pub fn drag_area<E: InteractiveElement>(bar: E) -> E {
    if SHOWN { bar.window_control_area(WindowControlArea::Drag) } else { bar }
}

/// Title bar options for the secondary windows (settings, About, updates, skills). macOS: a
/// transparent bar with the traffic lights over our content. Windows: the system's own title
/// bar, which brings its caption buttons, snapping and dark mode.
pub fn secondary_titlebar(title: &'static str) -> gpui::TitlebarOptions {
    gpui::TitlebarOptions {
        title: Some(title.into()),
        appears_transparent: !SHOWN,
        traffic_light_position: (!SHOWN).then(crate::ui::theme::traffic_light_position),
    }
}
