pub mod custom_output;
pub mod heatmap;
pub mod weekly_report;

use track_core::model::{GroupBy, ReportEntry, ReportQuery, ReportRange, ReportResponse};
use crate::app::AppState;
use crate::core::geometry::at_minutes;
use track_core::report::group::group_entries_by_title;
use track_core::report::view::*;
use crate::core::time::format_duration;
use crate::persist::DurationStyle;
use crate::ui::{controls, date_nav::{self, DateNav, HasDateNav, NavEvent, NavKind}, theme::*};
use chrono::{Datelike, Duration, Local, NaiveDate};
use gpui::{
    AnyElement, AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, KeyDownEvent, ParentElement,
    Render, StatefulInteractiveElement, Styled, Subscription, Task, Window, div, prelude::FluentBuilder, px,
};
use gpui_component::input::{Input, InputEvent, InputState};
use gpui_component::tooltip::Tooltip;
use gpui_component::{Icon, IconName};
use std::collections::{HashMap, HashSet};

/// The button that copies the period's totals (its id, and its key in `ReportsView::copied`).
const COPY_TOTALS: &str = "copy-totals";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FilterKind {
    Client,
    Project,
    Tag,
}

#[cfg(test)]
pub type CustomOutputView = custom_output::CustomOutput;

#[derive(Debug, Clone)]
pub enum Children {
    Loading,
    Failed(String),
    Loaded(Vec<ReportEntry>),
    /// Under 休暇: the period's leave days.
    Leave(Vec<track_core::model::LeaveDay>),
}

/// 休暇 days of one kind, for 「同じタイトルでまとめる」 (holidays are one kind, 「祝日」).
#[derive(Debug, Clone, PartialEq)]
pub struct LeaveGroup {
    pub label: String,
    pub count: usize,
    pub minutes: i64,
}

/// Leave days by kind, most minutes first (ties keep the first-seen order).
pub fn group_leave_days(days: &[track_core::model::LeaveDay]) -> Vec<LeaveGroup> {
    use track_core::model::LeaveDayKind;
    let mut out: Vec<LeaveGroup> = Vec::new();
    for d in days {
        let label = match d.kind {
            LeaveDayKind::Holiday(_) => "祝日".to_string(),
            ref k => k.label(),
        };
        match out.iter_mut().find(|g| g.label == label) {
            Some(g) => {
                g.count += 1;
                g.minutes += d.minutes;
            }
            None => out.push(LeaveGroup { label, count: 1, minutes: d.minutes }),
        }
    }
    out.sort_by_key(|g| std::cmp::Reverse(g.minutes));
    out
}

/// Loads what goes under a row: its entries, or (under 休暇) its days.
fn fetch_children(api: &crate::data::DataClient, q: &track_core::model::ReportQuery, group_by: GroupBy, key: &str) -> impl std::future::Future<Output = Children> + Send + 'static {
    let (api, q, key) = (api.clone(), q.clone(), key.to_string());
    async move {
        if key == track_core::reports::LEAVE_KEY {
            return match api.report_leave(&q).await {
                Ok(d) => Children::Leave(d),
                Err(e) => Children::Failed(e.message),
            };
        }
        match api.report_entries(&child_query(&q, group_by, &key)).await {
            Ok(e) => Children::Loaded(e.entries),
            Err(e) => Children::Failed(e.message),
        }
    }
}

/// What the report asks of the window around it.
#[derive(Debug, Clone, PartialEq)]
pub enum ReportsEvent {
    /// An entry's row was pressed: show it in the calendar.
    ShowEntry { id: String, start: chrono::DateTime<chrono::Utc> },
}

impl gpui::EventEmitter<ReportsEvent> for ReportsView {}

pub struct ReportsView {
    pub state: Entity<AppState>,
    pub anchor: NaiveDate,
    pub range: ReportRange,
    pub group_by: GroupBy,
    pub client_ids: Vec<String>,
    pub project_ids: Vec<String>,
    pub tag_ids: Vec<String>,
    nav: DateNav,
    pub data: Option<ReportResponse>,
    /// 「休暇を含める」 (kept in the persist file).
    pub include_leave: bool,
    /// The days of the activity heatmap (around the period, same filters and grouping).
    pub heatmap: Option<Vec<track_core::reports::HeatDay>>,
    /// How many weeks the heatmap fits in the window, and the load of the days for a new count.
    pub heat_weeks: i64,
    heat_task: Option<Task<()>>,
    /// The heatmap day under the pointer: its week (or month) is marked as what a click picks.
    pub heat_hover: Option<NaiveDate>,
    /// The period the heatmap shows strong, and the one before it: cells whose state changed fade
    /// between the two (`heat_gen` restarts the fades).
    pub heat_shown: Option<(NaiveDate, NaiveDate)>,
    pub heat_from: Option<(NaiveDate, NaiveDate)>,
    heat_gen: usize,
    /// Weeks the heatmap's range moved with the last data (negative: back in time), so the grid
    /// slides from where those days were; `heat_slide_gen` restarts the slide.
    pub heat_shift: i64,
    heat_slide_gen: usize,
    pub loading: bool,
    pub error: Option<String>,
    requested: Option<ReportQuery>,
    load_task: Option<Task<()>>,
    pub children: HashMap<String, Children>,
    pub expanded: HashSet<String>,
    expand_all: bool,
    pub open_filter: Option<FilterKind>,
    filter_query: Entity<InputState>,
    pub output: Option<Entity<custom_output::CustomOutput>>,
    pub weekly: Option<Entity<weekly_report::WeeklyReport>>,
    /// What was copied a moment ago (the id of the button or the time): it says so in its place.
    pub copied: Option<String>,
    copied_task: Option<Task<()>>,
    copy_task: Option<Task<()>>,
    _subs: Vec<Subscription>,
}

impl ReportsView {
    pub fn new(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        cx.observe(&state, |_, _, cx| cx.notify()).detach();
        let filter_query = cx.new(|cx| InputState::new(window, cx));
        let subs = vec![cx.subscribe(&filter_query, |_, _, _: &InputEvent, cx| cx.notify())];
        let include_leave = state.read(cx).persist.include_leave;
        let expanded = state.read(cx).persist.reports_expanded.get("project").cloned().unwrap_or_default().into_iter().collect();
        Self {
            state,
            anchor: Local::now().date_naive(),
            range: ReportRange::Week,
            group_by: GroupBy::Project,
            client_ids: vec![],
            project_ids: vec![],
            tag_ids: vec![],
            nav: DateNav::default(),
            data: None,
            heatmap: None,
            heat_weeks: track_core::reports::HEATMAP_WEEKS,
            heat_task: None,
            include_leave,
            heat_hover: None,
            heat_shown: None,
            heat_from: None,
            heat_gen: 0,
            heat_shift: 0,
            heat_slide_gen: 0,
            loading: false,
            error: None,
            requested: None,
            load_task: None,
            children: HashMap::new(),
            expanded,
            expand_all: false,
            open_filter: None,
            filter_query,
            output: None,
            weekly: None,
            copied: None,
            copied_task: None,
            copy_task: None,
            _subs: subs,
        }
    }

    pub fn current_query(&self) -> ReportQuery {
        ReportQuery {
            range: self.range,
            anchor: at_minutes(self.anchor, 0).to_utc(),
            group_by: self.group_by,
            client_ids: self.client_ids.clone(),
            project_ids: self.project_ids.clone(),
            tag_ids: self.tag_ids.clone(),
            include_leave: self.include_leave,
        }
    }

    /// Re-fetch `/reports` and the open rows' entries, then swap them in together, so the table
    /// never shows a blank or 「読み込み中…」 in between.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        let q = self.current_query();
        self.requested = Some(q.clone());
        self.loading = self.data.is_none();
        let api = self.state.read(cx).api.clone();
        let fut = api.report(&q);
        let heat = api.heatmap(&q, self.heat_weeks);
        let (group_by, expanded, expand_all) = (self.group_by, self.expanded.clone(), self.expand_all);
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let result = fut.await;
            let heat = heat.await;
            // The entries of the rows that will be open, fetched before anything changes on screen.
            let mut children = HashMap::new();
            if let Ok(data) = &result {
                for r in &data.rows {
                    let path = row_path(group_by, &r.key);
                    if expand_all || expanded.contains(&path) {
                        children.insert(path, fetch_children(&api, &q, group_by, &r.key).await);
                    }
                }
            }
            let _ = this.update(cx, |this, cx| {
                if this.requested.as_ref() != Some(&q) {
                    return;
                }
                this.loading = false;
                // The heatmap is extra: keep the last one if it fails.
                if let Ok(days) = heat {
                    this.set_heatmap(days);
                }
                match result {
                    Ok(data) => {
                        if this.expand_all {
                            for r in &data.rows {
                                this.expanded.insert(row_path(this.group_by, &r.key));
                            }
                        }
                        this.data = Some(data);
                        this.error = None;
                    }
                    Err(e) => this.error = Some(e.message),
                }
                this.children = children;
                this.load_visible_children(cx);
                cx.notify();
            });
        }));
    }

    /// Live-update hook: only refetch once the screen has loaded something.
    pub fn reload_if_shown(&mut self, cx: &mut Context<Self>) {
        if self.requested.is_some() {
            self.reload(cx);
        }
    }

    pub(crate) fn ensure_loaded(&mut self, cx: &mut Context<Self>) {
        if self.state.read(cx).data.is_none() {
            return;
        }
        // The table on screen stays until the new one (with its open rows) is ready.
        if self.requested.as_ref() != Some(&self.current_query()) {
            self.reload(cx);
        }
    }

    fn load_visible_children(&mut self, cx: &mut Context<Self>) {
        let Some(data) = self.data.clone() else { return };
        for r in &data.rows {
            let path = row_path(self.group_by, &r.key);
            if self.expanded.contains(&path) && !self.children.contains_key(&path) {
                self.load_children(path, r.key.clone(), cx);
            }
        }
    }

    fn load_children(&mut self, path: String, key: String, cx: &mut Context<Self>) {
        self.children.insert(path.clone(), Children::Loading);
        let fut = fetch_children(&self.state.read(cx).api, &self.current_query(), self.group_by, &key);
        cx.spawn(async move |this, cx| {
            let next = fut.await;
            let _ = this.update(cx, |this, cx| {
                if let Some(Children::Loading) = this.children.get(&path) {
                    this.children.insert(path, next);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn save_expanded(&mut self, cx: &mut Context<Self>) {
        let key = group_key(self.group_by).to_string();
        let list: Vec<String> = self.expanded.iter().cloned().collect();
        self.state.update(cx, |s, _| s.update_persist(|p| {
            p.reports_expanded.insert(key, list);
        }));
    }

    pub fn toggle_row(&mut self, path: String, key: String, cx: &mut Context<Self>) {
        if !self.expanded.remove(&path) {
            self.expanded.insert(path.clone());
            if !self.children.contains_key(&path) {
                self.load_children(path, key, cx);
            }
        }
        self.save_expanded(cx);
        cx.notify();
    }

    /// Rows in the table that are clients/projects/tags (the 休暇 row is not one).
    pub fn row_count(&self) -> Option<usize> {
        self.data.as_ref().filter(|_| !self.loading).map(|d| d.rows.iter().filter(|r| r.key != track_core::reports::LEAVE_KEY).count())
    }

    /// Whether a row on screen is open. `expanded` also remembers rows of other periods.
    fn any_open(&self) -> bool {
        self.data.iter().flat_map(|d| &d.rows).any(|r| self.expanded.contains(&row_path(self.group_by, &r.key)))
    }

    /// What `toggle_all` does now, for its tooltip.
    pub fn toggle_all_label(&self) -> &'static str {
        if self.any_open() { "すべて閉じる" } else { "すべて開く" }
    }

    pub fn toggle_all(&mut self, cx: &mut Context<Self>) {
        if self.any_open() {
            self.expanded.clear();
            self.expand_all = false;
        } else {
            // 休暇 has nothing to open.
            for r in self.data.as_ref().map(|d| d.rows.clone()).unwrap_or_default().iter() {
                self.expanded.insert(row_path(self.group_by, &r.key));
            }
            self.expand_all = true;
            self.load_visible_children(cx);
        }
        self.save_expanded(cx);
        cx.notify();
    }

    fn style(&self, cx: &gpui::App) -> DurationStyle {
        self.state.read(cx).persist.duration_style
    }

    /// A duration as the report shows it ("1.5h" or "1h 30m").
    #[cfg(test)]
    pub fn duration(&self, minutes: i64, cx: &gpui::App) -> String {
        format_duration(minutes, self.style(cx))
    }

    /// Copies "project<TAB>hours" lines for the shown week or month, for pasting into a timesheet.
    pub fn copy_totals(&mut self, cx: &mut Context<Self>) {
        let fut = self.state.read(cx).api.weekly_copy(&self.current_query());
        self.copy_task = Some(cx.spawn(async move |this, cx| {
            let result = fut.await;
            let _ = this.update(cx, |this, cx| match result {
                Ok(text) => {
                    this.error = None;
                    this.copy(COPY_TOTALS.into(), text, cx);
                }
                Err(e) => {
                    this.error = Some(e.message);
                    cx.notify();
                }
            });
        }));
    }

    /// Puts `text` on the clipboard, and has the thing pressed (`id`) say so for two seconds.
    fn copy(&mut self, id: String, text: String, cx: &mut Context<Self>) {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
        self.copied = Some(id);
        self.copied_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_secs(2)).await;
            let _ = this.update(cx, |this, cx| {
                this.copied = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// A time in the table. A press copies it as decimal hours without a unit, like 「合計をコピー」,
    /// whichever way it is shown; the press stops here, so the row under it does not open.
    fn time_cell(&self, id: String, minutes: i64, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let hours = decimal_hours(minutes);
        let tip = format!("{hours} をコピー");
        let sel = id.clone();
        div()
            .id(gpui::SharedString::from(id.clone()))
            .debug_selector(move || sel.clone())
            .rounded(RADIUS_SM)
            // Room around the figure when hovered, without moving it off the column's edge.
            .px_1()
            .mx(px(-4.))
            .whitespace_nowrap()
            .cursor_pointer()
            .hover(move |s| s.bg(with_alpha(p.border, 0.7)))
            .map(|d| {
                if self.copied.as_ref() == Some(&id) {
                    d.text_xs().text_color(p.success).child("コピー済み")
                } else {
                    d.font_family(MONO).child(format_duration(minutes, self.style(cx)))
                }
            })
            .tooltip(move |window, cx| Tooltip::new(tip.clone()).build(window, cx))
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.copy(id.clone(), hours.clone(), cx);
            }))
            .into_any_element()
    }

    pub fn set_group_by(&mut self, g: GroupBy, cx: &mut Context<Self>) {
        if self.group_by == g {
            return;
        }
        self.group_by = g;
        self.expanded = self.state.read(cx).persist.reports_expanded.get(group_key(g)).cloned().unwrap_or_default().into_iter().collect();
        self.expand_all = false;
        cx.notify();
    }

    fn options(&self, kind: FilterKind, cx: &gpui::App) -> Vec<FilterOption> {
        let Some(data) = self.state.read(cx).data.as_ref() else { return vec![] };
        match kind {
            FilterKind::Client => data.clients.iter().filter(|c| !c.archived).map(|c| FilterOption { id: c.id.clone(), label: c.name.clone(), hint: None, color: None }).collect(),
            FilterKind::Project => data
                .projects
                .iter()
                .filter(|p| !p.archived && (self.client_ids.is_empty() || self.client_ids.contains(&p.client_id)))
                .map(|p| FilterOption { id: p.id.clone(), label: p.name.clone(), hint: Some(p.client.name.clone()), color: Some(p.color.clone()) })
                .collect(),
            FilterKind::Tag => data.tags.iter().map(|t| FilterOption { id: t.id.clone(), label: t.name.clone(), hint: None, color: Some(t.color.clone()) }).collect(),
        }
    }

    fn selected(&self, kind: FilterKind) -> &Vec<String> {
        match kind {
            FilterKind::Client => &self.client_ids,
            FilterKind::Project => &self.project_ids,
            FilterKind::Tag => &self.tag_ids,
        }
    }

    pub fn set_selected(&mut self, kind: FilterKind, next: Vec<String>, cx: &mut Context<Self>) {
        match kind {
            FilterKind::Client => {
                let projects = self.state.read(cx).data.as_ref().map(|d| d.projects.clone()).unwrap_or_default();
                self.project_ids = keep_projects_for_clients(&self.project_ids, &next, &projects);
                self.client_ids = next;
            }
            FilterKind::Project => self.project_ids = next,
            FilterKind::Tag => self.tag_ids = next,
        }
        cx.notify();
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let kind = if self.range == ReportRange::Week { NavKind::Week } else { NavKind::Month };
        controls::toolbar(&p)
            .child(date_nav::render(self.nav, self.anchor, kind, cx))
            .child(controls::group(&p).children([(ReportRange::Week, "週"), (ReportRange::Month, "月")].into_iter().map(|(r, label)| {
                controls::button(&p, label, self.range == r, false).child(label).on_click(cx.listener(move |this, _, _, cx| {
                    this.range = r;
                    cx.notify();
                }))
            })))
            .child(controls::group(&p).children([(GroupBy::Client, "クライアント"), (GroupBy::Project, "プロジェクト"), (GroupBy::Tag, "タグ")].into_iter().map(
                |(g, label)| controls::button(&p, label, self.group_by == g, false).child(label).on_click(cx.listener(move |this, _, _, cx| this.set_group_by(g, cx))),
            )))
            .child(controls::duration_style_group(&p, &self.state, cx))
            .child(
                controls::chip(&p, "include-leave", self.include_leave)
                    .debug_selector(|| "include-leave".into())
                    .child("休暇を含める")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.include_leave = !this.include_leave;
                        let on = this.include_leave;
                        this.state.update(cx, |s, _| s.update_persist(|p| p.include_leave = on));
                        cx.notify();
                    })),
            )
    }

    fn render_filter(&self, kind: FilterKind, label: &'static str, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let options = self.options(kind, cx);
        let selected = self.selected(kind).clone();
        let active = !selected.is_empty();
        let open = self.open_filter == Some(kind);
        let id = format!("filter-{label}");
        div()
            .relative()
            .child(
                div()
                    .id(gpui::SharedString::from(id.clone()))
                    .debug_selector(move || id.clone())
                    .flex()
                    .h(crate::ui::controls::SEGMENT_HEIGHT)
                    .items_center()
                    .gap(px(6.))
                    .rounded_md()
                    .border_1()
                    .px_3()
                    .text_xs()
                    .cursor_pointer()
                    // On (filtering) like a chip that is on, not filled black.
                    .map(|d| if active { d.border_color(p.border).bg(p.selected).text_color(p.text).font_weight(gpui::FontWeight::MEDIUM) } else { d.border_color(p.border).bg(p.bg).text_color(p.text).hover(|s| s.bg(p.hover)) })
                    .child(filter_label(label, &options, &selected))
                    .child(div().opacity(0.7).child(Icon::new(IconName::ChevronDown).size_3()))
                    .on_click(cx.listener(move |this, _, w, cx| {
                        this.open_filter = if this.open_filter == Some(kind) { None } else { Some(kind) };
                        this.filter_query.update(cx, |s, cx| {
                            s.set_value("", w, cx);
                            s.set_placeholder(format!("{label}を検索"), w, cx);
                            s.focus(w, cx);
                        });
                        cx.notify();
                    })),
            )
            .when(open, |d| {
                let q = self.filter_query.read(cx).value().to_string();
                let rows: Vec<AnyElement> = filter_options(&options, &q)
                    .into_iter()
                    .map(|o| {
                        let checked = selected.contains(&o.id);
                        let oid = o.id.clone();
                        let sel = format!("filter-option-{}", o.id);
                        div()
                            .id(gpui::SharedString::from(format!("opt-{}", o.id)))
                            .debug_selector(move || sel.clone())
                            .flex()
                            .w_full()
                            .items_center()
                            .gap_2()
                            .px_3()
                            .py(px(6.))
                            .text_sm()
                            .cursor_pointer()
                            .hover(|s| s.bg(p.hover))
                            .child(
                                div()
                                    .size_4()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .rounded(RADIUS_SM)
                                    .border_1()
                                    .map(|d| if checked { d.border_color(p.text).bg(p.primary).text_color(p.on_color) } else { d.border_color(p.border).bg(p.bg) })
                                    .when(checked, |d| d.child(Icon::new(IconName::Check).size_3())),
                            )
                            .when_some(o.color.clone(), |d, c| d.child(div().size(px(10.)).flex_shrink_0().rounded_full().bg(hex(&c))))
                            .child(div().flex_1().truncate().child(o.label.clone()))
                            .when_some(o.hint.clone(), |d, h| d.child(div().text_size(px(10.)).text_color(p.text_faint).child(h)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                let mut next = this.selected(kind).clone();
                                if let Some(i) = next.iter().position(|x| *x == oid) {
                                    next.remove(i);
                                } else {
                                    next.push(oid.clone());
                                }
                                this.set_selected(kind, next, cx);
                            }))
                            .into_any_element()
                    })
                    .collect();
                let empty = rows.is_empty();
                d.child(date_nav::below(
                    div()
                        .id("filter-popover")
                        .mt_1()
                        .w(px(240.))
                        .overflow_hidden()
                        .rounded_md()
                        .border_1()
                        .border_color(p.border)
                        .bg(p.bg)
                        .shadow_lg()
                        .occlude()
                        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            this.open_filter = None;
                            cx.notify();
                        }))
                        .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                            if ev.keystroke.key == "escape" {
                                this.open_filter = None;
                                cx.notify();
                            }
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .border_b_1()
                                .border_color(p.border)
                                .px_3()
                                .py_1()
                                .child(div().flex_1().child(Input::new(&self.filter_query).appearance(false)))
                                .when(active, |d| {
                                    d.child(
                                        div()
                                            .id("filter-clear")
                                            .ml_2()
                                            .text_size(px(11.))
                                            .text_color(p.text_muted)
                                            .cursor_pointer()
                                            .hover(|s| s.text_color(p.text))
                                            .child("クリア")
                                            .on_click(cx.listener(move |this, _, _, cx| this.set_selected(kind, vec![], cx))),
                                    )
                                }),
                        )
                        .child(
                            div()
                                .id("filter-options")
                                .max_h(px(300.))
                                .overflow_y_scroll()
                                .py_1()
                                .when(empty, |d| d.child(div().px_3().py_4().flex().justify_center().text_xs().text_color(p.text_faint).child(format!("該当する{label}がありません"))))
                                .children(rows),
                        ),
                ))
            })
    }

    fn render_filter_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let any = !(self.client_ids.is_empty() && self.project_ids.is_empty() && self.tag_ids.is_empty());
        div()
            .flex()
            .flex_shrink_0()
            .flex_wrap()
            .items_center()
            .gap_2()
            .border_b_1()
            .border_color(p.border)
            .bg(with_alpha(p.surface, 0.6))
            .px_3()
            .py_2()
            .child(div().mr_1().text_xs().font_weight(FontWeight::MEDIUM).text_color(p.text_muted).child("絞り込み"))
            .child(self.render_filter(FilterKind::Client, "クライアント", cx))
            .child(self.render_filter(FilterKind::Project, "プロジェクト", cx))
            .child(self.render_filter(FilterKind::Tag, "タグ", cx))
            .when(any, |d| {
                d.child(
                    div()
                        .id("filter-clear-all")
                        .ml_1()
                        .text_xs()
                        .text_color(p.text_muted)
                        .cursor_pointer()
                        .hover(|s| s.text_color(p.text).underline())
                        .child("すべてクリア")
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.client_ids.clear();
                            this.project_ids.clear();
                            this.tag_ids.clear();
                            cx.notify();
                        })),
                )
            })
    }

    /// How wide the table's 時間 column is, for every row alike: what any time up to the total can
    /// take (so opening a row does not change it), and never narrower than usual.
    fn time_column_width(&self, data: &ReportResponse, window: &Window, cx: &gpui::App) -> gpui::Pixels {
        // No time in the table is over the total, and 59 minutes take the most room either way
        // (「1.98h」, 「1h 59m」).
        let longest = format_duration(data.total_minutes / 60 * 60 + 59, self.style(cx));
        let run = gpui::TextRun { len: longest.len(), font: gpui::font(MONO), color: palette(cx).text, background_color: None, underline: None, strikethrough: None };
        // `text_sm`, and `px_3` on both sides.
        let text = window.text_system().shape_line(longest.into(), window.rem_size() * 0.875, &[run], None).width;
        (text.ceil() + px(24.)).max(px(96.))
    }

    fn render_details(&self, data: &ReportResponse, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let time_width = self.time_column_width(data, window, cx);
        let group_same = self.state.read(cx).persist.group_same_titles;
        let total = data.total_minutes;
        let cols = |content: AnyElement, date: AnyElement, tags: AnyElement, time: AnyElement, pct: AnyElement| {
            div()
                .flex()
                .items_center()
                .child(div().flex_1().min_w_0().px_3().child(content))
                .child(div().w(px(160.)).flex_shrink_0().px_3().child(date))
                .child(div().w(px(112.)).flex_shrink_0().px_3().child(tags))
                .child(div().w(time_width).flex_shrink_0().px_3().flex().justify_end().child(time))
                .child(div().w(px(80.)).flex_shrink_0().px_3().flex().justify_end().child(pct))
        };
        let e = || div().into_any_element();
        let header = div()
            .flex_shrink_0()
            .border_b_1()
            .border_color(p.border)
            .bg(with_alpha(p.surface, 0.8))
            .py_2()
            .text_sm()
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.text_muted)
            .child(cols(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .child(
                        controls::icon_button_sized(&p, "toggle-all", Icon::new(IconName::ChevronsUpDown), px(12.), self.toggle_all_label())
                            .debug_selector(|| "toggle-all".into())
                            // As wide as the rows' chevrons, so they line up.
                            .mx(px(-2.))
                            .on_click(cx.listener(|this, _, _, cx| this.toggle_all(cx))),
                    )
                    .child("内容")
                    .child(
                        div()
                            .id("group-same-titles")
                            .debug_selector(|| "group-same-titles".into())
                            .ml_2()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_xs()
                            .font_weight(FontWeight::NORMAL)
                            .text_color(p.text_muted)
                            .cursor_pointer()
                            .child("まとめる")
                            .child(
                                div()
                                    .relative()
                                    .h_4()
                                    .w(px(28.))
                                    .flex_shrink_0()
                                    .rounded_full()
                                    .bg(if group_same { p.text } else { p.text_faint })
                                    .child(div().absolute().top(px(2.)).left(px(if group_same { 14. } else { 2. })).size_3().rounded_full().bg(p.bg).shadow_sm()),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.state.update(cx, |s, _| s.update_persist(|p| p.group_same_titles = !p.group_same_titles));
                                cx.notify();
                            })),
                    )
                    .into_any_element(),
                div().child("日時").into_any_element(),
                div().child("タグ").into_any_element(),
                div().debug_selector(|| "time-column".into()).w_full().flex().justify_end().child("時間").into_any_element(),
                div().child("割合").into_any_element(),
            ));
        let tag_pills = |tags: &[track_core::model::Tag]| -> AnyElement {
            if tags.is_empty() {
                div().text_color(p.text_faint).child("—").into_any_element()
            } else {
                div()
                    .flex()
                    .flex_wrap()
                    .gap_1()
                    .children(tags.iter().map(|t| div().rounded_full().px(px(6.)).text_size(px(10.)).text_color(p.on_color).bg(hex(&t.color)).child(t.name.clone())))
                    .into_any_element()
            }
        };
        let mut body: Vec<AnyElement> = Vec::new();
        for r in data.rows.iter() {
            let path = row_path(self.group_by, &r.key);
            let open = self.expanded.contains(&path);
            let (p2, k2) = (path.clone(), r.key.clone());
            let sel = format!("row-{}", r.key);
            body.push(
                div()
                    .id(gpui::SharedString::from(format!("row-{path}")))
                    .debug_selector(move || sel.clone())
                    .border_b_1()
                    .border_color(p.border_subtle)
                    .py_2()
                    .text_sm()
                    .cursor_pointer()
                    .hover(|s| s.bg(p.hover))
                    .child(cols(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(div().size_4().flex_shrink_0().flex().items_center().justify_center().text_color(p.text_faint).child(Icon::new(if open { IconName::ChevronDown } else { IconName::ChevronRight }).size_3()))
                            .child(div().size_3().flex_shrink_0().rounded(RADIUS_SM).bg(hex(r.color.as_deref().unwrap_or(NO_PROJECT))))
                            .child(title(format!("title-{}", r.key), Some(&r.label), p))
                            .into_any_element(),
                        e(),
                        e(),
                        self.time_cell(format!("time-{}", r.key), r.total_minutes, cx),
                        share_cell(p.text_muted, &r.key, r.total_minutes, total),
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_row(p2.clone(), k2.clone(), cx)))
                    .into_any_element(),
            );
            if !open {
                continue;
            }
            // `child` names the row among the open row's own, for its time's id.
            let child_row = |child: &str, content: AnyElement, date: AnyElement, tags: AnyElement, minutes: i64, cx: &mut Context<Self>| {
                let sel = format!("row-{}-{child}", r.key);
                div()
                    .id(gpui::SharedString::from(sel.clone()))
                    .debug_selector(move || sel.clone())
                    .border_b_1()
                    .border_color(p.border_subtle)
                    .py(px(6.))
                    .text_sm()
                    .text_color(p.text)
                    .child(cols(
                        div().pl(px(20.)).flex().items_center().gap_2().child(div().size_4().flex_shrink_0()).child(content).into_any_element(),
                        date,
                        tags,
                        self.time_cell(format!("time-{}-{child}", r.key), minutes, cx),
                        // Of the whole period, like the row above: what a row holds adds up to it.
                        share_cell(p.text_faint, &format!("{}-{child}", r.key), minutes, total),
                    ))
            };
            let note_row = |text: &'static str| div().py_2().pl(px(32.)).px_3().text_xs().text_color(p.text_faint).child(text).into_any_element();
            match self.children.get(&path) {
                None | Some(Children::Loading) => body.push(note_row("読み込み中…")),
                Some(Children::Failed(msg)) => body.push(div().py_2().pl(px(32.)).px_3().text_xs().text_color(p.danger).child(format!("読み込みに失敗しました（{msg}）")).into_any_element()),
                Some(Children::Loaded(es)) if es.is_empty() => body.push(note_row("エントリがありません")),
                Some(Children::Leave(days)) => {
                    let leave_dot = || div().size_2().flex_shrink_0().rounded_full().bg(hex(r.color.as_deref().unwrap_or(NO_PROJECT)));
                    let dash = || div().text_xs().text_color(p.text_faint).child("—").into_any_element();
                    if group_same {
                        for g in group_leave_days(days) {
                            body.push(child_row(
                                &g.label.clone(),
                                div()
                                    .flex()
                                    .min_w_0()
                                    .items_center()
                                    .gap_2()
                                    .child(leave_dot())
                                    .child(div().min_w_0().truncate().child(g.label))
                                    .child(div().text_size(px(10.)).text_color(p.text_faint).child(format!("×{}", g.count)))
                                    .into_any_element(),
                                dash(),
                                dash(),
                                g.minutes,
                                cx,
                            ).into_any_element());
                        }
                    } else {
                        for d in days {
                            body.push(child_row(
                                &d.date.to_string(),
                                div().flex().min_w_0().items_center().gap_2().child(leave_dot()).child(div().min_w_0().truncate().child(d.kind.label())).into_any_element(),
                                div().text_xs().text_color(p.text_muted).whitespace_nowrap().child(format!("{} ({})", d.date.format("%m/%d"), crate::core::time::weekday_ja(d.date))).into_any_element(),
                                dash(),
                                d.minutes,
                                cx,
                            ).into_any_element());
                        }
                    }
                }
                Some(Children::Loaded(es)) if group_same => {
                    for g in group_entries_by_title(es) {
                        body.push(child_row(
                            &g.key,
                            div()
                                .flex()
                                .min_w_0()
                                .items_center()
                                .gap_2()
                                .child(div().size_2().flex_shrink_0().rounded_full().bg(g.project.as_ref().map(|pr| gpui::Hsla::from(hex(&pr.color))).unwrap_or(p.text_faint)))
                                .child(title(format!("title-{}-{}", r.key, g.key), g.title.as_deref(), p))
                                .child(div().text_size(px(10.)).text_color(p.text_faint).child(format!("×{}", g.count)))
                                .into_any_element(),
                            div().text_xs().text_color(p.text_faint).child("—").into_any_element(),
                            tag_pills(&g.tags),
                            g.minutes,
                            cx,
                        ).into_any_element());
                    }
                }
                Some(Children::Loaded(es)) => {
                    for en in es {
                        let s = en.start.with_timezone(&Local);
                        let end = en.end.with_timezone(&Local);
                        let (id, start) = (en.id.clone(), en.start);
                        let row = child_row(
                            &en.id,
                            div()
                                .flex()
                                .min_w_0()
                                .items_center()
                                .gap_2()
                                .child(div().size_2().flex_shrink_0().rounded_full().bg(en.project.as_ref().map(|pr| gpui::Hsla::from(hex(&pr.color))).unwrap_or(p.text_faint)))
                                .child(title(format!("title-{}-{}", r.key, en.id), en.title.as_deref(), p))
                                .into_any_element(),
                            div()
                                .text_xs()
                                .text_color(p.text_muted)
                                .whitespace_nowrap()
                                .child(format!("{} ({}) {}–{}", s.format("%m/%d"), crate::core::time::weekday_ja(s.date_naive()), s.format("%H:%M"), end.format("%H:%M")))
                                .into_any_element(),
                            tag_pills(&en.tags),
                            en.minutes,
                            cx,
                        );
                        body.push(
                            row.cursor_pointer()
                                .hover(|s| s.bg(p.hover))
                                .on_click(cx.listener(move |_, _, _, cx| cx.emit(ReportsEvent::ShowEntry { id: id.clone(), start })))
                                .into_any_element(),
                        );
                    }
                }
            }
        }
        div()
            .flex()
            .flex_col()
            .min_h_0()
            .min_w_0()
            .flex_1()
            .overflow_hidden()
            .child(
                div()
                    .flex()
                    .min_h(px(48.))
                    .flex_shrink_0()
                    .flex_wrap()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .border_b_1()
                    .border_color(p.border)
                    .px_3()
                    .py(px(10.))
                    .child(div().text_sm().font_weight(FontWeight::MEDIUM).text_color(p.text).child("明細"))
                    .child(self.render_output_buttons(cx)),
            )
            .child(header)
            .child(div().id("report-body").flex_1().min_h_0().overflow_y_scroll().children(body))
            .child(
                div().flex_shrink_0().border_t_1().border_color(p.border).bg(with_alpha(p.surface, 0.5)).py_2().text_sm().font_weight(FontWeight::MEDIUM).child(cols(
                    div().child("合計").into_any_element(),
                    e(),
                    e(),
                    self.time_cell("time-total".into(), total, cx),
                    div().child("100%").into_any_element(),
                )),
            )
            .into_any_element()
    }

    /// The 明細 bar's actions, all drawn alike. 「週報を生成」 is only for a week, so it comes first:
    /// the row ends on the right, and the others stay where they are when it goes.
    fn render_output_buttons(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let button = |id: &'static str, icon: IconName| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex()
                .flex_shrink_0()
                .items_center()
                .gap(px(6.))
                .rounded_md()
                .border_1()
                .border_color(p.border)
                .bg(p.bg)
                .px(px(10.))
                .py_1()
                .text_xs()
                .font_weight(FontWeight::MEDIUM)
                .text_color(p.text)
                .cursor_pointer()
                .hover(move |s| s.bg(p.hover))
                .child(Icon::new(icon).size_3p5())
        };
        let week = self.range == ReportRange::Week;
        let copied = self.copied.as_deref() == Some(COPY_TOTALS);
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_end()
            .gap_3()
            .when(week, |d| d.child(button("weekly-open", IconName::Bot).child("週報を生成").on_click(cx.listener(|this, _, w, cx| this.open_weekly(w, cx)))))
            .child(
                button(COPY_TOTALS, if copied { IconName::Check } else { IconName::Copy })
                    .child(steady_label(if week { "週の合計をコピー" } else { "月の合計をコピー" }, copied.then_some("コピーしました")))
                    .on_click(cx.listener(|this, _, _, cx| this.copy_totals(cx))),
            )
            .child(button("output-open", IconName::FileText).child("出力を作成").on_click(cx.listener(|this, _, w, cx| this.open_output(w, cx))))
            .into_any_element()
    }

    /// What the custom output works from: the report's rows and total, never with leave (the
    /// spec keeps 休暇 out of output formats).
    pub fn output_context(&self) -> custom_output::OutputContext {
        let rows: Vec<_> = self.data.as_ref().map(|d| d.rows.clone()).unwrap_or_default();
        let leave: i64 = rows.iter().filter(|r| r.key == track_core::reports::LEAVE_KEY).map(|r| r.total_minutes).sum();
        custom_output::OutputContext {
            query: ReportQuery { include_leave: false, ..self.current_query() },
            anchor: self.anchor,
            rows: rows.into_iter().filter(|r| r.key != track_core::reports::LEAVE_KEY).collect(),
            total: self.data.as_ref().map(|d| d.total_minutes).unwrap_or(0) - leave,
        }
    }

    pub fn open_output(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_component::WindowExt as _;
        let ctx = self.output_context();
        let state = self.state.clone();
        let view = cx.new(|cx| custom_output::CustomOutput::new(state, ctx, cx));
        self.output = Some(view.clone());
        window.open_dialog(cx, move |dialog, _, _| dialog.title("カスタム出力").w(px(1100.)).child(view.clone()));
    }

    pub fn open_weekly(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_component::WindowExt as _;
        let (state, q, anchor) = (self.state.clone(), self.current_query(), self.anchor);
        let view = cx.new(|cx| weekly_report::WeeklyReport::new(state, q, anchor, window, cx));
        self.weekly = Some(view.clone());
        window.open_dialog(cx, move |dialog, _, _| dialog.title("週報").w(px(760.)).child(view.clone()));
    }
}

impl HasDateNav for ReportsView {
    fn date_nav(&mut self) -> &mut DateNav {
        &mut self.nav
    }

    fn on_nav(&mut self, ev: NavEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.anchor = match (ev, self.range) {
            (NavEvent::Prev, ReportRange::Week) => self.anchor - Duration::days(7),
            (NavEvent::Next, ReportRange::Week) => self.anchor + Duration::days(7),
            (NavEvent::Prev, ReportRange::Month) => shift_month(self.anchor, -1),
            (NavEvent::Next, ReportRange::Month) => shift_month(self.anchor, 1),
            (NavEvent::Today, _) => Local::now().date_naive(),
            (NavEvent::Pick(d), _) => d,
        };
        cx.notify();
    }
}

pub fn shift_month(d: NaiveDate, delta: i32) -> NaiveDate {
    let total = d.year() * 12 + d.month0() as i32 + delta;
    let (y, m) = (total.div_euclid(12), total.rem_euclid(12) as u32 + 1);
    let last = crate::core::time::month_range(NaiveDate::from_ymd_opt(y, m, 1).unwrap()).1 - Duration::days(1);
    NaiveDate::from_ymd_opt(y, m, d.day().min(last.day())).unwrap()
}

impl Render for ReportsView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        self.fit_heatmap(window, cx);
        self.ensure_loaded(cx);
        self.track_heat_period();
        let error_banner = self.error.clone().map(|msg| controls::error_banner(&p, "reports-retry", &msg).on_click(cx.listener(|this, _, _, cx| this.reload(cx))));
        let body: AnyElement = match (&self.data, self.loading) {
            (None, false) if self.error.is_some() => div().flex_1().into_any_element(),
            (None, _) | (_, true) => div().flex_1().flex().items_center().justify_center().text_sm().text_color(p.text_faint).child("読み込み中…").into_any_element(),
            (Some(d), _) if d.rows.is_empty() => div().flex_1().flex().items_center().justify_center().text_color(p.text_faint).child("この期間にデータがありません").into_any_element(),
            (Some(d), _) => {
                let d = d.clone();
                self.render_details(&d, window, cx)
            }
        };
        div()
            .id("reports-root")
            .size_full()
            .flex()
            .flex_col()
            .overflow_hidden()
            .child(self.render_toolbar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .bg(p.bg)
                    .child(self.render_filter_bar(cx))
                    .children(error_banner)
                    .children(self.render_heatmap(window, cx))
                    .child(body),
            )
    }
}

/// A row's name on one line. When it is cut short, the pointer over it shows all of it.
fn title(id: String, text: Option<&str>, p: Palette) -> AnyElement {
    let Some(text) = text.filter(|t| !t.is_empty()) else {
        return div().min_w_0().truncate().text_color(p.text_faint).child("（タイトルなし）").into_any_element();
    };
    let full = gpui::SharedString::from(text.to_string());
    let line = gpui::StyledText::new(full.clone());
    let layout = line.layout().clone();
    let sel = id.clone();
    div()
        .id(gpui::SharedString::from(id))
        .debug_selector(move || sel.clone())
        .min_w_0()
        .truncate()
        .child(line)
        .tooltip(move |window, cx| {
            // What was drawn ends in 「…」 when it did not fit.
            if layout.text() == full.as_ref() {
                return cx.new(|_| gpui::EmptyView).into();
            }
            let full = full.clone();
            Tooltip::element(move |_, _| div().debug_selector(|| "title-tooltip".into()).max_w(px(480.)).child(full.clone())).build(window, cx)
        })
        .into_any_element()
}

/// `label`, or `instead` in the room `label` takes, so a button keeps its width while it says
/// something else for a moment.
fn steady_label(label: &'static str, instead: Option<&'static str>) -> gpui::Div {
    div()
        .relative()
        .child(div().when(instead.is_some(), |d| d.invisible()).child(label))
        .children(instead.map(|text| div().absolute().top_0().left_0().whitespace_nowrap().child(text)))
}

/// Share of the period, as a percentage. A little is 「<1%」, not nothing.
pub fn share_text(minutes: i64, total: i64) -> String {
    match percent(minutes, total) {
        0 if minutes > 0 && total > 0 => "<1%".into(),
        n => format!("{n}%"),
    }
}

fn share_cell(color: gpui::Hsla, key: &str, minutes: i64, total: i64) -> AnyElement {
    let sel = format!("share-{key}");
    div().debug_selector(move || sel.clone()).font_family(MONO).text_color(color).child(share_text(minutes, total)).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shift_month_clamps_day() {
        let d = |y, m, day| NaiveDate::from_ymd_opt(y, m, day).unwrap();
        assert_eq!(shift_month(d(2026, 3, 31), -1), d(2026, 2, 28));
        assert_eq!(shift_month(d(2026, 12, 15), 1), d(2027, 1, 15));
    }
}
