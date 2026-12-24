//! The entry's edit dialog: its keys, times, project, tags and layout.
use crate::testing::{Fixture, insert_entry, open_app_db, wait_io};
use chrono::{DateTime, Local, NaiveDate, TimeZone, Utc};
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};
use track_core::Db;
use track_core::model::TimeEntry;

type App = Entity<crate::app::TrackApp>;

fn at(h: u32, m: u32) -> DateTime<Utc> {
    Local.with_ymd_and_hms(2026, 11, 12, h, m, 0).unwrap().to_utc()
}

/// Calendar on 2026-11-12 with entry "a" (10:00–11:00, Alpha, 「作業a」), plus `seed`.
fn setup_with(cx: &mut TestAppContext, seed: impl FnOnce(&mut Db)) -> (App, &mut VisualTestContext, Fixture) {
    let (app, cx, f) = open_app_db(cx, |db| {
        insert_entry(db, "a", at(10, 0), at(11, 0), Some("p1"), "作業a");
        seed(db);
    });
    app.update(cx, |a, cx| {
        a.calendar.update(cx, |c, cx| {
            c.anchor = NaiveDate::from_ymd_opt(2026, 11, 12).unwrap();
            cx.notify();
        })
    });
    wait_io(cx);
    (app, cx, f)
}

/// The same, with the dialog of "a" open.
fn open_with(cx: &mut TestAppContext, seed: impl FnOnce(&mut Db)) -> (App, &mut VisualTestContext, Fixture) {
    let (app, cx, f) = setup_with(cx, seed);
    open_edit(cx);
    assert!(is_open(&app, cx));
    (app, cx, f)
}

fn open(cx: &mut TestAppContext) -> (App, &mut VisualTestContext, Fixture) {
    open_with(cx, |_| {})
}

fn open_edit(cx: &mut VisualTestContext) {
    let position = cx.debug_bounds("entry-a").expect("entry block").center();
    cx.simulate_mouse_move(position, None, Modifiers::none());
    cx.simulate_event(gpui::MouseDownEvent { button: MouseButton::Left, position, modifiers: Modifiers::none(), click_count: 2, first_mouse: false });
    cx.simulate_event(gpui::MouseUpEvent { button: MouseButton::Left, position, modifiers: Modifiers::none(), click_count: 2 });
    cx.run_until_parked();
}

fn is_open(app: &App, cx: &mut VisualTestContext) -> bool {
    app.read_with(cx, |a, cx| a.calendar.read(cx).editing.is_some())
}

fn stored(f: &Fixture) -> Option<TimeEntry> {
    f.db().entry("a").unwrap()
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let b = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} not rendered"));
    cx.simulate_click(b.center(), Modifiers::none());
}

/// Presses a key, and releases a plain one: a focused button is pressed as the key comes up.
fn press(cx: &mut VisualTestContext, key: &'static str) {
    cx.simulate_keystrokes(key);
    if !key.contains('-') {
        cx.simulate_event(gpui::KeyUpEvent { keystroke: gpui::Keystroke::parse(key).unwrap() });
    }
    cx.run_until_parked();
}

#[gpui::test]
fn deleting_asks_in_a_popover_from_the_button(cx: &mut TestAppContext) {
    let (app, cx, f) = open(cx);
    let button = cx.debug_bounds("edit-delete").unwrap();
    click(cx, "edit-delete");
    wait_io(cx);
    assert!(stored(&f).is_some(), "nothing is deleted before confirming");
    let pop = cx.debug_bounds("edit-delete-popover").expect("the confirmation");
    assert!(pop.bottom() <= button.top(), "above the button, not over it: {pop:?} {button:?}");
    assert!((pop.left() - button.left()).abs() < gpui::px(24.), "from the button: {pop:?} {button:?}");
    assert_eq!(cx.debug_bounds("edit-delete").unwrap(), button, "the confirmation does not move the dialog");
    click(cx, "edit-delete-cancel");
    assert!(cx.debug_bounds("edit-delete-popover").is_none());
    assert!(is_open(&app, cx), "キャンセル goes back to the dialog");
    click(cx, "edit-delete");
    click(cx, "edit-delete-confirm");
    wait_io(cx);
    assert!(stored(&f).is_none());
    assert!(!is_open(&app, cx));
}

/// Ctrl+Backspace in a text field deletes a word where that is what it does (not on macOS), so
/// this leaves the title first.
#[gpui::test]
fn the_delete_key_asks_and_enter_confirms(cx: &mut TestAppContext) {
    let (app, cx, f) = open(cx);
    press(cx, "tab");
    press(cx, "secondary-backspace");
    assert!(cx.debug_bounds("edit-delete-popover").is_some());
    press(cx, "escape");
    assert!(cx.debug_bounds("edit-delete-popover").is_none(), "Esc closes the confirmation");
    assert!(is_open(&app, cx), "and only the confirmation");
    press(cx, "secondary-backspace");
    press(cx, "secondary-enter");
    wait_io(cx);
    assert!(is_open(&app, cx) && stored(&f).is_some(), "the save key waits while the confirmation is open");
    press(cx, "enter");
    wait_io(cx);
    assert!(stored(&f).is_none());
    assert!(!is_open(&app, cx));
}

/// macOS clears the line with ⌘⌫ in a text field; in this dialog it asks to delete there too.
#[gpui::test]
fn on_macos_the_delete_key_asks_from_a_text_field(cx: &mut TestAppContext) {
    let (_app, cx, _f) = open(cx);
    cx.update(|_, cx| {
        cx.bind_keys([gpui::KeyBinding::new("cmd-backspace", gpui_component::input::DeleteToBeginningOfLine, Some("Input"))]);
        cx.bind_keys(crate::calendar::edit_dialog_keys(true));
    });
    press(cx, "cmd-backspace");
    assert!(cx.debug_bounds("edit-delete-popover").is_some());
}

#[gpui::test]
fn enter_never_closes_the_dialog_without_saving(cx: &mut TestAppContext) {
    let (app, cx, _f) = open(cx);
    press(cx, "enter");
    assert!(is_open(&app, cx), "from the title");
    press(cx, "tab");
    press(cx, "enter");
    assert!(is_open(&app, cx), "from the start time");
}

/// Tab goes down the dialog: start, end, break (and the usual ones), title, project, tags, memo, the buttons.
#[gpui::test]
fn tab_goes_from_top_to_bottom(cx: &mut TestAppContext) {
    let (app, cx, f) = open_with(cx, |db| {
        db.create_tag("調査", "#ef4444").unwrap();
    });
    let times = cx.debug_bounds("edit-times").unwrap();
    cx.simulate_click(gpui::point(times.left() + gpui::px(40.), times.bottom() - gpui::px(16.)), Modifiers::none());
    press(cx, "left");
    // Two digits of the hour move on to the minutes; the next Tab leaves the field.
    for key in ["0", "9", "tab", "1", "2", "tab"] {
        press(cx, key);
    }
    press(cx, "secondary-a");
    cx.simulate_input("15");
    // The usual breaks: 0, 30, 60.
    for _ in 0..3 {
        press(cx, "tab");
    }
    press(cx, "tab");
    press(cx, "secondary-a");
    cx.simulate_input("題");
    // The project button opens its list, and has the focus again once it closes.
    press(cx, "tab");
    press(cx, "enter");
    assert!(cx.debug_bounds("project-list").is_some(), "Enter presses the project button");
    press(cx, "escape");
    assert!(cx.debug_bounds("project-list").is_none() && is_open(&app, cx));
    // The tags are one stop: their search.
    press(cx, "tab");
    cx.simulate_input("調");
    press(cx, "enter");
    press(cx, "tab");
    cx.simulate_input("め");
    press(cx, "tab");
    press(cx, "shift-tab");
    cx.simulate_input("も");
    // 削除, キャンセル, 保存.
    press(cx, "tab");
    press(cx, "tab");
    press(cx, "tab");
    press(cx, "enter");
    wait_io(cx);
    assert!(!is_open(&app, cx), "saved from the button");
    let e = stored(&f).unwrap();
    assert_eq!((e.start, e.end, e.break_minutes, e.title.as_deref(), e.note.as_deref()), (at(9, 0), at(12, 0), 15, Some("題"), Some("めも")));
    let tags = f.db().tags().unwrap();
    let mut names: Vec<_> = e.tags.iter().map(|t| tags.iter().find(|x| x.id == t.tag_id).unwrap().name.as_str()).collect();
    names.sort();
    assert_eq!(names, vec!["定例", "調査"]);
}

/// Types the end time (two digits of the hour, then of the minutes).
fn type_end(cx: &mut VisualTestContext, hhmm: [&'static str; 4]) {
    let times = cx.debug_bounds("edit-times").expect("the time row");
    // The end is the second of the two time fields.
    cx.simulate_click(gpui::point(times.left() + gpui::px(80. + 12. + 40.), times.bottom() - gpui::px(16.)), Modifiers::none());
    press(cx, "left");
    for key in hhmm {
        press(cx, key);
    }
}

#[gpui::test]
fn the_time_row_says_how_long_was_worked(cx: &mut TestAppContext) {
    let (_app, cx, f) = open(cx);
    let row = cx.debug_bounds("edit-times").unwrap();
    let worked = cx.debug_bounds("edit-worked").expect("the time worked");
    assert!(worked.top() >= row.top() && worked.bottom() <= row.bottom() && worked.right() <= row.right(), "in the time row: {worked:?} {row:?}");
    type_end(cx, ["1", "2", "3", "0"]);
    click(cx, "edit-break-30");
    assert!(cx.debug_bounds("edit-worked").is_some());
    press(cx, "secondary-enter");
    wait_io(cx);
    let e = stored(&f).unwrap();
    assert_eq!((e.start, e.end, e.break_minutes), (at(10, 0), at(12, 30), 30));
}

#[gpui::test]
fn an_end_before_the_start_is_said_in_the_row_and_not_saved(cx: &mut TestAppContext) {
    let (app, cx, f) = open(cx);
    let row = cx.debug_bounds("edit-times").unwrap();
    type_end(cx, ["0", "9", "0", "0"]);
    let error = cx.debug_bounds("edit-times-error").expect("the error");
    assert!(cx.debug_bounds("edit-worked").is_none(), "in place of the time worked");
    assert!(error.top() >= row.top() && error.bottom() <= row.bottom() && error.right() <= row.right(), "in the time row: {error:?} {row:?}");
    assert_eq!(cx.debug_bounds("edit-times").unwrap(), row, "the row keeps its size");
    press(cx, "secondary-enter");
    click(cx, "edit-save");
    wait_io(cx);
    assert!(is_open(&app, cx), "neither the key nor the button saves");
    assert_eq!(stored(&f).unwrap().end, at(11, 0));
    // Put right, it saves. 00:00 is that day's 24:00.
    type_end(cx, ["0", "0", "0", "0"]);
    assert!(cx.debug_bounds("edit-times-error").is_none());
    click(cx, "edit-save");
    wait_io(cx);
    assert_eq!((is_open(&app, cx), stored(&f).unwrap().end), (false, at(0, 0) + chrono::Duration::days(1)));
}

/// Two more projects of Acme, Gamma (p3) and Delta (p4), with entries: the newest is Delta's,
/// then "a"'s Alpha, then Gamma's.
fn more_projects(db: &mut Db) {
    let now = track_core::time::now_db();
    for (id, name) in [("p3", "Gamma"), ("p4", "Delta")] {
        db.conn().execute(r##"INSERT INTO "Project"(id, clientId, name, color, createdAt) VALUES (?1, 'c1', ?2, '#64748b', ?3)"##, [id, name, &now]).unwrap();
    }
    insert_entry(db, "gamma", at(8, 0), at(9, 0), Some("p3"), "作業g");
    insert_entry(db, "delta", at(13, 0), at(14, 0), Some("p4"), "作業d");
}

/// Whether the highlighted row of the project list is `selector`.
fn is_active(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    let (Some(mark), Some(row)) = (cx.debug_bounds("project-active"), cx.debug_bounds(selector)) else { return false };
    row.contains(&mark.center())
}

#[gpui::test]
fn recently_used_projects_lead_the_list(cx: &mut TestAppContext) {
    let (_app, cx, _f) = open_with(cx, more_projects);
    click(cx, "edit-project-button");
    wait_io(cx);
    let top = |cx: &mut VisualTestContext, s: &'static str| cx.debug_bounds(s).unwrap_or_else(|| panic!("{s} not rendered")).top();
    let tops: Vec<_> = ["project-recent-p4", "project-recent-p1", "project-recent-p3", "project-p1", "project-p2", "project-none"].into_iter().map(|s| top(cx, s)).collect();
    assert!(tops.is_sorted(), "newest first, then everything by client: {tops:?}");
    cx.simulate_input("a");
    assert!(cx.debug_bounds("project-recent-p4").is_none(), "searching shows only the matches");
}

#[gpui::test]
fn the_arrows_and_enter_pick_a_project_in_the_dialog(cx: &mut TestAppContext) {
    let (app, cx, f) = open_with(cx, more_projects);
    click(cx, "edit-project-button");
    wait_io(cx);
    assert!(cx.debug_bounds("project-active").is_none(), "nothing highlighted at first");
    press(cx, "enter");
    assert!(cx.debug_bounds("project-list").is_some(), "so Enter picks nothing");
    press(cx, "up");
    assert!(is_active(cx, "project-none"), "up from the top goes round to the end");
    for _ in 0..4 {
        press(cx, "down");
    }
    assert!(is_active(cx, "project-p1"), "through the recent ones into the clients");
    press(cx, "down");
    assert!(is_active(cx, "project-p2"));
    press(cx, "enter");
    assert!(cx.debug_bounds("project-list").is_none() && is_open(&app, cx), "picked: the list closes, the dialog stays");
    press(cx, "secondary-enter");
    wait_io(cx);
    assert_eq!(stored(&f).unwrap().project_id.as_deref(), Some("p2"));
}

#[gpui::test]
fn enter_takes_the_first_match_of_what_was_typed(cx: &mut TestAppContext) {
    let (_app, cx, f) = open_with(cx, more_projects);
    click(cx, "edit-project-button");
    cx.simulate_input("zzz");
    press(cx, "enter");
    assert!(cx.debug_bounds("project-list").is_some(), "no match: nothing is picked");
    press(cx, "secondary-a");
    cx.simulate_input("gam");
    assert!(is_active(cx, "project-p3"));
    press(cx, "enter");
    // Opened again, the list starts over.
    click(cx, "edit-project-button");
    assert!(cx.debug_bounds("project-p1").is_some() && cx.debug_bounds("project-active").is_none());
    press(cx, "escape");
    press(cx, "secondary-enter");
    wait_io(cx);
    assert_eq!(stored(&f).unwrap().project_id.as_deref(), Some("p3"));
}

/// The popover for a new entry shares the list, and its keys.
#[gpui::test]
fn a_new_entry_picks_its_project_with_the_same_keys(cx: &mut TestAppContext) {
    let (_app, cx, f) = setup_with(cx, more_projects);
    let b = cx.debug_bounds("entry-a").expect("entry block");
    let from = gpui::point(b.center().x, b.bottom() + b.size.height / 4.);
    let to = gpui::point(from.x, from.y + b.size.height / 2.);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    wait_io(cx);
    assert!(cx.debug_bounds("project-recent-p4").is_some());
    press(cx, "down");
    assert!(is_active(cx, "project-recent-p4"));
    press(cx, "enter");
    cx.simulate_input("新しい作業");
    press(cx, "secondary-enter");
    wait_io(cx);
    let made = f.db().entries(at(0, 0), at(23, 0)).unwrap().into_iter().find(|e| e.title.as_deref() == Some("新しい作業")).expect("made");
    assert_eq!(made.project_id.as_deref(), Some("p4"));
}

/// Tags 会議 (g1), 調査 (g2) and 調整 (g3), beside 定例 (t1), which is Alpha's own.
fn more_tags(db: &mut Db) {
    let now = track_core::time::now_db();
    for (id, name) in [("g1", "会議"), ("g2", "調査"), ("g3", "調整")] {
        db.conn().execute(r##"INSERT INTO "Tag"(id, name, color, createdAt) VALUES (?1, ?2, '#64748b', ?3)"##, [id, name, &now]).unwrap();
    }
}

fn tag_names(f: &Fixture) -> Vec<String> {
    let tags = f.db().tags().unwrap();
    let mut names: Vec<_> = stored(f).unwrap().tags.iter().map(|t| tags.iter().find(|x| x.id == t.tag_id).unwrap().name.clone()).collect();
    names.sort();
    names
}

#[gpui::test]
fn typing_narrows_the_tags_and_enter_turns_one_on(cx: &mut TestAppContext) {
    let (app, cx, f) = open_with(cx, more_tags);
    click(cx, "edit-tag-query");
    cx.simulate_input("調");
    assert!(cx.debug_bounds("edit-tag-g1").is_none() && cx.debug_bounds("edit-tag-t1").is_none(), "only the matches");
    let active = |cx: &mut VisualTestContext, s: &'static str| cx.debug_bounds(s).unwrap().contains(&cx.debug_bounds("edit-tag-active").unwrap().center());
    // (In the order of their names' code points: 調整, 調査 as the DB sorts them.)
    let (first, second) = if cx.debug_bounds("edit-tag-g2").unwrap().left() < cx.debug_bounds("edit-tag-g3").unwrap().left() { ("edit-tag-g2", "edit-tag-g3") } else { ("edit-tag-g3", "edit-tag-g2") };
    assert!(active(cx, first));
    press(cx, "down");
    assert!(active(cx, second));
    press(cx, "enter");
    assert!(cx.debug_bounds("edit-tag-g1").is_some(), "the search starts over");
    // Esc empties the search, and only then closes the dialog.
    cx.simulate_input("会");
    press(cx, "escape");
    assert!(is_open(&app, cx) && cx.debug_bounds("edit-tag-g2").is_some());
    click(cx, "edit-tag-g1");
    press(cx, "secondary-enter");
    wait_io(cx);
    let picked = if second == "edit-tag-g2" { "調査" } else { "調整" };
    assert_eq!(tag_names(&f), vec!["会議", "定例", picked]);
}

#[gpui::test]
fn a_new_tag_is_made_from_what_was_typed(cx: &mut TestAppContext) {
    let (app, cx, f) = open_with(cx, more_tags);
    click(cx, "edit-tag-query");
    cx.simulate_input("調査");
    assert!(cx.debug_bounds("edit-tag-create").is_none(), "there is one called that");
    press(cx, "secondary-a");
    cx.simulate_input("調査の続き");
    assert!(cx.debug_bounds("edit-tag-create").is_some());
    press(cx, "enter");
    wait_io(cx);
    let made = f.db().tags().unwrap().into_iter().find(|t| t.name == "調査の続き").expect("made at once");
    assert!(cx.debug_bounds(Box::leak(format!("edit-tag-{}", made.id).into_boxed_str())).is_some(), "among the tags now");
    assert!(app.read_with(cx, |a, cx| a.state.read(cx).data.as_ref().unwrap().tags.iter().any(|t| t.id == made.id)), "and for the rest of the app");
    press(cx, "secondary-enter");
    wait_io(cx);
    assert_eq!(tag_names(&f), vec!["定例", "調査の続き"]);
}

#[gpui::test]
fn a_tag_that_cannot_be_made_is_said_in_the_dialog(cx: &mut TestAppContext) {
    let (app, cx, f) = open(cx);
    click(cx, "edit-tag-query");
    cx.simulate_input(&"あ".repeat(51));
    click(cx, "edit-tag-create");
    wait_io(cx);
    assert!(cx.debug_bounds("candidate-error").is_some() && is_open(&app, cx));
    assert_eq!(f.db().tags().unwrap().len(), 1);
}

/// The project's own tags come first and cannot be taken off here.
#[gpui::test]
fn the_projects_own_tags_come_first(cx: &mut TestAppContext) {
    let (_app, cx, f) = open_with(cx, more_tags);
    let own = cx.debug_bounds("edit-tag-t1").unwrap();
    for other in ["edit-tag-g1", "edit-tag-g2", "edit-tag-g3"] {
        assert!(own.left() < cx.debug_bounds(other).unwrap().left());
    }
    click(cx, "edit-tag-t1");
    click(cx, "edit-tag-query");
    press(cx, "down");
    press(cx, "enter");
    click(cx, "edit-save");
    wait_io(cx);
    let names = tag_names(&f);
    assert!(names.contains(&"定例".to_string()) && names.len() == 2, "the highlight passes it by: {names:?}");
}

/// The times come first; every field starts and ends on the same lines, with controls of one height.
#[gpui::test]
fn the_fields_line_up_under_the_times(cx: &mut TestAppContext) {
    let (_app, cx, _f) = open_with(cx, more_tags);
    let fields: Vec<_> = ["edit-times", "edit-title", "edit-project-button", "edit-tag-field", "edit-note", "edit-save"].into_iter().map(|s| (s, cx.debug_bounds(s).unwrap_or_else(|| panic!("{s} not rendered")))).collect();
    for pair in fields.windows(2) {
        assert!(pair[0].1.bottom() < pair[1].1.top(), "{} above {}", pair[0].0, pair[1].0);
    }
    let (_, times) = fields[0];
    for (name, b) in &fields[..5] {
        assert_eq!((b.left(), b.right()), (times.left(), times.right()), "{name}");
    }
    // A label (20px), the space under it, and the control.
    let control = cx.debug_bounds("edit-tag-query").unwrap().size.height;
    assert_eq!(cx.debug_bounds("edit-project-button").unwrap().size.height, control);
    assert_eq!(cx.debug_bounds("edit-title").unwrap().size.height, times.size.height, "the break buttons are no taller");
}

/// Presses beside the dialog, in the left margin of the window.
fn press_outside(cx: &mut VisualTestContext) {
    let dialog = cx.debug_bounds("dialog-0").expect("the dialog");
    cx.simulate_click(gpui::point(dialog.left() / 2., dialog.center().y), Modifiers::none());
    cx.run_until_parked();
}

/// Presses the × at the dialog's top right.
fn press_close(cx: &mut VisualTestContext) {
    let dialog = cx.debug_bounds("dialog-0").expect("the dialog");
    cx.simulate_click(gpui::point(dialog.right() - gpui::px(20.), dialog.top() + gpui::px(20.)), Modifiers::none());
    cx.run_until_parked();
}

fn asks(cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds("edit-leave-popover").is_some()
}

#[gpui::test]
fn an_unchanged_dialog_closes_without_asking(cx: &mut TestAppContext) {
    let (app, cx, _f) = open(cx);
    for close in [|cx: &mut VisualTestContext| press(cx, "escape"), press_close, press_outside] {
        close(cx);
        assert!(!is_open(&app, cx));
        wait_io(cx);
        open_edit(cx);
        assert!(is_open(&app, cx));
    }
    // An edit taken back by hand is no change.
    cx.simulate_input("題");
    press(cx, "backspace");
    press(cx, "escape");
    assert!(!is_open(&app, cx));
}

#[gpui::test]
fn closing_with_something_changed_asks_first(cx: &mut TestAppContext) {
    let (app, cx, f) = open(cx);
    let button = cx.debug_bounds("edit-cancel").unwrap();
    press(cx, "end");
    cx.simulate_input("の続き");
    for close in [|cx: &mut VisualTestContext| press(cx, "escape"), press_close, press_outside] {
        close(cx);
        assert!(asks(cx) && is_open(&app, cx));
        let pop = cx.debug_bounds("edit-leave-popover").unwrap();
        assert!(pop.bottom() <= button.top() && (pop.right() - button.right()).abs() < gpui::px(24.), "above キャンセル: {pop:?} {button:?}");
        assert_eq!(cx.debug_bounds("edit-cancel").unwrap(), button, "the question does not move the dialog");
        click(cx, "edit-leave-back");
        assert!(!asks(cx) && is_open(&app, cx), "編集に戻る goes back to the dialog");
    }
    press(cx, "escape");
    press(cx, "enter");
    wait_io(cx);
    assert!(!is_open(&app, cx), "Enter closes it");
    assert_eq!(stored(&f).unwrap().title.as_deref(), Some("作業a"), "nothing is saved");
}

/// Esc twice is back at the field, with what was typed.
#[gpui::test]
fn escape_goes_back_from_the_question(cx: &mut TestAppContext) {
    let (app, cx, f) = open(cx);
    press(cx, "end");
    cx.simulate_input("の");
    press(cx, "escape");
    press(cx, "escape");
    assert!(!asks(cx) && is_open(&app, cx));
    cx.simulate_input("続き");
    press(cx, "escape");
    press(cx, "secondary-enter");
    wait_io(cx);
    assert!(!is_open(&app, cx), "the save key saves from the question too");
    assert_eq!(stored(&f).unwrap().title.as_deref(), Some("作業aの続き"));
}

#[gpui::test]
fn cancel_closes_at_once_even_with_something_changed(cx: &mut TestAppContext) {
    let (app, cx, f) = open(cx);
    cx.simulate_input("題");
    click(cx, "edit-cancel");
    assert!(!is_open(&app, cx) && !asks(cx));
    assert_eq!(stored(&f).unwrap().title.as_deref(), Some("作業a"));
}

type Change = fn(&mut VisualTestContext);

/// Every field counts: the times, the break, the project, a tag and the memo.
#[gpui::test]
fn a_change_in_any_field_asks(cx: &mut TestAppContext) {
    let (app, cx, _f) = open_with(cx, |db| {
        more_projects(db);
        more_tags(db);
    });
    let changes: [(&str, Change); 5] = [
        ("time", |cx| type_end(cx, ["1", "2", "0", "0"])),
        ("break", |cx| click(cx, "edit-break-30")),
        ("project", |cx| {
            click(cx, "edit-project-button");
            cx.simulate_input("gam");
            press(cx, "enter");
        }),
        ("tag", |cx| click(cx, "edit-tag-g1")),
        ("memo", |cx| {
            let note = cx.debug_bounds("edit-note").unwrap();
            cx.simulate_click(note.center(), Modifiers::none());
            cx.simulate_input("め");
        }),
    ];
    for (name, change) in changes {
        change(cx);
        press(cx, "escape");
        assert!(asks(cx) && is_open(&app, cx), "{name}");
        click(cx, "edit-leave-confirm");
        assert!(!is_open(&app, cx), "{name}");
        wait_io(cx);
        open_edit(cx);
    }
}

/// A press outside while the delete confirmation is open does not drop what was typed either.
#[gpui::test]
fn a_press_outside_the_delete_confirmation_asks_too(cx: &mut TestAppContext) {
    let (app, cx, f) = open(cx);
    cx.simulate_input("題");
    click(cx, "edit-delete");
    press_outside(cx);
    assert!(cx.debug_bounds("edit-delete-popover").is_none() && asks(cx) && is_open(&app, cx));
    press(cx, "enter");
    wait_io(cx);
    assert!(stored(&f).is_some(), "Enter answers the question that is open, not the deletion");
}
