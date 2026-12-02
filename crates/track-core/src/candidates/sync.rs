//! Turns a day's conversations into candidates and saves the groups that have closed.
use super::allocate::{AllocInput, allocate};
use crate::error::Result;
use crate::model::Candidate;
use crate::prepare::{DailySession, Interval, day_bounds, subtract_coverage};
use crate::repo::candidates::{NewCandidateWindow, normalize_folder};
use crate::Db;
use chrono::{DateTime, Utc};

fn utc(ms: i64) -> DateTime<Utc> {
    DateTime::from_timestamp_millis(ms).unwrap_or_default()
}

fn span(start: DateTime<Utc>, end: DateTime<Utc>) -> Interval {
    Interval { start: start.timestamp_millis(), end: end.timestamp_millis() }
}

/// Saves every group that has closed and returns the day's candidates: saved ones (id `Some`)
/// and the still-open ones (id `None`), earliest first. No file I/O.
///
/// A window is closed once `idle_minutes` have passed since its last activity; a group (windows
/// joined by overlap) once all its windows are. A closed group's split is saved and never worked
/// out again, so registering or discarding one candidate leaves the others as they were. Time
/// already taken (entries, saved slices in any state, what the skill registered for the same
/// conversation) is cut away before the split.
pub fn sync_day(db: &mut Db, sessions: &[DailySession], day: &str, now: i64, idle_minutes: i64) -> Result<Vec<Candidate>> {
    let bounds = day_bounds(day)?;
    let (from, to) = (utc(bounds.start), utc(bounds.end));
    let saved = db.saved_windows(from, to)?;
    let mut taken: Vec<Interval> = db.entries(from, to)?.iter().map(|e| span(e.start, e.end)).collect();
    taken.extend(db.saved_slice_spans(from, to)?.into_iter().map(|(s, e)| span(s, e)));

    // What is left of each window that is not saved yet. `raw[i][k]` is the window that
    // `inputs[i].windows[k]` was cut from.
    let mut inputs: Vec<AllocInput> = Vec::new();
    let mut raw: Vec<Vec<Interval>> = Vec::new();
    for s in sessions {
        let mut covered = taken.clone();
        covered.extend(db.ai_coverage(s.source.as_str(), &s.id)?.into_iter().map(|(f, until)| Interval {
            start: f.map(|f| f.timestamp_millis()).unwrap_or(bounds.start),
            end: until.timestamp_millis(),
        }));
        let (mut pieces, mut origin) = (Vec::new(), Vec::new());
        for w in &s.windows {
            if saved.iter().any(|(source, id, start)| source == s.source.as_str() && *id == s.id && start.timestamp_millis() == w.start) {
                continue;
            }
            for piece in subtract_coverage(std::slice::from_ref(w), &covered) {
                pieces.push(piece);
                origin.push(*w);
            }
        }
        inputs.push(AllocInput { windows: pieces, user_times: s.user_times.clone() });
        raw.push(origin);
    }

    let idle = idle_minutes * 60_000;
    let closed = |s: &DailySession, w: Interval| s.times.iter().rev().find(|t| **t >= w.start && **t <= w.end).is_none_or(|last| now - last >= idle);
    let mut open: Vec<Candidate> = Vec::new();
    for group in allocate(&inputs) {
        if group.members.iter().all(|&(si, wi)| closed(&sessions[si], raw[si][wi])) {
            let mut windows: Vec<(usize, Interval)> = group.members.iter().map(|&(si, wi)| (si, raw[si][wi])).collect();
            windows.dedup();
            let new: Vec<NewCandidateWindow> = windows
                .into_iter()
                .map(|(si, w)| NewCandidateWindow {
                    source: sessions[si].source.as_str().into(),
                    session_id: sessions[si].id.clone(),
                    window_start: utc(w.start),
                    window_end: utc(w.end),
                    folder: sessions[si].cwd.as_deref().map(normalize_folder),
                    provisional_title: sessions[si].title.clone(),
                    slices: group.slices.iter().filter(|x| x.session == si && raw[si][x.window] == w).map(|x| (utc(x.start), utc(x.end))).collect(),
                })
                .collect();
            db.save_group(&new)?;
        } else {
            for x in &group.slices {
                let s = &sessions[x.session];
                let folder = s.cwd.as_deref().map(normalize_folder);
                let project = match &folder {
                    Some(f) => db.folder_project(f)?,
                    None => None,
                };
                open.push(Candidate { id: None, source: s.source.as_str().into(), session_id: s.id.clone(), start: utc(x.start), end: utc(x.end), folder, provisional_title: s.title.clone(), project });
            }
        }
    }
    let mut out = db.saved_candidates(from, to)?;
    out.extend(open);
    out.sort_by_key(|c| c.start);
    Ok(out)
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
