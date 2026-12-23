//! The activity heatmap between the filters and the table: GitHub's contributions graph, one
//! column per Sunday-start week and one row per weekday, across the full width: 53 weeks, their
//! dots growing with the window up to a largest size, then more weeks. The period's week is in the
//! middle; a band behind
//! the dots marks the report's period. A day is a dot: its size is its hours (with the filters),
//! its colour a mix of the two projects (clients, tags) it went to most. Clicking a day moves the
//! report to the period that holds it.
//!
//! Everything sits on one grid of slots: the weekday names take the column left of the days and the
//! month names the row above them, each centred on a grid point. The dot of an empty day repeats
//! over the rest of the area as its background (`backdrop`).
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
/// The room left and right of the graph (`px_3`).
const PADDING: f32 = 12.;
/// The room above the month names. Below the days it is a whole row of background dots.
const PADDING_TOP: f32 = 4.;
/// The largest a cell grows (without its gap), so the graph stays low in a wide window, which
/// shows more weeks instead.
pub const MAX_SIDE: f32 = 14.;
/// A dot's diameter as a share of its slot (cell and gap): a day without entries, the least a day
/// with entries gets, and what is added up to `FULL_DAY` minutes.
const EMPTY_DOT: f32 = 0.15;
const MIN_DOT: f32 = 0.33;
const GROW_DOT: f32 = 0.61;
const FULL_DAY: f32 = 480.;
/// How strong the band is behind the days under the pointer (what a click would pick).
const HOVERED: f32 = 0.5;
/// Half the room a month name takes around its grid point: background dots closer than this are
/// left out.
const MONTH_HALF: f32 = 13.;
/// How far a month name may stick out of its slot (「12月」 in the first and last weeks).
const MONTH_OVERHANG: f32 = 3.;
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

/// Whether the background has a dot at grid point (`col`, `row`), counted from the first week's
/// Sunday: everywhere but the days (they draw their own), the weekday names beside them and the
/// month names above them (`months`: the columns that have one). `moved` is how many slots the
/// grid is from its place while it slides: the days and month names move with it, the weekday
/// names and the edges that clip the days stay.
pub fn has_backdrop_dot(col: i32, row: i32, weeks: i32, months: &[i32], slot: f32, moved: f32) -> bool {
    // Where the dot's centre is now, in slots from the first week's place.
    let x = col as f32 + 0.5 + moved;
    match row {
        0..7 => {
            let weekday = x > -1. && x < 0.;
            let day = (0..weeks).contains(&col) && x >= 0. && x <= weeks as f32;
            !weekday && !day
        }
        -1 => months.iter().all(|m| (m - col).abs() as f32 * slot >= MONTH_HALF),
        _ => true,
    }
}

/// The empty days' dot repeated over the whole area behind the graph, `moved` slots from its
/// place. Placed over the days' grid (month row included), so both share the same points; the
/// area clips it.
fn backdrop(slot: f32, weeks: i32, months: std::rc::Rc<[i32]>, color: gpui::Hsla, moved: f32) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            // Whole device pixels, as the days' own dots get from the layout.
            let scale = window.scale_factor();
            let snap = |v: f32| (v * scale).round() / scale;
            let (x0, y0) = (f32::from(bounds.left()) + moved * slot, f32::from(bounds.top()) + slot);
            let d = snap(slot * EMPTY_DOT);
            let right = f32::from(window.viewport_size().width);
            for col in (-x0 / slot).floor() as i32..=((right - x0) / slot).ceil() as i32 {
                for row in (-1..=7).filter(|row| has_backdrop_dot(col, *row, weeks, &months, slot, moved)) {
                    let at = |start: f32, i: i32| px(snap(start + (i as f32 + 0.5) * slot - d / 2.));
                    let dot = gpui::Bounds::new(gpui::point(at(x0, col), at(y0, row)), gpui::size(px(d), px(d)));
                    window.paint_quad(gpui::fill(dot, color).corner_radii(px(d / 2.)));
                }
            }
        },
    )
    .size_full()
}

/// How many weeks fill a window `width` wide: 53, or as many of the largest slots as fit beside
/// the weekday names.
pub fn weeks_for_width(width: f32) -> i64 {
    (((width - PADDING * 2.) / (MAX_SIDE + GAP)).floor() as i64 - 1).max(track_core::reports::HEATMAP_WEEKS)
}

/// The middle `weeks` weeks of `days`: what is drawn while the days for a narrower window load.
fn middle(days: &[HeatDay], weeks: i64) -> &[HeatDay] {
    let extra = (days.len() as i64 / 7 / 2 - weeks / 2).max(0) as usize * 7;
    let end = (extra + weeks as usize * 7).min(days.len());
    &days[extra..end]
}

/// The first day of the week in the middle.
fn centre(days: &[HeatDay]) -> Option<NaiveDate> {
    days.get(days.len() / 7 / 2 * 7).map(|d| d.date)
}

impl ReportsView {
    /// Matches the number of weeks to the window, loading the heatmap's days again when it changed.
    pub(super) fn fit_heatmap(&mut self, window: &gpui::Window, cx: &mut Context<Self>) {
        let weeks = weeks_for_width(window.viewport_size().width.into());
        if weeks == self.heat_weeks {
            return;
        }
        self.heat_weeks = weeks;
        let Some(q) = self.requested.clone() else { return };
        let days = self.state.read(cx).api.heatmap(&q, weeks);
        self.heat_task = Some(cx.spawn(async move |this, cx| {
            let Ok(days) = days.await else { return };
            let _ = this.update(cx, |this, cx| {
                if this.requested.as_ref() == Some(&q) {
                    this.set_heatmap(days);
                    cx.notify();
                }
            });
        }));
    }

    /// Takes new days, sliding the grid when the period's week moved. Days for another number of
    /// weeks are dropped: `fit_heatmap` has asked for the right ones.
    pub(super) fn set_heatmap(&mut self, days: Vec<HeatDay>) {
        if days.len() as i64 != self.heat_weeks * 7 {
            return;
        }
        if let (Some(old), Some(new)) = (self.heatmap.as_deref().and_then(centre), centre(&days))
            && old != new
        {
            self.heat_shift = (new - old).num_weeks();
            self.heat_slide_gen += 1;
        }
        self.heatmap = Some(days);
    }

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
        let weeks: Vec<&[HeatDay]> = middle(&days, self.heat_weeks).chunks(7).collect();
        // Square slots across the full width: the page spans the window, so the side is the
        // window's width less the padding, shared by the weeks and the column of weekday names. In a wide
        // window the side stops at MAX_SIDE and `heat_weeks` grows instead.
        let n = weeks.len() as f32;
        let side = ((f32::from(window.viewport_size().width) - PADDING * 2.) / (n + 1.) - GAP).floor().clamp(6., MAX_SIDE);
        // A day's hit area is its whole slot, so the space around its dot clicks too.
        let slot = side + GAP;
        let label = |text: &'static str| div().debug_selector(move || format!("heat-weekday-{text}")).size(px(slot)).flex().items_center().justify_center().text_size(px(10.)).text_color(p.text_faint).child(text);
        // Month names over the weeks that hold a 1st, centred on the grid point above the week.
        // The months of the report's period are darker.
        let months = div().flex().h(px(slot)).children(weeks.iter().map(|w| {
            let first = w.iter().map(|d| d.date).find(|d| d.day() == 1);
            let shown = first.is_some_and(|d| {
                let (from, to) = track_core::dates::month_range(d);
                from < active_to && active_from < to
            });
            let color = if shown { p.text } else { p.text_faint };
            let name = month_label(w[0].date).map(|m| {
                let sel = format!("heat-month-{}", w[0].date);
                div().debug_selector(move || sel.clone()).flex_none().child(m)
            });
            div().size(px(slot)).flex_none().flex().items_center().justify_center().text_size(px(10.)).text_color(color).whitespace_nowrap().children(name)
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
                // Other years say so: a wide graph has the same month twice.
                let date = d.format(if d.year() == today.year() { "%-m/%-d" } else { "%Y/%-m/%-d" });
                let title = format!("{date}（{}） {}", WEEKDAYS[wd], crate::core::time::format_duration(day.minutes, style));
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
        let named: std::rc::Rc<[i32]> = (0..).zip(&weeks).filter(|(_, w)| month_label(w[0].date).is_some()).map(|(i, _)| i).collect();
        let (count, empty) = (weeks.len() as i32, p.heat_empty);
        let behind = div().absolute().inset_0();
        // When the range moved, the grid slides from where its days were, the background with it
        // (the weekday names stay put).
        let shift = self.heat_shift;
        let (grid, behind) = if shift != 0 && shift.abs() < weeks.len() as i64 {
            let slide = || Animation::new(SLIDE).with_easing(gpui::ease_out_quint());
            let (from, generation) = (shift as f32, self.heat_slide_gen);
            let grid = grid.relative().with_animation(SharedString::from(format!("heat-slide-{generation}")), slide(), move |g, t| g.left(px(from * slot * (1. - t))));
            let behind = behind.with_animation(SharedString::from(format!("heat-slide-behind-{generation}")), slide(), move |b, t| {
                b.child(backdrop(slot, count, named.clone(), empty, from * (1. - t)))
            });
            (grid.into_any_element(), behind.into_any_element())
        } else {
            (grid.into_any_element(), behind.child(backdrop(slot, count, named, empty, 0.)).into_any_element())
        };
        // Clips the sliding grid, with room for a month name over the first or last week.
        let grid = div()
            .mx(px(-MONTH_OVERHANG))
            .px(px(MONTH_OVERHANG))
            .overflow_hidden()
            .child(div().debug_selector(|| "report-heatmap-grid".into()).w(px(n * slot)).child(grid));
        Some(
            div()
                .debug_selector(|| "report-heatmap".into())
                .flex()
                .justify_center()
                .flex_shrink_0()
                .overflow_hidden()
                .px_3()
                .pt(px(PADDING_TOP))
                .pb(px(slot))
                .border_b_1()
                .border_color(p.border)
                .child(div().w(px(slot)).flex_none().flex().flex_col().pt(px(slot)).children(WEEKDAYS.iter().map(|w| label(w))))
                // In a window too narrow for the smallest slots, the last weeks are cut off.
                .child(div().relative().w(px(n * slot)).flex_shrink(1.).min_w_0().child(behind).child(grid))
                .into_any_element(),
        )
    }
}
