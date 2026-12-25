pub mod candidate_block;
mod day_menu;
mod edit_dialog;
mod entry_block;
pub mod grid;
mod picker;
mod register_all;

use std::collections::HashMap;
use track_core::model::{EntryPatch, NewEntry, TimeEntry};
use crate::app::{AppState, StatusNote};
use crate::core::interaction::{self, DragState, Edge, EntryCache};
use crate::core::geometry::{BUFFER_PX, GUTTER_PX, ZOOM_LEVELS, at_minutes, edge_scroll_speed, grid_height, minutes_to_y, y_to_minutes, zoom_scroll};
use crate::core::holidays::holiday_name;
use crate::core::layout::{day_total_minutes, entries_for_day, entry_span_minutes, layout_blocks};
use crate::core::time::{DAY_MINUTES, DayCount, effective_day_count, format_duration, step_days, visible_days, weekday_ja};
use crate::ui::{controls, date_nav::{self, DateNav, HasDateNav, NavEvent, NavKind}, theme::*};
use chrono::{Datelike, Duration, Local, NaiveDate, Timelike};
use edit_dialog::{EditEvent, EditForm};
pub use edit_dialog::key_bindings as edit_dialog_keys;
use entry_block::{BlockGeometry, BlockLook, duration_beside_title, lane_slot, render_block, sticky_title_offset};
use picker::{PICKER_WIDTH, PickerEvent, ProjectPicker};
use gpui::{
    AnyElement, App, AppContext, Bounds, Context, Entity, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point, Render, ScrollHandle,
    StatefulInteractiveElement, Styled, Subscription, Task, Window, anchored, canvas, deferred, div, point, prelude::FluentBuilder, px,
};
use gpui_component::{Icon, IconName, WindowExt, menu::ContextMenuExt};
use crate::core::navigation::{Dir, NavBlock, move_selection};
use std::cell::RefCell;
use std::rc::Rc;

/// A 終日 keeps the work hours it was made with: it is never dragged or resized.
fn is_direct(e: &TimeEntry) -> bool {
    e.kind == track_core::model::EntryKind::Direct
}

/// The work hours lit on a day, in minutes: none on a day off or a day of full leave (a
/// holiday counts unless 「休暇にしない」), and the half that is worked on a half day.
pub fn work_band(s: &track_core::model::Settings, day: NaiveDate, leave: Option<track_core::model::LeaveKind>) -> Option<(i64, i64)> {
    use track_core::model::LeaveKind;
    if !s.work_days.contains(&day.weekday().num_days_from_sunday()) {
        return None;
    }
    // A half day is half the scheduled work (the hours less the break), taken without a break:
    // 10:00–18:30 → 後半休 works 10:00–13:45, 前半休 works 14:45–18:30.
    let half = track_core::repo::scheduled_minutes(s) / 2;
    match leave {
        Some(LeaveKind::Full) => None,
        Some(LeaveKind::Am) => Some((s.work_end - half, s.work_end)),
        Some(LeaveKind::Pm) => Some((s.work_start, s.work_start + half)),
        Some(LeaveKind::None) => Some((s.work_start, s.work_end)),
        None if holiday_name(day).is_some() => None,
        None => Some((s.work_start, s.work_end)),
    }
}

/// How dark off hours get at midnight (the border color's alpha); next to the work hours they
/// stay at `OFF_HOURS_LIGHTEST`, as before.
pub const OFF_HOURS_DARKEST: f32 = 0.9;
pub const OFF_HOURS_LIGHTEST: f32 = 0.2;

/// How an off-hours span is shaded.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Shade {
    /// 0:00 → work start: darkest at the top.
    DarkTop,
    /// Work end → 24:00: darkest at the bottom.
    DarkBottom,
    /// Unworked time inside the work hours (a day off, a half day): the lightest, evenly.
    Flat,
}

/// The off-hours spans of a day with work `hours` of which `band` is worked: a gradient on each
/// side of the work hours, and flat where the work hours are not worked.
pub fn off_hours_spans(hours: (i64, i64), band: Option<(i64, i64)>) -> Vec<(i64, i64, Shade)> {
    let (start, end) = hours;
    let mut out = vec![(0, start, Shade::DarkTop)];
    match band {
        None => out.push((start, end, Shade::Flat)),
        Some((from, to)) => {
            out.push((start, from.max(start), Shade::Flat));
            out.push((to.min(end), end, Shade::Flat));
        }
    }
    out.push((end, DAY_MINUTES, Shade::DarkBottom));
    out.retain(|(from, to, _)| to > from);
    out
}

/// The off-hours background's alpha for `t` from the work hours (0) to midnight (1).
fn off_hours_depth(t: f32) -> f32 {
    OFF_HOURS_LIGHTEST + (OFF_HOURS_DARKEST - OFF_HOURS_LIGHTEST) * t
}

/// How dark the off-hours background is at `minute` (the border color's alpha): 0 in worked hours,
/// `OFF_HOURS_LIGHTEST` next to the work hours and through unworked ones, rising in proportion to
/// `OFF_HOURS_DARKEST` at midnight.
pub fn off_hours_alpha(minute: i64, hours: (i64, i64), band: Option<(i64, i64)>) -> f32 {
    off_hours_spans(hours, band)
        .into_iter()
        .find(|(from, to, _)| (*from..=*to).contains(&minute))
        .map(|(from, to, shade)| match shade {
            Shade::DarkTop => off_hours_depth((to - minute) as f32 / (to - from) as f32),
            Shade::DarkBottom => off_hours_depth((minute - from) as f32 / (to - from) as f32),
            Shade::Flat => OFF_HOURS_LIGHTEST,
        })
        .unwrap_or(0.)
}

pub struct CalendarView {
    state: Entity<AppState>,
    pub anchor: NaiveDate,
    pub day_count: DayCount,
    nav: DateNav,
    pub cache: EntryCache,
    /// Stored leave rows of the shown days (holidays' automatic leave is worked out when drawn).
    pub leaves: HashMap<NaiveDate, track_core::model::LeaveKind>,
    /// The day whose 休暇・予定 menu is open.
    day_menu: Option<NaiveDate>,
    /// 「まとめて登録」's confirmation is open.
    register_all_open: bool,
    /// 「まとめて登録」 is naming and registering the unnamed ones: (done, all) of those.
    pub(crate) registering: Option<(usize, usize)>,
    /// Naming is on and its AI can run, as last checked when a day menu opened or the
    /// candidates changed: the menu then offers 「候補に名前を付ける」, and 「まとめて登録」
    /// takes the unnamed ones too.
    naming_ready: bool,
    /// The open picker makes the framed day's 終日 (from the day menu), not a plain entry.
    all_day: bool,
    pub load_error: Option<String>,
    pub drag: DragState,
    pub editing: Option<String>,
    /// The form of the candidate being registered, while its dialog is open.
    pub candidate_form: Option<Entity<EditForm>>,
    /// Tests: the form of the entry last opened for editing.
    #[cfg(test)]
    pub edit_form: Option<Entity<EditForm>>,
    pub picker: Option<(Entity<ProjectPicker>, Subscription)>,
    edit_sub: Option<Subscription>,
    focus: FocusHandle,
    rendered_days: Vec<NaiveDate>,
    window: Option<gpui::AnyWindowHandle>,
    requested: Option<(NaiveDate, NaiveDate)>,
    load_task: Option<Task<()>>,
    /// The selected entries (Shift-click adds and takes out; ⌘A picks every one shown).
    pub selected: Vec<String>,
    /// The entries the last undo made again (their new ids): ⌘⇧Z deletes them again. A new
    /// deletion empties it.
    redo: Vec<String>,
    hovered_entry: String,
    hover: Option<(usize, i64)>,
    column_bounds: Rc<RefCell<Vec<Bounds<Pixels>>>>,
    scroll: ScrollHandle,
    initial_scroll_done: bool,
    /// The last zoom: the hour it kept in the middle of the view, and the hour that is there when
    /// an end of the day stopped it short. Zooming on from there still goes by the first one.
    zoom_middle: Option<(f32, f32)>,
    /// The entry the report asked for (`show_entry`), until it is loaded and scrolled to.
    revealing: Option<String>,
    /// Where the mouse last was during a drag, to redo the drag as the grid auto-scrolls.
    last_drag_pos: Option<Point<Pixels>>,
    /// Scrolls the grid while a drag is held near its top or bottom edge.
    autoscroll: Option<Task<()>>,
    _ticker: Task<()>,
}

impl CalendarView {
    pub fn new(state: Entity<AppState>, _window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        // Re-render every minute for the current-time line.
        let ticker = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(std::time::Duration::from_secs(60)).await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                break;
            }
        });
        Self {
            state,
            anchor: Local::now().date_naive(),
            day_count: DayCount::Workdays,
            nav: DateNav::default(),
            cache: EntryCache::default(),
            leaves: HashMap::new(),
            day_menu: None,
            register_all_open: false,
            registering: None,
            naming_ready: false,
            all_day: false,
            load_error: None,
            drag: DragState::Idle,
            editing: None,
            candidate_form: None,
            #[cfg(test)]
            edit_form: None,
            picker: None,
            edit_sub: None,
            focus: cx.focus_handle(),
            rendered_days: Vec::new(),
            window: None,
            requested: None,
            load_task: None,
            selected: Vec::new(),
            redo: Vec::new(),
            hovered_entry: String::new(),
            hover: None,
            column_bounds: Rc::default(),
            scroll: ScrollHandle::new(),
            initial_scroll_done: false,
            zoom_middle: None,
            revealing: None,
            last_drag_pos: None,
            autoscroll: None,
            _ticker: ticker,
        }
    }

    #[cfg(test)]
    pub fn nav_open(&self) -> bool {
        self.nav.open
    }

    /// Zooms the time axis by `delta` levels, keeping the time in the middle of the view there.
    pub fn zoom(&mut self, delta: i32, cx: &mut Context<Self>) {
        let from_px = self.hour_px(cx);
        self.state.update(cx, |s, _| {
            s.update_persist(|p| p.zoom_index = (p.zoom_index as i32 + delta).clamp(0, ZOOM_LEVELS.len() as i32 - 1) as usize)
        });
        self.keep_middle(from_px, self.hour_px(cx));
        cx.notify();
    }

    /// Scrolls so that the time in the middle of the view stays there as an hour goes from
    /// `from_px` to `to_px`.
    fn keep_middle(&mut self, from_px: f32, to_px: f32) {
        // Already at the last level, or never drawn: the first scroll is still to come.
        if from_px == to_px || !self.initial_scroll_done {
            return;
        }
        let half = f32::from(self.scroll.bounds().size.height) / 2.;
        let middle = |scrolled: f32, hour_px: f32| (scrolled + half - BUFFER_PX) / hour_px;
        let old = self.scroll.offset();
        let shown = middle(-f32::from(old.y), from_px);
        // Not scrolled since the last zoom: what that one kept.
        let keep = self.zoom_middle.filter(|(_, left)| ((left - shown) * from_px).abs() < 1.).map_or(shown, |(kept, _)| kept);
        let to = zoom_scroll(keep, half * 2., to_px);
        self.scroll.set_offset(point(old.x, px(-to)));
        // The columns move with the content: an open picker is placed by them before they are drawn.
        for b in self.column_bounds.borrow_mut().iter_mut() {
            b.origin.y += px(-to) - old.y;
        }
        self.zoom_middle = Some((keep, middle(to, to_px)));
    }

    /// A duration as the reports show it (the user's 「1.5h」/「1h 30m」 choice).
    pub fn duration(&self, minutes: i64, cx: &gpui::App) -> String {
        format_duration(minutes, self.state.read(cx).persist.duration_style)
    }

    fn hour_px(&self, cx: &gpui::App) -> f32 {
        ZOOM_LEVELS[self.state.read(cx).persist.zoom_index.min(ZOOM_LEVELS.len() - 1)]
    }

    fn effective(&self, window: &Window) -> DayCount {
        effective_day_count(self.day_count, f32::from(window.viewport_size().width))
    }

    pub fn days(&self, window: &Window, cx: &gpui::App) -> Vec<NaiveDate> {
        let work_days = self.state.read(cx).data.as_ref().map(|d| d.settings.work_days.clone()).unwrap_or_default();
        visible_days(self.anchor, self.effective(window), &work_days)
    }

    /// Re-fetches `/entries` for the visible range.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let Some((from, to)) = self.requested else { return };
        let api = self.state.read(cx).api.clone();
        let fut = api.entries(at_minutes(from, 0).to_utc(), at_minutes(to, 0).to_utc());
        let leaves = api.leaves(from, to);
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let result = fut.await;
            let leaves = leaves.await;
            let _ = this.update(cx, |this, cx| {
                if this.requested != Some((from, to)) {
                    return;
                }
                match result {
                    Ok(entries) => {
                        this.cache = EntryCache::new(entries);
                        this.load_error = None;
                    }
                    Err(e) => this.load_error = Some(e.message),
                }
                match leaves {
                    Ok(rows) => this.leaves = rows.into_iter().map(|l| (l.date, l.kind)).collect(),
                    Err(e) => this.load_error = Some(e.message),
                }
                cx.notify();
            });
        }));
    }

    /// Reads the shown days' leave again: a 終日 on a holiday takes it away, deleting it gives it back.
    fn reload_leaves(&mut self, cx: &mut Context<Self>) {
        let Some((from, to)) = self.requested else { return };
        let fut = self.state.read(cx).api.leaves(from, to);
        cx.spawn(async move |this, cx| {
            let Ok(rows) = fut.await else { return };
            let _ = this.update(cx, |this, cx| {
                if this.requested == Some((from, to)) {
                    this.leaves = rows.into_iter().map(|l| (l.date, l.kind)).collect();
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn ensure_loaded(&mut self, days: &[NaiveDate], cx: &mut Context<Self>) {
        let (Some(first), Some(last)) = (days.first(), days.last()) else { return };
        let key = (*first, *last + Duration::days(1));
        if self.requested != Some(key) {
            self.requested = Some(key);
            self.reload(cx);
            // The candidates follow the shown days (deferred: this runs while drawing).
            let state = self.state.clone();
            cx.defer(move |cx| state.update(cx, |s, cx| s.set_candidate_range(Some(key), cx)));
        }
    }

    /// Tests: start scrolled to an hour before 09:00, as during the day, whatever the clock says
    /// (at night the real first scroll goes to the current time).
    #[cfg(test)]
    pub fn pin_daytime_scroll(&mut self, cx: &gpui::App) {
        self.scroll.set_offset(point(px(0.), -px(BUFFER_PX + minutes_to_y(8 * 60, self.hour_px(cx)))));
        self.initial_scroll_done = true;
    }

    #[cfg(test)]
    pub(crate) fn scroll_down(&mut self, by: gpui::Pixels) {
        let at = self.scroll.offset();
        self.scroll.set_offset(point(at.x, at.y - by));
    }

    /// Minutes recorded on the shown days (the same per-day totals as the day headers).
    pub fn visible_total_minutes(&self, days: &[NaiveDate]) -> i64 {
        days.iter().map(|d| day_total_minutes(self.cache.entries(), *d)).sum()
    }

    /// 「<タイトル> HH:MM–HH:MM（H:MM）」 for the selected entry, 「3件選択中」 for several.
    pub fn selection_label(&self) -> Option<String> {
        if self.selected.len() > 1 {
            return Some(format!("{}件選択中", self.selected.len()));
        }
        let e = self.selected.first().and_then(|id| self.cache.get(id))?;
        let (s, t) = (e.start.with_timezone(&Local), e.end.with_timezone(&Local));
        let end = if t.date_naive() > s.date_naive() && t.hour() == 0 && t.minute() == 0 { "24:00".to_string() } else { t.format("%H:%M").to_string() };
        let net = ((e.end - e.start).num_minutes() - e.break_minutes).max(0);
        let title = e.title.clone().filter(|t| !t.is_empty()).unwrap_or_else(|| "（タイトルなし）".into());
        Some(format!("{title} {}–{end}（{}:{:02}）", s.format("%H:%M"), net / 60, net % 60))
    }

    fn initial_scroll(&mut self, hour_px: f32, cx: &gpui::App) {
        if self.initial_scroll_done {
            return;
        }
        let Some(data) = self.state.read(cx).data.as_ref() else { return };
        let now = Local::now();
        let now_min = (now.hour() * 60 + now.minute()) as i64;
        // The browser demo opens on its made-up entries, whatever time the visitor comes.
        let from = if cfg!(target_family = "wasm") { data.settings.work_start } else { data.settings.work_start.min(now_min) };
        let target = (from - 60).max(0);
        self.scroll.set_offset(point(px(0.), -px(BUFFER_PX + minutes_to_y(target, hour_px))));
        self.initial_scroll_done = true;
    }

    fn render_toolbar(&mut self, eff: DayCount, zoom_index: usize, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let kind = match eff {
            DayCount::One => NavKind::Day,
            DayCount::Three => NavKind::Days(3),
            _ => NavKind::Week,
        };
        let width = f32::from(window.viewport_size().width);
        let options = [(DayCount::One, 0.), (DayCount::Three, 640.), (DayCount::Workdays, 768.), (DayCount::Seven, 768.)];
        // Zoom sits beside the day count, like the other view controls.
        let zoom_btn = |id: &'static str, icon: IconName, tip: gpui::SharedString, disabled: bool, delta: i32, cx: &mut Context<Self>| {
            controls::disabled(
                controls::button(&p, id, false, true)
                    .debug_selector(move || id.into())
                    .child(Icon::new(icon).size_4())
                    .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !disabled {
                            this.zoom(delta, cx)
                        }
                    })),
                disabled,
            )
        };
        let zoom_out = zoom_btn("zoom-out", IconName::Minus, format!("縮小（{}）", crate::actions::key_label("⌘-")).into(), zoom_index == 0, -1, cx);
        let zoom_in = zoom_btn("zoom-in", IconName::Plus, format!("拡大（{}）", crate::actions::key_label("⌘+")).into(), zoom_index == ZOOM_LEVELS.len() - 1, 1, cx);
        controls::toolbar(&p)
            .child(date_nav::render(self.nav, self.anchor, kind, cx))
            .child(controls::group(&p).children(options.into_iter().filter(|(_, min)| width >= *min).map(|(dc, _)| {
                controls::button(&p, dc.label(), eff == dc, false).child(dc.label()).on_click(cx.listener(move |this, _, _, cx| {
                    this.day_count = dc;
                    cx.notify();
                }))
            })))
            .child(
                controls::group(&p)
                    .child(zoom_out)
                    .child(zoom_in),
            )
            // Below 640px (one day shown) the toolbar keeps to the essentials; the reports still have it.
            .when(width >= 640., |t| t.child(controls::duration_style_group(&p, &self.state, cx)))
            .children(self.render_register_all(window, cx))
    }

    /// One row per day: the date (a pill for today), weekday, holiday and the day menu.
    fn render_day_header(&self, days: &[NaiveDate], cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let today = Local::now().date_naive();
        div()
            .debug_selector(|| "day-header".into())
            .flex()
            .flex_shrink_0()
            .border_b_1()
            .border_color(p.border)
            .child(div().w(px(GUTTER_PX)).flex_shrink_0())
            .children(days.iter().map(|&d| {
                let holiday = holiday_name(d);
                let is_today = d == today;
                div()
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .h(px(36.))
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_l_1()
                    .border_color(p.border)
                    .px_2()
                    .text_xs()
                    // Today: a line on the column's top edge and the date in the accent (it wins
                    // over a holiday, which has its own label).
                    .when(is_today, |c| {
                        c.child(div().debug_selector(|| "today-bar".into()).absolute().top_0().left_0().right_0().h(px(3.)).bg(p.accent))
                    })
                    .child(
                        div()
                            .h(px(24.))
                            .min_w(px(24.))
                            .px_1()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .justify_center()
                            .when(is_today, |c| c.text_color(p.accent))
                            .text_base()
                            .font_weight(FontWeight::BOLD)
                            .child(d.day().to_string()),
                    )
                    .child(div().flex_shrink_0().text_color(if is_today { p.accent } else { p.text_muted }).font_weight(FontWeight::SEMIBOLD).child(weekday_ja(d)))
                    .when_some(holiday, |s, name| {
                        // A holiday on a work day counts as leave unless the day menu says otherwise.
                        let tip = if self.counts_holiday_leave(d, cx) { format!("{name}（休暇）") } else { name.to_string() };
                        s.child(
                            div()
                                .id(gpui::SharedString::from(format!("holiday-{d}")))
                                .min_w_0()
                                .rounded(RADIUS_SM)
                                .bg(p.holiday)
                                .px_1()
                                .py(px(2.))
                                .text_size(px(10.))
                                .line_height(px(12.))
                                .text_color(p.on_color)
                                .truncate()
                                .child(name)
                                .tooltip(move |window, cx| gpui_component::tooltip::Tooltip::new(tip.clone()).build(window, cx)),
                        )
                    })
                    .children(self.day_mark(d, cx))
                    .child(div().flex_1())
                    .child(self.render_day_menu(d, cx))
            }))
    }

    /// One row under the grid with each day's total, in line with the day columns. When the
    /// columns are too narrow for a row of dots beside the widest total, the dots are left out
    /// on every day and only the totals show.
    fn render_day_footer(&self, days: &[NaiveDate], window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let scheduled = self.state.read(cx).data.as_ref().map(|data| track_core::repo::scheduled_minutes(&data.settings)).unwrap_or(0);
        let column_px = (f32::from(window.viewport_size().width) - GUTTER_PX) / days.len().max(1) as f32;
        let widest = days.iter().map(|&d| self.duration(day_total_minutes(self.cache.entries(), d), cx).chars().count()).max().unwrap_or(0);
        let show_dots = footer_dots_fit(column_px, widest);
        div()
            .debug_selector(|| "day-footer".into())
            .flex()
            .flex_shrink_0()
            .border_t_1()
            .border_color(p.border)
            .child(div().w(px(GUTTER_PX)).flex_shrink_0())
            .children(days.iter().map(|&d| {
                let total = day_total_minutes(self.cache.entries(), d);
                // Ten dots for the work hours (more on a day of overtime), in the colours of the
                // projects the time went to; the rest are not drawn.
                let colors: HashMap<String, String> = self.cache.entries().iter().filter_map(|e| Some((e.project_id.clone()?, e.project.as_ref()?.color.clone()))).collect();
                // On a half day the dots stand for the half that is worked.
                let base = if matches!(self.leaves.get(&d), Some(track_core::model::LeaveKind::Am | track_core::model::LeaveKind::Pm)) { scheduled / 2 } else { scheduled };
                let dots = crate::core::layout::day_dots(self.cache.entries(), d, base, FOOTER_DOTS);
                div()
                    .debug_selector(move || format!("day-foot-{d}"))
                    .flex_1()
                    .min_w_0()
                    .h(px(28.))
                    .flex()
                    .items_center()
                    // The dots at the left and the total at the right; without the dots the total
                    // keeps to the right.
                    .map(|c| if show_dots { c.justify_between() } else { c.justify_end() })
                    .gap_2()
                    .border_l_1()
                    .border_color(p.border)
                    .px_2()
                    .text_xs()
                    // Whatever the estimate misses stays inside the column.
                    .overflow_hidden()
                    // Twenty to a row (a long day wraps under the first twenty).
                    .when(show_dots, |c| {
                        c.child(div().debug_selector(move || format!("day-dots-{d}")).flex_none().w(px(FOOTER_DOTS_WIDTH)).flex().flex_wrap().gap(px(FOOTER_DOT_GAP)).children(dots.into_iter().enumerate().map(|(i, project)| {
                            let color = project.and_then(|id| colors.get(&id).cloned()).filter(|c| !c.is_empty());
                            div()
                                .debug_selector(move || format!("day-dot-{d}-{i}"))
                                .flex_none()
                                .size(px(FOOTER_DOT))
                                .bg(hex(color.as_deref().unwrap_or(NO_PROJECT)))
                        })))
                    })
                    .child(
                        div()
                            .debug_selector(move || format!("day-total-{d}"))
                            .flex_shrink_0()
                            .font_family(MONO)
                            .text_color(p.text_muted)
                            .child(self.duration(total, cx)),
                    )
            }))
    }

    fn render_gutter(&self, p: Palette, hour_px: f32) -> impl IntoElement {
        let height = grid_height(hour_px);
        let label = |top: f32, text: String, half: bool| {
            div()
                .absolute()
                .right_2()
                .top(px(top - if half { 6. } else { 7. }))
                .text_size(px(if half { 9. } else { 10. }))
                .line_height(px(if half { 12. } else { 14. }))
                .font_family(MONO)
                .text_color(if half { p.text_faint } else { p.text_muted })
                .child(text)
        };
        div()
            .relative()
            .flex_shrink_0()
            .w(px(GUTTER_PX))
            .h(px(height))
            .children((0..=24).map(|h| label(BUFFER_PX + h as f32 * hour_px, format!("{h:02}:00"), false)))
            .when(hour_px >= 96., |d| d.children((0..24).map(|h| label(BUFFER_PX + h as f32 * hour_px + hour_px / 2., format!("{h:02}:30"), true))))
    }

    fn render_column(&self, day_index: usize, day: NaiveDate, rendered: &[TimeEntry], ghost_id: Option<&str>, hour_px: f32, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let state = self.state.read(cx);
        let settings = state.data.as_ref().map(|d| d.settings.clone());
        let band = settings.as_ref().and_then(|s| work_band(s, day, self.leaves.get(&day).copied()));
        let hours = settings.as_ref().map(|s| (s.work_start, s.work_end)).unwrap_or((DAY_MINUTES / 2, DAY_MINUTES / 2));
        let body_h = 24. * hour_px + 1.;
        let bounds_store = self.column_bounds.clone();
        let day_entries: Vec<&TimeEntry> = entries_for_day(rendered, day);
        let spans: Vec<(i64, i64)> = day_entries.iter().map(|e| {
            let (s, e2) = entry_span_minutes(e, day);
            (s, e2.min(DAY_MINUTES))
        }).collect();
        // Candidates take lanes along with the entries, so one beside an entry sits next to it.
        let day_candidates: Vec<(&track_core::model::Candidate, (i64, i64))> = state.candidates.iter().filter_map(|c| Some((c, candidate_block::candidate_span(c, day)?))).collect();
        let all_spans: Vec<(i64, i64)> = spans.iter().copied().chain(day_candidates.iter().map(|(_, s)| *s)).collect();
        let (mut laid, candidates_laid): (Vec<_>, Vec<_>) = layout_blocks(&all_spans, |s| *s).into_iter().partition(|l| l.index < spans.len());
        // GPUI paints in child order: draw the selected block last so it sits on top (z-index: 2).
        laid.sort_by_key(|l| self.selected.contains(&day_entries[l.index].id));
        let now = Local::now();
        let style = state.persist.duration_style;
        // The top of the scrolled view in this column's coordinates (the body starts below the buffer).
        let visible_top = -f32::from(self.scroll.offset().y) - BUFFER_PX;
        let col_width = self.column_bounds.borrow().get(day_index).map(|b| f32::from(b.size.width)).unwrap_or(200.);
        let hover = self.display_hover().filter(|(i, _)| *i == day_index).map(|(_, m)| m);

        let hatch = || canvas(|_, _, _| (), |b, _, w, cx| grid::paint_hatch(b, w, cx)).w_full().h(px(BUFFER_PX));
        let body = div()
            .id(("day-col", day_index))
            .relative()
            .h(px(body_h))
            .cursor(gpui::CursorStyle::Crosshair)
            .bg(p.work_hours)
            .child(
                canvas(move |b, _, _| {
                    let mut v = bounds_store.borrow_mut();
                    if v.len() <= day_index {
                        v.resize(day_index + 1, Bounds::default());
                    }
                    v[day_index] = b;
                }, |_, _, _, _| ())
                .absolute()
                .size_full(),
            )
            .children(off_hours_spans(hours, band).into_iter().map(|(from, to, shade)| {
                // (top, bottom) depth of the span; the divider on its left deepens alike.
                let (top_a, bottom_a) = match shade {
                    Shade::DarkTop => (OFF_HOURS_DARKEST, OFF_HOURS_LIGHTEST),
                    Shade::DarkBottom => (OFF_HOURS_LIGHTEST, OFF_HOURS_DARKEST),
                    Shade::Flat => (OFF_HOURS_LIGHTEST, OFF_HOURS_LIGHTEST),
                };
                let gradient = |f: &dyn Fn(f32) -> gpui::Hsla| gpui::linear_gradient(180., gpui::linear_color_stop(f(top_a), 0.), gpui::linear_color_stop(f(bottom_a), 1.));
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .top(px(minutes_to_y(from, hour_px)))
                    // The body is 1px taller than 24 hours (for the 24:00 line): reach its bottom.
                    .h(px(minutes_to_y(to - from, hour_px) + if to == DAY_MINUTES { 1. } else { 0. }))
                    .bg(gradient(&|a| grid::off_hours_bg(&p, a)))
                    // Over the divider (p.border), deepening with the background.
                    .child(div().absolute().top_0().bottom_0().left(px(-1.)).w(px(1.)).bg(gradient(&|a| grid::off_hours_divider(&p, a))))
            }))
            .child(canvas(|_, _, _| (), move |b, _, w, cx| grid::paint_grid_lines(b, hour_px, hours, band, w, cx)).absolute().size_full())
            // Under the entries: a candidate never covers one.
            .children(candidates_laid.iter().map(|l| {
                let (c, (start_min, end_min)) = day_candidates[l.index - spans.len()];
                let g = BlockGeometry { start_min, end_min, lane: l.lane, lane_count: l.lane_count, span: l.span };
                let block_top = minutes_to_y(g.start_min, hour_px) + 2.;
                let block_h = (minutes_to_y(g.end_min - g.start_min, hour_px) - 5.).max(14.);
                let width = col_width * g.span.max(1) as f32 / g.lane_count.max(1) as f32 - 6.;
                let look = BlockLook { style, height: block_h, title_top: sticky_title_offset(block_top, block_h, visible_top), beside: duration_beside_title(width) };
                let find = |id: &String| state.data.as_ref()?.projects.iter().find(|p| &p.id == id);
                // The folder's project; failing that, the one the AI guessed (marked as a guess).
                let known = c.project_id.as_ref().and_then(find);
                let guess = known.is_none().then(|| c.name.as_ref()?.guessed_project_id.as_ref().and_then(find)).flatten();
                lane_slot(&g, hour_px).child(
                    candidate_block::render_candidate(p, c, known.or(guess), guess.is_some(), look)
                        // A candidate opens to be read, put right and registered: a press on it is not
                        // the start of a new entry. One still running opens too, as it stands now.
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click({
                            let key = candidate_block::candidate_key(c);
                            cx.listener(move |this, _, w, cx| this.open_candidate(&key, w, cx))
                        }),
                )
            }))
            .children(laid.iter().map(|l| {
                let e = day_entries[l.index];
                let g = BlockGeometry { start_min: spans[l.index].0, end_min: spans[l.index].1, lane: l.lane, lane_count: l.lane_count, span: l.span };
                // The title stays in view while the block's top is scrolled out; a narrow block puts
                // its duration under the title.
                let block_top = minutes_to_y(g.start_min, hour_px) + 2.;
                let block_h = (minutes_to_y(g.end_min - g.start_min, hour_px) - 5.).max(14.);
                let width = col_width * g.span.max(1) as f32 / g.lane_count.max(1) as f32 - 6.;
                let look = BlockLook { style, height: block_h, title_top: sticky_title_offset(block_top, block_h, visible_top), beside: duration_beside_title(width) };
                let ghost = ghost_id == Some(e.id.as_str());
                let selected = !ghost && self.selected.contains(&e.id);
                let (id_hover, id_down, id_click, id_top, id_bottom) = (e.id.clone(), e.id.clone(), e.id.clone(), e.id.clone(), e.id.clone());
                let (id_right, id_menu, direct) = (e.id.clone(), e.id.clone(), is_direct(e));
                let view = cx.entity().downgrade();
                let handle = |edge: Edge, id: String| {
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .h(px(6.))
                        .map(|d| if edge == Edge::Top { d.top_0() } else { d.bottom_0() })
                        .cursor(gpui::CursorStyle::ResizeUpDown)
                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, w, cx| {
                            cx.stop_propagation();
                            this.begin_resize(&id, edge, ev.position, w, cx);
                        }))
                };
                lane_slot(&g, hour_px).child(
                    render_block(p, e, selected, ghost, &self.hovered_entry, look)
                        .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                            if *hovered {
                                this.hovered_entry = id_hover.clone();
                            } else if this.hovered_entry == id_hover {
                                this.hovered_entry.clear();
                            }
                            cx.notify();
                        }))
                        .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, w, cx| {
                            cx.stop_propagation();
                            if ev.modifiers.shift {
                                this.toggle_selected(&id_down, w, cx);
                                return;
                            }
                            this.begin_move(&id_down, ev.position, w, cx);
                        }))
                        .on_click(cx.listener(move |this, ev: &gpui::ClickEvent, w, cx| {
                            if ev.modifiers().shift {
                                return;
                            }
                            this.selected = vec![id_click.clone()];
                            if ev.click_count() >= 2 {
                                this.open_edit(&id_click, w, cx);
                            }
                            cx.notify();
                        }))
                        // Right-click selects the entry (keeping a selection it is part of)…
                        .on_mouse_down(MouseButton::Right, cx.listener(move |this, _: &MouseDownEvent, w, cx| {
                            this.focus.focus(w, cx);
                            if !this.selected.contains(&id_right) {
                                this.selected = vec![id_right.clone()];
                            }
                            cx.notify();
                        }))
                        .when(!ghost && !is_direct(e), |d| d.child(handle(Edge::Top, id_top)).child(handle(Edge::Bottom, id_bottom)))
                        // …and opens 編集… / 複製 / 削除 there.
                        .context_menu(move |menu, _, cx| entry_menu(menu, view.clone(), id_menu.clone(), direct, cx)),
                )
            }))
            .map(|d| match &self.drag {
                DragState::Creating { day_index: di, anchor_min, current_min } if *di == day_index => {
                    let (a, b) = (*anchor_min.min(current_min), *anchor_min.max(current_min));
                    d.child(placeholder(a, b, hour_px, p.text_muted, with_alpha(p.text_faint, 0.3)))
                }
                DragState::Picking { day_index: di, start_min, end_min } if *di == day_index => {
                    d.child(placeholder(*start_min, *end_min, hour_px, p.text_faint, with_alpha(p.border, 0.5)))
                }
                _ => d,
            })
            .when(day == now.date_naive(), |d| {
                let m = (now.hour() * 60 + now.minute()) as i64;
                d.child(div().absolute().left_0().right_0().top(px(minutes_to_y(m, hour_px))).h(px(1.)).bg(p.now_line))
            })
            .when_some(hover, |d, m| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .top(px(minutes_to_y(m, hour_px) - 1.))
                        .h(px(1.))
                        .bg(p.text_faint)
                        .child(
                            div()
                                .debug_selector(|| "hover-time".into())
                                .absolute()
                                .right_full()
                                .top(px(-7.))
                                .whitespace_nowrap()
                                .rounded_full()
                                .bg(p.primary)
                                .px_1()
                                .text_size(px(9.))
                                .line_height(px(13.))
                                .text_color(p.on_color)
                                .child(format!("{:02}:{:02}", m / 60, m % 60)),
                        ),
                )
            })
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                if this.drag != DragState::Idle {
                    return;
                }
                let Some(b) = this.column_bounds.borrow().get(day_index).copied() else { return };
                let m = y_to_minutes(f32::from(ev.position.y - b.origin.y), this.hour_px(cx));
                if this.hover != Some((day_index, m)) {
                    this.hover = Some((day_index, m));
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if !*hovered && this.hover.is_some_and(|(i, _)| i == day_index) {
                    this.hover = None;
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Left, cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                this.selected.clear();
                if matches!(this.drag, DragState::Picking { .. }) {
                    this.close_picker(cx);
                    return;
                }
                if let Some(m) = this.pointer_minutes(day_index, ev.position, cx) {
                    this.drag = interaction::begin_create(day_index, m);
                }
                cx.notify();
            }));

        div()
            .relative()
            .flex_1()
            .min_w_0()
            // The divider is drawn as a child (a border would paint over the off-hours tint).
            .border_l_1()
            .border_color(gpui::transparent_black())
            .child(div().absolute().top_0().bottom_0().left(px(-1.)).w(px(1.)).bg(p.border))
            .child(hatch())
            .child(body)
            .child(hatch())
            // Beside the buffers the divider keeps the darkest off-hours shade.
            .children([true, false].map(|top| {
                div()
                    .absolute()
                    .map(|d| if top { d.top_0() } else { d.bottom_0() })
                    .h(px(BUFFER_PX))
                    .left(px(-1.))
                    .w(px(1.))
                    .bg(grid::off_hours_divider(&p, OFF_HOURS_DARKEST))
            }))
            .into_any_element()
    }
}

fn placeholder(a: i64, b: i64, hour_px: f32, border: gpui::Hsla, bg: gpui::Hsla) -> impl IntoElement {
    div()
        .absolute()
        .left(px(3.))
        .right(px(3.))
        .top(px(minutes_to_y(a, hour_px) + 1.))
        .h(px((minutes_to_y(b - a, hour_px) - 3.).max(2.)))
        .rounded(RADIUS_SM)
        .border_1()
        .border_dashed()
        .border_color(border)
        .bg(bg)
}

impl CalendarView {
    fn pointer_minutes(&self, day_index: usize, pos: Point<Pixels>, cx: &App) -> Option<i64> {
        let b = self.column_bounds.borrow().get(day_index).copied()?;
        Some(y_to_minutes(f32::from(pos.y - b.origin.y), self.hour_px(cx)))
    }

    fn hit_day(&self, pos: Point<Pixels>) -> Option<usize> {
        self.column_bounds.borrow().iter().position(|b| pos.x >= b.origin.x && pos.x < b.origin.x + b.size.width)
    }

    /// Hover line: follows the cursor when idle, or the active edge while dragging.
    fn display_hover(&self) -> Option<(usize, i64)> {
        match &self.drag {
            DragState::Creating { day_index, current_min, .. } => Some((*day_index, *current_min)),
            DragState::Moving { day_index, start_min, duration, .. } => Some((*day_index, start_min + duration)),
            DragState::Resizing { day_index, edge, start_min, end_min, .. } => Some((*day_index, if *edge == Edge::Top { *start_min } else { *end_min })),
            DragState::Idle => self.hover,
            DragState::Picking { .. } => None,
        }
    }

    fn day_index_of(&self, e: &TimeEntry) -> Option<usize> {
        let d = e.start.with_timezone(&Local).date_naive();
        self.rendered_days.iter().position(|x| *x == d)
    }

    /// Shift-click: adds the entry to the selection, or takes it out.
    fn toggle_selected(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        if let Some(i) = self.selected.iter().position(|s| s == id) {
            self.selected.remove(i);
        } else {
            self.selected.push(id.to_string());
        }
        cx.notify();
    }

    /// ⌘A: every entry on the shown days.
    fn select_all(&mut self, cx: &mut Context<Self>) {
        let shown: Vec<String> = self.cache.entries().iter().filter(|e| self.day_index_of(e).is_some()).map(|e| e.id.clone()).collect();
        self.selected = shown;
        cx.notify();
    }

    /// 複製: the same entry right after it, the same length (see `duplicate_span`); the copy is
    /// selected once made.
    pub fn duplicate(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.window = Some(window.window_handle());
        let Some(e) = self.cache.get(id).cloned() else { return };
        let day = e.start.with_timezone(&Local).date_naive();
        let (s, en) = entry_span_minutes(&e, day);
        let (ns, ne) = duplicate_span(s, en);
        let body = NewEntry { start: at_minutes(day, ns).to_utc(), end: at_minutes(day, ne).to_utc(), ..Self::recreate(e) };
        let fut = self.state.read(cx).api.create_entry(body);
        cx.spawn(async move |this, cx| {
            let result = fut.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(made) => {
                        this.selected = vec![made.id.clone()];
                        this.cache.insert(made);
                    }
                    Err(_) => this.note(StatusNote::Error("複製できませんでした".into()), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// ⌘⇧Z: deletes again what the last undo brought back.
    fn redo_deletion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = std::mem::take(&mut self.redo);
        if !ids.is_empty() {
            self.delete(&ids, window, cx);
        }
    }

    /// ⌘Z: brings back the newest deletion that has not been undone (all its entries).
    fn undo_last_deletion(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.state.read(cx).last_undoable_deletion() else { return };
        if let Some(entries) = self.state.update(cx, |s, cx| s.undo_from_history(id, cx)) {
            self.restore_deleted(id, entries, window, cx);
        }
    }

    fn begin_move(&mut self, id: &str, pos: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        let Some(e) = self.cache.get(id).cloned() else { return };
        if is_direct(&e) {
            self.selected = vec![id.to_string()];
            cx.notify();
            return;
        }
        let Some(di) = self.day_index_of(&e) else { return };
        let day = self.rendered_days[di];
        let (s, en) = entry_span_minutes(&e, day);
        let Some(pm) = self.pointer_minutes(di, pos, cx) else { return };
        self.selected = vec![id.to_string()];
        self.drag = DragState::Moving { id: id.into(), day_index: di, start_min: s, duration: en - s, offset_min: pm - s, orig_day_index: di, orig_start_min: s };
        cx.notify();
    }

    fn begin_resize(&mut self, id: &str, edge: Edge, _pos: Point<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        let Some(e) = self.cache.get(id).cloned() else { return };
        if is_direct(&e) {
            return;
        }
        let Some(di) = self.day_index_of(&e) else { return };
        let (s, en) = entry_span_minutes(&e, self.rendered_days[di]);
        self.selected = vec![id.to_string()];
        self.drag = DragState::Resizing { id: id.into(), day_index: di, edge, start_min: s, end_min: en, orig: (s, en) };
        cx.notify();
    }

    #[cfg(test)]
    pub fn scroll_offset_y(&self) -> f32 {
        f32::from(self.scroll.offset().y)
    }

    fn dragging(&self) -> bool {
        matches!(self.drag, DragState::Creating { .. } | DragState::Moving { .. } | DragState::Resizing { .. })
    }

    /// The auto-scroll step for the last drag position (0 when not dragging or away from the edges).
    fn autoscroll_step(&self) -> f32 {
        let (Some(pos), true) = (self.last_drag_pos, self.dragging()) else { return 0. };
        let view = self.scroll.bounds();
        edge_scroll_speed(f32::from(pos.y), f32::from(view.top()), f32::from(view.bottom()))
    }

    /// Starts the auto-scroll loop if the drag sits at an edge and none is running.
    fn maybe_autoscroll(&mut self, cx: &mut Context<Self>) {
        if self.autoscroll.is_some() || self.autoscroll_step() == 0. {
            return;
        }
        self.autoscroll = Some(cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(std::time::Duration::from_millis(16)).await;
            let go_on = this.update(cx, |this, cx| this.step_autoscroll(cx)).unwrap_or(false);
            if !go_on {
                break;
            }
        }));
    }

    /// Scrolls one step and redoes the drag at the last mouse position; false ends the loop.
    fn step_autoscroll(&mut self, cx: &mut Context<Self>) -> bool {
        let step = self.autoscroll_step();
        let old = self.scroll.offset();
        let new_y = (f32::from(old.y) - step).clamp(-f32::from(self.scroll.max_offset().y), 0.);
        let delta = new_y - f32::from(old.y);
        if step == 0. || delta == 0. {
            self.autoscroll = None;
            return false;
        }
        self.scroll.set_offset(point(old.x, px(new_y)));
        // The columns moved with the content; shift their bounds now rather than wait for a frame.
        for b in self.column_bounds.borrow_mut().iter_mut() {
            b.origin.y += px(delta);
        }
        if let Some(pos) = self.last_drag_pos {
            self.on_drag_move(pos, cx);
        }
        cx.notify();
        true
    }

    fn stop_autoscroll(&mut self) {
        self.autoscroll = None;
        self.last_drag_pos = None;
    }

    fn on_drag_move(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        if self.dragging() {
            self.last_drag_pos = Some(pos);
            self.maybe_autoscroll(cx);
        }
        let next = match &self.drag {
            DragState::Creating { day_index, .. } => match self.pointer_minutes(*day_index, pos, cx) {
                Some(m) => interaction::update_create(&self.drag, m),
                None => return,
            },
            DragState::Moving { day_index, .. } => {
                let hit = self.hit_day(pos);
                match self.pointer_minutes(hit.unwrap_or(*day_index), pos, cx) {
                    Some(m) => interaction::update_move(&self.drag, hit, m),
                    None => return,
                }
            }
            DragState::Resizing { day_index, .. } => match self.pointer_minutes(*day_index, pos, cx) {
                Some(m) => interaction::update_resize(&self.drag, m),
                None => return,
            },
            _ => return,
        };
        if next != self.drag {
            self.drag = next;
            cx.notify();
        }
    }

    fn on_drag_end(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stop_autoscroll();
        let drag = std::mem::take(&mut self.drag);
        match drag {
            DragState::Creating { .. } => {
                if let Some(p) = interaction::finish_create(&drag) {
                    self.drag = p;
                    self.open_picker(window, cx);
                }
            }
            DragState::Moving { id, day_index, start_min, duration, orig_day_index, orig_start_min, .. } => {
                if let (true, Some(&day)) = ((day_index, start_min) != (orig_day_index, orig_start_min), self.rendered_days.get(day_index)) {
                    self.commit_times(&id, at_minutes(day, start_min).to_utc(), at_minutes(day, start_min + duration).to_utc(), window, cx);
                }
            }
            DragState::Resizing { id, day_index, start_min, end_min, orig, .. } => {
                if let (true, Some(&day)) = ((start_min, end_min) != orig, self.rendered_days.get(day_index)) {
                    self.commit_times(&id, at_minutes(day, start_min).to_utc(), at_minutes(day, end_min).to_utc(), window, cx);
                }
            }
            other => self.drag = other,
        }
        cx.notify();
    }

    /// Entries as drawn: the one being moved/resized is replaced by its ghost.
    fn rendered_entries(&self) -> (Vec<TimeEntry>, Option<String>) {
        let mut list = self.cache.snapshot();
        let ghost = match &self.drag {
            DragState::Moving { id, day_index, start_min, duration, .. } => Some((id.clone(), *day_index, *start_min, start_min + duration)),
            DragState::Resizing { id, day_index, start_min, end_min, .. } => Some((id.clone(), *day_index, *start_min, *end_min)),
            _ => None,
        };
        let Some((id, di, s, e)) = ghost else { return (list, None) };
        if let (Some(entry), Some(day)) = (list.iter_mut().find(|x| x.id == id), self.rendered_days.get(di)) {
            entry.start = at_minutes(*day, s).to_utc();
            entry.end = at_minutes(*day, e).to_utc();
        }
        (list, Some(id))
    }

    /// Tells about a change in the status bar.
    fn note(&self, note: StatusNote, cx: &mut Context<Self>) {
        self.state.update(cx, |s, cx| s.set_note(note, cx));
    }

    /// 「元に戻す」 for the deletion in history row `notice`: makes the same entries again (without
    /// tags deleted since). What could not be made stays in the row, to be tried again.
    /// Remembers the new entries' ids, so ⌘⇧Z can delete them again.
    pub fn restore_deleted(&mut self, notice: u64, mut removed: Vec<TimeEntry>, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(data) = &self.state.read(cx).data {
            for e in &mut removed {
                e.tags.retain(|t| data.tags.iter().any(|x| x.id == t.tag_id));
            }
        }
        let wanted = removed.clone();
        self.window = Some(window.window_handle());
        self.redo.clear();
        let api = self.state.read(cx).api.clone();
        let futs: Vec<_> = removed.into_iter().map(|e| api.recreate_entry(e)).collect();
        cx.spawn(async move |this, cx| {
            let mut made = Vec::new();
            let mut failed = false;
            let mut left = Vec::new();
            for (fut, e) in futs.into_iter().zip(wanted) {
                match fut.await {
                    Ok(e) => made.push(e),
                    Err(_) => {
                        failed = true;
                        left.push(e);
                    }
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.redo = made.iter().map(|e| e.id.clone()).collect();
                for e in made {
                    this.cache.insert(e);
                }
                this.reload_leaves(cx);
                if failed {
                    this.note(StatusNote::Error("記録の作成に失敗しました".into()), cx);
                }
                this.state.update(cx, |s, cx| s.finish_restore(notice, left, cx));
                cx.notify();
            });
        })
        .detach();
    }

    /// The same content, for a copy.
    fn recreate(removed: TimeEntry) -> NewEntry {
        NewEntry {
            project_id: removed.project_id.clone(),
            start: removed.start,
            end: removed.end,
            title: removed.title.clone(),
            note: removed.note.clone(),
            tag_ids: removed.tags.iter().map(|t| t.tag_id.clone()).collect(),
            external_event_id: removed.external_event_id.clone(),
            external_event_source: removed.external_event_source.clone(),
            break_minutes: removed.break_minutes,
        }
    }

    /// Saves new start/end, showing them at once and rolling back if the save fails.
    pub fn commit_times(&mut self, id: &str, start: chrono::DateTime<chrono::Utc>, end: chrono::DateTime<chrono::Utc>, window: &mut Window, cx: &mut Context<Self>) {
        let patch = EntryPatch { start: Some(start), end: Some(end), ..Default::default() };
        let snapshot = self.cache.snapshot();
        self.cache.apply(id, start, end);
        self.commit_patch(id, patch, snapshot, window, cx);
    }

    /// `snapshot` is the cache before the optimistic change; restored on failure.
    pub fn commit_patch(&mut self, id: &str, patch: EntryPatch, snapshot: Vec<TimeEntry>, window: &mut Window, cx: &mut Context<Self>) {
        self.window = Some(window.window_handle());
        let fut = self.state.read(cx).api.update_entry(id, patch);
        cx.spawn(async move |this, cx| {
            let result = fut.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(updated) => this.cache.replace(updated),
                    Err(_) => {
                        this.cache.rollback(snapshot);
                        this.note(StatusNote::Error("更新に失敗しました".into()), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    pub fn create(&mut self, body: NewEntry, window: &mut Window, cx: &mut Context<Self>) {
        self.window = Some(window.window_handle());
        let fut = self.state.read(cx).api.create_entry(body);
        cx.spawn(async move |this, cx| {
            let result = fut.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(e) => this.cache.insert(e),
                    Err(_) => this.note(StatusNote::Error("記録の作成に失敗しました".into()), cx),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// Deletes at once; the notice offers 「元に戻す」 (and ⌘Z), which makes the same entries again.
    /// Several are one notice and come back together.
    pub fn delete(&mut self, ids: &[String], window: &mut Window, cx: &mut Context<Self>) {
        self.window = Some(window.window_handle());
        let snapshot = self.cache.snapshot();
        let removed: Vec<TimeEntry> = ids.iter().filter_map(|id| self.cache.remove(id)).collect();
        if removed.is_empty() {
            return;
        }
        self.selected.retain(|s| !ids.contains(s));
        self.redo.clear();
        let api = self.state.read(cx).api.clone();
        let futs: Vec<_> = removed.iter().map(|e| api.delete_entry(&e.id)).collect();
        cx.spawn(async move |this, cx| {
            let mut deleted = Vec::new();
            let mut failed = false;
            for (fut, e) in futs.into_iter().zip(removed) {
                match fut.await {
                    Ok(_) => deleted.push(e),
                    Err(_) => failed = true,
                }
            }
            let _ = this.update(cx, |this, cx| {
                if failed {
                    // Put back what was not deleted: the snapshot, less what was.
                    this.cache.rollback(snapshot);
                    for e in &deleted {
                        this.cache.remove(&e.id);
                    }
                    this.note(StatusNote::Error("削除に失敗しました".into()), cx);
                }
                if deleted.iter().any(is_direct) {
                    this.reload_leaves(cx);
                }
                if !deleted.is_empty() {
                    this.note(StatusNote::Deleted(deleted), cx);
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn on_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.drag, DragState::Picking { .. }) && ev.keystroke.key == "escape" {
            self.close_picker(cx);
            return;
        }
        // Only when the calendar itself has focus (not a text field inside a popover/dialog).
        if !self.focus.is_focused(window) {
            return;
        }
        match ev.keystroke.key.as_str() {
            "backspace" | "delete" if !self.selected.is_empty() => {
                let ids = self.selected.clone();
                self.delete(&ids, window, cx);
                return;
            }
            "escape" if !self.selected.is_empty() => {
                self.selected.clear();
                cx.notify();
                return;
            }
            _ => {}
        }
        // The arrows move the selection to a neighbouring entry (see `core::navigation`); with
        // Shift they add it to the selection.
        let dir = match ev.keystroke.key.as_str() {
            "up" => Dir::Up,
            "down" => Dir::Down,
            "left" => Dir::Left,
            "right" => Dir::Right,
            _ => return,
        };
        let blocks = self.nav_blocks();
        let current = self.selected.last().cloned();
        let today = self.rendered_days.iter().position(|d| *d == Local::now().date_naive());
        if let Some(id) = move_selection(&blocks, current.as_deref(), dir, today) {
            if let Some(b) = blocks.iter().find(|b| b.id == id) {
                self.reveal(b.start, b.end, cx);
            }
            if ev.keystroke.modifiers.shift {
                // Shift adds it; the last selected is where the next arrow starts from.
                self.selected.retain(|s| *s != id);
                self.selected.push(id);
            } else {
                self.selected = vec![id];
            }
            cx.notify();
        }
    }

    /// The shown entries as drawn (column, span, lane), for the arrow keys.
    fn nav_blocks(&self) -> Vec<NavBlock> {
        let mut out = Vec::new();
        for (day_index, &day) in self.rendered_days.iter().enumerate() {
            let entries = crate::core::layout::entries_for_day(self.cache.entries(), day);
            let spans: Vec<(i64, i64)> = entries.iter().map(|e| entry_span_minutes(e, day)).collect();
            for l in layout_blocks(&spans, |s| *s) {
                let (start, end) = spans[l.index];
                out.push(NavBlock { id: entries[l.index].id.clone(), day: day_index, start, end, lane: l.lane });
            }
        }
        out
    }

    /// Moves to an entry's day (pressed in the report), selects it and scrolls to it.
    pub fn show_entry(&mut self, id: &str, start: chrono::DateTime<chrono::Utc>, cx: &mut Context<Self>) {
        let day = start.with_timezone(&Local).date_naive();
        // A picker left open belongs to the days shown before.
        self.close_picker(cx);
        self.anchor = day;
        // 「稼働日」 leaves out days off: show the whole week for work on one.
        let work_days = self.state.read(cx).data.as_ref().map(|d| d.settings.work_days.clone()).unwrap_or_default();
        if self.day_count == DayCount::Workdays && !visible_days(day, self.day_count, &work_days).contains(&day) {
            self.day_count = DayCount::Seven;
        }
        self.selected = vec![id.to_string()];
        self.revealing = Some(id.to_string());
        cx.notify();
    }

    /// Scrolls to the entry `show_entry` asked for, once it is loaded and the grid has a size.
    fn reveal_shown_entry(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = self.revealing.clone() else { return };
        let Some(b) = self.nav_blocks().into_iter().find(|b| b.id == id) else { return };
        if self.scroll.bounds().size.height <= px(0.) {
            // The calendar has not been drawn yet: once this frame is, its size is known.
            cx.on_next_frame(window, |_, _, cx| cx.notify());
            return;
        }
        self.revealing = None;
        self.reveal(b.start, b.end, cx);
    }

    /// Scrolls just enough for minutes `start`–`end` to be in view.
    fn reveal(&mut self, start: i64, end: i64, cx: &App) {
        let hour_px = self.hour_px(cx);
        let view_h = f32::from(self.scroll.bounds().size.height);
        if view_h <= 0. {
            return;
        }
        let (top, bottom) = (BUFFER_PX + minutes_to_y(start, hour_px), BUFFER_PX + minutes_to_y(end, hour_px));
        let shown = -f32::from(self.scroll.offset().y);
        let margin = 8.;
        let to = if top < shown + margin {
            top - margin
        } else if bottom > shown + view_h - margin {
            (bottom + margin - view_h).min(top - margin)
        } else {
            return;
        };
        let max = f32::from(self.scroll.max_offset().y);
        self.scroll.set_offset(point(px(0.), -px(to.clamp(0., max))));
    }
}

impl CalendarView {
    fn open_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let Some(data) = state.data.clone() else { return };
        let api = state.api.clone();
        let picker = cx.new(|cx| ProjectPicker::new(data.projects.clone(), data.tags.clone(), api, window, cx));
        let sub = cx.subscribe_in(&picker, window, |this, _, ev: &PickerEvent, window, cx| {
            match ev.clone() {
                PickerEvent::Submit { project_id, title, note, tag_ids } => {
                    if let DragState::Picking { day_index, start_min, end_min } = this.drag
                        && let Some(day) = this.rendered_days.get(day_index).copied() {
                            let body = NewEntry {
                                project_id,
                                start: at_minutes(day, start_min).to_utc(),
                                end: at_minutes(day, end_min).to_utc(),
                                title: (!title.is_empty()).then_some(title),
                                note: (!note.is_empty()).then_some(note),
                                tag_ids,
                                ..Default::default()
                            };
                            if this.all_day {
                                let fut = this.state.read(cx).api.set_direct(day, body);
                                this.save_day(fut, cx);
                            } else {
                                this.create(body, window, cx);
                            }
                        }
                    this.close_picker(cx);
                    this.focus.focus(window, cx);
                }
                PickerEvent::Cancel => {
                    this.close_picker(cx);
                    this.focus.focus(window, cx);
                }
            }
        });
        self.picker = Some((picker, sub));
        cx.notify();
    }

    /// 「終日」 in the day menu: frames the day's work hours and opens the picker, like a new entry.
    pub(super) fn start_all_day(&mut self, d: NaiveDate, window: &mut Window, cx: &mut Context<Self>) {
        let Some(day_index) = self.rendered_days.iter().position(|x| *x == d) else { return };
        let Some(s) = self.state.read(cx).data.as_ref().map(|data| data.settings.clone()) else { return };
        self.day_menu = None;
        self.all_day = true;
        self.drag = DragState::Picking { day_index, start_min: s.work_start, end_min: s.work_end };
        self.open_picker(window, cx);
    }

    /// Stops a drag or closes the picker, whichever is going on.
    fn cancel_drag(&mut self) {
        self.picker = None;
        self.all_day = false;
        self.drag = DragState::Idle;
    }

    /// The shown days are about to change under a drag or an open picker (a resized window, other
    /// work days). Those keep a column index: a pick moves on with its day, or closes when that day
    /// is no longer shown; a drag stops.
    fn follow_days(&mut self, days: &[NaiveDate], window: &mut Window, cx: &mut Context<Self>) {
        if self.drag == DragState::Idle || self.rendered_days == days {
            return;
        }
        if let DragState::Picking { day_index, .. } = &mut self.drag
            && let Some(i) = self.rendered_days.get(*day_index).and_then(|d| days.iter().position(|x| x == d))
        {
            *day_index = i;
            return;
        }
        self.stop_autoscroll();
        self.cancel_drag();
        // The closed picker's field had the focus.
        cx.defer_in(window, |this, window, cx| this.focus.focus(window, cx));
    }

    fn close_picker(&mut self, cx: &mut Context<Self>) {
        self.picker = None;
        self.all_day = false;
        if matches!(self.drag, DragState::Picking { .. }) {
            self.drag = DragState::Idle;
        }
        cx.notify();
    }

    /// Picker anchor: horizontally centred on the column, 4px below the selection.
    fn picker_position(&self, cx: &App) -> Option<Point<Pixels>> {
        let DragState::Picking { day_index, end_min, .. } = self.drag else { return None };
        let b = self.column_bounds.borrow().get(day_index).copied()?;
        Some(point(b.origin.x + b.size.width / 2. - px(PICKER_WIDTH / 2.), b.origin.y + px(minutes_to_y(end_min, self.hour_px(cx)) + 4.)))
    }

    pub fn open_edit(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(entry) = self.cache.get(id).cloned() else { return };
        let Some(data) = self.state.read(cx).data.clone() else { return };
        self.editing = Some(id.to_string());
        let state = self.state.clone();
        let form = cx.new(|cx| EditForm::new(entry, data.projects.clone(), data.tags.clone(), state, window, cx));
        #[cfg(test)]
        {
            self.edit_form = Some(form.clone());
        }
        self.edit_sub = Some(cx.subscribe_in(&form, window, |this, _, ev: &EditEvent, window, cx| {
            match ev.clone() {
                EditEvent::Save(id, patch) => {
                    let snapshot = this.cache.snapshot();
                    this.commit_patch(&id, patch, snapshot, window, cx);
                }
                EditEvent::Delete(id) => this.delete(&[id], window, cx),
                // An entry's form never registers or discards.
                EditEvent::Cancel | EditEvent::Register(_) | EditEvent::Discard => {}
            }
            this.editing = None;
            window.close_dialog(cx);
            this.focus.focus(window, cx);
        }));
        let weak = cx.weak_entity();
        let first = std::cell::Cell::new(true);
        // The dialog gives the focus back to what has it now, which is the form's own title field.
        self.focus.focus(window, cx);
        window.open_dialog(cx, move |dialog, window, cx| {
            // open_dialog focuses the dialog shell; move focus to the title once per opening.
            if first.replace(false) {
                let title = form.read(cx).title_state();
                title.update(cx, |s, cx| s.focus(window, cx));
            }
            let weak = weak.clone();
            let closing = form.clone();
            dialog
                .title("予定を編集")
                .w(px(512.))
                .child(form.clone())
                .on_cancel(move |_, _, cx| closing.update(cx, |f, cx| f.may_close(cx)))
                .on_close(move |_, _, cx| {
                    let _ = weak.update(cx, |this, _| this.editing = None);
                })
        });
        cx.notify();
    }
}

impl CalendarView {
    /// Opens a candidate (by `candidate_key`) in the entry dialog as 「候補を登録」. One still
    /// running opens with its time as it stands now; what is registered is taken off it, and
    /// the rest goes on as a candidate.
    pub fn open_candidate(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.state.read(cx);
        let Some(candidate) = state.candidates.iter().find(|c| candidate_block::candidate_key(c) == key).cloned() else { return };
        let Some(data) = state.data.clone() else { return };
        self.window = Some(window.window_handle());
        let app_state = self.state.clone();
        let form = cx.new(|cx| EditForm::for_candidate(&candidate, data.projects.clone(), data.tags.clone(), app_state, window, cx));
        self.candidate_form = Some(form.clone());
        let label = candidate_block::candidate_label(&candidate);
        // The slice the form knows, and the neighbours shown as part of it.
        let ids: Vec<String> = candidate.id.iter().chain(&candidate.more_ids).cloned().collect();
        self.edit_sub = Some(cx.subscribe_in(&form, window, move |this, form, ev: &EditEvent, window, cx| match ev.clone() {
            EditEvent::Register(body) => {
                let api = this.state.read(cx).api.clone();
                let fut: std::pin::Pin<Box<dyn Future<Output = crate::data::DataResult<TimeEntry>> + Send>> = if ids.is_empty() {
                    Box::pin(api.register_open_candidate(candidate.source.clone(), candidate.session_id.clone(), candidate.more_sessions.clone(), candidate.folder.clone(), body))
                } else {
                    Box::pin(api.register_candidate(ids.clone(), body))
                };
                this.register_candidate(fut, form.clone(), cx)
            }
            EditEvent::Discard => this.discard_candidate(ids.clone(), label.clone(), cx),
            _ => this.close_candidate(window, cx),
        }));
        let weak = cx.weak_entity();
        let first = std::cell::Cell::new(true);
        // The dialog gives the focus back to what has it now, which is the form's own title field.
        self.focus.focus(window, cx);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first.replace(false) {
                let title = form.read(cx).title_state();
                title.update(cx, |s, cx| s.focus(window, cx));
            }
            let weak = weak.clone();
            let closing = form.clone();
            dialog
                .title("候補を登録")
                .w(px(512.))
                .child(form.clone())
                .on_cancel(move |_, _, cx| closing.update(cx, |f, cx| f.may_close(cx)))
                .on_close(move |_, _, cx| {
                    let _ = weak.update(cx, |this, _| this.candidate_form = None);
                })
        });
        cx.notify();
    }

    fn close_candidate(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.candidate_form = None;
        window.close_dialog(cx);
        self.focus.focus(window, cx);
    }

    /// The dialog goes away once its candidate is gone (registered or discarded); the entries
    /// and the candidates are read again.
    fn finish_candidate(&mut self, cx: &mut Context<Self>) {
        if let Some(handle) = self.window {
            let _ = cx.update_window(handle, |_, window, cx| {
                window.close_dialog(cx);
            });
        }
        self.candidate_form = None;
        self.reload(cx);
        self.state.update(cx, |s, cx| s.refresh_candidates(cx));
    }

    fn register_candidate(&mut self, fut: std::pin::Pin<Box<dyn Future<Output = crate::data::DataResult<TimeEntry>> + Send>>, form: Entity<EditForm>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let result = fut.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(_) => this.finish_candidate(cx),
                // Said in the dialog, which stays open so the time or title can be put right.
                Err(e) => form.update(cx, |f, cx| {
                    f.busy = false;
                    f.error = Some(if e.code == "overlap_requires_confirmation" { "この時間には、すでに稼働があります。時間を直してください。".into() } else { e.message });
                    cx.notify();
                }),
            });
        })
        .detach();
    }

    fn discard_candidate(&mut self, ids: Vec<String>, label: String, cx: &mut Context<Self>) {
        let fut = self.state.read(cx).api.discard_candidate(ids);
        cx.spawn(async move |this, cx| {
            let result = fut.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(()) => this.note(StatusNote::Done(format!("候補を捨てました：{label}")), cx),
                    Err(e) => this.note(StatusNote::Error(e.message), cx),
                }
                this.finish_candidate(cx);
            });
        })
        .detach();
    }
}

impl Focusable for CalendarView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl HasDateNav for CalendarView {
    fn date_nav(&mut self) -> &mut DateNav {
        &mut self.nav
    }

    fn on_nav(&mut self, ev: NavEvent, window: &mut Window, cx: &mut Context<Self>) {
        // A drag or pending pick refers to column indexes of the current range: cancel it.
        self.stop_autoscroll();
        self.cancel_drag();
        let step = step_days(self.effective(window));
        self.anchor = match ev {
            NavEvent::Prev => self.anchor - Duration::days(step),
            NavEvent::Next => self.anchor + Duration::days(step),
            NavEvent::Today => Local::now().date_naive(),
            NavEvent::Pick(d) => d,
        };
        self.revealing = None;
        cx.notify();
    }
}

impl Render for CalendarView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let eff = self.effective(window);
        let days = self.days(window, cx);
        self.follow_days(&days, window, cx);
        self.ensure_loaded(&days, cx);
        let hour_px = self.hour_px(cx);
        self.initial_scroll(hour_px, cx);
        let zoom_index = self.state.read(cx).persist.zoom_index;
        self.column_bounds.borrow_mut().truncate(days.len());
        self.rendered_days = days.clone();
        self.window = Some(window.window_handle());
        self.reveal_shown_entry(window, cx);
        let (rendered, ghost) = self.rendered_entries();
        let columns: Vec<AnyElement> = days.iter().enumerate().map(|(i, &d)| self.render_column(i, d, &rendered, ghost.as_deref(), hour_px, cx)).collect();
        let picker_overlay = self.picker.as_ref().zip(self.picker_position(cx)).map(|((p, _), pos)| {
            deferred(anchored().position(pos).snap_to_window_with_margin(px(8.)).child(p.clone())).with_priority(5)
        });
        div()
            .id("calendar-root")
            .key_context("Calendar")
            .track_focus(&self.focus)
            .on_action(cx.listener(|this, _: &gpui_component::input::SelectAll, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &gpui_component::input::Undo, w, cx| this.undo_last_deletion(w, cx)))
            .on_action(cx.listener(|this, _: &gpui_component::input::Redo, w, cx| this.redo_deletion(w, cx)))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, w, cx| this.on_key(ev, w, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, w, cx| this.focus.focus(w, cx)))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, _, cx| this.on_drag_move(ev.position, cx)))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, w, cx| this.on_drag_end(w, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|this, _: &MouseUpEvent, w, cx| this.on_drag_end(w, cx)))
            .size_full()
            .flex()
            .flex_col()
            .child(self.render_toolbar(eff, zoom_index, window, cx))
            .when_some(self.load_error.clone(), |d, msg| {
                d.child(controls::error_banner(&p, "calendar-retry", &msg).on_click(cx.listener(|this, _, _, cx| this.reload(cx))))
            })
            .child(self.render_day_header(&days, cx))
            .child(
                div()
                    .id("calendar-scroll")
                    .debug_selector(|| "calendar-scroll".into())
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    // Long blocks keep their titles in view: redraw as the view scrolls.
                    .on_scroll(cx.listener(|_, _, _, cx| cx.notify()))
                    .child(div().flex().items_start().child(self.render_gutter(p, hour_px)).child(div().flex_1().flex().items_start().children(columns))),
            )
            .child(self.render_day_footer(&days, window, cx))
            .children(picker_overlay)
    }
}

/// How many dots in the footer stand for a day's work hours.
const FOOTER_DOTS: usize = 10;
/// How many footer dots go in a row (two days of work hours) before wrapping.
const FOOTER_ROW: usize = 20;
/// A footer dot's side and the space between dots.
const FOOTER_DOT: f32 = 4.;
const FOOTER_DOT_GAP: f32 = 2.;
/// A full row of footer dots.
const FOOTER_DOTS_WIDTH: f32 = FOOTER_DOT * FOOTER_ROW as f32 + FOOTER_DOT_GAP * (FOOTER_ROW - 1) as f32;

/// Whether a footer cell `column_px` wide fits a full row of dots beside a total of
/// `total_chars` characters: the cell's left border and `px_2` padding, the dots, the `gap_2`,
/// and the total in MONO at `text_xs` (12px; an advance of about 0.6em, rounded up for room).
pub(crate) fn footer_dots_fit(column_px: f32, total_chars: usize) -> bool {
    const CHAR_PX: f32 = 12. * 0.65;
    1. + 16. + FOOTER_DOTS_WIDTH + 8. + total_chars as f32 * CHAR_PX <= column_px
}

/// Where 複製 puts a copy of an entry spanning `start`–`end` (minutes into its day): right after
/// it, the same length; one that would run past 24:00 ends there instead.
pub fn duplicate_span(start: i64, end: i64) -> (i64, i64) {
    let len = (end - start).max(0);
    if end + len > DAY_MINUTES { (DAY_MINUTES - len, DAY_MINUTES) } else { (end, end + len) }
}

/// The entry's right-click menu. Several selected (this one among them): only 「N件を削除」.
fn entry_menu(menu: gpui_component::menu::PopupMenu, view: gpui::WeakEntity<CalendarView>, id: String, direct: bool, cx: &mut Context<gpui_component::menu::PopupMenu>) -> gpui_component::menu::PopupMenu {
    use gpui_component::menu::PopupMenuItem;
    let selected = view.upgrade().map(|v| v.read(cx).selected.clone()).unwrap_or_default();
    let several = selected.len() > 1 && selected.contains(&id);
    let item = |sel: &'static str, label: String| PopupMenuItem::element(move |_, _| div().debug_selector(move || sel.into()).child(label.clone()));
    let act = |f: fn(&mut CalendarView, &str, &mut Window, &mut Context<CalendarView>)| {
        let (view, id) = (view.clone(), id.clone());
        move |_: &gpui::ClickEvent, window: &mut Window, cx: &mut App| {
            let _ = view.update(cx, |c, cx| f(c, &id, window, cx));
        }
    };
    if several {
        let view = view.clone();
        return menu.item(item("entry-menu-delete", format!("{}件を削除", selected.len())).on_click(move |_, window, cx| {
            let _ = view.update(cx, |c, cx| {
                let ids = c.selected.clone();
                c.delete(&ids, window, cx);
            });
        }));
    }
    let menu = menu.item(item("entry-menu-edit", "編集…".into()).on_click(act(|c, id, w, cx| c.open_edit(id, w, cx))));
    let menu = if direct { menu } else { menu.item(item("entry-menu-duplicate", "複製".into()).on_click(act(|c, id, w, cx| c.duplicate(id, w, cx)))) };
    menu.separator().item(item("entry-menu-delete", "削除".into()).on_click(act(|c, id, w, cx| c.delete(&[id.to_string()], w, cx))))
}
