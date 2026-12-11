use super::*;
use crate::prepare::Interval;

const MIN: i64 = 60_000;

fn at(m: i64) -> i64 {
    m * MIN
}

fn iv(a: i64, b: i64) -> Interval {
    Interval { start: at(a), end: at(b) }
}

/// One conversation: its windows and the minutes at which the user spoke.
fn s(windows: &[(i64, i64)], spoke: &[i64]) -> AllocInput {
    AllocInput { windows: windows.iter().map(|&(a, b)| iv(a, b)).collect(), user_times: spoke.iter().map(|&m| at(m)).collect() }
}

/// (session, start minute, end minute) of every slice, in order.
fn spans(groups: &[Group]) -> Vec<(usize, i64, i64)> {
    groups.iter().flat_map(|g| g.slices.iter().map(|x| (x.session, x.start / MIN, x.end / MIN))).collect()
}

fn total(groups: &[Group], session: usize) -> i64 {
    spans(groups).iter().filter(|x| x.0 == session).map(|x| x.2 - x.1).sum()
}

#[test]
fn alone_keeps_its_time() {
    let g = allocate(&[s(&[(60, 120)], &[])]);
    assert_eq!(g.len(), 1);
    assert_eq!(spans(&g), vec![(0, 60, 120)]);
}

#[test]
fn two_speakers_split_evenly() {
    let g = allocate(&[s(&[(0, 120)], &[70]), s(&[(60, 180)], &[80])]);
    assert_eq!(spans(&g), vec![(0, 0, 90), (1, 90, 180)]);
}

#[test]
fn silent_session_gets_nothing() {
    let g = allocate(&[s(&[(0, 120)], &[70]), s(&[(60, 120)], &[])]);
    assert_eq!(spans(&g), vec![(0, 0, 120)]);
}

#[test]
fn nobody_spoke_splits_evenly() {
    let g = allocate(&[s(&[(0, 60)], &[]), s(&[(0, 60)], &[])]);
    assert_eq!(spans(&g), vec![(0, 0, 30), (1, 30, 60)]);
}

#[test]
fn odd_quarter_goes_to_the_earlier() {
    let g = allocate(&[s(&[(0, 45)], &[5]), s(&[(0, 45)], &[10])]);
    assert_eq!(spans(&g), vec![(0, 0, 30), (1, 30, 45)]);
}

#[test]
fn share_is_capped_by_own_activity() {
    // C is only there for 15 minutes of the two-hour overlap, so it cannot take a third of it.
    let g = allocate(&[s(&[(0, 120)], &[5]), s(&[(0, 120)], &[6]), s(&[(0, 15)], &[7])]);
    assert_eq!((total(&g, 0), total(&g, 1), total(&g, 2)), (60, 45, 15));
}

#[test]
fn leftover_goes_to_silent_sessions() {
    // Only A spoke, and A was there for 15 minutes: the other 45 go to the silent ones.
    let g = allocate(&[s(&[(0, 15)], &[5]), s(&[(0, 60)], &[]), s(&[(0, 60)], &[])]);
    assert_eq!((total(&g, 0), total(&g, 1), total(&g, 2)), (15, 30, 15));
}

#[test]
fn many_way_overlap_keeps_every_speaker() {
    let input: Vec<AllocInput> = (0..6).map(|i| s(&[(15 * i, 105)], &[80 + i])).collect();
    let g = allocate(&input);
    for i in 0..6 {
        assert!(total(&g, i) >= 15, "session {i} got {}", total(&g, i));
    }
    assert_eq!((0..6).map(|i| total(&g, i)).sum::<i64>(), 105);
}

#[test]
fn nested_overlap_returns_two_pieces() {
    let g = allocate(&[s(&[(0, 240)], &[10, 80, 200]), s(&[(60, 120)], &[70])]);
    assert_eq!(spans(&g), vec![(0, 0, 90), (1, 90, 120), (0, 120, 240)]);
}

#[test]
fn chained_windows_form_one_group() {
    let g = allocate(&[s(&[(0, 60)], &[]), s(&[(45, 120)], &[]), s(&[(105, 180)], &[])]);
    assert_eq!(g.len(), 1);
    assert_eq!(g[0].members, vec![(0, 0), (1, 0), (2, 0)]);
}

#[test]
fn separate_windows_form_separate_groups() {
    let g = allocate(&[s(&[(0, 60)], &[]), s(&[(120, 180)], &[])]);
    assert_eq!(g.len(), 2);
    assert_eq!((g[0].members.clone(), g[1].members.clone()), (vec![(0, 0)], vec![(1, 0)]));
    // Touching is not overlapping.
    assert_eq!(allocate(&[s(&[(0, 60)], &[]), s(&[(60, 120)], &[])]).len(), 2);
}

#[test]
fn one_session_with_two_windows_keeps_them_apart() {
    let g = allocate(&[s(&[(0, 30), (120, 150)], &[])]);
    assert_eq!(g.len(), 2);
    assert_eq!(g[1].slices, vec![Slice { session: 0, window: 1, start: at(120), end: at(150) }]);
}

#[test]
fn total_equals_union() {
    let cases: Vec<(Vec<AllocInput>, i64)> = vec![
        (vec![s(&[(0, 120)], &[70]), s(&[(60, 180)], &[80])], 180),
        (vec![s(&[(0, 120)], &[70]), s(&[(60, 120)], &[])], 120),
        (vec![s(&[(0, 15)], &[5]), s(&[(0, 60)], &[]), s(&[(0, 60)], &[])], 60),
        (vec![s(&[(0, 240)], &[10, 80, 200]), s(&[(60, 120)], &[70])], 240),
        (vec![s(&[(0, 60)], &[]), s(&[(45, 120)], &[50]), s(&[(105, 180)], &[110]), s(&[(300, 315)], &[])], 195),
    ];
    for (input, union) in cases {
        let g = allocate(&input);
        assert_eq!((0..input.len()).map(|i| total(&g, i)).sum::<i64>(), union);
    }
}

/// Every slice lies inside a window of its own conversation.
fn inside_own_windows(sessions: &[AllocInput], groups: &[Group]) -> bool {
    groups.iter().flat_map(|g| g.slices.iter()).all(|x| sessions[x.session].windows.iter().any(|w| w.start <= x.start && x.end <= w.end))
}

#[test]
fn a_share_is_placed_only_where_its_conversation_ran() {
    // A's first half hour is taken (registered before); B and C ran the whole hour. All spoke.
    let sessions = [s(&[(30, 60)], &[35]), s(&[(0, 60)], &[5]), s(&[(0, 60)], &[10])];
    let g = allocate(&sessions);
    assert!(inside_own_windows(&sessions, &g), "{:?}", spans(&g));
    // Four quarters between three: the earliest conversation gets the odd one, in its own half.
    assert_eq!(spans(&g), vec![(1, 0, 15), (2, 15, 30), (0, 30, 60)]);
}

#[test]
fn a_share_never_exceeds_what_can_be_placed() {
    // A and B ran only the first half hour, C the whole two hours: an even split by count alone
    // would give A and B more than the half hour they can share.
    let sessions = [s(&[(0, 30)], &[5]), s(&[(0, 30)], &[10]), s(&[(0, 120)], &[15])];
    let g = allocate(&sessions);
    assert!(inside_own_windows(&sessions, &g), "{:?}", spans(&g));
    assert_eq!((total(&g, 0), total(&g, 1), total(&g, 2)), (15, 15, 90));
}

#[test]
fn two_windows_of_one_conversation_each_keep_their_share() {
    // A stopped and came back while B ran throughout; only A spoke.
    let sessions = [s(&[(0, 30), (60, 90)], &[5, 65]), s(&[(0, 90)], &[])];
    let g = allocate(&sessions);
    assert!(inside_own_windows(&sessions, &g), "{:?}", spans(&g));
    assert_eq!(spans(&g), vec![(0, 0, 30), (1, 30, 60), (0, 60, 90)]);
}
