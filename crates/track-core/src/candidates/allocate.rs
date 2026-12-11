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

/// The owner of each slot of one stretch where two or more conversations run at once. A slot
/// only ever goes to a conversation running in it (time cut out of a conversation, by an entry
/// or an earlier registration, is never handed back to it).
fn share_run(sessions: &[AllocInput], active: &[Vec<(usize, usize)>], lo: i64, hi: i64) -> Vec<(usize, usize)> {
    let mut parties: Vec<usize> = active.iter().flatten().map(|&(si, _)| si).collect();
    parties.sort();
    parties.dedup();
    let spoke: Vec<bool> = parties.iter().map(|&si| sessions[si].user_times.iter().any(|&t| lo <= t && t < hi)).collect();
    // Who may own each slot (indexes into `parties`, earlier conversations first): the ones
    // running there that the user spoke in, or everyone running there when there is none.
    let eligible: Vec<Vec<usize>> = active
        .iter()
        .map(|here| {
            let mut running: Vec<usize> = here.iter().filter_map(|&(si, _)| parties.binary_search(&si).ok()).collect();
            running.dedup();
            let speakers: Vec<usize> = running.iter().copied().filter(|&k| spoke[k]).collect();
            if speakers.is_empty() { running } else { speakers }
        })
        .collect();
    let mut slots_of: Vec<Vec<usize>> = vec![Vec::new(); parties.len()];
    for (t, who) in eligible.iter().enumerate() {
        who.iter().for_each(|&k| slots_of[k].push(t));
    }
    // How much each gets: one more slot each in turn, earlier conversations first, for as long
    // as anyone can still take one. Taking a slot may move another conversation to a different
    // slot of its own, never out of one, so the shares stay as even as where they ran allows.
    let mut owner: Vec<Option<usize>> = vec![None; active.len()];
    loop {
        let mut grew = false;
        for k in 0..parties.len() {
            grew |= take_slot(k, &slots_of, &mut owner, &mut vec![false; active.len()]);
        }
        if !grew {
            break;
        }
    }
    let mut left = vec![0usize; parties.len()];
    owner.iter().flatten().for_each(|&k| left[k] += 1);
    // Where: in time order, each conversation's share in one piece where it can be (going on
    // with the one before, else the earliest conversation), as long as the rest still fits.
    let mut out = Vec::with_capacity(active.len());
    let mut before: Option<usize> = None;
    for t in 0..active.len() {
        let mut order = eligible[t].clone();
        if let Some(at) = before.and_then(|p| order.iter().position(|&k| k == p)) {
            let p = order.remove(at);
            order.insert(0, p);
        }
        let mut chosen = None;
        for k in order {
            if left[k] == 0 {
                continue;
            }
            left[k] -= 1;
            if fits(&eligible[t + 1..], &left) {
                chosen = Some(k);
                break;
            }
            left[k] += 1;
        }
        // The shares were counted from an assignment that fits, so one of them always does.
        let k = chosen.or(owner[t]).expect("every slot has an owner");
        before = Some(k);
        let window = active[t].iter().find(|&&(si, _)| si == parties[k]).map(|&(_, wi)| wi).unwrap_or_default();
        out.push((parties[k], window));
    }
    out
}

/// Gives `k` one more slot: a free one, or one whose owner can take another instead.
fn take_slot(k: usize, slots_of: &[Vec<usize>], owner: &mut [Option<usize>], seen: &mut [bool]) -> bool {
    for &t in &slots_of[k] {
        if std::mem::replace(&mut seen[t], true) {
            continue;
        }
        let free = match owner[t] {
            None => true,
            Some(o) if o != k => take_slot(o, slots_of, owner, seen),
            Some(_) => false,
        };
        if free {
            owner[t] = Some(k);
            return true;
        }
    }
    false
}

/// Whether the slots can all be owned with exactly `left[k]` more for each conversation.
fn fits(eligible: &[Vec<usize>], left: &[usize]) -> bool {
    fn place(t: usize, eligible: &[Vec<usize>], left: &[usize], held: &mut [Vec<usize>], seen: &mut [bool]) -> bool {
        for &k in &eligible[t] {
            if std::mem::replace(&mut seen[k], true) {
                continue;
            }
            if held[k].len() < left[k] {
                held[k].push(t);
                return true;
            }
            for i in 0..held[k].len() {
                let other = held[k][i];
                if place(other, eligible, left, held, seen) {
                    held[k][i] = t;
                    return true;
                }
            }
        }
        false
    }
    let mut held: Vec<Vec<usize>> = vec![Vec::new(); left.len()];
    (0..eligible.len()).all(|t| place(t, eligible, left, &mut held, &mut vec![false; left.len()]))
}

#[cfg(test)]
#[path = "allocate_tests.rs"]
mod tests;
