use super::*;
use crate::ai_registration::AiRegistrationInput;
use crate::candidates::LogScanner;
use crate::model::NewEntry;
use crate::prepare::{PrepareEnv, Source, daily_windows, day_bounds, parse_ms};
use crate::repo::repo_tests::{db, seed};
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};

const DAY: &str = "2026-11-10";

fn ms(clock: &str) -> i64 {
    parse_ms(&format!("{DAY}T{clock}:00+09:00")).unwrap()
}

fn at(clock: &str) -> DateTime<Utc> {
    DateTime::from_timestamp_millis(ms(clock)).unwrap()
}

/// A conversation with a timestamp at each of `times`; the user spoke at `spoke`.
fn session(source: Source, id: &str, cwd: Option<&str>, times: &[&str], spoke: &[&str], now: &str) -> DailySession {
    let times: Vec<i64> = times.iter().map(|t| ms(t)).collect();
    DailySession {
        id: id.into(),
        file: PathBuf::new(),
        source,
        cwd: cwd.map(String::from),
        messages: vec![],
        windows: daily_windows(&times, day_bounds(DAY).unwrap(), ms(now), 30),
        times,
        user_times: spoke.iter().map(|t| ms(t)).collect(),
        title: Some(format!("{id} の題")),
    }
}

/// A conversation in a folder of its own (`/w/<id>`): neighbours from one folder would merge.
fn claude(id: &str, times: &[&str], spoke: &[&str], now: &str) -> DailySession {
    session(Source::Claude, id, Some(&format!("/w/{id}")), times, spoke, now)
}

/// (session, start, end, saved?) of each candidate.
fn spans(c: &[crate::model::Candidate]) -> Vec<(String, DateTime<Utc>, DateTime<Utc>, bool)> {
    c.iter().map(|c| (c.session_id.clone(), c.start, c.end, c.id.is_some())).collect()
}

fn entry(title: &str, from: &str, to: &str) -> NewEntry {
    NewEntry { title: Some(title.into()), start: at(from), end: at(to), ..Default::default() }
}

#[test]
fn closed_group_is_saved_and_returned() {
    let (_d, mut db) = db();
    let got = sync_day(&mut db, &[claude("a", &["10:00", "10:25", "10:50"], &["10:00"], "12:00")], DAY, ms("12:00"), 30).unwrap();
    assert_eq!(spans(&got), vec![("a".into(), at("10:00"), at("11:00"), true)]);
    assert_eq!(got[0].source, "claude");
    assert_eq!(got[0].folder.as_deref(), Some("/w/a"));
    assert_eq!(got[0].provisional_title.as_deref(), Some("a の題"));
}

#[test]
fn open_group_is_returned_without_an_id() {
    let (_d, mut db) = db();
    let s = [claude("a", &["11:00", "11:25", "11:50"], &["11:00"], "12:00")];
    for _ in 0..2 {
        let got = sync_day(&mut db, &s, DAY, ms("12:00"), 30).unwrap();
        assert_eq!(spans(&got), vec![("a".into(), at("11:00"), at("12:00"), false)]);
    }
    let n: i64 = db.conn().query_row(r#"SELECT count(*) FROM "CandidateWindow""#, [], |r| r.get(0)).unwrap();
    assert_eq!(n, 0);
}

#[test]
fn a_group_waits_for_all_its_windows() {
    let (_d, mut db) = db();
    let s = [claude("a", &["10:00", "10:25", "10:50"], &["10:00"], "12:00"), claude("b", &["10:30", "10:55", "11:20", "11:45"], &["10:30"], "12:00")];
    let got = sync_day(&mut db, &s, DAY, ms("12:00"), 30).unwrap();
    assert!(got.iter().all(|c| c.id.is_none()), "{:?}", spans(&got));
    assert_eq!(got.iter().map(|c| (c.end - c.start).num_minutes()).sum::<i64>(), 120);
}

#[test]
fn second_sync_changes_nothing() {
    let (_d, mut db) = db();
    let s = [claude("a", &["10:00", "10:25", "10:50"], &["10:00", "10:40"], "12:00"), claude("b", &["10:30", "10:55"], &["10:30"], "12:00")];
    let first = sync_day(&mut db, &s, DAY, ms("12:00"), 30).unwrap();
    let second = sync_day(&mut db, &s, DAY, ms("12:05"), 30).unwrap();
    assert_eq!(first, second);
    assert!(first.iter().all(|c| c.id.is_some()));
    // a 10:00-10:30 alone, then 10:30-11:00 shared by the two speakers.
    assert_eq!(spans(&first), vec![("a".into(), at("10:00"), at("10:45"), true), ("b".into(), at("10:45"), at("11:00"), true)]);
}

#[test]
fn registered_entries_are_subtracted() {
    let (_d, mut db) = db();
    db.create_entry(entry("会議", "10:00", "10:30")).unwrap();
    let got = sync_day(&mut db, &[claude("a", &["10:00", "10:25", "10:50"], &["10:00"], "12:00")], DAY, ms("12:00"), 30).unwrap();
    assert_eq!(spans(&got), vec![("a".into(), at("10:30"), at("11:00"), true)]);
}

#[test]
fn registering_one_keeps_the_others() {
    let (_d, mut db) = db();
    let s = [claude("a", &["10:00", "10:25", "10:50"], &["10:00", "10:40"], "12:00"), claude("b", &["10:30", "10:55"], &["10:30"], "12:00")];
    let first = sync_day(&mut db, &s, DAY, ms("12:00"), 30).unwrap();
    db.register_candidate(&[first[0].id.clone().unwrap()], entry("設計", "10:00", "10:45")).unwrap();
    let again = sync_day(&mut db, &s, DAY, ms("12:10"), 30).unwrap();
    assert_eq!(again.iter().map(|c| c.id.clone()).collect::<Vec<_>>(), vec![first[1].id.clone()]);
    assert_eq!(spans(&again), spans(&first[1..]));
}

#[test]
fn discarding_one_does_not_hand_its_time_over() {
    let (_d, mut db) = db();
    let s = [claude("a", &["10:00", "10:25", "10:50"], &["10:00", "10:40"], "12:00"), claude("b", &["10:30", "10:55"], &["10:30"], "12:00")];
    let first = sync_day(&mut db, &s, DAY, ms("12:00"), 30).unwrap();
    db.discard_candidates(&[first[1].id.clone().unwrap()]).unwrap();
    let again = sync_day(&mut db, &s, DAY, ms("12:10"), 30).unwrap();
    assert_eq!(again, vec![first[0].clone()]);
}

#[test]
fn late_log_only_gets_what_is_left() {
    let (_d, mut db) = db();
    let a = claude("a", &["10:00", "10:25", "10:50"], &["10:00"], "13:00");
    sync_day(&mut db, std::slice::from_ref(&a), DAY, ms("13:00"), 30).unwrap();
    let c = claude("c", &["10:00", "10:30", "10:55", "11:20"], &["10:00"], "13:00");
    let got = sync_day(&mut db, &[a, c], DAY, ms("13:00"), 30).unwrap();
    assert_eq!(spans(&got), vec![("a".into(), at("10:00"), at("11:00"), true), ("c".into(), at("11:00"), at("11:30"), true)]);
}

#[test]
fn skill_registrations_are_subtracted() {
    let (_d, mut db) = db();
    let reg = AiRegistrationInput { request_id: "6f1c1f8e-2a6b-4c1d-9d3e-1a2b3c4d5e6f".into(), source: "claude".into(), session_id: "a".into(), allow_overlap: false };
    let (made, ..) = db.record_ai_entry("claude", entry("設計", "10:00", "10:30"), reg).unwrap();
    // Even with the entry moved away, what the skill registered for this conversation stays covered.
    db.delete_entry(&made.id).unwrap();
    let got = sync_day(&mut db, &[claude("a", &["10:00", "10:25", "10:50"], &["10:00"], "12:00")], DAY, ms("12:00"), 30).unwrap();
    assert_eq!(spans(&got), vec![("a".into(), at("10:30"), at("11:00"), true)]);
}

#[test]
fn skill_registrations_are_subtracted_from_saved_candidates_too() {
    let (_d, mut db) = db();
    let s = [claude("a", &LONG, &["10:00"], "13:00")];
    let whole = sync_day(&mut db, &s, DAY, ms("13:00"), 30).unwrap();
    assert_eq!(spans(&whole), vec![("a".into(), at("10:00"), at("11:45"), true)]);
    // The skill registers the middle of the conversation after its candidate was saved, and
    // the entry is deleted before the candidates are read again.
    let reg = AiRegistrationInput { request_id: "6f1c1f8e-2a6b-4c1d-9d3e-1a2b3c4d5e6f".into(), source: "claude".into(), session_id: "a".into(), allow_overlap: false };
    let (made, ..) = db.record_ai_entry("claude", entry("設計", "10:30", "11:00"), reg).unwrap();
    db.delete_entry(&made.id).unwrap();
    // What was registered is not offered again; the time on both sides still is.
    let left = sync_day(&mut db, &s, DAY, ms("13:05"), 30).unwrap();
    assert_eq!(spans(&left), vec![("a".into(), at("10:00"), at("10:30"), true), ("a".into(), at("11:00"), at("11:45"), true)]);
    assert_ne!(left[0].id, left[1].id);
    // Another conversation's registration takes nothing away from this one.
    let other = AiRegistrationInput { request_id: "6f1c1f8e-2a6b-4c1d-9d3e-1a2b3c4d5e70".into(), source: "claude".into(), session_id: "b".into(), allow_overlap: false };
    let (made, ..) = db.record_ai_entry("claude", entry("別件", "11:00", "11:30"), other).unwrap();
    db.delete_entry(&made.id).unwrap();
    let same = sync_day(&mut db, &s, DAY, ms("13:10"), 30).unwrap();
    assert_eq!(spans(&same), spans(&left));
}

#[test]
fn folder_mapping_is_filled_in() {
    let (_d, mut db) = db();
    let (p, ..) = seed(&mut db);
    db.set_folder_project("/w/app", &p).unwrap();
    let closed = session(Source::Claude, "a", Some("/w/app/.claude/worktrees/fix-1a2b"), &["10:00", "10:25", "10:50"], &[], "12:00");
    let open = session(Source::Codex, "b", Some("/w/app/"), &["11:40", "11:55"], &[], "12:00");
    let got = sync_day(&mut db, &[closed, open], DAY, ms("12:00"), 30).unwrap();
    assert_eq!(got.len(), 2);
    assert!(got.iter().all(|c| c.project_id == Some(p.clone()) && c.folder.as_deref() == Some("/w/app")), "{got:?}");
    assert_eq!((got[1].source.as_str(), got[1].id.is_none()), ("codex", true));
}

#[test]
fn session_without_cwd_does_not_break() {
    let (_d, mut db) = db();
    let got = sync_day(&mut db, &[session(Source::Codex, "a", None, &["10:00", "10:25", "10:50"], &[], "12:00")], DAY, ms("12:00"), 30).unwrap();
    assert_eq!((got.len(), got[0].folder.clone(), got[0].project_id.clone()), (1, None, None));
}

#[test]
fn a_silent_window_in_a_closed_group_is_saved_without_slices() {
    let (_d, mut db) = db();
    let s = [claude("a", &["10:00", "10:25", "10:50"], &["10:00"], "12:00"), claude("b", &["10:00", "10:25", "10:50"], &[], "12:00")];
    let first = sync_day(&mut db, &s, DAY, ms("12:00"), 30).unwrap();
    assert_eq!(spans(&first), vec![("a".into(), at("10:00"), at("11:00"), true)]);
    // b got nothing, but is remembered: registering a does not make b appear.
    db.register_candidate(&[first[0].id.clone().unwrap()], entry("設計", "10:00", "10:30")).unwrap();
    assert!(sync_day(&mut db, &s, DAY, ms("12:10"), 30).unwrap().is_empty());
}

// --- reading the logs ---

fn write(path: &Path, rows: &[Value]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, rows.iter().map(|r| r.to_string()).collect::<Vec<_>>().join("\n")).unwrap();
}

fn env(root: &Path, now: &str) -> PrepareEnv {
    PrepareEnv { now: parse_ms(now).unwrap(), codex_root: root.join("codex"), codex_archived_root: None, claude_root: root.join("claude"), cwd: root.to_path_buf(), codex_thread_id: None }
}

fn claude_rows(id: &str, stamps: &[&str]) -> Vec<Value> {
    stamps.iter().map(|t| json!({"sessionId": id, "cwd": "/w/app", "timestamp": t, "type": "user", "message": {"content": "直して"}})).collect()
}

#[test]
fn scanner_reads_each_day_and_skips_unchanged_files() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    write(&root.join("codex/c1.jsonl"), &[
        json!({"type": "session_meta", "payload": {"id": "c1", "cwd": "/w/api", "thread_source": "user", "source": "vscode"}}),
        json!({"timestamp": "2026-11-10T09:00:00+09:00", "type": "event_msg", "payload": {"type": "user_message", "message": "直して"}}),
        json!({"timestamp": "2026-11-11T09:00:00+09:00", "type": "event_msg", "payload": {"type": "agent_message", "message": "はい"}}),
    ]);
    write(&root.join("codex/auto.jsonl"), &[
        json!({"type": "session_meta", "payload": {"id": "auto", "thread_source": "automation", "source": "vscode"}}),
        json!({"timestamp": "2026-11-10T18:15:00+09:00"}),
    ]);
    write(&root.join("codex/guard.jsonl"), &[
        json!({"type": "session_meta", "payload": {"id": "guard", "source": {"subagent": {"other": "guardian"}}}}),
        json!({"timestamp": "2026-11-10T18:20:00+09:00"}),
    ]);
    // One conversation in two files (resumed): counted once, with the times of both.
    write(&root.join("claude/-w-app/s1.jsonl"), &claude_rows("s1", &["2026-11-10T10:00:00+09:00"]));
    write(&root.join("claude/-w-app/s1-resumed.jsonl"), &claude_rows("s1", &["2026-11-10T10:00:00+09:00", "2026-11-10T10:20:00+09:00"]));
    write(&root.join("claude/-w-app/subagents/agent.jsonl"), &claude_rows("agent", &["2026-11-10T10:05:00+09:00"]));
    let env = env(root, "2026-11-12T00:00:00+09:00");
    let days = ["2026-11-10".to_string(), "2026-11-11".to_string()];
    let mut scanner = LogScanner::default();
    let got = scanner.scan(&env, &days, 30);
    let ids = |day: &str| got[day].iter().map(|s| s.id.clone()).collect::<Vec<_>>();
    assert_eq!(ids("2026-11-10"), vec!["c1", "s1"]);
    assert_eq!(ids("2026-11-11"), vec!["c1"]);
    let s1 = &got["2026-11-10"][1];
    assert_eq!(s1.times, vec![ms("10:00"), ms("10:20")]);
    assert_eq!(s1.user_times, vec![ms("10:00"), ms("10:20")]);
    assert_eq!((s1.windows[0].start, s1.windows[0].end), (ms("10:00"), ms("10:30")));
    assert_eq!(got["2026-11-10"][0].cwd.as_deref(), Some("/w/api"));
    assert_eq!(got["2026-11-10"][0].user_times, vec![ms("09:00")]);

    // A file that went away is forgotten; an unchanged one is answered from memory even if
    // its content would now read differently (same size and modified time).
    fs::remove_file(root.join("claude/-w-app/s1.jsonl")).unwrap();
    fs::remove_file(root.join("claude/-w-app/s1-resumed.jsonl")).unwrap();
    let again = scanner.scan(&env, &days, 30);
    assert_eq!(again["2026-11-10"].iter().map(|s| s.id.clone()).collect::<Vec<_>>(), vec!["c1"]);
}

#[test]
fn scanner_does_not_open_files_older_than_the_earliest_day() {
    let tmp = tempfile::tempdir().unwrap();
    write(&tmp.path().join("claude/-w-app/s1.jsonl"), &claude_rows("s1", &["2099-01-01T10:00:00+09:00"]));
    // The file was written today, long before 2099.
    let got = LogScanner::default().scan(&env(tmp.path(), "2099-01-02T00:00:00+09:00"), &["2099-01-01".to_string()], 30);
    assert!(got["2099-01-01"].is_empty());
}

#[test]
fn window_crossing_midnight_is_cut_per_day() {
    let tmp = tempfile::tempdir().unwrap();
    write(&tmp.path().join("claude/-w-app/s1.jsonl"), &claude_rows("s1", &["2026-11-10T23:35:00+09:00", "2026-11-10T23:55:00+09:00", "2026-11-11T00:20:00+09:00"]));
    let env = env(tmp.path(), "2026-11-11T12:00:00+09:00");
    let days = ["2026-11-10".to_string(), "2026-11-11".to_string()];
    let got = LogScanner::default().scan(&env, &days, 30);
    let (_d, mut db) = db();
    let first = sync_day(&mut db, &got["2026-11-10"], "2026-11-10", env.now, 30).unwrap();
    let second = sync_day(&mut db, &got["2026-11-11"], "2026-11-11", env.now, 30).unwrap();
    let t = |s: &str| DateTime::from_timestamp_millis(parse_ms(s).unwrap()).unwrap();
    assert_eq!(spans(&first), vec![("s1".into(), t("2026-11-10T23:30:00+09:00"), t("2026-11-11T00:00:00+09:00"), true)]);
    // Each day is read on its own (as `prepare` does), so the second day starts at its first timestamp.
    assert_eq!(spans(&second), vec![("s1".into(), t("2026-11-11T00:15:00+09:00"), t("2026-11-11T00:30:00+09:00"), true)]);
}

// --- the computer's own midnight (its clock is not JST) ---

#[test]
fn a_candidate_ends_at_the_computers_midnight() {
    let (_d, mut db) = db();
    // The computer's day changes at 10:30 JST here: a candidate is shown and registered within one of its days.
    let cuts = [ms("10:30")];
    let s = [claude("a", &["10:00", "10:25", "10:50"], &["10:00"], "12:00")];
    let got = sync_day_cut(&mut db, &s, DAY, ms("12:00"), 30, &cuts).unwrap();
    assert_eq!(spans(&got), vec![("a".into(), at("10:00"), at("10:30"), true), ("a".into(), at("10:30"), at("11:00"), true)]);
    assert_ne!(got[0].id, got[1].id);
    // Registering the evening's part leaves the next morning's.
    db.register_candidate(&[got[0].id.clone().unwrap()], entry("設計", "10:00", "10:30")).unwrap();
    let left = sync_day_cut(&mut db, &s, DAY, ms("12:05"), 30, &cuts).unwrap();
    assert_eq!(spans(&left), vec![("a".into(), at("10:30"), at("11:00"), true)]);
}

#[test]
fn a_running_candidate_ends_at_the_computers_midnight_too() {
    let (_d, mut db) = db();
    let s = [claude("a", &["10:00", "10:25", "10:50"], &["10:00"], "11:00")];
    let got = sync_day_cut(&mut db, &s, DAY, ms("11:00"), 30, &[ms("10:30")]).unwrap();
    assert_eq!(spans(&got), vec![("a".into(), at("10:00"), at("10:30"), false), ("a".into(), at("10:30"), at("11:00"), false)]);
}

// --- an entry in the middle of a conversation ---

const LONG: [&str; 5] = ["10:00", "10:25", "10:50", "11:15", "11:40"];

#[test]
fn an_entry_in_the_middle_keeps_both_sides() {
    let (_d, mut db) = db();
    db.create_entry(entry("会議", "10:30", "11:00")).unwrap();
    let s = [claude("a", &LONG, &["10:00"], "13:00")];
    let want = vec![("a".to_string(), at("10:00"), at("10:30"), true), ("a".to_string(), at("11:00"), at("11:45"), true)];
    assert_eq!(spans(&sync_day(&mut db, &s, DAY, ms("13:00"), 30).unwrap()), want);
    assert_eq!(spans(&sync_day(&mut db, &s, DAY, ms("13:05"), 30).unwrap()), want, "and it stays so");
}

#[test]
fn a_window_cut_by_an_entry_is_saved_only_when_both_sides_have_closed() {
    let (_d, mut db) = db();
    db.create_entry(entry("会議", "10:30", "11:00")).unwrap();
    // b runs beside a's second half and is still going at 12:00.
    let a = claude("a", &LONG, &["10:00", "11:15"], "12:00");
    let b = claude("b", &["11:20", "11:45"], &["11:20"], "12:00");
    let early = sync_day(&mut db, &[a, b], DAY, ms("12:00"), 30).unwrap();
    assert!(early.iter().all(|c| c.id.is_none()), "{:?}", spans(&early));
    assert_eq!(early.iter().map(|c| (c.end - c.start).num_minutes()).sum::<i64>(), 30 + 60);
    // An hour later both have ended: everything is saved, a's two sides included.
    let b = claude("b", &["11:20", "11:45"], &["11:20"], "13:00");
    let a = claude("a", &LONG, &["10:00", "11:15"], "13:00");
    let late = sync_day(&mut db, &[a, b], DAY, ms("13:00"), 30).unwrap();
    assert!(late.iter().all(|c| c.id.is_some()), "{:?}", spans(&late));
    assert_eq!(late.iter().filter(|c| c.session_id == "a").map(|c| (c.end - c.start).num_minutes()).sum::<i64>(), 30 + 30);
    // b ended at 11:45 (while it ran, its window reached to "now"): 10:00–10:30 and 11:00–11:45.
    assert_eq!(late.iter().map(|c| (c.end - c.start).num_minutes()).sum::<i64>(), 30 + 45);
}

#[test]
fn an_entry_put_on_a_saved_candidate_leaves_both_parts_to_register() {
    let (_d, mut db) = db();
    let s = [claude("a", &LONG, &["10:00"], "13:00")];
    let whole = sync_day(&mut db, &s, DAY, ms("13:00"), 30).unwrap();
    assert_eq!(spans(&whole), vec![("a".into(), at("10:00"), at("11:45"), true)]);
    let meeting = db.create_entry(entry("会議", "10:30", "11:00")).unwrap();
    let parts = sync_day(&mut db, &s, DAY, ms("13:05"), 30).unwrap();
    assert_eq!(spans(&parts), vec![("a".into(), at("10:00"), at("10:30"), true), ("a".into(), at("11:00"), at("11:45"), true)]);
    assert_ne!(parts[0].id, parts[1].id);
    // Registering the first part leaves the second.
    db.register_candidate(&[parts[0].id.clone().unwrap()], entry("設計", "10:00", "10:30")).unwrap();
    let left = sync_day(&mut db, &s, DAY, ms("13:10"), 30).unwrap();
    assert_eq!(spans(&left), vec![("a".into(), at("11:00"), at("11:45"), true)]);
    // And nothing was lost: with the meeting gone, its half hour is a candidate again.
    db.delete_entry(&meeting.id).unwrap();
    let back = sync_day(&mut db, &s, DAY, ms("13:15"), 30).unwrap();
    // (Shown as one block with the part after it: neighbours from one folder.)
    assert_eq!(spans(&back), vec![("a".into(), at("10:30"), at("11:45"), true)]);
    assert_eq!(back[0].more_ids.len(), 1);
}

// --- one piece of work spread over several conversations ---

fn in_folder(id: &str, folder: &str, times: &[&str], spoke: &[&str], now: &str) -> DailySession {
    session(Source::Claude, id, Some(folder), times, spoke, now)
}

#[test]
fn conversations_in_one_folder_show_as_one_candidate() {
    let (_d, mut db) = db();
    // Two conversations in the same repository (one in a worktree), one after the other.
    let s = [in_folder("a", "/w/app", &["10:00", "10:25"], &["10:00"], "13:00"), in_folder("b", "/w/app/.claude/worktrees/fix-1", &["10:30", "10:55"], &["10:30"], "13:00")];
    let got = sync_day(&mut db, &s, DAY, ms("13:00"), 30).unwrap();
    assert_eq!(spans(&got), vec![("a".into(), at("10:00"), at("11:00"), true)]);
    assert_eq!(got[0].more_ids.len(), 1);
    assert_eq!(got[0].provisional_title.as_deref(), Some("a の題／b の題"));
}

#[test]
fn within_an_overlap_one_folder_keeps_its_time_together() {
    let (_d, mut db) = db();
    // x1 and x2 are the same repository; y started between them. All three spoke while they ran together.
    let s = [
        in_folder("x1", "/w/x", &["10:00", "10:20", "10:40"], &["10:05"], "13:00"),
        in_folder("y", "/w/y", &["10:01", "10:20", "10:40"], &["10:06"], "13:00"),
        in_folder("x2", "/w/x", &["10:02", "10:20", "10:40"], &["10:07"], "13:00"),
    ];
    let got = sync_day(&mut db, &s, DAY, ms("13:00"), 30).unwrap();
    // 45 minutes, 15 each: x's two conversations side by side (one candidate of 30), then y.
    assert_eq!(spans(&got), vec![("x1".into(), at("10:00"), at("10:30"), true), ("y".into(), at("10:30"), at("10:45"), true)]);
}

#[test]
fn open_and_saved_neighbours_are_not_merged() {
    let (_d, mut db) = db();
    let s = [in_folder("a", "/w/app", &["10:00", "10:25"], &["10:00"], "11:40"), in_folder("b", "/w/app", &["10:30", "10:55", "11:20"], &["10:30"], "11:40")];
    let got = sync_day(&mut db, &s, DAY, ms("11:40"), 30).unwrap();
    assert_eq!(spans(&got), vec![("a".into(), at("10:00"), at("10:30"), true), ("b".into(), at("10:30"), at("11:45"), false)]);
}

#[test]
fn scanner_lists_every_conversation_folder_once() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    write(&root.join("codex/2026/10/c1.jsonl"), &[json!({"type": "session_meta", "payload": {"id": "c1", "cwd": "/w/api"}}), json!({"timestamp": "2026-10-01T09:00:00+09:00"})]);
    // An old log, far outside any day being shown: it still tells its folder.
    write(&root.join("claude/-w-app/s1.jsonl"), &[json!({"type": "summary"}), json!({"sessionId": "s1", "cwd": "/w/app", "timestamp": "2026-09-01T10:00:00+09:00", "type": "user", "message": {"content": "直して"}})]);
    write(&root.join("claude/-w-app/nocwd.jsonl"), &[json!({"sessionId": "s2", "timestamp": "2026-09-01T10:00:00+09:00"})]);
    write(&root.join("claude/-w-app/subagents/agent.jsonl"), &claude_rows("agent", &["2026-09-01T10:05:00+09:00"]));
    let env = env(root, "2026-11-12T00:00:00+09:00");
    let mut scanner = LogScanner::default();
    let mut got = scanner.session_folders(&env).expect("the first time");
    got.sort();
    assert_eq!(got, vec![("claude".to_string(), "s1".to_string(), "/w/app".to_string()), ("codex".to_string(), "c1".to_string(), "/w/api".to_string())]);
    assert!(scanner.session_folders(&env).is_none(), "asked once per run of the app");
}

// --- registering while the conversation is still going ---

#[test]
fn a_running_conversation_can_be_registered_up_to_now() {
    let (_d, mut db) = db();
    let (p, ..) = seed(&mut db);
    let s = [in_folder("a", "/w/app/.claude/worktrees/x-1", &["10:00", "10:25", "10:50"], &["10:00"], "11:00")];
    let open = sync_day(&mut db, &s, DAY, ms("11:00"), 30).unwrap();
    assert_eq!(spans(&open), vec![("a".into(), at("10:00"), at("11:00"), false)]);
    let body = NewEntry { project_id: Some(p.clone()), ..entry("設計", "10:00", "10:45") };
    let made = db.register_open_candidate("claude", "a", &[], open[0].folder.as_deref(), body).unwrap();
    assert_eq!((made.start, made.end), (at("10:00"), at("10:45")));
    assert_eq!(db.folder_project("/w/app").unwrap(), Some(p));
    // It goes on: what was registered is not offered again, the rest still is.
    let later = [in_folder("a", "/w/app/.claude/worktrees/x-1", &["10:00", "10:25", "10:50", "11:15"], &["10:00"], "11:20")];
    let rest = sync_day(&mut db, &later, DAY, ms("11:20"), 30).unwrap();
    assert_eq!(spans(&rest), vec![("a".into(), at("10:45"), at("11:30"), false)]);
    // And once it has ended, the rest is saved like any other.
    let done = sync_day(&mut db, &later, DAY, ms("13:00"), 30).unwrap();
    assert_eq!(spans(&done), vec![("a".into(), at("10:45"), at("11:30"), true)]);
}

#[test]
fn registering_merged_running_conversations_records_every_one_of_them() {
    let (_d, mut db) = db();
    // Two conversations in one folder, one after the other, both still going: one candidate.
    let s = [in_folder("a", "/w/app", &["10:00", "10:25"], &["10:00"], "10:50"), in_folder("b", "/w/app", &["10:30", "10:45"], &["10:30"], "10:50")];
    let open = sync_day(&mut db, &s, DAY, ms("10:50"), 30).unwrap();
    assert_eq!(spans(&open).iter().map(|x| (x.0.as_str(), x.3)).collect::<Vec<_>>(), vec![("a", false)]);
    assert_eq!(open[0].more_sessions, vec![("claude".to_string(), "b".to_string())]);
    let body = NewEntry { title: Some("設計".into()), start: open[0].start, end: open[0].end, ..Default::default() };
    let made = db.register_open_candidate("claude", "a", &open[0].more_sessions, open[0].folder.as_deref(), body).unwrap();
    // With the entry gone before the conversations end, neither one's time is offered again.
    db.delete_entry(&made.id).unwrap();
    assert!(sync_day(&mut db, &s, DAY, ms("10:55"), 30).unwrap().is_empty());
    assert!(sync_day(&mut db, &s, DAY, ms("13:00"), 30).unwrap().is_empty());
}

#[test]
fn registering_a_running_conversation_over_an_entry_is_refused() {
    let (_d, mut db) = db();
    db.create_entry(entry("会議", "10:30", "11:00")).unwrap();
    let err = db.register_open_candidate("claude", "a", &[], None, entry("設計", "10:00", "10:45")).unwrap_err();
    assert_eq!(err.code(), "overlap_requires_confirmation");
    assert!(db.ai_coverage("claude", "a").unwrap().is_empty());
}

#[test]
fn sync_day_attaches_names() {
    let (_d, mut db) = db();
    let s = [claude("a", &["10:00", "10:25", "10:50"], &["10:00"], "12:00")];
    let first = sync_day(&mut db, &s, DAY, ms("12:00"), 30).unwrap();
    assert!(first[0].name.is_none());
    let key = crate::repo::candidates::name_key(&first[0]).unwrap();
    db.save_candidate_name(&key, &crate::candidates::Name { title: "設計".into(), memo: None, project_id: None, flagged: false }).unwrap();
    let again = sync_day(&mut db, &s, DAY, ms("12:05"), 30).unwrap();
    assert_eq!(again[0].name.as_ref().map(|n| n.title.as_str()), Some("設計"));
}
