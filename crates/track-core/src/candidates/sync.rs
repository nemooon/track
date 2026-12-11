//! Turns a day's conversations into candidates and saves the groups that have closed.
use super::allocate::{AllocInput, allocate};
use crate::error::Result;
use crate::model::Candidate;
use crate::prepare::{DailySession, Interval, day_bounds, subtract_coverage};
use crate::repo::candidates::{NewCandidateWindow, merge_neighbours_within, normalize_folder};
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
/// conversation) is cut away before the split. What is registered for a conversation after its
/// candidates were saved is cut away from them as well (`Db::saved_candidates`).
pub fn sync_day(db: &mut Db, sessions: &[DailySession], day: &str, now: i64, idle_minutes: i64) -> Result<Vec<Candidate>> {
    sync_day_cut(db, sessions, day, now, idle_minutes, &[])
}

/// `sync_day`, with every candidate ending at the `cuts` that fall inside it (the midnights of
/// the computer's own clock: days are JST here, the calendar's are the computer's, and a
/// candidate is shown and registered within one calendar day). The two sides of a cut are
/// candidates of their own.
pub fn sync_day_cut(db: &mut Db, sessions: &[DailySession], day: &str, now: i64, idle_minutes: i64, cuts: &[i64]) -> Result<Vec<Candidate>> {
    let bounds = day_bounds(day)?;
    // Conversations of one folder next to each other (the folder that began first comes first),
    // so the time an overlap gives them lies side by side and reads as one block.
    let began = |s: &DailySession| s.windows.first().map(|w| w.start).unwrap_or(i64::MAX);
    let folder_of = |s: &DailySession| s.cwd.as_deref().map(normalize_folder);
    let mut folder_began: std::collections::HashMap<String, i64> = std::collections::HashMap::new();
    for s in sessions {
        if let Some(f) = folder_of(s) {
            let at = folder_began.entry(f).or_insert(i64::MAX);
            *at = (*at).min(began(s));
        }
    }
    let mut sessions: Vec<&DailySession> = sessions.iter().collect();
    sessions.sort_by_key(|s| {
        let folder = folder_of(s);
        (folder.as_ref().map(|f| folder_began[f]).unwrap_or_else(|| began(s)), folder, began(s))
    });
    let (from, to) = (utc(bounds.start), utc(bounds.end));
    let saved = db.saved_windows(from, to)?;
    let mut taken: Vec<Interval> = db.entries(from, to)?.iter().map(|e| span(e.start, e.end)).collect();
    taken.extend(db.saved_slice_spans(from, to)?.into_iter().map(|(s, e)| span(s, e)));

    // What is left of each window that is not saved yet. `raw[i][k]` is the window that
    // `inputs[i].windows[k]` was cut from.
    let mut inputs: Vec<AllocInput> = Vec::new();
    let mut raw: Vec<Vec<Interval>> = Vec::new();
    for s in &sessions {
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
    // An entry in the middle of a window cuts it in two, and the two sides can land in different
    // groups. They are saved together or not at all (a window is saved once, with all its
    // slices), so groups sharing a window are settled as one.
    let groups = allocate(&inputs);
    let mut settled_with: Vec<usize> = (0..groups.len()).collect();
    let mut first_group: std::collections::HashMap<(usize, i64), usize> = std::collections::HashMap::new();
    for (g, group) in groups.iter().enumerate() {
        for &(si, wi) in &group.members {
            let earlier = *first_group.entry((si, raw[si][wi].start)).or_insert(g);
            let (from_root, to_root) = (settled_with[g], settled_with[earlier]);
            if from_root != to_root {
                settled_with.iter_mut().filter(|r| **r == from_root).for_each(|r| *r = to_root);
            }
        }
    }
    let mut open: Vec<Candidate> = Vec::new();
    let mut roots: Vec<usize> = settled_with.clone();
    roots.sort();
    roots.dedup();
    for root in roots {
        let together: Vec<&super::allocate::Group> = groups.iter().enumerate().filter(|(g, _)| settled_with[*g] == root).map(|(_, group)| group).collect();
        let mut windows: Vec<(usize, Interval)> = together.iter().flat_map(|group| group.members.iter().map(|&(si, wi)| (si, raw[si][wi]))).collect();
        windows.sort_by_key(|&(si, w)| (si, w.start));
        windows.dedup();
        if windows.iter().all(|&(si, w)| closed(sessions[si], w)) {
            let new: Vec<NewCandidateWindow> = windows
                .into_iter()
                .map(|(si, w)| NewCandidateWindow {
                    source: sessions[si].source.as_str().into(),
                    session_id: sessions[si].id.clone(),
                    window_start: utc(w.start),
                    window_end: utc(w.end),
                    folder: sessions[si].cwd.as_deref().map(normalize_folder),
                    provisional_title: sessions[si].title.clone(),
                    slices: together.iter().flat_map(|group| group.slices.iter()).filter(|x| x.session == si && raw[si][x.window] == w).map(|x| (utc(x.start), utc(x.end))).collect(),
                })
                .collect();
            db.save_group(&new)?;
        } else {
            for x in together.iter().flat_map(|group| group.slices.iter()) {
                let s = sessions[x.session];
                let folder = s.cwd.as_deref().map(normalize_folder);
                let project = match &folder {
                    Some(f) => db.candidate_project(f)?,
                    None => None,
                };
                let mut edges: Vec<i64> = cuts.iter().copied().filter(|t| x.start < *t && *t < x.end).collect();
                edges.sort();
                edges.dedup();
                edges.insert(0, x.start);
                edges.push(x.end);
                for part in edges.windows(2) {
                    open.push(Candidate {
                        id: None,
                        more_ids: vec![],
                        more_sessions: vec![],
                        source: s.source.as_str().into(),
                        session_id: s.id.clone(),
                        start: utc(part[0]),
                        end: utc(part[1]),
                        folder: folder.clone(),
                        provisional_title: s.title.clone(),
                        project_id: project.clone(),
                        name: None,
                        naming_failures: 0,
                    });
                }
            }
        }
    }
    // An entry put on a saved candidate since: its two sides become candidates of their own.
    db.split_candidates_at_entries(from, to)?;
    db.split_candidates_at(from, to, cuts)?;
    let mut out = db.saved_candidates(from, to)?;
    out.extend(open);
    out.sort_by_key(|c| c.start);
    let mut merged = merge_neighbours_within(out, cuts);
    db.attach_names(&mut merged)?;
    Ok(merged)
}

#[cfg(test)]
#[path = "sync_tests.rs"]
mod tests;
