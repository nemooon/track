//! Report aggregation.
use crate::dates::{month_range, week_range};
use crate::error::Result;
use crate::model::*;
use crate::Db;
use chrono::{DateTime, Local, Utc};
use std::collections::HashMap;

const NONE: &str = "__none__";
const NONE_COLOR: &str = "#9ca3af";
/// The 「休暇」 row (`ReportQuery.include_leave`).
pub const LEAVE_KEY: &str = "__leave__";
const LEAVE_COLOR: &str = "#a3a3a3";

use crate::dates::local_midnight;

/// [from, to) for the query's week (Sunday start) or month, in local time.
pub fn query_range(q: &ReportQuery) -> (DateTime<Utc>, DateTime<Utc>) {
    let day = q.anchor.with_timezone(&Local).date_naive();
    let (f, t) = if q.range == ReportRange::Week { week_range(day) } else { month_range(day) };
    (local_midnight(f), local_midnight(t))
}

/// The fewest weeks in the activity heatmap (about a year, like GitHub's); a wide window shows more.
pub const HEATMAP_WEEKS: i64 = 53;

/// The days the activity heatmap shows, `[from, to)`: `weeks` Sunday-start weeks with the
/// week of the period's first day in the middle (for 53, 26 weeks before it and 26 after).
pub fn heatmap_range(q: &ReportQuery, weeks: i64) -> (chrono::NaiveDate, chrono::NaiveDate) {
    use crate::dates::week_start;
    use chrono::Duration;
    let first = query_range(q).0.with_timezone(&Local).date_naive();
    let centre = week_start(first);
    let before = weeks / 2;
    (centre - Duration::weeks(before), centre + Duration::weeks(weeks - before))
}

/// Leave is added only when asked for and no filter is set.
fn leave_applies(q: &ReportQuery) -> bool {
    q.include_leave && q.client_ids.is_empty() && q.project_ids.is_empty() && q.tag_ids.is_empty()
}

fn split_none(ids: &[String]) -> (Vec<&String>, bool) {
    let real: Vec<&String> = ids.iter().filter(|i| *i != NONE).collect();
    let has_none = real.len() != ids.len();
    (real, has_none)
}

fn entry_tag_ids(e: &TimeEntry) -> impl Iterator<Item = &String> {
    e.tags.iter().map(|t| &t.tag_id)
}

fn project_tag_ids(e: &TimeEntry) -> impl Iterator<Item = &String> {
    e.project.iter().flat_map(|p| p.tags.iter().map(|t| &t.tag_id))
}

/// `buildWhere`: each dimension ORs its ids, dimensions AND together.
fn matches(e: &TimeEntry, q: &ReportQuery) -> bool {
    let (clients, none) = split_none(&q.client_ids);
    if !clients.is_empty() || none {
        let ok = (none && e.project_id.is_none()) || e.project.as_ref().is_some_and(|p| clients.contains(&&p.client_id));
        if !ok {
            return false;
        }
    }
    let (projects, none) = split_none(&q.project_ids);
    if !projects.is_empty() || none {
        let ok = (none && e.project_id.is_none()) || e.project_id.as_ref().is_some_and(|p| projects.contains(&p));
        if !ok {
            return false;
        }
    }
    let (tags, none) = split_none(&q.tag_ids);
    if !tags.is_empty() || none {
        let no_tags = e.tags.is_empty() && project_tag_ids(e).next().is_none();
        let ok = (none && no_tags) || entry_tag_ids(e).chain(project_tag_ids(e)).any(|t| tags.contains(&t));
        if !ok {
            return false;
        }
    }
    true
}

/// Minutes inside [from, to) minus the prorated break.
fn visible_minutes(e: &TimeEntry, from: DateTime<Utc>, to: DateTime<Utc>) -> i64 {
    let s = e.start.max(from);
    let en = e.end.min(to);
    let vis_ms = (en - s).num_milliseconds() as f64;
    let full_ms = (e.end - e.start).num_milliseconds() as f64;
    let gross = (vis_ms / 60_000.).round() as i64;
    let brk = if full_ms > 0. { (e.break_minutes as f64 * (vis_ms / full_ms)).round() as i64 } else { 0 };
    (gross - brk).max(0)
}

/// The row an entry's time goes to (a report row, or a share of a heatmap day).
struct Group {
    key: String,
    label: String,
    /// See `ReportRow::name`.
    name: String,
    color: String,
}

/// The rows `e` counts toward with the query's grouping. By tag an entry counts once for each of
/// its tags (its own and its project's), so the rows can add up to more than the total.
fn entry_groups(e: &TimeEntry, q: &ReportQuery, client_colors: &HashMap<String, String>) -> Vec<Group> {
    let none = |label: &str| Group { key: NONE.into(), label: label.into(), name: label.into(), color: NONE_COLOR.into() };
    match (q.group_by, &e.project) {
        (GroupBy::Tag, _) => {
            let mut tags: Vec<Group> = Vec::new();
            for t in e.tags.iter().chain(e.project.iter().flat_map(|p| p.tags.iter())) {
                if !tags.iter().any(|g| g.key == t.tag_id) {
                    tags.push(Group { key: t.tag_id.clone(), label: t.tag.name.clone(), name: t.tag.name.clone(), color: t.tag.color.clone() });
                }
            }
            if q.tag_ids.is_empty() {
                if tags.is_empty() {
                    tags.push(none("タグなし"));
                }
            } else {
                tags.retain(|g| q.tag_ids.contains(&g.key));
            }
            tags
        }
        (_, None) => vec![none("プロジェクトなし")],
        (GroupBy::Client, Some(p)) => {
            let color = client_colors.get(&p.client_id).cloned().unwrap_or_else(|| NONE_COLOR.into());
            vec![Group { key: p.client_id.clone(), label: p.client.name.clone(), name: p.client.name.clone(), color }]
        }
        (GroupBy::Project, Some(p)) => vec![Group { key: p.id.clone(), label: format!("{} · {}", p.client.name, p.name), name: p.name.clone(), color: p.color.clone() }],
    }
}

/// One day of the activity heatmap.
#[derive(Debug, Clone, PartialEq)]
pub struct HeatDay {
    pub date: chrono::NaiveDate,
    /// The day's time, each entry counted once.
    pub minutes: i64,
    /// What the time went to with the query's grouping, most first (ties keep first-seen order).
    pub shares: Vec<HeatShare>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct HeatShare {
    pub key: String,
    pub label: String,
    pub color: String,
    pub minutes: i64,
}

impl HeatDay {
    fn add(&mut self, g: Group, minutes: i64) {
        match self.shares.iter_mut().find(|s| s.key == g.key) {
            Some(s) => s.minutes += minutes,
            None => self.shares.push(HeatShare { key: g.key, label: g.label, color: g.color, minutes }),
        }
    }
}

impl Db {
    /// Clients have no colour of their own: each gets one by the order it was added, so it keeps
    /// the same colour whatever the period shows. Empty unless grouping by client.
    fn client_colors(&self, q: &ReportQuery) -> Result<HashMap<String, String>> {
        use crate::report::view::PALETTE;
        if q.group_by != GroupBy::Client {
            return Ok(HashMap::new());
        }
        Ok(self.clients()?.into_iter().enumerate().map(|(i, c)| (c.id, PALETTE[i % PALETTE.len()].to_string())).collect())
    }

    fn report_source(&self, q: &ReportQuery) -> Result<(DateTime<Utc>, DateTime<Utc>, Vec<TimeEntry>)> {
        let (from, to) = query_range(q);
        let entries = self.entries(from, to)?.into_iter().filter(|e| matches(e, q)).collect();
        Ok((from, to, entries))
    }

    pub fn report(&self, q: &ReportQuery) -> Result<ReportResponse> {
        let (from, to, entries) = self.report_source(q)?;
        let mut order: Vec<String> = Vec::new();
        let mut rows: HashMap<String, ReportRow> = HashMap::new();
        let colors = self.client_colors(q)?;
        let mut add = |Group { key, label, name, color }: Group, mins: i64, order: &mut Vec<String>| {
            rows.entry(key.clone())
                .and_modify(|r| r.total_minutes += mins)
                .or_insert_with(|| {
                    order.push(key.clone());
                    ReportRow { key, label, name, color: Some(color), total_minutes: mins }
                });
        };
        let mut total = 0;
        for e in &entries {
            let mins = visible_minutes(e, from, to);
            total += mins;
            for g in entry_groups(e, q, &colors) {
                add(g, mins, &mut order);
            }
        }
        // stable sort by minutes, ties keep first-seen order
        let mut out: Vec<ReportRow> = order.into_iter().filter_map(|k| rows.remove(&k)).collect();
        if let Some(leave) = self.leave_in(q, from, to)?.filter(|m| *m > 0) {
            total += leave;
            out.push(ReportRow { key: LEAVE_KEY.into(), label: "休暇".into(), name: "休暇".into(), color: Some(LEAVE_COLOR.into()), total_minutes: leave });
        }
        out.sort_by_key(|r| std::cmp::Reverse(r.total_minutes));
        Ok(ReportResponse { rows: out, total_minutes: total, range: DateSpan { from, to } })
    }

    /// Leave minutes in `[from, to)` when the query asks for them and sets no filter (leave
    /// belongs to no client, project or tag).
    fn leave_in(&self, q: &ReportQuery, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Option<i64>> {
        if !leave_applies(q) {
            return Ok(None);
        }
        let (f, t) = (from.with_timezone(&Local).date_naive(), to.with_timezone(&Local).date_naive());
        Ok(Some(self.leave_minutes(f, t)?.iter().map(|(_, m)| m).sum()))
    }

    /// The 休暇 row's breakdown: the period's leave days, or none when the row is not shown.
    pub fn report_leave(&self, q: &ReportQuery) -> Result<Vec<LeaveDay>> {
        if !leave_applies(q) {
            return Ok(Vec::new());
        }
        let (from, to) = query_range(q);
        self.leave_days(from.with_timezone(&Local).date_naive(), to.with_timezone(&Local).date_naive())
    }

    /// Time per local day over `heatmap_range` and what it went to, with the query's filters and
    /// grouping (every day listed, in order; days without entries are 0).
    pub fn heatmap(&self, q: &ReportQuery, weeks: i64) -> Result<Vec<HeatDay>> {
        use chrono::Duration;
        let (from, to) = heatmap_range(q, weeks);
        let colors = self.client_colors(q)?;
        let mut days: Vec<HeatDay> = from.iter_days().take_while(|d| *d < to).map(|date| HeatDay { date, minutes: 0, shares: Vec::new() }).collect();
        for e in self.entries(local_midnight(from), local_midnight(to))?.into_iter().filter(|e| matches(e, q)) {
            let mut d = e.start.with_timezone(&Local).date_naive().max(from);
            let last = e.end.with_timezone(&Local).date_naive();
            while d <= last && d < to {
                let mins = visible_minutes(&e, local_midnight(d), local_midnight(d + Duration::days(1)));
                if mins > 0
                    && let Some(day) = days.get_mut((d - from).num_days() as usize)
                {
                    day.minutes += mins;
                    for g in entry_groups(&e, q, &colors) {
                        day.add(g, mins);
                    }
                }
                d += Duration::days(1);
            }
        }
        if leave_applies(q) {
            for (day, (_, leave)) in days.iter_mut().zip(self.leave_minutes(from, to)?) {
                if leave > 0 {
                    day.minutes += leave;
                    day.add(Group { key: LEAVE_KEY.into(), label: "休暇".into(), name: "休暇".into(), color: LEAVE_COLOR.into() }, leave);
                }
            }
        }
        for day in &mut days {
            day.shares.sort_by_key(|s| std::cmp::Reverse(s.minutes));
        }
        Ok(days)
    }

    /// Project totals for the query's range and filters, whatever the screen groups by (never
    /// with leave).
    pub fn weekly_copy(&self, q: &ReportQuery) -> Result<String> {
        let by_project = ReportQuery { group_by: GroupBy::Project, include_leave: false, ..q.clone() };
        Ok(crate::report::view::weekly_copy_text(&self.report(&by_project)?.rows))
    }

    pub fn report_entries(&self, q: &ReportQuery) -> Result<ReportEntriesResponse> {
        let (from, to, entries) = self.report_source(q)?;
        let mut total = 0;
        let entries = entries
            .into_iter()
            .map(|e| {
                let minutes = visible_minutes(&e, from, to);
                total += minutes;
                ReportEntry {
                    minutes,
                    project: e.project.as_ref().map(|p| ReportEntryProject {
                        id: p.id.clone(),
                        name: p.name.clone(),
                        color: p.color.clone(),
                        client: ReportEntryClient { id: p.client.id.clone(), name: p.client.name.clone() },
                    }),
                    tags: e.tags.iter().map(|t| t.tag.clone()).collect(),
                    id: e.id,
                    start: e.start,
                    end: e.end,
                    title: e.title,
                    note: e.note,
                }
            })
            .collect();
        Ok(ReportEntriesResponse { entries, total_minutes: total })
    }
}
