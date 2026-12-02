use crate::app::StateEvent;
use crate::candidates::scan_days;
use crate::testing::{open_app_db, wait_io};
use chrono::NaiveDate;
use gpui::{TestAppContext, VisualTestContext};
use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;
use track_core::prepare::PrepareEnv;

fn d(m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, m, day).unwrap()
}

#[test]
fn scan_days_are_the_visible_days_plus_today_and_three_before() {
    assert_eq!(scan_days(None, d(12, 2)), vec![d(11, 29), d(11, 30), d(12, 1), d(12, 2)]);
    assert_eq!(scan_days(Some((d(12, 1), d(12, 3))), d(12, 2)), vec![d(11, 29), d(11, 30), d(12, 1), d(12, 2)]);
    assert_eq!(scan_days(Some((d(11, 16), d(11, 18))), d(12, 2)), vec![d(11, 16), d(11, 17), d(11, 29), d(11, 30), d(12, 1), d(12, 2)]);
}

/// A Claude Code log with one closed conversation on 2026-11-10, 10:00–10:30 JST.
fn write_log(root: &Path) {
    let dir = root.join("claude").join("-w-app");
    std::fs::create_dir_all(&dir).unwrap();
    let rows = ["2026-11-10T10:00:00+09:00", "2026-11-10T10:20:00+09:00"]
        .map(|t| serde_json::json!({"sessionId": "s1", "cwd": "/w/app", "timestamp": t, "type": "user", "message": {"content": "直して"}}).to_string());
    std::fs::write(dir.join("s1.jsonl"), rows.join("\n")).unwrap();
}

fn env(root: &Path) -> PrepareEnv {
    PrepareEnv { now: 0, codex_root: root.join("codex"), codex_archived_root: None, claude_root: root.join("claude"), cwd: root.to_path_buf(), codex_thread_id: None }
}

/// Points the app at the logs under `root`, shows 2026-11-10, and counts the candidate events.
fn watch(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut VisualTestContext, root: &Path, enabled: bool) -> Rc<RefCell<usize>> {
    let events = Rc::new(RefCell::new(0));
    let seen = events.clone();
    let env = env(root);
    cx.update(|_, cx| {
        let state = app.read(cx).state.clone();
        cx.subscribe(&state, move |_, ev: &StateEvent, _| {
            if *ev == StateEvent::CandidatesChanged {
                *seen.borrow_mut() += 1;
            }
        })
        .detach();
        state.update(cx, |s, cx| {
            s.data.as_mut().unwrap().config.candidates_enabled = enabled;
            s.scan_env = Some(env);
            s.candidate_range = Some((d(11, 10), d(11, 11)));
            s.refresh_candidates(cx);
        });
    });
    wait_io(cx);
    events
}

#[gpui::test]
fn candidates_reach_the_state_after_a_refresh(cx: &mut TestAppContext) {
    let logs = tempfile::tempdir().unwrap();
    write_log(logs.path());
    let (app, cx, _f) = open_app_db(cx, |_| {});
    let events = watch(&app, cx, logs.path(), true);
    let got = app.read_with(cx, |a, cx| a.state.read(cx).candidates.clone());
    assert_eq!(got.len(), 1);
    assert_eq!((got[0].session_id.as_str(), got[0].id.is_some(), got[0].folder.as_deref()), ("s1", true, Some("/w/app")));
    assert_eq!((got[0].end - got[0].start).num_minutes(), 30);
    assert_eq!(*events.borrow(), 1);
    // Reading again finds the same candidate: nothing to announce.
    cx.update(|_, cx| app.read(cx).state.clone().update(cx, |s, cx| s.refresh_candidates(cx)));
    wait_io(cx);
    assert_eq!(*events.borrow(), 1);
    assert_eq!(app.read_with(cx, |a, cx| a.state.read(cx).candidates.clone()), got);
}

#[gpui::test]
fn nothing_is_read_while_the_setting_is_off(cx: &mut TestAppContext) {
    let logs = tempfile::tempdir().unwrap();
    write_log(logs.path());
    let (app, cx, _f) = open_app_db(cx, |_| {});
    let events = watch(&app, cx, logs.path(), false);
    assert!(app.read_with(cx, |a, cx| a.state.read(cx).candidates.is_empty()));
    assert_eq!(*events.borrow(), 0);
}

#[gpui::test]
fn switching_the_setting_off_clears_the_candidates(cx: &mut TestAppContext) {
    let logs = tempfile::tempdir().unwrap();
    write_log(logs.path());
    let (app, cx, _f) = open_app_db(cx, |_| {});
    let events = watch(&app, cx, logs.path(), true);
    cx.update(|_, cx| {
        app.read(cx).state.clone().update(cx, |s, cx| {
            s.data.as_mut().unwrap().config.candidates_enabled = false;
            s.refresh_candidates(cx);
        })
    });
    wait_io(cx);
    assert!(app.read_with(cx, |a, cx| a.state.read(cx).candidates.is_empty()));
    assert_eq!(*events.borrow(), 2);
}

#[gpui::test]
fn without_log_folders_the_app_reads_nothing(cx: &mut TestAppContext) {
    // Tests never point at the real logs: with no scan_env there is nothing to read.
    let (app, cx, _f) = open_app_db(cx, |_| {});
    cx.update(|_, cx| {
        app.read(cx).state.clone().update(cx, |s, cx| {
            s.data.as_mut().unwrap().config.candidates_enabled = true;
            s.refresh_candidates(cx);
        })
    });
    wait_io(cx);
    assert!(app.read_with(cx, |a, cx| a.state.read(cx).candidates.is_empty()));
}

#[gpui::test]
fn folders_learn_their_project_from_earlier_registrations(cx: &mut TestAppContext) {
    let logs = tempfile::tempdir().unwrap();
    write_log(logs.path());
    // The skill registered part of this conversation to Alpha (p1) some days before.
    let (app, cx, _f) = open_app_db(cx, |db| {
        let reg = track_core::ai_registration::AiRegistrationInput { request_id: "6f1c1f8e-2a6b-4c1d-9d3e-1a2b3c4d5e6f".into(), source: "claude".into(), session_id: "s1".into(), allow_overlap: false };
        let at = |h: u32| chrono::TimeZone::with_ymd_and_hms(&chrono::Local, 2026, 11, 5, h, 0, 0).unwrap().to_utc();
        let body = track_core::model::NewEntry { project_id: Some("p1".into()), title: Some("設計".into()), start: at(9), end: at(10), ..Default::default() };
        db.create_ai_entry(body, reg).unwrap();
    });
    watch(&app, cx, logs.path(), true);
    let got = app.read_with(cx, |a, cx| a.state.read(cx).candidates.clone());
    assert_eq!(got.iter().map(|c| c.project_id.as_deref()).collect::<Vec<_>>(), vec![Some("p1")]);
}
