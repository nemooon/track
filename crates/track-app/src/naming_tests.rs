use crate::naming::next_to_name;
use crate::testing::{fake_ai, local, open_app_db, wait_io};
use chrono::{Duration, Local, NaiveDate};
use gpui::{TestAppContext, VisualTestContext};
use std::path::Path;
use track_core::Db;
use track_core::model::{Candidate, CandidateName};
use track_core::prepare::PrepareEnv;

fn d(m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, m, day).unwrap()
}

fn cand(id: Option<&str>, day: NaiveDate, h: u32) -> Candidate {
    Candidate {
        id: id.map(String::from), more_ids: vec![], source: "claude".into(), session_id: format!("s-{day}-{h}"), start: local(day, h, 0), end: local(day, h, 30),
        folder: Some("/w/app".into()), provisional_title: None, project_id: None, name: None, naming_failures: 0,
    }
}

#[test]
fn the_next_to_name_is_the_newest_unnamed_saved_candidate_of_the_last_days() {
    let named = Candidate { name: Some(CandidateName { title: "済み".into(), memo: None, guessed_project_id: None, flagged: false }), ..cand(Some("named"), d(12, 2), 9) };
    let failed = Candidate { naming_failures: 2, ..cand(Some("failed"), d(12, 1), 15) };
    let once = Candidate { naming_failures: 1, ..cand(Some("once"), d(11, 29), 9) };
    let all = vec![cand(Some("old"), d(11, 28), 9), once, cand(Some("want"), d(12, 1), 10), cand(None, d(12, 2), 11), named, failed];
    assert_eq!(next_to_name(&all, d(12, 2)).and_then(|c| c.id.as_deref()), Some("want"));
    // Once that one is named, the next newest (failed once only) is next; 11/28 never is.
    let rest: Vec<Candidate> = all.iter().filter(|c| c.id.as_deref() != Some("want")).cloned().collect();
    assert_eq!(next_to_name(&rest, d(12, 2)).and_then(|c| c.id.as_deref()), Some("once"));
    let none: Vec<Candidate> = rest.iter().filter(|c| c.id.as_deref() != Some("once")).cloned().collect();
    assert!(next_to_name(&none, d(12, 2)).is_none());
}

/// A closed Claude Code conversation `id` in `folder` on `day`, 10:00–10:20 local time (+ `hour` hours):
/// `said`, the AI's answer, then thanks (three messages, so a memo is asked for).
fn write_log(root: &Path, id: &str, folder: &str, day: NaiveDate, hour: u32, said: &str) {
    let dir = root.join("claude").join(folder.replace('/', "-"));
    std::fs::create_dir_all(&dir).unwrap();
    let rows = [(0, "user", said), (10, "assistant", "直しました"), (20, "user", "ありがとう")].map(|(m, kind, text)| {
        let t = local(day, 10 + hour, m).with_timezone(&Local).to_rfc3339();
        let message = if kind == "user" { serde_json::json!({"role": "user", "content": text}) } else { serde_json::json!({"role": "assistant", "content": [{"type": "text", "text": text}]}) };
        serde_json::json!({"sessionId": id, "cwd": folder, "timestamp": t, "type": kind, "message": message}).to_string()
    });
    std::fs::write(dir.join(format!("{id}.jsonl")), rows.join("\n")).unwrap();
}

fn env(root: &Path) -> PrepareEnv {
    PrepareEnv { now: 0, codex_root: root.join("codex"), codex_archived_root: None, claude_root: root.join("claude"), cwd: root.to_path_buf(), codex_thread_id: None }
}

fn today() -> NaiveDate {
    Local::now().date_naive()
}

type App = gpui::Entity<crate::app::TrackApp>;

/// Turns candidates on (naming as given), points the app at `logs`, shows `range` and reads.
fn start(app: &App, cx: &mut VisualTestContext, logs: &Path, naming: bool, range: Option<(NaiveDate, NaiveDate)>) {
    let env = env(logs);
    cx.update(|_, cx| {
        app.read(cx).state.clone().update(cx, |s, cx| {
            let config = &mut s.data.as_mut().unwrap().config;
            config.candidates_enabled = true;
            config.candidate_naming = naming;
            s.scan_env = Some(env);
            s.candidate_range = range;
            s.refresh_candidates(cx);
        })
    });
    settle(app, cx);
}

/// Waits until no naming request is running and the DB is quiet (bounded).
fn settle(app: &App, cx: &mut VisualTestContext) {
    for _ in 0..50 {
        wait_io(cx);
        if !app.read_with(cx, |a, cx| a.state.read(cx).naming) {
            wait_io(cx);
            return;
        }
    }
    panic!("naming did not finish");
}

fn candidates(app: &App, cx: &mut VisualTestContext) -> Vec<Candidate> {
    app.read_with(cx, |a, cx| a.state.read(cx).candidates.clone())
}

fn ai_input(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join("ai-input.txt")).ok()
}

const ANSWER: &str = r#"{"title":"設計の見直し","memo":["A","B"],"projectId":null}"#;

#[gpui::test]
fn candidates_get_their_names_one_after_another(cx: &mut TestAppContext) {
    let logs = tempfile::tempdir().unwrap();
    write_log(logs.path(), "s1", "/w/app", today() - Duration::days(1), 0, "設定画面を直して");
    write_log(logs.path(), "s2", "/w/site", today() - Duration::days(2), 4, "見出しを整えて");
    let (app, cx, f) = open_app_db(cx, |_| {});
    fake_ai(&f.dir, ANSWER);
    start(&app, cx, logs.path(), true, None);
    let got = candidates(&app, cx);
    assert_eq!(got.len(), 2);
    for c in &got {
        let name = c.name.as_ref().expect("named");
        assert_eq!((name.title.as_str(), name.memo.as_deref()), ("設計の見直し", Some("・A\n・B")));
    }
    // The last request was the older one (newest first): its words reached the AI.
    let input = ai_input(&f.dir).expect("the AI was asked");
    assert!(input.contains("自分: 見出しを整えて"), "{input}");
    assert!(input.contains("AI: 直しました"), "{input}");
}

#[gpui::test]
fn nothing_is_named_while_naming_is_off(cx: &mut TestAppContext) {
    let logs = tempfile::tempdir().unwrap();
    write_log(logs.path(), "s1", "/w/app", today() - Duration::days(1), 0, "設定画面を直して");
    let (app, cx, f) = open_app_db(cx, |_| {});
    fake_ai(&f.dir, ANSWER);
    start(&app, cx, logs.path(), false, None);
    let got = candidates(&app, cx);
    assert_eq!(got.len(), 1);
    assert!(got[0].name.is_none());
    assert!(ai_input(&f.dir).is_none());
}

#[gpui::test]
fn a_failing_ai_is_tried_twice_and_no_more(cx: &mut TestAppContext) {
    let logs = tempfile::tempdir().unwrap();
    write_log(logs.path(), "s1", "/w/app", today() - Duration::days(1), 0, "設定画面を直して");
    let (app, cx, f) = open_app_db(cx, |_| {});
    fake_ai(&f.dir, "だめ");
    let notices = app.read_with(cx, |a, cx| a.state.read(cx).history.items.len());
    start(&app, cx, logs.path(), true, None);
    let got = candidates(&app, cx);
    assert_eq!((got[0].name.is_none(), got[0].naming_failures), (true, 2));
    // Reading again (the 5-minute scan) asks no more.
    std::fs::remove_file(f.dir.join("ai-input.txt")).unwrap();
    cx.update(|_, cx| app.read(cx).state.clone().update(cx, |s, cx| s.refresh_candidates(cx)));
    settle(&app, cx);
    assert!(ai_input(&f.dir).is_none());
    assert_eq!(candidates(&app, cx)[0].naming_failures, 2);
    assert_eq!(app.read_with(cx, |a, cx| a.state.read(cx).history.items.len()), notices);
}

#[gpui::test]
fn an_unavailable_ai_does_nothing(cx: &mut TestAppContext) {
    let logs = tempfile::tempdir().unwrap();
    write_log(logs.path(), "s1", "/w/app", today() - Duration::days(1), 0, "設定画面を直して");
    let (app, cx, f) = open_app_db(cx, |_| {});
    let config = serde_json::json!({ "aiProvider": "custom-command", "aiCommandExecutable": f.dir.join("no-such-command") });
    std::fs::write(f.dir.join(track_core::config::FILE), config.to_string()).unwrap();
    let notices = app.read_with(cx, |a, cx| a.state.read(cx).history.items.len());
    start(&app, cx, logs.path(), true, None);
    let got = candidates(&app, cx);
    assert_eq!((got[0].name.is_none(), got[0].naming_failures), (true, 0));
    assert_eq!(app.read_with(cx, |a, cx| a.state.read(cx).history.items.len()), notices);
}

#[gpui::test]
fn a_day_outside_the_range_is_named_on_request(cx: &mut TestAppContext) {
    let logs = tempfile::tempdir().unwrap();
    write_log(logs.path(), "s1", "/w/app", d(11, 10), 0, "設定画面を直して");
    let (app, cx, f) = open_app_db(cx, |_| {});
    fake_ai(&f.dir, ANSWER);
    start(&app, cx, logs.path(), true, Some((d(11, 10), d(11, 11))));
    let got = candidates(&app, cx);
    assert_eq!(got.len(), 1);
    assert!(got[0].name.is_none());
    assert!(ai_input(&f.dir).is_none());
    cx.update(|_, cx| app.read(cx).state.clone().update(cx, |s, cx| s.name_day(d(11, 10), cx)));
    settle(&app, cx);
    let got = candidates(&app, cx);
    assert_eq!(got[0].name.as_ref().map(|n| n.title.as_str()), Some("設計の見直し"));
}

#[gpui::test]
fn the_folder_with_a_project_is_not_asked_for_one(cx: &mut TestAppContext) {
    let logs = tempfile::tempdir().unwrap();
    write_log(logs.path(), "s1", "/w/app", today() - Duration::days(1), 0, "設定画面を直して");
    let (app, cx, f) = open_app_db(cx, |db: &mut Db| db.set_folder_project("/w/app", "p1").unwrap());
    fake_ai(&f.dir, ANSWER);
    start(&app, cx, logs.path(), true, None);
    assert_eq!(candidates(&app, cx)[0].project_id.as_deref(), Some("p1"));
    // (The instructions mention the section; the section itself starts "プロジェクトの候補:".)
    let input = ai_input(&f.dir).expect("the AI was asked");
    assert!(!input.contains("プロジェクトの候補:"), "{input}");

    // A folder with no project yet: the AI may pick one of the projects.
    write_log(logs.path(), "s2", "/w/site", today() - Duration::days(2), 4, "見出しを整えて");
    std::fs::remove_file(f.dir.join("ai-input.txt")).unwrap();
    cx.update(|_, cx| app.read(cx).state.clone().update(cx, |s, cx| s.refresh_candidates(cx)));
    settle(&app, cx);
    let input = ai_input(&f.dir).expect("the AI was asked");
    assert!(input.contains("プロジェクトの候補:"), "{input}");
    assert!(input.contains("p1: Acme / Alpha"), "{input}");
}
