use super::candidates::*;
use super::repo_tests::{db, local, seed};
use crate::model::{Candidate, FolderProject, NewEntry};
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
    db.set_folder_project(FOLDER, Some(&p)).unwrap();
    assert_eq!(db.folder_project(FOLDER).unwrap(), Some(FolderProject::Project(p)));
    db.set_folder_project(FOLDER, None).unwrap();
    assert_eq!(db.folder_project(FOLDER).unwrap(), Some(FolderProject::NoProject));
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
    assert_eq!(got[0].project, None);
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
    let made = db.register_candidate(&id, entry(Some(&p), "設計", (10, 0), (11, 0))).unwrap();
    assert_eq!((made.start, made.end, made.title.as_deref()), (local(10, 10, 0), local(10, 11, 0), Some("設計")));
    assert_eq!(made.project.as_ref().map(|x| x.id.clone()), Some(p.clone()));
    assert!(shown(&db).is_empty());
    assert_eq!(db.folder_project(FOLDER).unwrap(), Some(FolderProject::Project(p)));
    assert_eq!(db.ai_coverage("claude", "s1").unwrap(), vec![(Some(local(10, 10, 0)), local(10, 11, 0))]);
    let (from, to) = day();
    assert_eq!(db.saved_slice_spans(from, to).unwrap().len(), 1);
    let (state, entry_id): (String, Option<String>) = db.conn().query_row(r#"SELECT state, entryId FROM "CandidateSlice" WHERE id = ?1"#, [&id], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
    assert_eq!((state.as_str(), entry_id), ("registered", Some(made.id)));
}

#[test]
fn registering_without_a_project_remembers_no_project() {
    let (_d, mut db) = db();
    let id = one(&mut db);
    db.register_candidate(&id, entry(None, "調査", (10, 0), (11, 0))).unwrap();
    assert_eq!(db.folder_project(FOLDER).unwrap(), Some(FolderProject::NoProject));
}

#[test]
fn registering_over_an_existing_entry_fails_and_keeps_the_candidate() {
    let (_d, mut db) = db();
    let id = one(&mut db);
    // Saved before the entry existed; the entry now sits on part of the same time.
    db.create_entry(entry(None, "会議", (10, 30), (11, 0))).unwrap();
    let err = db.register_candidate(&id, entry(None, "調査", (10, 0), (11, 0))).unwrap_err();
    assert_eq!(err.code(), "overlap_requires_confirmation");
    assert_eq!(shown(&db).len(), 1);
    assert_eq!(db.folder_project(FOLDER).unwrap(), None);
    assert!(db.ai_coverage("claude", "s1").unwrap().is_empty());
}

#[test]
fn a_candidate_is_registered_only_once() {
    let (_d, mut db) = db();
    let id = one(&mut db);
    db.register_candidate(&id, entry(None, "調査", (10, 0), (10, 30))).unwrap();
    assert_eq!(db.register_candidate(&id, entry(None, "調査", (10, 30), (11, 0))).unwrap_err().code(), "candidate_gone");
    assert_eq!(db.register_candidate("nope", entry(None, "調査", (12, 0), (13, 0))).unwrap_err().code(), "candidate_gone");
}

#[test]
fn discarded_candidates_disappear_but_keep_their_time() {
    let (_d, mut db) = db();
    let id = one(&mut db);
    db.discard_candidate(&id).unwrap();
    assert!(shown(&db).is_empty());
    let (from, to) = day();
    assert_eq!(db.saved_slice_spans(from, to).unwrap().len(), 1);
    assert_eq!(db.discard_candidate(&id).unwrap_err().code(), "candidate_gone");
}

#[test]
fn deleting_the_registered_entry_does_not_bring_the_candidate_back() {
    let (_d, mut db) = db();
    let id = one(&mut db);
    let made = db.register_candidate(&id, entry(None, "調査", (10, 0), (11, 0))).unwrap();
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
    db.set_folder_project(FOLDER, Some(&p)).unwrap();
    one(&mut db);
    assert_eq!(shown(&db)[0].project, Some(FolderProject::Project(p)));
}
