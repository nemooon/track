use super::candidates::*;
use super::repo_tests::{db, local, seed};
use crate::model::{Candidate, NewEntry};
use crate::Db;
use chrono::{DateTime, Utc};

const FOLDER: &str = "/Users/a/Workspace/app";

/// (hour, minute) on the 10th.
type Clock = (u32, u32);

fn window(session: &str, from: Clock, to: Clock, slices: &[(Clock, Clock)]) -> NewCandidateWindow {
    NewCandidateWindow {
        source: "claude".into(),
        session_id: session.into(),
        window_start: local(10, from.0, from.1),
        window_end: local(10, to.0, to.1),
        folder: Some(FOLDER.into()),
        provisional_title: Some("仮の題".into()),
        slices: slices.iter().map(|&(a, b)| (local(10, a.0, a.1), local(10, b.0, b.1))).collect(),
    }
}

fn day() -> (DateTime<Utc>, DateTime<Utc>) {
    (local(10, 0, 0), local(11, 0, 0))
}

fn shown(db: &Db) -> Vec<Candidate> {
    let (from, to) = day();
    db.saved_candidates(from, to).unwrap()
}

/// One saved candidate, 10:00–11:00 on the 10th.
fn one(db: &mut Db) -> String {
    db.save_group(&[window("s1", (10, 0), (11, 0), &[((10, 0), (11, 0))])]).unwrap();
    shown(db)[0].id.clone().unwrap()
}

fn entry(project: Option<&str>, title: &str, from: (u32, u32), to: (u32, u32)) -> NewEntry {
    NewEntry { project_id: project.map(String::from), title: Some(title.into()), start: local(10, from.0, from.1), end: local(10, to.0, to.1), ..Default::default() }
}

#[test]
fn folders_are_normalised() {
    assert_eq!(normalize_folder("/Users/a/Workspace/app/.claude/worktrees/fix-login-1a2b3c"), "/Users/a/Workspace/app");
    assert_eq!(normalize_folder("/Users/a/Workspace/app/"), "/Users/a/Workspace/app");
    assert_eq!(normalize_folder("/Users/a/Workspace/app"), "/Users/a/Workspace/app");
    assert_eq!(normalize_folder(r"C:\Users\a\app\.claude\worktrees\x-1"), r"C:\Users\a\app");
    // Only a worktree folder itself is folded back, not a folder that merely has the name inside.
    assert_eq!(normalize_folder("/Users/a/app/.claude/worktrees/x/sub"), "/Users/a/app/.claude/worktrees/x/sub");
    assert_eq!(folder_label("/Users/a/Workspace/app"), "app");
    assert_eq!(folder_label(r"C:\Users\a\app"), "app");
}

#[test]
fn migration_adds_the_three_tables() {
    let (_d, db) = db();
    for table in ["CandidateWindow", "CandidateSlice", "FolderProject"] {
        let n: i64 = db.conn().query_row(&format!(r#"SELECT count(*) FROM "{table}""#), [], |r| r.get(0)).unwrap();
        assert_eq!(n, 0, "{table}");
    }
}

#[test]
fn folder_project_round_trips() {
    let (_d, mut db) = db();
    let (p, ..) = seed(&mut db);
    assert_eq!(db.folder_project(FOLDER).unwrap(), None);
    db.set_folder_project(FOLDER, &p).unwrap();
    assert_eq!(db.folder_project(FOLDER).unwrap(), Some(p.clone()));
    let other = db.create_project(&db.clients().unwrap()[0].id.clone(), "Beta", "#ef4444").unwrap();
    db.set_folder_project(FOLDER, &other).unwrap();
    assert_eq!(db.folder_project(FOLDER).unwrap(), Some(other));
}

#[test]
fn saved_group_comes_back_as_candidates() {
    let (_d, mut db) = db();
    db.save_group(&[window("s1", (10, 0), (12, 0), &[((10, 0), (10, 30)), ((11, 0), (12, 0))])]).unwrap();
    let got = shown(&db);
    assert_eq!(got.len(), 2);
    assert!(got.iter().all(|c| c.id.is_some() && c.source == "claude" && c.session_id == "s1"));
    assert_eq!((got[0].start, got[0].end), (local(10, 10, 0), local(10, 10, 30)));
    assert_eq!((got[1].start, got[1].end), (local(10, 11, 0), local(10, 12, 0)));
    assert_eq!(got[0].provisional_title.as_deref(), Some("仮の題"));
    assert_eq!(got[0].folder.as_deref(), Some(FOLDER));
    assert_eq!(got[0].project_id, None);
    assert!(got[0].more_ids.is_empty());
    let (from, to) = day();
    assert_eq!(db.saved_windows(from, to).unwrap(), vec![("claude".to_string(), "s1".to_string(), local(10, 10, 0))]);
    assert_eq!(db.saved_slice_spans(from, to).unwrap(), vec![(local(10, 10, 0), local(10, 10, 30)), (local(10, 11, 0), local(10, 12, 0))]);
    // Another day shows none of it.
    assert!(db.saved_candidates(local(11, 0, 0), local(12, 0, 0)).unwrap().is_empty());
}

#[test]
fn a_window_without_slices_is_still_remembered() {
    let (_d, mut db) = db();
    db.save_group(&[window("s1", (10, 0), (11, 0), &[])]).unwrap();
    let (from, to) = day();
    assert!(shown(&db).is_empty());
    assert_eq!(db.saved_windows(from, to).unwrap().len(), 1);
}

#[test]
fn saving_the_same_window_twice_is_refused_quietly() {
    let (_d, mut db) = db();
    one(&mut db);
    db.save_group(&[window("s1", (10, 0), (11, 0), &[((10, 0), (10, 30))])]).unwrap();
    let got = shown(&db);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].end, local(10, 11, 0));
}

#[test]
fn registering_makes_an_entry_and_remembers_the_folder() {
    let (_d, mut db) = db();
    let (p, ..) = seed(&mut db);
    let id = one(&mut db);
    let made = db.register_candidate(std::slice::from_ref(&id), entry(Some(&p), "設計", (10, 0), (11, 0))).unwrap();
    assert_eq!((made.start, made.end, made.title.as_deref()), (local(10, 10, 0), local(10, 11, 0), Some("設計")));
    assert_eq!(made.project.as_ref().map(|x| x.id.clone()), Some(p.clone()));
    assert!(shown(&db).is_empty());
    assert_eq!(db.folder_project(FOLDER).unwrap(), Some(p));
    assert_eq!(db.ai_coverage("claude", "s1").unwrap(), vec![(Some(local(10, 10, 0)), local(10, 11, 0))]);
    let (from, to) = day();
    assert_eq!(db.saved_slice_spans(from, to).unwrap().len(), 1);
    let (state, entry_id): (String, Option<String>) = db.conn().query_row(r#"SELECT state, entryId FROM "CandidateSlice" WHERE id = ?1"#, [&id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((state.as_str(), entry_id), ("registered", Some(made.id)));
}

#[test]
fn registering_without_a_project_teaches_nothing() {
    let (_d, mut db) = db();
    let (p, ..) = seed(&mut db);
    let id = one(&mut db);
    db.register_candidate(&[id], entry(None, "調査", (10, 0), (11, 0))).unwrap();
    assert_eq!(db.folder_project(FOLDER).unwrap(), None);
    // Nor does it wipe what was learnt before.
    db.set_folder_project(FOLDER, &p).unwrap();
    db.save_group(&[window("s2", (12, 0), (13, 0), &[((12, 0), (13, 0))])]).unwrap();
    let id = shown(&db)[0].id.clone().unwrap();
    db.register_candidate(&[id], entry(None, "調査", (12, 0), (13, 0))).unwrap();
    assert_eq!(db.folder_project(FOLDER).unwrap(), Some(p));
}

#[test]
fn registering_over_an_existing_entry_fails_and_keeps_the_candidate() {
    let (_d, mut db) = db();
    let id = one(&mut db);
    // Saved before the entry existed; the entry now sits on part of the same time.
    db.create_entry(entry(None, "会議", (10, 30), (11, 0))).unwrap();
    let err = db.register_candidate(std::slice::from_ref(&id), entry(None, "調査", (10, 0), (11, 0))).unwrap_err();
    assert_eq!(err.code(), "overlap_requires_confirmation");
    assert_eq!(shown(&db).len(), 1);
    assert_eq!(db.folder_project(FOLDER).unwrap(), None);
    assert!(db.ai_coverage("claude", "s1").unwrap().is_empty());
}

#[test]
fn a_candidate_is_registered_only_once() {
    let (_d, mut db) = db();
    let id = one(&mut db);
    db.register_candidate(std::slice::from_ref(&id), entry(None, "調査", (10, 0), (10, 30))).unwrap();
    assert_eq!(db.register_candidate(&[id], entry(None, "調査", (10, 30), (11, 0))).unwrap_err().code(), "candidate_gone");
    assert_eq!(db.register_candidate(&["nope".to_string()], entry(None, "調査", (12, 0), (13, 0))).unwrap_err().code(), "candidate_gone");
    assert_eq!(db.register_candidate(&[], entry(None, "調査", (12, 0), (13, 0))).unwrap_err().code(), "candidate_gone");
}

#[test]
fn discarded_candidates_disappear_but_keep_their_time() {
    let (_d, mut db) = db();
    let id = one(&mut db);
    db.discard_candidates(std::slice::from_ref(&id)).unwrap();
    assert!(shown(&db).is_empty());
    let (from, to) = day();
    assert_eq!(db.saved_slice_spans(from, to).unwrap().len(), 1);
    assert_eq!(db.discard_candidates(&[id]).unwrap_err().code(), "candidate_gone");
}

#[test]
fn deleting_the_registered_entry_does_not_bring_the_candidate_back() {
    let (_d, mut db) = db();
    let id = one(&mut db);
    let made = db.register_candidate(&[id], entry(None, "調査", (10, 0), (11, 0))).unwrap();
    db.delete_entry(&made.id).unwrap();
    assert!(shown(&db).is_empty());
}

#[test]
fn candidates_are_trimmed_by_later_entries() {
    let (_d, mut db) = db();
    db.save_group(&[window("s1", (10, 0), (12, 0), &[((10, 0), (12, 0))])]).unwrap();
    db.create_entry(entry(None, "会議", (10, 0), (10, 30))).unwrap();
    let got = shown(&db);
    assert_eq!((got[0].start, got[0].end), (local(10, 10, 30), local(10, 12, 0)));
    db.create_entry(entry(None, "会議2", (10, 30), (12, 0))).unwrap();
    assert!(shown(&db).is_empty());
}

#[test]
fn the_folder_project_is_filled_in() {
    let (_d, mut db) = db();
    let (p, ..) = seed(&mut db);
    db.set_folder_project(FOLDER, &p).unwrap();
    one(&mut db);
    assert_eq!(shown(&db)[0].project_id, Some(p));
}

#[test]
fn a_folder_kept_for_an_archived_project_has_no_project() {
    let (_d, mut db) = db();
    let (p, ..) = seed(&mut db);
    db.set_folder_project(FOLDER, &p).unwrap();
    db.update_project(&p, crate::model::ProjectPatch { archived: Some(true), ..Default::default() }).unwrap();
    one(&mut db);
    let mut c = shown(&db).remove(0);
    assert_eq!(c.project_id, None);
    c.name = Some(crate::model::CandidateName { title: "設計".into(), memo: None, guessed_project_id: None, flagged: false });
    assert!(!bulk_ready(&c, |_| true), "not registered in bulk to an archived project");
}

// --- several slices shown as one candidate ---

#[test]
fn neighbours_from_one_folder_are_merged() {
    let (_d, mut db) = db();
    db.save_group(&[window("s1", (10, 0), (11, 0), &[((10, 0), (10, 30))]), window("s2", (10, 0), (11, 0), &[((10, 30), (11, 0))]), window("s3", (10, 0), (12, 0), &[((11, 30), (12, 0))])]).unwrap();
    let merged = merge_neighbours(shown(&db));
    assert_eq!(merged.len(), 2, "10:00–11:00 as one, 11:30–12:00 apart");
    assert_eq!((merged[0].start, merged[0].end, merged[0].more_ids.len()), (local(10, 10, 0), local(10, 11, 0), 1));
    assert_eq!(merged[0].session_id, "s1", "named after the first");
    assert!(merged[1].more_ids.is_empty());
}

#[test]
fn different_folders_and_no_folder_stay_apart() {
    let (_d, mut db) = db();
    let mut other = window("s2", (10, 0), (11, 0), &[((10, 30), (11, 0))]);
    other.folder = Some("/Users/a/Workspace/api".into());
    let mut none1 = window("s3", (12, 0), (13, 0), &[((12, 0), (12, 30))]);
    none1.folder = None;
    let mut none2 = window("s4", (12, 0), (13, 0), &[((12, 30), (13, 0))]);
    none2.folder = None;
    db.save_group(&[window("s1", (10, 0), (11, 0), &[((10, 0), (10, 30))]), other, none1, none2]).unwrap();
    assert_eq!(merge_neighbours(shown(&db)).len(), 4);
}

#[test]
fn merged_titles_are_listed_once_each() {
    let (_d, mut db) = db();
    let mut second = window("s2", (10, 0), (11, 0), &[((10, 30), (10, 45))]);
    second.provisional_title = Some("別の題".into());
    let mut third = window("s3", (10, 0), (11, 0), &[((10, 45), (11, 0))]);
    third.provisional_title = None;
    db.save_group(&[window("s1", (10, 0), (11, 0), &[((10, 0), (10, 15))]), window("s0", (10, 0), (11, 0), &[((10, 15), (10, 30))]), second, third]).unwrap();
    let merged = merge_neighbours(shown(&db));
    assert_eq!(merged.len(), 1);
    assert_eq!(merged[0].provisional_title.as_deref(), Some("仮の題／別の題"));
}

#[test]
fn a_merged_candidate_registers_as_one_entry_and_discards_as_one() {
    let (_d, mut db) = db();
    let (p, ..) = seed(&mut db);
    db.save_group(&[window("s1", (10, 0), (11, 0), &[((10, 0), (10, 30))]), window("s2", (10, 0), (11, 0), &[((10, 30), (11, 0))]), window("s3", (13, 0), (14, 0), &[((13, 0), (13, 30))]), window("s4", (13, 0), (14, 0), &[((13, 30), (14, 0))])]).unwrap();
    let merged = merge_neighbours(shown(&db));
    let ids = |c: &Candidate| c.id.iter().chain(&c.more_ids).cloned().collect::<Vec<_>>();
    let made = db.register_candidate(&ids(&merged[0]), entry(Some(&p), "設計", (10, 0), (11, 0))).unwrap();
    assert_eq!((made.start, made.end), (local(10, 10, 0), local(10, 11, 0)));
    let (from, to) = day();
    assert_eq!(db.entries(from, to).unwrap().len(), 1, "one entry for the two slices");
    let linked: i64 = db.conn().query_row(r#"SELECT count(*) FROM "CandidateSlice" WHERE state = 'registered' AND entryId = ?1"#, [&made.id], |r| r.get(0)).unwrap();
    assert_eq!(linked, 2);
    db.discard_candidates(&ids(&merged[1])).unwrap();
    assert!(shown(&db).is_empty());
    // One of several already gone: nothing is registered or discarded by halves.
    db.save_group(&[window("s5", (15, 0), (16, 0), &[((15, 0), (15, 30))])]).unwrap();
    let left = shown(&db)[0].id.clone().unwrap();
    assert_eq!(db.register_candidate(&[left.clone(), "nope".into()], entry(None, "調査", (15, 0), (15, 30))).unwrap_err().code(), "candidate_gone");
    assert_eq!(shown(&db).len(), 1);
}

// --- learning the folders' projects from what was registered before ---

fn registered(db: &mut Db, session: &str, project: Option<&str>, from: (u32, u32), to: (u32, u32), rid: u8) {
    let reg = crate::ai_registration::AiRegistrationInput { request_id: format!("6f1c1f8e-2a6b-4c1d-9d3e-1a2b3c4d5e{rid:02x}"), source: "claude".into(), session_id: session.into(), allow_overlap: false };
    db.create_ai_entry(entry(project, "作業", from, to), reg).unwrap();
}

#[test]
fn folders_learn_their_project_from_earlier_registrations() {
    let (_d, mut db) = db();
    let (p, ..) = seed(&mut db);
    let other = db.create_project(&db.clients().unwrap()[0].id.clone(), "Beta", "#ef4444").unwrap();
    registered(&mut db, "old", Some(&other), (9, 0), (10, 0), 1);
    registered(&mut db, "new", Some(&p), (11, 0), (12, 0), 2);
    registered(&mut db, "none", None, (13, 0), (14, 0), 3);
    let s = |source: &str, id: &str, folder: &str| (source.to_string(), id.to_string(), folder.to_string());
    let learnt = db
        .learn_folder_projects(&[s("claude", "old", "/w/app"), s("claude", "new", "/w/app/.claude/worktrees/x-1"), s("claude", "none", "/w/notes"), s("claude", "unknown", "/w/else"), s("codex", "new", "/w/codex")])
        .unwrap();
    assert_eq!(learnt, 1);
    assert_eq!(db.folder_project("/w/app").unwrap(), Some(p.clone()), "the latest registration from the folder (worktrees folded back)");
    assert_eq!(db.folder_project("/w/notes").unwrap(), None, "registered without a project: nothing to learn");
    assert_eq!(db.folder_project("/w/else").unwrap(), None);
    assert_eq!(db.folder_project("/w/codex").unwrap(), None, "another tool's conversation of the same id is not it");
    // What the user chose since is not overwritten.
    db.set_folder_project("/w/app", &other).unwrap();
    assert_eq!(db.learn_folder_projects(&[s("claude", "new", "/w/app")]).unwrap(), 0);
    assert_eq!(db.folder_project("/w/app").unwrap(), Some(other));
}

// --- names ---

fn name(title: &str, project: Option<&str>) -> crate::candidates::Name {
    crate::candidates::Name { title: title.into(), memo: Some("メモ".into()), project_id: project.map(String::from), flagged: false }
}

fn two_slices(db: &mut Db) -> Vec<Candidate> {
    db.save_group(&[window("s1", (10, 0), (11, 0), &[((10, 0), (11, 0))]), window("s2", (12, 0), (13, 0), &[((12, 0), (13, 0))])]).unwrap();
    shown(db)
}

#[test]
fn a_saved_name_comes_back_on_the_candidate() {
    let (_d, mut db) = db();
    let mut c = two_slices(&mut db);
    let key = name_key(&c[0]).unwrap();
    db.save_candidate_name(&key, &name("設計", None)).unwrap();
    db.save_candidate_name(&key, &name("設計し直し", None)).unwrap();
    db.attach_names(&mut c).unwrap();
    let got = c[0].name.as_ref().unwrap();
    assert_eq!((got.title.as_str(), got.memo.as_deref(), got.guessed_project_id.clone(), got.flagged), ("設計し直し", Some("メモ"), None, false));
    assert!(c[1].name.is_none());
}

#[test]
fn the_key_is_the_set_of_slices() {
    let (_d, mut db) = db();
    db.save_group(&[window("s1", (10, 0), (11, 0), &[((10, 0), (10, 30))]), window("s2", (10, 0), (11, 0), &[((10, 30), (11, 0))])]).unwrap();
    let merged = merge_neighbours(shown(&db));
    let mut swapped = merged[0].clone();
    swapped.more_ids.push(swapped.id.clone().unwrap());
    swapped.id = Some(merged[0].more_ids[0].clone());
    swapped.more_ids.retain(|i| Some(i) != swapped.id.as_ref());
    let key = name_key(&merged[0]).unwrap();
    assert_eq!(key, name_key(&swapped).unwrap());
    assert!(key.contains(','));
    let mut open = merged[0].clone();
    open.id = None;
    open.more_ids.clear();
    assert_eq!(name_key(&open), None);
}

#[test]
fn a_changed_merge_drops_the_old_name() {
    let (_d, mut db) = db();
    let (p, ..) = seed(&mut db);
    db.save_group(&[window("s1", (10, 0), (11, 0), &[((10, 0), (10, 30))]), window("s2", (10, 0), (11, 0), &[((10, 30), (11, 0))])]).unwrap();
    let mut merged = merge_neighbours(shown(&db));
    assert_eq!(merged.len(), 1);
    db.save_candidate_name(&name_key(&merged[0]).unwrap(), &name("設計", None)).unwrap();
    db.register_candidate(&[merged[0].id.clone().unwrap()], entry(Some(&p), "設計", (10, 0), (10, 30))).unwrap();
    let mut now = merge_neighbours(shown(&db));
    assert_eq!(now.len(), 1);
    assert!(now[0].more_ids.is_empty());
    db.attach_names(&mut now).unwrap();
    assert!(now[0].name.is_none());
    db.attach_names(&mut merged).unwrap();
    assert!(merged[0].name.is_some(), "the old set still has its row");
}

#[test]
fn failures_are_counted_and_cleared_by_a_name() {
    let (_d, mut db) = db();
    let mut c = two_slices(&mut db);
    let key = name_key(&c[0]).unwrap();
    db.note_naming_failure(&key).unwrap();
    db.note_naming_failure(&key).unwrap();
    db.attach_names(&mut c).unwrap();
    assert_eq!((c[0].naming_failures, c[0].name.is_none(), c[1].naming_failures), (2, true, 0));
    db.save_candidate_name(&key, &name("設計", None)).unwrap();
    db.attach_names(&mut c).unwrap();
    assert_eq!((c[0].naming_failures, c[0].name.is_some()), (0, true));
}

#[test]
fn a_flagged_name_is_saved_and_read_back_flagged() {
    let (_d, mut db) = db();
    let mut c = two_slices(&mut db);
    let flagged = crate::candidates::Name { flagged: true, ..name("token=abcDEF123456 を設定", None) };
    db.save_candidate_name(&name_key(&c[0]).unwrap(), &flagged).unwrap();
    db.save_candidate_name(&name_key(&c[1]).unwrap(), &name("設計", None)).unwrap();
    db.attach_names(&mut c).unwrap();
    assert_eq!((c[0].name.as_ref().unwrap().flagged, c[1].name.as_ref().unwrap().flagged), (true, false));
    assert!(!bulk_ready(&c[0], |_| true));
}

#[test]
fn the_guess_is_kept_apart_from_the_folders_project() {
    let (_d, mut db) = db();
    let (p, ..) = seed(&mut db);
    let mut c = two_slices(&mut db);
    db.save_candidate_name(&name_key(&c[0]).unwrap(), &name("設計", Some(&p))).unwrap();
    db.attach_names(&mut c).unwrap();
    assert_eq!(c[0].name.as_ref().unwrap().guessed_project_id.as_deref(), Some(p.as_str()));
    assert_eq!(c[0].project_id, None);
    assert_eq!(db.folder_project(FOLDER).unwrap(), None);
}

#[test]
fn a_deleted_project_clears_the_guess() {
    let (_d, mut db) = db();
    let (p, ..) = seed(&mut db);
    let mut c = two_slices(&mut db);
    db.save_candidate_name(&name_key(&c[0]).unwrap(), &name("設計", Some(&p))).unwrap();
    db.delete_project(&p).unwrap();
    db.attach_names(&mut c).unwrap();
    let got = c[0].name.as_ref().unwrap();
    assert_eq!((got.title.as_str(), got.guessed_project_id.clone()), ("設計", None));
}

#[test]
fn bulk_ready_needs_a_name_a_project_and_no_flag() {
    let (_d, mut db) = db();
    let (p, ..) = seed(&mut db);
    let c = two_slices(&mut db).remove(0);
    let named = |flagged: bool, guessed: Option<&str>, folder_project: Option<&str>| {
        let mut c = c.clone();
        c.name = Some(crate::model::CandidateName { title: "設計".into(), memo: None, guessed_project_id: guessed.map(String::from), flagged });
        c.project_id = folder_project.map(String::from);
        c
    };
    let live = |id: &str| id == p;
    assert!(!bulk_ready(&c, live), "no name");
    assert!(bulk_ready(&named(false, Some(&p), None), live), "guessed by the AI (a project in the list)");
    assert!(!bulk_ready(&named(false, Some(&p), None), |_| false), "the guess is not in the list (archived)");
    assert!(!bulk_ready(&named(false, None, None), live), "no project and no guess");
    assert!(!bulk_ready(&named(true, None, Some(&p)), live), "flagged");
    assert!(bulk_ready(&named(false, None, Some(&p)), live));
    assert_eq!(bulk_project(&named(false, Some("x"), Some(&p)), live), Some((p.clone(), false)), "the folder's project first");
    assert_eq!(bulk_project(&named(false, Some(&p), None), live), Some((p.clone(), true)));
    let mut open = named(false, None, Some(&p));
    open.id = None;
    assert!(!bulk_ready(&open, live), "still open");
}

// --- registering in bulk ---

/// Four saved candidates on the 10th (10–11, 12–13, 14–15, 16–17), the first three named and the
/// third flagged; the folder knows project `p`.
fn four_for_bulk(db: &mut Db, p: &str) -> Vec<Candidate> {
    db.set_folder_project(FOLDER, p).unwrap();
    db.save_group(&[
        window("s1", (10, 0), (11, 0), &[((10, 0), (11, 0))]),
        window("s2", (12, 0), (13, 0), &[((12, 0), (13, 0))]),
        window("s3", (14, 0), (15, 0), &[((14, 0), (15, 0))]),
        window("s4", (16, 0), (17, 0), &[((16, 0), (17, 0))]),
    ])
    .unwrap();
    let mut c = shown(db);
    let named = |title: &str, flagged: bool| crate::candidates::Name { title: title.into(), memo: Some(format!("{title}のメモ")), project_id: None, flagged };
    db.save_candidate_name(&name_key(&c[0]).unwrap(), &named("設計", false)).unwrap();
    db.save_candidate_name(&name_key(&c[1]).unwrap(), &named("実装", false)).unwrap();
    db.save_candidate_name(&name_key(&c[2]).unwrap(), &named("鍵 sk-xxxx", true)).unwrap();
    db.attach_names(&mut c).unwrap();
    c
}

#[test]
fn ready_candidates_are_registered_and_the_rest_left() {
    let (_d, mut db) = db();
    let (p, ..) = seed(&mut db);
    let c = four_for_bulk(&mut db, &p);
    let (made, failed) = db.register_ready_candidates(&c).unwrap();
    assert!(failed.is_empty(), "{failed:?}");
    assert_eq!(made.len(), 2);
    let (from, to) = day();
    let entries = db.entries(from, to).unwrap();
    let got: Vec<_> = entries.iter().map(|e| (e.title.as_deref(), e.note.as_deref(), e.project_id.as_deref(), e.start, e.end)).collect();
    assert_eq!(
        got,
        vec![
            (Some("設計"), Some("設計のメモ"), Some(p.as_str()), local(10, 10, 0), local(10, 11, 0)),
            (Some("実装"), Some("実装のメモ"), Some(p.as_str()), local(10, 12, 0), local(10, 13, 0)),
        ]
    );
    let left: Vec<_> = shown(&db).into_iter().map(|c| c.session_id).collect();
    assert_eq!(left, vec!["s3", "s4"], "the flagged one and the unnamed one stay candidates");
}

#[test]
fn one_overlap_does_not_stop_the_others() {
    let (_d, mut db) = db();
    let (p, ..) = seed(&mut db);
    let c = four_for_bulk(&mut db, &p);
    db.create_entry(entry(None, "会議", (10, 15), (10, 45))).unwrap();
    let (made, failed) = db.register_ready_candidates(&c).unwrap();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].title.as_deref(), Some("実装"));
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].0, "設計");
    assert!(!failed[0].1.is_empty());
    assert!(shown(&db).iter().any(|x| x.session_id == "s1"), "the one that failed is still a candidate");
}

#[test]
fn a_guessed_project_is_registered_in_bulk_without_teaching_the_folder() {
    let (_d, mut db) = db();
    let (p, ..) = seed(&mut db);
    let c = four_for_bulk(&mut db, &p);
    // The folder forgets its project; the fourth gets a name with the AI's guess.
    db.conn().execute(r#"DELETE FROM "FolderProject""#, []).unwrap();
    let guessed = crate::candidates::Name { title: "調査".into(), memo: None, project_id: Some(p.clone()), flagged: false };
    db.save_candidate_name(&name_key(&c[3]).unwrap(), &guessed).unwrap();
    let mut c = shown(&db);
    db.attach_names(&mut c).unwrap();
    let (made, failed) = db.register_ready_candidates(&c).unwrap();
    assert!(failed.is_empty(), "{failed:?}");
    let got: Vec<_> = made.iter().map(|e| (e.title.as_deref(), e.project_id.as_deref())).collect();
    assert_eq!(got, vec![(Some("調査"), Some(p.as_str()))], "only the guessed one: the others have no project now");
    assert_eq!(db.folder_project(FOLDER).unwrap(), None, "a guess is not learnt for the folder");
}

#[test]
fn a_guess_of_an_archived_project_is_not_registered_in_bulk() {
    let (_d, mut db) = db();
    let (p, ..) = seed(&mut db);
    let c = four_for_bulk(&mut db, &p);
    db.conn().execute(r#"DELETE FROM "FolderProject""#, []).unwrap();
    let guessed = crate::candidates::Name { title: "調査".into(), memo: None, project_id: Some(p.clone()), flagged: false };
    db.save_candidate_name(&name_key(&c[3]).unwrap(), &guessed).unwrap();
    db.update_project(&p, crate::model::ProjectPatch { archived: Some(true), ..Default::default() }).unwrap();
    let mut c = shown(&db);
    db.attach_names(&mut c).unwrap();
    let (made, failed) = db.register_ready_candidates(&c).unwrap();
    assert_eq!((made.len(), failed.len()), (0, 0));
}

/// Open neighbours from one folder are one block; the conversations after the first are kept
/// (each once) so that naming it by hand reads all of them.
#[test]
fn merged_open_candidates_keep_their_other_conversations() {
    let at = |m: i64| DateTime::from_timestamp_millis(1_800_000_000_000 + m * 60_000).unwrap();
    let c = |id: Option<&str>, source: &str, session: &str, from: i64, to: i64| Candidate {
        id: id.map(String::from),
        more_ids: vec![],
        source: source.into(),
        session_id: session.into(),
        more_sessions: vec![],
        start: at(from),
        end: at(to),
        folder: Some("/w/app".into()),
        provisional_title: None,
        project_id: None,
        name: None,
        naming_failures: 0,
    };
    let merged = merge_neighbours(vec![c(None, "claude", "a", 0, 15), c(None, "codex", "b", 15, 30), c(None, "claude", "a", 30, 45), c(None, "codex", "b", 45, 60)]);
    assert_eq!(merged.len(), 1);
    assert_eq!((merged[0].source.as_str(), merged[0].session_id.as_str()), ("claude", "a"));
    assert_eq!(merged[0].more_sessions, vec![("codex".to_string(), "b".to_string())]);
    let saved = merge_neighbours(vec![c(Some("1"), "claude", "a", 0, 15), c(Some("2"), "codex", "b", 15, 30)]);
    assert_eq!((saved[0].more_ids.clone(), saved[0].more_sessions.clone()), (vec!["2".to_string()], vec![("codex".to_string(), "b".to_string())]));
}
