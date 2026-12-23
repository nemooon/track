//! The activity heatmap between the filters and the table: GitHub's contributions graph, one
//! column per Sunday-start week and one row per weekday, across the full width (up to a largest
//! size, then centered). It covers 53 weeks with the period's week in the middle; a band behind
//! the dots marks the report's period. A day is a dot: its size is its hours (with the filters),
//! its colour a mix of the two projects (clients, tags) it went to most. Clicking a day moves the
//! report to the period that holds it.
use super::ReportsView;
use track_core::model::ReportRange;
use track_core::reports::HeatDay;
use crate::ui::date_nav::{HasDateNav, NavEvent};
use crate::ui::theme::*;
use chrono::{Datelike, Duration, Local, NaiveDate};
use gpui::{Animation, AnimationExt};
use gpui::{AnyElement, Context, InteractiveElement, IntoElement, ParentElement, SharedString, StatefulInteractiveElement, Styled, div, prelude::FluentBuilder, px};

const WEEKDAYS: [&str; 7] = ["日", "月", "火", "水", "木", "金", "土"];
const GAP: f32 = 3.;
/// The largest a cell grows in a wide window: about half the height the graph had on a
/// 1920-wide window before there was a limit. Below that the cells fill the width.
pub const MAX_SIDE: f32 = 14.;
/// A dot's diameter as a share of its slot (cell and gap): a day without entries, the least a day
/// with entries gets, and what is added up to `FULL_DAY` minutes.
const EMPTY_DOT: f32 = 0.15;
const MIN_DOT: f32 = 0.33;
const GROW_DOT: f32 = 0.61;
const FULL_DAY: f32 = 480.;
/// How strong the band is behind the days under the pointer (what a click would pick).
const HOVERED: f32 = 0.5;
/// How many of a day's shares its tooltip names.
const NAMED: usize = 3;
/// How long a cell takes to fade in or out when the period moves.
const FADE: std::time::Duration = std::time::Duration::from_millis(220);
/// How long the grid takes to slide when its range moves.
const SLIDE: std::time::Duration = std::time::Duration::from_millis(320);

/// 「12月」 when the week starting `week_first` holds the 1st of a month (where GitHub puts its
/// month labels).
pub fn month_label(week_first: NaiveDate) -> Option<String> {
    (0..7).map(|i| week_first + Duration::days(i)).find(|d| d.day() == 1).map(|d| format!("{}月", d.month()))
}

/// What clicking `day` moves the report to: its Sunday-start week, or its month (`[from, to)`).
pub fn pick_range(range: ReportRange, day: NaiveDate) -> (NaiveDate, NaiveDate) {
    match range {
        ReportRange::Week => track_core::dates::week_range(day),
        ReportRange::Month => track_core::dates::month_range(day),
    }
}

/// How strong the band is behind a day: full in the report's period, lighter in the range under
/// the pointer, none elsewhere.
pub fn band_opacity(active: bool, picked: bool) -> f32 {
    if active {
        1.
    } else if picked {
        HOVERED
    } else {
        0.
    }
}

/// A dot's diameter as a share of its slot: it grows with the hours up to 8h (by the square root,
/// so its area follows the time).
pub fn dot_ratio(minutes: i64) -> f32 {
    if minutes <= 0 { EMPTY_DOT } else { MIN_DOT + GROW_DOT * (minutes as f32 / FULL_DAY).min(1.).sqrt() }
}

/// The tooltip's lines under the day: each share's name and percentage, most first, with the ones
/// after `NAMED` counted in the last line.
pub fn share_lines(day: &HeatDay) -> Vec<String> {
    let total: i64 = day.shares.iter().map(|s| s.minutes).sum();
    let mut lines: Vec<String> = day.shares.iter().take(NAMED).map(|s| format!("{} {}%", s.label, track_core::report::view::percent(s.minutes, total))).collect();
    if day.shares.len() > NAMED {
        lines.push(format!("ほか{}件", day.shares.len() - NAMED));
    }
    lines
}

/// Which corners of `day`'s piece of the band are round (top left, top right, bottom right, bottom
/// left): the ones with no neighbour in `[from, to)` on either side. Weeks are columns.
pub fn band_corners(day: NaiveDate, (from, to): (NaiveDate, NaiveDate)) -> [bool; 4] {
    let has = |d: NaiveDate| d >= from && d < to;
    let row = day.weekday().num_days_from_sunday();
    let up = row > 0 && has(day - Duration::days(1));
    let down = row < 6 && has(day + Duration::days(1));
    let (left, right) = (has(day - Duration::days(7)), has(day + Duration::days(7)));
    [!up && !left, !up && !right, !down && !right, !down && !left]
}

impl ReportsView {
    /// The period the band marks (local dates). When it moves, the old one is kept to fade from.
    fn heat_period(&self) -> (NaiveDate, NaiveDate) {
        let (from, to) = track_core::reports::query_range(&self.current_query());
        (from.with_timezone(&Local).date_naive(), to.with_timezone(&Local).date_naive())
    }

    pub(super) fn track_heat_period(&mut self) {
        let now = self.heat_period();
        if self.heat_shown != Some(now) {
            self.heat_from = self.heat_shown;
            self.heat_shown = Some(now);
            self.heat_gen += 1;
        }
    }

    pub(super) fn render_heatmap(&self, window: &gpui::Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let days = self.heatmap.clone()?;
        if days.len() < 7 {
            return None;
        }
        let p = palette(cx);
        let (active_from, active_to) = self.heat_period();
        let before = self.heat_from;
        let generation = self.heat_gen;
        let today = Local::now().date_naive();
        let pick = self.heat_hover.map(|d| pick_range(self.range, d));
        let style = self.style(cx);
        let weeks: Vec<&[HeatDay]> = days.chunks(7).collect();
        // Square slots across the full width: the page spans the window, so the side is the
        // window's width less the padding and the weekday labels, shared by the weeks. In a wide
        // window the side stops at MAX_SIDE and the graph sits in the middle.
        let n = weeks.len() as f32;
        let side = ((f32::from(window.viewport_size().width) - 24. - 18.) / n - GAP).floor().clamp(6., MAX_SIDE);
        // A day's hit area is its whole slot, so the space around its dot clicks too.
        let slot = side + GAP;
        let label = |text: &'static str| div().h(px(slot)).flex().items_center().text_size(px(10.)).text_color(p.text_faint).child(text);
        // Month names over the weeks that hold a 1st (they may run over the next columns).
        // The months of the report's period are darker.
        let months = div().flex().h(px(14.)).children(weeks.iter().map(|w| {
            let first = w.iter().map(|d| d.date).find(|d| d.day() == 1);
            let shown = first.is_some_and(|d| {
                let (from, to) = track_core::dates::month_range(d);
                from < active_to && active_from < to
            });
            let color = if shown { p.text } else { p.text_faint };
            div().w(px(slot)).flex_none().pl(px(GAP / 2.)).text_size(px(10.)).text_color(color).whitespace_nowrap().children(month_label(w[0].date))
        }));
        // One row per weekday; the hit areas touch, so the rows line up with the labels.
        let rows = (0..7).map(|wd| {
            div().flex().children(weeks.iter().map(|w| {
                let day = &w[wd];
                let d = day.date;
                let active = d >= active_from && d < active_to;
                let picked = pick.is_some_and(|(f, t)| d >= f && d < t);
                let was = before.map(|(f, t)| d >= f && d < t);
                let sel = format!("heat-{d}");
                let title = format!("{}（{}） {}", d.format("%-m/%-d"), WEEKDAYS[wd], crate::core::time::format_duration(day.minutes, style));
                let lines = share_lines(day);
                let parts: Vec<_> = day.shares.iter().map(|s| (hex(&s.color), s.minutes)).collect();
                // Time without a share (a filter for 「タグなし」 by tag) is grey, like its missing row.
                let color = match day.minutes {
                    m if m <= 0 => p.heat_empty,
                    m => blend(&parts, p.heat_tone).or_else(|| blend(&[(hex(NO_PROJECT), m)], p.heat_tone)).map_or(p.heat_empty, Into::into),
                };
                let dot = div().debug_selector(move || sel.clone()).size(px(slot * dot_ratio(day.minutes))).rounded_full().bg(color);
                let target = band_opacity(active, picked);
                // The band is one piece per day: pieces touch, and only its outer corners are round.
                let shape = if active {
                    Some((active_from, active_to))
                } else if was == Some(true) {
                    before
                } else {
                    pick.filter(|_| picked)
                };
                let [tl, tr, br, bl] = shape.map_or([false; 4], |r| band_corners(d, r));
                let round = px(slot / 2.);
                let band = div()
                    .absolute()
                    .inset_0()
                    .bg(p.heat_band)
                    .when(tl, |b| b.rounded_tl(round))
                    .when(tr, |b| b.rounded_tr(round))
                    .when(br, |b| b.rounded_br(round))
                    .when(bl, |b| b.rounded_bl(round));
                let band = match was {
                    // Moved into or out of the period: fade over FADE. The band stays in this
                    // branch whatever the pointer does, so leaving it does not restart the fade.
                    Some(was) if was != active => {
                        let start = band_opacity(was, false);
                        band.with_animation(SharedString::from(format!("heat-fade-{d}-{generation}")), Animation::new(FADE).with_easing(gpui::ease_out_quint()), move |b, t| {
                            b.opacity(start + (target - start) * t)
                        })
                        .into_any_element()
                    }
                    _ => band.opacity(target).into_any_element(),
                };
                div()
                    .id(SharedString::from(format!("heat-hit-{d}")))
                    .relative()
                    .size(px(slot))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(band)
                    .when(d == today, |c| c.child(div().absolute().inset_0().rounded_full().border_1().border_color(p.text_faint)))
                    .child(dot)
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            this.heat_hover = Some(d);
                        } else if this.heat_hover == Some(d) {
                            this.heat_hover = None;
                        }
                        cx.notify();
                    }))
                    .tooltip(move |window, cx| {
                        let (title, lines) = (title.clone(), lines.clone());
                        gpui_component::tooltip::Tooltip::element(move |_, cx| {
                            let muted = palette(cx).text_muted;
                            div().flex().flex_col().child(title.clone()).children(lines.iter().map(|l| div().text_color(muted).child(l.clone())))
                        })
                        .build(window, cx)
                    })
                    .on_click(cx.listener(move |this, _, window, cx| this.on_nav(NavEvent::Pick(d), window, cx)))
            }))
        });
        let grid = div().flex().flex_col().child(months).children(rows);
        // When the range moved, the grid slides from where its days were (labels stay put).
        let shift = self.heat_shift;
        let grid = if shift != 0 && shift.abs() < weeks.len() as i64 {
            let from = shift as f32 * slot;
            grid.relative()
                .with_animation(SharedString::from(format!("heat-slide-{}", self.heat_slide_gen)), Animation::new(SLIDE).with_easing(gpui::ease_out_quint()), move |g, t| {
                    g.left(px(from * (1. - t)))
                })
                .into_any_element()
        } else {
            grid.into_any_element()
        };
        Some(
            div()
                .debug_selector(|| "report-heatmap".into())
                .flex()
                .justify_center()
                .flex_shrink_0()
                .px_3()
                .py_3()
                .border_b_1()
                .border_color(p.border)
                .child(div().w(px(18.)).flex_none().flex().flex_col().pt(px(14.)).children(WEEKDAYS.iter().map(|w| label(w))))
                .child(div().debug_selector(|| "report-heatmap-grid".into()).w(px(n * slot)).flex_shrink(1.).min_w_0().overflow_hidden().child(grid))
                .into_any_element(),
        )
    }
}
