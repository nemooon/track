use super::*;
use crate::candidates::LogScanner;
use crate::prepare::{PrepareEnv, parse_ms};
use crate::repo::repo_tests::db;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use std::fs;
use std::path::Path;

fn write(path: &Path, rows: &[Value]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, rows.iter().map(|r| r.to_string()).collect::<Vec<_>>().join("\n")).unwrap();
}

fn at(clock: &str) -> DateTime<Utc> {
    DateTime::from_timestamp_millis(parse_ms(&format!("2026-11-10T{clock}:00+09:00")).unwrap()).unwrap()
}

fn stamp(clock: &str) -> String {
    format!("2026-11-10T{clock}:00+09:00")
}

fn window(source: &str, session: &str, from: &str, to: &str) -> NamingWindow {
    NamingWindow { source: source.into(), session_id: session.into(), start: at(from), end: at(to) }
}

fn said(clock: &str, text: &str) -> Value {
    json!({"sessionId": "s1", "timestamp": stamp(clock), "type": "user", "message": {"content": text}})
}

fn replied(clock: &str, text: &str) -> Value {
    json!({"sessionId": "s1", "timestamp": stamp(clock), "type": "assistant", "message": {"content": [{"type": "text", "text": text}]}})
}

fn one_file(dir: &Path, name: &str, rows: &[Value]) -> Vec<PathBuf> {
    let p = dir.join(name);
    write(&p, rows);
    vec![p]
}

#[test]
fn picks_evenly_across_the_window() {
    let tmp = tempfile::tempdir().unwrap();
    let rows: Vec<Value> = (0..30).map(|i| said(&format!("10:{i:02}"), &format!("m{i}"))).collect();
    let files = one_file(tmp.path(), "a.jsonl", &rows);
    let got = excerpt(&[(window("claude", "s1", "10:00", "11:00"), files)], 10, 450);
    let want: Vec<String> = [0, 3, 6, 10, 13, 16, 19, 23, 26, 29].iter().map(|i| format!("自分: m{i}")).collect();
    assert_eq!(got, want);
}

#[test]
fn keeps_only_what_was_said_in_the_window() {
    let tmp = tempfile::tempdir().unwrap();
    let rows = vec![
        said("09:59", "前"),
        said("10:00", "始め"),
        json!({"sessionId": "s1", "timestamp": stamp("10:10"), "type": "user", "message": {"content": [{"type": "tool_result", "content": "出力"}]}}),
        said("10:20", "<system-reminder>差し込み</system-reminder>"),
        said("10:30", "   "),
        said("11:00", "終わり"),
        said("11:30", "後"),
    ];
    let files = one_file(tmp.path(), "a.jsonl", &rows);
    let got = excerpt(&[(window("claude", "s1", "10:00", "11:00"), files)], 10, 450);
    assert_eq!(got, vec!["自分: 始め".to_string()]);
}

#[test]
fn labels_who_spoke_and_cuts_long_ones() {
    let tmp = tempfile::tempdir().unwrap();
    let long = "あ".repeat(500);
    let rows = vec![said("10:00", "直して"), replied("10:01", "はい"), said("10:02", &long), said("10:03", "a   b\n c")];
    let files = one_file(tmp.path(), "a.jsonl", &rows);
    let got = excerpt(&[(window("claude", "s1", "10:00", "11:00"), files)], 10, 450);
    assert_eq!(got[0], "自分: 直して");
    assert_eq!(got[1], "AI: はい");
    assert_eq!(got[2], format!("自分: {}", "あ".repeat(450)));
    assert_eq!(got[3], "自分: a b c");
}

#[test]
fn reads_codex_and_claude() {
    let tmp = tempfile::tempdir().unwrap();
    let codex = one_file(
        tmp.path(),
        "c.jsonl",
        &[
            json!({"type": "session_meta", "payload": {"id": "c1"}}),
            json!({"timestamp": stamp("10:00"), "type": "event_msg", "payload": {"type": "user_message", "message": "コーデックスへ"}}),
            json!({"timestamp": stamp("10:01"), "type": "event_msg", "payload": {"type": "agent_message", "message": "了解"}}),
            json!({"timestamp": stamp("10:02"), "type": "event_msg", "payload": {"type": "tool_call", "message": "無視"}}),
        ],
    );
    assert_eq!(excerpt(&[(window("codex", "c1", "10:00", "11:00"), codex)], 10, 450), vec!["自分: コーデックスへ".to_string(), "AI: 了解".to_string()]);
    let claude = one_file(tmp.path(), "k.jsonl", &[said("10:00", "クロードへ"), replied("10:01", "はい")]);
    assert_eq!(excerpt(&[(window("claude", "s1", "10:00", "11:00"), claude)], 10, 450), vec!["自分: クロードへ".to_string(), "AI: はい".to_string()]);
}

#[test]
fn several_windows_are_read_as_one_story() {
    let tmp = tempfile::tempdir().unwrap();
    let a = one_file(tmp.path(), "a.jsonl", &[said("10:00", "a1"), said("10:20", "a2")]);
    let b = one_file(tmp.path(), "b.jsonl", &[said("10:10", "b1"), said("10:30", "b2")]);
    let got = excerpt(&[(window("claude", "s1", "10:00", "10:45"), a), (window("claude", "s2", "10:00", "10:45"), b)], 10, 450);
    assert_eq!(got, vec!["自分: a1", "自分: b1", "自分: a2", "自分: b2"]);
    // Picked evenly from the merged story, not per window.
    let a = one_file(tmp.path(), "a.jsonl", &[said("10:00", "a1"), said("10:20", "a2")]);
    let b = one_file(tmp.path(), "b.jsonl", &[said("10:10", "b1"), said("10:30", "b2")]);
    let got = excerpt(&[(window("claude", "s1", "10:00", "10:45"), a), (window("claude", "s2", "10:00", "10:45"), b)], 2, 450);
    assert_eq!(got, vec!["自分: a1", "自分: b2"]);
}

#[test]
fn the_same_message_in_two_files_counts_once() {
    let tmp = tempfile::tempdir().unwrap();
    let mut files = one_file(tmp.path(), "a.jsonl", &[said("10:00", "同じ"), said("10:05", "ここだけ")]);
    files.extend(one_file(tmp.path(), "b.jsonl", &[said("10:00", "同じ"), said("10:10", "別")]));
    let got = excerpt(&[(window("claude", "s1", "10:00", "11:00"), files)], 10, 450);
    assert_eq!(got, vec!["自分: 同じ", "自分: ここだけ", "自分: 別"]);
}

#[test]
fn candidate_windows_lists_each_window_once() {
    use crate::repo::candidates::NewCandidateWindow;
    use crate::repo::repo_tests::local;
    let (_d, mut db) = db();
    let w = |s: &str, from: (u32, u32), to: (u32, u32), slices: Vec<((u32, u32), (u32, u32))>| NewCandidateWindow {
        source: "claude".into(),
        session_id: s.into(),
        window_start: local(10, from.0, from.1),
        window_end: local(10, to.0, to.1),
        folder: None,
        provisional_title: None,
        slices: slices.into_iter().map(|(a, b)| (local(10, a.0, a.1), local(10, b.0, b.1))).collect(),
    };
    db.save_group(&[w("late", (14, 0), (15, 0), vec![((14, 0), (15, 0))]), w("early", (10, 0), (12, 0), vec![((10, 0), (11, 0)), ((11, 0), (12, 0))])]).unwrap();
    let ids: Vec<String> = db.conn().prepare(r#"SELECT id FROM "CandidateSlice" ORDER BY start"#).unwrap().query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
    assert_eq!(ids.len(), 3);
    let got = db.candidate_windows(&[ids[2].clone(), ids[0].clone(), ids[1].clone(), "nope".into()]).unwrap();
    assert_eq!(got.len(), 2);
    assert_eq!((got[0].session_id.as_str(), got[0].start, got[0].end), ("early", local(10, 10, 0), local(10, 12, 0)));
    assert_eq!((got[1].session_id.as_str(), got[1].source.as_str()), ("late", "claude"));
}

#[test]
fn scanner_remembers_the_files_of_a_conversation() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path();
    let rows = |t: &str| vec![json!({"sessionId": "s1", "cwd": "/w/app", "timestamp": t, "type": "user", "message": {"content": "直して"}})];
    write(&root.join("claude/-w-app/s1.jsonl"), &rows("2026-11-10T10:00:00+09:00"));
    write(&root.join("claude/-w-app/s1-resumed.jsonl"), &rows("2026-11-10T10:30:00+09:00"));
    write(&root.join("claude/-w-app/other.jsonl"), &[json!({"sessionId": "s2", "cwd": "/w/app", "timestamp": "2026-11-10T10:00:00+09:00", "type": "user", "message": {"content": "x"}})]);
    let env = PrepareEnv { now: parse_ms("2026-11-10T12:00:00+09:00").unwrap(), codex_root: root.join("codex"), codex_archived_root: None, claude_root: root.join("claude"), cwd: root.to_path_buf(), codex_thread_id: None };
    let mut scanner = LogScanner::default();
    scanner.scan(&env, &["2026-11-10".to_string()], 30);
    assert_eq!(scanner.files_of(Source::Claude, "s1"), vec![root.join("claude/-w-app/s1-resumed.jsonl"), root.join("claude/-w-app/s1.jsonl")]);
    assert!(scanner.files_of(Source::Claude, "nope").is_empty());
    assert!(scanner.files_of(Source::Codex, "s1").is_empty());
}

/// Codex writes one message in two shapes a few milliseconds apart: it is read once.
#[test]
fn a_codex_message_written_in_both_shapes_counts_once() {
    let tmp = tempfile::tempdir().unwrap();
    let ms = |clock: &str, ms: u32| format!("2026-11-10T{clock}:00.{ms:03}+09:00");
    let item = |at: String, role: &str, kind: &str, text: &str| json!({"timestamp": at, "type": "response_item", "payload": {"type": "message", "role": role, "content": [{"type": kind, "text": text}]}});
    let both = one_file(
        tmp.path(),
        "both.jsonl",
        &[
            json!({"type": "session_meta", "payload": {"id": "c1"}}),
            item(ms("10:00", 0), "user", "input_text", "直して"),
            json!({"timestamp": ms("10:00", 4), "type": "event_msg", "payload": {"type": "user_message", "message": "直して"}}),
            json!({"timestamp": ms("10:01", 0), "type": "event_msg", "payload": {"type": "agent_message", "message": "直しました"}}),
            item(ms("10:01", 7), "assistant", "output_text", "直しました"),
        ],
    );
    assert_eq!(excerpt(&[(window("codex", "c1", "10:00", "11:00"), both)], 10, 450), vec!["自分: 直して".to_string(), "AI: 直しました".to_string()]);
    // A log with only the `response_item` shape is still read.
    let items = one_file(tmp.path(), "items.jsonl", &[item(ms("10:00", 0), "user", "input_text", "直して"), item(ms("10:01", 0), "assistant", "output_text", "直しました")]);
    assert_eq!(excerpt(&[(window("codex", "c2", "10:00", "11:00"), items)], 10, 450), vec!["自分: 直して".to_string(), "AI: 直しました".to_string()]);
}

/// A log may carry both shapes for some messages and only `response_item` for others (resumed
/// with another version): only the real repeats are left out.
#[test]
fn a_codex_message_in_one_shape_only_is_kept_beside_doubled_ones() {
    let tmp = tempfile::tempdir().unwrap();
    let item = |clock: &str, role: &str, kind: &str, text: &str| json!({"timestamp": stamp(clock), "type": "response_item", "payload": {"type": "message", "role": role, "content": [{"type": kind, "text": text}]}});
    let event = |clock: &str, kind: &str, text: &str| json!({"timestamp": stamp(clock), "type": "event_msg", "payload": {"type": kind, "message": text}});
    let files = one_file(
        tmp.path(),
        "mixed.jsonl",
        &[
            // Written by the older version: `response_item` only.
            item("10:00", "user", "input_text", "直して"),
            item("10:01", "assistant", "output_text", "直しました"),
            // Resumed later (outside the window asked for): both shapes.
            item("12:00", "user", "input_text", "直して"),
            event("12:00", "user_message", "直して"),
            event("12:01", "agent_message", "直しました"),
            item("12:01", "assistant", "output_text", "直しました"),
        ],
    );
    let early = excerpt(&[(window("codex", "c1", "10:00", "11:00"), files.clone())], 10, 450);
    assert_eq!(early, vec!["自分: 直して".to_string(), "AI: 直しました".to_string()], "the same words said two hours later do not hide these");
    let late = excerpt(&[(window("codex", "c1", "12:00", "13:00"), files)], 10, 450);
    assert_eq!(late, vec!["自分: 直して".to_string(), "AI: 直しました".to_string()]);
}
