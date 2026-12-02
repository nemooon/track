//! Splits overlapping conversation time between the conversations.
use crate::prepare::{Interval, QUARTER_MS};

/// One conversation's remaining time on a day. `windows` are 15-minute aligned and do not overlap each other.
pub struct AllocInput {
    pub windows: Vec<Interval>,
    pub user_times: Vec<i64>,
}

/// A candidate: `session` indexes the input slice; `window` indexes that session's `windows`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Slice {
    pub session: usize,
    pub window: usize,
    pub start: i64,
    pub end: i64,
}

/// Windows joined by overlap; `members` are (session, window).
pub struct Group {
    pub members: Vec<(usize, usize)>,
    pub slices: Vec<Slice>,
}

/// (session, window, the window's time)
type Member = (usize, usize, Interval);

/// Groups the windows that overlap each other and hands every 15 minutes of a group to one
/// conversation. Where two or more run at once, the conversations the user spoke in share that
/// stretch evenly (15 minutes at a time, earlier conversations first), each up to the time it
/// was itself running there; what is left goes to the silent ones the same way. A group's
/// slices add up to the union of its windows, so nothing is counted twice.
///
/// `sessions` come in the order the conversations began.
pub fn allocate(sessions: &[AllocInput]) -> Vec<Group> {
    let mut windows: Vec<Member> =
        sessions.iter().enumerate().flat_map(|(si, s)| s.windows.iter().enumerate().map(move |(wi, w)| (si, wi, *w))).filter(|(_, _, w)| w.end > w.start).collect();
    windows.sort_by_key(|&(si, wi, w)| (w.start, si, wi));
    let mut groups: Vec<(i64, Vec<Member>)> = Vec::new();
    for item in windows {
        match groups.last_mut() {
            Some((end, members)) if item.2.start < *end => {
                *end = (*end).max(item.2.end);
                members.push(item);
            }
            _ => groups.push((item.2.end, vec![item])),
        }
    }
    groups.into_iter().map(|(end, members)| allocate_group(sessions, &members, end)).collect()
}

fn allocate_group(sessions: &[AllocInput], members: &[Member], end: i64) -> Group {
    let start = members[0].2.start;
    let slots: Vec<i64> = (0..(end - start) / QUARTER_MS).map(|i| start + i * QUARTER_MS).collect();
    // Who is running in each slot, earlier conversations first.
    let active: Vec<Vec<(usize, usize)>> = slots
        .iter()
        .map(|&t| {
            let mut a: Vec<(usize, usize)> = members.iter().filter(|(_, _, w)| w.start <= t && t < w.end).map(|&(si, wi, _)| (si, wi)).collect();
            a.sort();
            a
        })
        .collect();
    let mut owner: Vec<(usize, usize)> = Vec::with_capacity(slots.len());
    let mut i = 0;
    while i < slots.len() {
        if active[i].len() == 1 {
            owner.push(active[i][0]);
            i += 1;
            continue;
        }
        let mut j = i;
        while j + 1 < slots.len() && active[j + 1].len() > 1 {
            j += 1;
        }
        owner.extend(share_run(sessions, &active[i..=j], slots[i], slots[j] + QUARTER_MS));
        i = j + 1;
    }
    let mut slices: Vec<Slice> = Vec::new();
    for (k, &(session, window)) in owner.iter().enumerate() {
        match slices.last_mut() {
            Some(last) if last.session == session && last.window == window && last.end == slots[k] => last.end += QUARTER_MS,
            _ => slices.push(Slice { session, window, start: slots[k], end: slots[k] + QUARTER_MS }),
        }
    }
    let mut members: Vec<(usize, usize)> = members.iter().map(|&(si, wi, _)| (si, wi)).collect();
    members.sort();
    Group { members, slices }
}

/// The owner of each slot of one stretch where two or more conversations run at once.
fn share_run(sessions: &[AllocInput], active: &[Vec<(usize, usize)>], lo: i64, hi: i64) -> Vec<(usize, usize)> {
    // (session, the window it runs in here, slots it runs for here, whether the user spoke in it here)
    let mut parts: Vec<(usize, usize, usize, bool)> = Vec::new();
    for &(si, wi) in active.iter().flatten() {
        match parts.iter_mut().find(|p| p.0 == si) {
            Some(p) => p.2 += 1,
            None => parts.push((si, wi, 1, sessions[si].user_times.iter().any(|&t| lo <= t && t < hi))),
        }
    }
    parts.sort();
    if !parts.iter().any(|p| p.3) {
        parts.iter_mut().for_each(|p| p.3 = true);
    }
    let mut got = vec![0usize; parts.len()];
    for _ in 0..active.len() {
        let pick = |spoke: bool| (0..parts.len()).filter(|&k| parts[k].3 == spoke && got[k] < parts[k].2).min_by_key(|&k| (got[k], k));
        // Every slot has at least two conversations running, so someone always has room.
        let k = pick(true).or_else(|| pick(false)).expect("room for every slot");
        got[k] += 1;
    }
    parts.iter().zip(&got).flat_map(|(p, &n)| std::iter::repeat_n((p.0, p.1), n)).collect()
}

#[cfg(test)]
#[path = "allocate_tests.rs"]
mod tests;
