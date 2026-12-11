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
        id: id.map(String::from), more_ids: vec![], source: "claude".into(), session_id: format!("s-{day}-{h}"), more_sessions: vec![], start: local(day, h, 0), end: local(day, h, 30),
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

/// `fake_ai` that also counts its calls (`calls`).
fn counting_ai(dir: &Path, text: &str) {
    fake_ai(dir, text);
    #[cfg(unix)]
    std::fs::write(dir.join("fake-ai.sh"), "#!/bin/sh\nd=$(dirname \"$0\")\ncat > \"$d/ai-input.txt\"\necho x >> \"$d/ai-calls.txt\"\ncat \"$d/ai-answer.txt\"\n").unwrap();
    #[cfg(windows)]
    std::fs::write(dir.join("fake-ai.cmd"), "@echo off\r\nfindstr \"^\" > \"%~dp0ai-input.txt\"\r\necho x>> \"%~dp0ai-calls.txt\"\r\ntype \"%~dp0ai-answer.txt\"\r\n").unwrap();
}

/// How many times `counting_ai` was called.
fn calls(dir: &Path) -> usize {
    std::fs::read_to_string(dir.join("ai-calls.txt")).map(|s| s.lines().count()).unwrap_or(0)
}

/// Reads the logs again (as the 5-minute scan does) and waits.
fn read_again(app: &App, cx: &mut VisualTestContext) {
    cx.update(|_, cx| app.read(cx).state.clone().update(cx, |s, cx| s.refresh_candidates(cx)));
    settle(app, cx);
}

/// The failures of each candidate, newest first.
fn failures(app: &App, cx: &mut VisualTestContext) -> Vec<u32> {
    let mut got = candidates(app, cx);
    got.sort_by_key(|c| std::cmp::Reverse(c.start));
    got.iter().map(|c| c.naming_failures).collect()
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

/// A failure ends the chain: the same candidate is tried once more on the next read (not right
/// away), and after its second failure the next read moves on.
#[gpui::test]
fn a_failing_ai_is_tried_twice_and_no_more(cx: &mut TestAppContext) {
    let logs = tempfile::tempdir().unwrap();
    write_log(logs.path(), "s1", "/w/app", today() - Duration::days(1), 0, "設定画面を直して");
    write_log(logs.path(), "s2", "/w/site", today() - Duration::days(2), 4, "見出しを整えて");
    let (app, cx, f) = open_app_db(cx, |_| {});
    counting_ai(&f.dir, "だめ");
    let notices = app.read_with(cx, |a, cx| a.state.read(cx).history.items.len());
    start(&app, cx, logs.path(), true, None);
    assert_eq!(calls(&f.dir), 1, "not tried again right after failing");
    assert_eq!(failures(&app, cx), vec![1, 0]);
    // The next read tries the same one again (its second and last time)...
    read_again(&app, cx);
    assert_eq!((calls(&f.dir), failures(&app, cx)), (2, vec![2, 0]));
    // ...and the ones after go on to the other one.
    read_again(&app, cx);
    assert_eq!((calls(&f.dir), failures(&app, cx)), (3, vec![2, 1]));
    read_again(&app, cx);
    assert_eq!((calls(&f.dir), failures(&app, cx)), (4, vec![2, 2]));
    read_again(&app, cx);
    assert_eq!(calls(&f.dir), 4, "no more");
    assert_eq!(app.read_with(cx, |a, cx| a.state.read(cx).history.items.len()), notices);
}

/// Naming a day still goes through all of it when one fails; afterwards nothing is tried again
/// until the next read.
#[gpui::test]
fn a_day_named_with_failures_is_not_tried_again_at_once(cx: &mut TestAppContext) {
    let logs = tempfile::tempdir().unwrap();
    let day = today() - Duration::days(1);
    write_log(logs.path(), "s1", "/w/app", day, 0, "設定画面を直して");
    write_log(logs.path(), "s2", "/w/site", day, 4, "見出しを整えて");
    let (app, cx, f) = open_app_db(cx, |_| {});
    start(&app, cx, logs.path(), false, None);
    counting_ai(&f.dir, "だめ");
    cx.update(|_, cx| {
        app.read(cx).state.clone().update(cx, |s, cx| {
            s.data.as_mut().unwrap().config.candidate_naming = true;
            s.name_day(day, cx);
        })
    });
    settle(&app, cx);
    wait_io(cx);
    assert_eq!(calls(&f.dir), 2, "each once");
    assert_eq!(failures(&app, cx), vec![1, 1]);
    read_again(&app, cx);
    assert_eq!(calls(&f.dir), 3);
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

/// Counts `CandidatesChanged` from now on.
fn count_changes(app: &App, cx: &mut VisualTestContext) -> std::rc::Rc<std::cell::RefCell<usize>> {
    let events = std::rc::Rc::new(std::cell::RefCell::new(0));
    let seen = events.clone();
    cx.update(|_, cx| {
        let state = app.read(cx).state.clone();
        cx.subscribe(&state, move |_, ev: &crate::app::StateEvent, _| {
            if *ev == crate::app::StateEvent::CandidatesChanged {
                *seen.borrow_mut() += 1;
            }
        })
        .detach();
    });
    events
}

#[gpui::test]
fn a_failed_read_of_the_naming_inputs_ends_the_chain(cx: &mut TestAppContext) {
    let logs = tempfile::tempdir().unwrap();
    write_log(logs.path(), "s1", "/w/app", today() - Duration::days(1), 0, "設定画面を直して");
    let (app, cx, f) = open_app_db(cx, |_| {});
    fake_ai(&f.dir, ANSWER);
    f.data.fail_ops(&["naming_settings"]);
    start(&app, cx, logs.path(), true, None);
    let got = candidates(&app, cx);
    assert_eq!((got.len(), got[0].name.is_none(), got[0].naming_failures), (1, true, 0));
    assert!(ai_input(&f.dir).is_none());
    // Nothing reads the logs again by itself: a conversation added now is not picked up.
    let events = count_changes(&app, cx);
    write_log(logs.path(), "s2", "/w/site", today() - Duration::days(2), 4, "見出しを整えて");
    wait_io(cx);
    assert_eq!(*events.borrow(), 0);
    assert_eq!(candidates(&app, cx).len(), 1);
}

#[gpui::test]
fn a_candidate_with_nothing_said_is_not_sent_and_fails_twice(cx: &mut TestAppContext) {
    let logs = tempfile::tempdir().unwrap();
    // Only injected text (left out of the excerpt): the conversation shows, but nothing was said.
    let day = today() - Duration::days(1);
    let dir = logs.path().join("claude").join("-w-app");
    std::fs::create_dir_all(&dir).unwrap();
    let rows = [0, 20].map(|m| {
        let t = local(day, 10, m).with_timezone(&Local).to_rfc3339();
        serde_json::json!({"sessionId": "s1", "cwd": "/w/app", "timestamp": t, "type": "user", "message": {"role": "user", "content": "<command-name>/clear</command-name>"}}).to_string()
    });
    std::fs::write(dir.join("s1.jsonl"), rows.join("\n")).unwrap();
    let (app, cx, f) = open_app_db(cx, |_| {});
    fake_ai(&f.dir, ANSWER);
    start(&app, cx, logs.path(), true, None);
    let got = candidates(&app, cx);
    assert_eq!(got.len(), 1);
    // One failure per read.
    assert_eq!((got[0].name.is_none(), got[0].naming_failures), (true, 1));
    read_again(&app, cx);
    assert_eq!(candidates(&app, cx)[0].naming_failures, 2);
    read_again(&app, cx);
    assert_eq!(candidates(&app, cx)[0].naming_failures, 2);
    assert!(ai_input(&f.dir).is_none());
}

/// Switching naming off while `name_day` works through a day stops the requests not yet sent.
/// The fake AI waits for a `go` file, so the switch lands while the first request is out.
#[cfg(unix)]
#[gpui::test]
fn switching_naming_off_stops_a_day_being_named(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let logs = tempfile::tempdir().unwrap();
    write_log(logs.path(), "s1", "/w/app", d(11, 10), 0, "設定画面を直して");
    write_log(logs.path(), "s2", "/w/site", d(11, 10), 4, "見出しを整えて");
    let (app, cx, f) = open_app_db(cx, |_| {});
    std::fs::write(f.dir.join("ai-answer.txt"), ANSWER).unwrap();
    let script = f.dir.join("slow-ai.sh");
    std::fs::write(&script, "#!/bin/sh\nd=$(dirname \"$0\")\ncat > \"$d/ai-input.txt\"\necho x >> \"$d/ai-calls.txt\"\nwhile [ ! -f \"$d/go\" ]; do sleep 0.05; done\ncat \"$d/ai-answer.txt\"\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let config = serde_json::json!({ "aiProvider": "custom-command", "aiCommandExecutable": script });
    std::fs::write(f.dir.join(track_core::config::FILE), config.to_string()).unwrap();
    start(&app, cx, logs.path(), true, Some((d(11, 10), d(11, 11))));
    assert_eq!(candidates(&app, cx).len(), 2);
    let state = app.read_with(cx, |a, _| a.state.clone());
    cx.update(|_, cx| state.update(cx, |s, cx| s.name_day(d(11, 10), cx)));
    let calls = f.dir.join("ai-calls.txt");
    for _ in 0..1000 {
        if calls.exists() {
            break;
        }
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(calls.exists(), "the first request was sent");
    cx.update(|_, cx| state.update(cx, |s, _| s.data.as_mut().unwrap().config.candidate_naming = false));
    std::fs::write(f.dir.join("go"), "").unwrap();
    settle(&app, cx);
    assert_eq!(std::fs::read_to_string(&calls).unwrap().lines().count(), 1);
    let named = candidates(&app, cx).iter().filter(|c| c.name.is_some()).count();
    assert_eq!(named, 1);
}

/// The file is what was saved last: a request is not sent once it says naming is off, even if
/// the app's state has not caught up yet.
#[gpui::test]
fn nothing_is_sent_once_the_file_says_naming_is_off(cx: &mut TestAppContext) {
    let logs = tempfile::tempdir().unwrap();
    write_log(logs.path(), "s1", "/w/app", today() - Duration::days(1), 0, "設定画面を直して");
    let (app, cx, f) = open_app_db(cx, |_| {});
    fake_ai(&f.dir, ANSWER);
    let path = f.dir.join(track_core::config::FILE);
    let mut config: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    config["candidateNaming"] = false.into();
    std::fs::write(&path, config.to_string()).unwrap();
    start(&app, cx, logs.path(), true, None);
    let got = candidates(&app, cx);
    assert_eq!((got[0].name.is_none(), got[0].naming_failures), (true, 0), "not counted as a failure");
    assert!(ai_input(&f.dir).is_none());
}

/// An AI that could not answer (not logged in, timed out, offline) is not the candidate's
/// failure: nothing is counted, and the same candidate is tried again on each read.
#[cfg(unix)]
#[gpui::test]
fn an_ai_that_does_not_answer_is_not_counted(cx: &mut TestAppContext) {
    let logs = tempfile::tempdir().unwrap();
    write_log(logs.path(), "s1", "/w/app", today() - Duration::days(1), 0, "設定画面を直して");
    let (app, cx, f) = open_app_db(cx, |_| {});
    counting_ai(&f.dir, ANSWER);
    std::fs::write(f.dir.join("fake-ai.sh"), "#!/bin/sh\nd=$(dirname \"$0\")\ncat > /dev/null\necho x >> \"$d/ai-calls.txt\"\necho 'not logged in' >&2\nexit 1\n").unwrap();
    start(&app, cx, logs.path(), true, None);
    assert_eq!((calls(&f.dir), failures(&app, cx)), (1, vec![0]), "not tried again right away, not counted");
    read_again(&app, cx);
    read_again(&app, cx);
    assert_eq!((calls(&f.dir), failures(&app, cx)), (3, vec![0]), "tried again on each read");
    // Once the AI answers, the candidate gets its name.
    counting_ai(&f.dir, ANSWER);
    read_again(&app, cx);
    assert!(candidates(&app, cx)[0].name.is_some());
}

/// A day asked for while a request is out waits for it; the candidate that request named is not
/// asked for again, though the candidates have not been read back yet.
#[cfg(unix)]
#[gpui::test]
fn a_queued_day_does_not_ask_again_for_the_name_just_made(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt;
    let logs = tempfile::tempdir().unwrap();
    let day = today() - Duration::days(1);
    write_log(logs.path(), "s1", "/w/app", day, 0, "設定画面を直して");
    write_log(logs.path(), "s2", "/w/site", day, 4, "見出しを整えて");
    let (app, cx, f) = open_app_db(cx, |_| {});
    std::fs::write(f.dir.join("ai-answer.txt"), ANSWER).unwrap();
    let script = f.dir.join("slow-ai.sh");
    std::fs::write(&script, "#!/bin/sh\nd=$(dirname \"$0\")\ncat > \"$d/ai-input.txt\"\necho x >> \"$d/ai-calls.txt\"\nwhile [ ! -f \"$d/go\" ]; do sleep 0.05; done\ncat \"$d/ai-answer.txt\"\n").unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let config = serde_json::json!({ "aiProvider": "custom-command", "aiCommandExecutable": script });
    std::fs::write(f.dir.join(track_core::config::FILE), config.to_string()).unwrap();
    // The read starts naming the newest one by itself; the AI holds its answer back.
    let state = app.read_with(cx, |a, _| a.state.clone());
    let env = env(logs.path());
    cx.update(|_, cx| {
        state.update(cx, |s, cx| {
            let config = &mut s.data.as_mut().unwrap().config;
            config.candidates_enabled = true;
            config.candidate_naming = true;
            s.scan_env = Some(env);
            s.refresh_candidates(cx);
        })
    });
    let calls_file = f.dir.join("ai-calls.txt");
    for _ in 0..1000 {
        if calls_file.exists() {
            break;
        }
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    assert!(calls_file.exists(), "the first request was sent");
    cx.update(|_, cx| state.update(cx, |s, cx| s.name_day(day, cx)));
    assert_eq!(state.read_with(cx, |s, _| s.naming_day_queued), Some(day));
    std::fs::write(f.dir.join("go"), "").unwrap();
    settle(&app, cx);
    assert!(candidates(&app, cx).iter().all(|c| c.name.is_some()));
    assert_eq!(calls(&f.dir), 2, "each candidate once");
    assert!(state.read_with(cx, |s, _| s.recent_names.is_empty()), "forgotten once read back");
}
