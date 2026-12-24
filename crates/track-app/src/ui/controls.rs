//! `ToolbarControlGroup` / `ToolbarControlButton` from ToolbarControls.tsx.
use super::theme::*;
use gpui::{Div, ElementId, InteractiveElement, ParentElement, StatefulInteractiveElement, Stateful, Styled, div, prelude::FluentBuilder, px};

/// The height of a segment (and of every choice button, in settings too).
pub const SEGMENT_HEIGHT: gpui::Pixels = px(28.);

pub fn toolbar(p: &Palette) -> Div {
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_2()
        .min_h(px(48.))
        .flex_shrink_0()
        .px_3()
        .py_2()
        .bg(p.bg)
        .border_b_1()
        .border_color(p.border)
}

pub fn group(p: &Palette) -> Div {
    div().flex().flex_shrink_0().items_center().gap(px(2.)).rounded_md().bg(p.surface).border_1().border_color(p.border_subtle).p(px(2.))
}

/// A choice that can be on or off on its own (weekdays, a yes/no option): the segment's height
/// and corners, standing alone.
pub fn chip(p: &Palette, id: impl Into<ElementId>, on: bool) -> Stateful<Div> {
    let p = *p;
    div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .h(SEGMENT_HEIGHT)
        .min_w(px(32.))
        .px(px(10.))
        .rounded_md()
        .border_1()
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .cursor_pointer()
        .map(|d| {
            if on {
                d.bg(p.selected).border_color(p.border).text_color(p.text)
            } else {
                d.border_color(p.border_subtle).text_color(p.text_muted).hover(move |s| s.bg(p.hover).text_color(p.text))
            }
        })
}

/// An icon-only button. The tooltip is required: an icon alone does not say what it does.
pub fn icon_button(p: &Palette, id: impl Into<ElementId>, icon: gpui_component::Icon, tooltip: &'static str) -> Stateful<Div> {
    icon_button_sized(p, id, icon, px(16.), tooltip)
}

/// `icon_button` with an icon of `size` (the header's are larger). The icon's box carries the
/// debug selector `<id>-icon`. An empty `tooltip` shows none.
pub fn icon_button_sized(p: &Palette, id: impl Into<ElementId>, icon: gpui_component::Icon, size: gpui::Pixels, tooltip: &'static str) -> Stateful<Div> {
    use gpui::StatefulInteractiveElement;
    let p = *p;
    let id = id.into();
    let sel = format!("{id}-icon");
    div()
        .id(id)
        .flex_shrink_0()
        .p_1()
        .rounded(RADIUS_SM)
        .text_color(p.text_muted)
        .cursor_pointer()
        .hover(move |s| s.bg(p.hover).text_color(p.text))
        .child(div().debug_selector(move || sel.clone()).size(size).child(icon.size(size)))
        .when(!tooltip.is_empty(), |d| d.tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tooltip).build(window, cx)))
}

/// The 「1.5h ／ 1h 30m」 pair, in the calendar and the reports alike. Both change the one
/// `persist.duration_style`, and every view watching the state redraws.
pub fn duration_style_group(p: &Palette, state: &gpui::Entity<crate::app::AppState>, cx: &gpui::App) -> Div {
    use crate::persist::DurationStyle;
    let current = state.read(cx).persist.duration_style;
    group(p).children([(DurationStyle::Decimal, "duration-decimal", "1.5h"), (DurationStyle::HoursMinutes, "duration-hm", "1h 30m")].into_iter().map(|(style, id, label)| {
        let state = state.clone();
        button(p, id, current == style, false).debug_selector(move || id.into()).child(label).on_click(move |_, _, cx| {
            state.update(cx, |s, cx| {
                s.update_persist(|p| p.duration_style = style);
                cx.notify();
            })
        })
    }))
}

pub fn button(p: &Palette, id: impl Into<ElementId>, active: bool, icon_only: bool) -> Stateful<Div> {
    let p = *p;
    div()
        .id(id)
        .flex()
        .flex_shrink_0()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .h(SEGMENT_HEIGHT)
        .rounded_md()
        .text_xs()
        .font_weight(gpui::FontWeight::MEDIUM)
        .cursor_pointer()
        .map(|d| if icon_only { d.w(px(32.)) } else { d.px(px(10.)) })
        // Every segment has the border (clear when off), so turning one on changes no size.
        .border_1()
        .border_color(gpui::transparent_black())
        .map(|d| {
            if active {
                d.bg(p.bg).text_color(p.text).border_color(p.border)
            } else {
                d.text_color(p.text_muted).hover(move |s| s.bg(p.hover).text_color(p.text))
            }
        })
}

/// 「サーバーに接続できません」 strip with a 再試行 button (id `retry_id`).
pub fn error_banner(p: &Palette, retry_id: &'static str, message: &str) -> Stateful<Div> {
    div()
        .id(retry_id)
        .debug_selector(move || retry_id.into())
        .flex()
        .flex_shrink_0()
        .items_center()
        .gap_3()
        .px_3()
        .py_2()
        .bg(p.danger_bg) // keep: the connection banner across the window
        .border_b_1()
        .border_color(p.danger_border)
        .text_xs()
        .text_color(p.danger)
        .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("データを読み込めません"))
        .child(div().flex_1().truncate().child(message.to_string()))
        .child(div().rounded_md().bg(p.primary).text_color(p.on_color).px_3().py_1().cursor_pointer().hover(move |s| s.bg(p.primary_hover)).child("再試行"))
}

/// Reached with Tab and pressed with Enter or Space, with a ring around it while the keyboard is
/// what moved the focus there.
pub fn tab_stop(d: Stateful<Div>, p: &Palette) -> Stateful<Div> {
    tab_stop_on(d, p, p.bg)
}

/// `tab_stop` for a control of its own colour, `fill` (the ring's shadow shows through a control
/// that paints nothing).
pub fn tab_stop_on(d: Stateful<Div>, p: &Palette, fill: gpui::Hsla) -> Stateful<Div> {
    let ring = p.accent.opacity(0.5);
    d.tab_index(0).focus_visible(move |s| s.bg(fill).shadow(vec![gpui::BoxShadow { color: ring, offset: gpui::point(px(0.), px(0.)), blur_radius: px(0.), spread_radius: px(3.), inset: false }]))
}

#[allow(dead_code)]
pub fn disabled(d: Stateful<Div>, is_disabled: bool) -> Stateful<Div> {
    if is_disabled { d.opacity(0.4).cursor_default() } else { d }
}
