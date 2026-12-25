use crate::core::interaction::DragState;
use crate::testing::{Fixture, insert_entry, open_app_db, wait_io};
use chrono::{Local, NaiveDate, TimeZone};
use gpui::{Modifiers, MouseButton, TestAppContext, point, px};

/// Pixels per hour at the default zoom.
const HOUR: f32 = crate::core::geometry::ZOOM_LEVELS[crate::core::geometry::DEFAULT_ZOOM];

fn day(d: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(2026, 11, d).unwrap()
}

fn at(d: u32, h: u32, m: u32) -> chrono::DateTime<chrono::Utc> {
    Local.with_ymd_and_hms(2026, 11, d, h, m, 0).unwrap().to_utc()
}

/// Calendar on 2026-11-12 (Thu, 稼働日 → Mon 9 .. Fri 13) with entry "a" (10:00–11:00, Alpha).
/// Older entries give the picker title suggestions: Alpha 「定例会議」(newest) 「定例レビュー」「設計」,
/// no project 「ていれい会議」「設計」.
fn setup(cx: &mut TestAppContext) -> (gpui::Entity<crate::app::TrackApp>, &mut gpui::VisualTestContext, Fixture) {
    let (app, vcx, f) = open_app_db(
        cx,
        |db| {
            insert_entry(db, "a", at(12, 10, 0), at(12, 11, 0), Some("p1"), "作業a");
            insert_entry(db, "t3", local_day(2, 9), local_day(2, 10), Some("p1"), "設計");
            insert_entry(db, "t2", local_day(3, 9), local_day(3, 10), Some("p1"), "定例レビュー");
            insert_entry(db, "t1", local_day(4, 9), local_day(4, 10), Some("p1"), "定例会議");
            insert_entry(db, "n2", local_day(2, 11), local_day(2, 12), None, "設計");
            insert_entry(db, "n1", local_day(3, 11), local_day(3, 12), None, "ていれい会議");
        },
    );
    app.update(vcx, |a, cx| {
        a.calendar.update(cx, |c, cx| {
            c.anchor = day(12);
            cx.notify();
        })
    });
    wait_io(vcx);
    (app, vcx, f)
}

fn local_day(d: u32, h: u32) -> chrono::DateTime<chrono::Utc> {
    at(d, h, 0)
}

fn stored(f: &Fixture, id: &str) -> Option<track_core::model::TimeEntry> {
    f.db().entry(id).unwrap()
}

fn click(cx: &mut gpui::VisualTestContext, selector: &'static str) {
    let b = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} not rendered"));
    cx.simulate_click(b.center(), Modifiers::none());
}

#[gpui::test]
fn drag_on_empty_space_opens_picker_placeholder(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let b = cx.debug_bounds("entry-a").expect("entry block");
    let x = b.center().x;
    let start = point(x, b.origin.y + px(HOUR * 3.));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(point(x, start.y + px(HOUR)), Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(point(x, start.y + px(HOUR)), MouseButton::Left, Modifiers::none());
    let drag = app.read_with(cx, |a, cx| a.calendar.read(cx).drag.clone());
    let DragState::Picking { day_index, start_min, end_min } = drag else { panic!("expected Picking, got {drag:?}") };
    assert_eq!(day_index, 3);
    assert_eq!(end_min - start_min, 60);
    cx.simulate_keystrokes("escape");
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).drag.clone()), DragState::Idle);
}

fn drag_entry_one_column_right_and_30_minutes_down(cx: &mut gpui::VisualTestContext) {
    let b = cx.debug_bounds("entry-a").expect("entry block");
    let grab = b.center();
    cx.simulate_mouse_down(grab, MouseButton::Left, Modifiers::none());
    let col_w = b.size.width + px(6.);
    let to = point(grab.x + col_w, grab.y + px(HOUR / 2.));
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
}

#[gpui::test]
fn moving_entry_across_days_is_saved(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    drag_entry_one_column_right_and_30_minutes_down(cx);
    wait_io(cx);
    let e = stored(&f, "a").unwrap();
    assert_eq!((e.start, e.end), (at(13, 10, 30), at(13, 11, 30)));
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).cache.get("a").map(|e| e.start)), Some(at(13, 10, 30)));
}

#[gpui::test]
fn moving_entry_rolls_back_when_saving_fails(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    f.data.fail_ops(&["update_entry"]);
    drag_entry_one_column_right_and_30_minutes_down(cx);
    wait_io(cx);
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).cache.get("a").map(|e| e.start)), Some(at(12, 10, 0)));
    assert_eq!(stored(&f, "a").unwrap().start, at(12, 10, 0));
}

#[gpui::test]
fn resize_bottom_edge_extends_entry(cx: &mut TestAppContext) {
    let (_app, cx, f) = setup(cx);
    let b = cx.debug_bounds("entry-a").expect("entry block");
    let edge = point(b.center().x, b.origin.y + b.size.height - px(2.));
    cx.simulate_mouse_down(edge, MouseButton::Left, Modifiers::none());
    let to = point(edge.x, edge.y + px(HOUR / 2.));
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    wait_io(cx);
    let e = stored(&f, "a").unwrap();
    assert_eq!((e.start, e.end), (at(12, 10, 0), at(12, 11, 30)));
}

#[gpui::test]
fn delete_key_removes_entry(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    let b = cx.debug_bounds("entry-a").expect("entry block");
    cx.simulate_click(b.center(), Modifiers::none());
    cx.simulate_keystrokes("backspace");
    wait_io(cx);
    assert!(stored(&f, "a").is_none());
    assert!(app.read_with(cx, |a, cx| a.calendar.read(cx).cache.get("a").is_none()));
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).selected.clone()), Vec::<String>::new());
}

#[gpui::test]
fn delete_restores_entry_when_saving_fails(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    f.data.fail_ops(&["delete_entry"]);
    let b = cx.debug_bounds("entry-a").expect("entry block");
    cx.simulate_click(b.center(), Modifiers::none());
    cx.simulate_keystrokes("backspace");
    wait_io(cx);
    assert!(app.read_with(cx, |a, cx| a.calendar.read(cx).cache.get("a").is_some()));
    assert!(stored(&f, "a").is_some());
}

fn drag_create_one_hour(cx: &mut gpui::VisualTestContext) {
    let b = cx.debug_bounds("entry-a").expect("entry block");
    let start = point(b.center().x, b.origin.y + px(HOUR * 3.)); // 10:00 entry → 13:xx area
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(point(start.x, start.y + px(HOUR)), Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(point(start.x, start.y + px(HOUR)), MouseButton::Left, Modifiers::none());
}

/// Entries on the 12th other than the fixture's "a".
fn created_on_12th(f: &Fixture) -> Vec<track_core::model::TimeEntry> {
    f.db().entries(at(12, 0, 0), at(13, 0, 0)).unwrap().into_iter().filter(|e| e.id != "a").collect()
}

#[gpui::test]
fn picker_creates_entry_with_project_title_and_locked_tag(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    drag_create_one_hour(cx);
    assert!(cx.debug_bounds("project-picker").is_some(), "picker shown");
    click(cx, "project-p1");
    wait_io(cx); // titles
    cx.simulate_input("定例");
    cx.simulate_keystrokes("down enter"); // first suggestion → 定例会議
    cx.simulate_keystrokes("secondary-enter");
    wait_io(cx);
    let created = created_on_12th(&f);
    assert_eq!(created.len(), 1);
    let e = &created[0];
    assert_eq!(e.project_id.as_deref(), Some("p1"));
    assert_eq!(e.title.as_deref(), Some("定例会議"));
    assert_eq!(e.tags.iter().map(|t| t.tag_id.as_str()).collect::<Vec<_>>(), vec!["t1"]); // Alpha's project tag is locked on
    assert_eq!((e.end - e.start).num_minutes(), 60);
    assert!(app.read_with(cx, |a, cx| a.calendar.read(cx).picker.is_none()));
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).drag.clone()), DragState::Idle);
}

#[gpui::test]
fn picker_ignores_enter_while_ime_is_composing(cx: &mut TestAppContext) {
    // The composing text 「てい」 prefixes a suggestion, so without the guard Enter would accept it.
    let (app, cx, f) = setup(cx);
    drag_create_one_hour(cx);
    click(cx, "project-none");
    wait_io(cx);
    cx.simulate_keystrokes("down"); // highlight first suggestion
    let picker = app.read_with(cx, |a, cx| a.calendar.read(cx).picker.as_ref().unwrap().0.clone());
    let title = picker.read_with(cx, |p, _| p.title_state());
    cx.update(|window, cx| {
        use gpui::EntityInputHandler;
        title.update(cx, |s, cx| s.replace_and_mark_text_in_range(None, "てい", None, window, cx));
    });
    cx.simulate_keystrokes("enter");
    cx.simulate_keystrokes("secondary-enter");
    wait_io(cx);
    let created = created_on_12th(&f);
    assert!(created.iter().all(|e| e.title.as_deref() != Some("ていれい会議")), "{created:?}");
}

#[gpui::test]
fn picker_escape_cancels(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    drag_create_one_hour(cx);
    cx.simulate_keystrokes("escape");
    assert!(app.read_with(cx, |a, cx| a.calendar.read(cx).picker.is_none()));
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).drag.clone()), DragState::Idle);
}

/// The focus is on the calendar itself, where ⌫ and the arrow keys act on the selection.
fn calendar_focused(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext) -> bool {
    cx.update(|w, cx| gpui::Focusable::focus_handle(app.read(cx).calendar.read(cx), cx).is_focused(w))
}

fn anchor(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext) -> NaiveDate {
    app.read_with(cx, |a, cx| a.calendar.read(cx).anchor)
}

/// Leaving the calendar takes the element with the focus off the screen; the shortcuts go on
/// working, time after time.
#[gpui::test]
fn shortcuts_work_after_leaving_a_clicked_calendar(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    for _ in 0..2 {
        click(cx, "entry-a");
        assert!(calendar_focused(&app, cx));
        cx.simulate_keystrokes("secondary-2");
        wait_io(cx);
        let before = app.read_with(cx, |a, cx| a.reports.read(cx).anchor);
        cx.simulate_keystrokes("secondary-[");
        assert_eq!(app.read_with(cx, |a, cx| a.reports.read(cx).anchor), before - chrono::Duration::days(7), "⌘[ moves the reports");
        cx.simulate_keystrokes("secondary-1");
        wait_io(cx);
        cx.simulate_keystrokes("secondary-]");
        assert_eq!(anchor(&app, cx), day(19), "⌘] moves the calendar");
        cx.simulate_keystrokes("secondary-[");
        wait_io(cx);
    }
}

#[gpui::test]
fn shortcuts_work_after_escape_closes_the_picker(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    drag_create_one_hour(cx);
    cx.simulate_keystrokes("escape");
    assert!(app.read_with(cx, |a, cx| a.calendar.read(cx).picker.is_none()));
    assert!(calendar_focused(&app, cx), "the calendar gets the focus back");
    cx.simulate_keystrokes("secondary-]");
    assert_eq!(anchor(&app, cx), day(19));
}

#[gpui::test]
fn shortcuts_work_after_moving_the_period_with_the_picker_open(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    drag_create_one_hour(cx);
    cx.simulate_keystrokes("secondary-]");
    assert!(app.read_with(cx, |a, cx| a.calendar.read(cx).picker.is_none()));
    assert_eq!(anchor(&app, cx), day(19));
    assert!(calendar_focused(&app, cx), "the calendar gets the focus back");
    cx.simulate_keystrokes("secondary-[");
    assert_eq!(anchor(&app, cx), day(12));
}

/// The dialog gives the focus back by itself once it has faded out.
#[gpui::test]
fn shortcuts_work_after_escape_closes_the_edit_dialog(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    click(cx, "entry-a");
    app.update_in(cx, |a, w, cx| a.calendar.update(cx, |c, cx| c.open_edit("a", w, cx)));
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).editing.clone()), None);
    assert!(calendar_focused(&app, cx), "the calendar gets the focus back");
    cx.simulate_keystrokes("secondary-]");
    assert_eq!(anchor(&app, cx), day(19));
}

#[gpui::test]
fn edit_dialog_saves_changes(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    let b = cx.debug_bounds("entry-a").expect("entry block");
    cx.simulate_click(b.center(), Modifiers::none());
    assert_eq!(cx.debug_bounds("entry-a"), Some(b), "selecting must not change the block's geometry");
    cx.simulate_mouse_move(b.center(), None, Modifiers::none());
    cx.simulate_event(gpui::MouseDownEvent { button: MouseButton::Left, position: b.center(), modifiers: Modifiers::none(), click_count: 2, first_mouse: false });
    cx.simulate_event(gpui::MouseUpEvent { button: MouseButton::Left, position: b.center(), modifiers: Modifiers::none(), click_count: 2 });
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).editing.clone()), Some("a".into()));
    cx.simulate_keystrokes("secondary-a");
    cx.simulate_input("新タイトル");
    click(cx, "edit-project-button");
    click(cx, "project-p2");
    click(cx, "edit-save");
    wait_io(cx);
    let e = stored(&f, "a").unwrap();
    assert_eq!(e.title.as_deref(), Some("新タイトル"));
    assert_eq!(e.project_id.as_deref(), Some("p2"));
    assert_eq!((e.note.clone(), e.break_minutes, e.start), (None, 0, at(12, 10, 0)));
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).editing.clone()), None);
}

fn open_entry_a(cx: &mut gpui::VisualTestContext) {
    let position = cx.debug_bounds("entry-a").expect("entry block").center();
    cx.simulate_mouse_move(position, None, Modifiers::none());
    cx.simulate_event(gpui::MouseDownEvent { button: MouseButton::Left, position, modifiers: Modifiers::none(), click_count: 2, first_mouse: false });
    cx.simulate_event(gpui::MouseUpEvent { button: MouseButton::Left, position, modifiers: Modifiers::none(), click_count: 2 });
}

/// Alpha's own tag (定例) goes on an entry with the project, and off again with it; a tag chosen
/// by hand stays.
#[gpui::test]
fn moving_an_entry_to_another_project_drops_the_old_ones_own_tags(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    let tag = f.db().create_tag("調査", "#64748b").unwrap();
    f.db().update_entry("a", track_core::model::EntryPatch { tag_ids: Some(vec!["t1".into(), tag.clone()]), ..Default::default() }).unwrap();
    app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.reload(cx)));
    wait_io(cx);
    let tags = |f: &Fixture| stored(f, "a").unwrap().tags.into_iter().map(|t| t.tag_id).collect::<Vec<_>>();
    // Saved under the same project, both stay.
    open_entry_a(cx);
    click(cx, "edit-save");
    wait_io(cx);
    assert_eq!(tags(&f).len(), 2);
    open_entry_a(cx);
    click(cx, "edit-project-button");
    click(cx, "project-p2");
    click(cx, "edit-save");
    wait_io(cx);
    assert_eq!(stored(&f, "a").unwrap().project_id.as_deref(), Some("p2"));
    assert_eq!(tags(&f), vec![tag]);
}

/// The project list leaves archived projects out, but an entry of one still says which it is and
/// keeps that project's own tag.
#[gpui::test]
fn an_entry_of_an_archived_project_still_shows_it(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    f.db().update_entry("a", track_core::model::EntryPatch { tag_ids: Some(vec!["t1".into()]), ..Default::default() }).unwrap();
    f.db().update_project("p1", track_core::model::ProjectPatch { archived: Some(true), ..Default::default() }).unwrap();
    app.update(cx, |a, cx| a.state.update(cx, |s, cx| s.refresh_all(cx)));
    wait_io(cx);
    open_entry_a(cx);
    let form = app.read_with(cx, |a, cx| a.calendar.read(cx).edit_form.clone()).expect("the open form");
    assert_eq!(form.read_with(cx, |f, _| f.project_label()), "Acme / Alpha");
    click(cx, "edit-save");
    wait_io(cx);
    let e = stored(&f, "a").unwrap();
    assert_eq!((e.project_id.as_deref(), e.tags.len()), (Some("p1"), 1));
}

#[gpui::test]
fn changing_period_mid_drag_cancels_instead_of_saving_elsewhere(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    let b = cx.debug_bounds("entry-a").expect("entry block");
    cx.simulate_mouse_down(b.center(), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(point(b.center().x, b.center().y + px(HOUR / 2.)), Some(MouseButton::Left), Modifiers::none());
    cx.simulate_keystrokes("secondary-]");
    cx.simulate_mouse_up(point(b.center().x, b.center().y + px(HOUR / 2.)), MouseButton::Left, Modifiers::none());
    wait_io(cx);
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).drag.clone()), DragState::Idle);
    let e = stored(&f, "a").unwrap();
    assert_eq!((e.start, e.end), (at(12, 10, 0), at(12, 11, 0)), "no save after navigating away");
}

/// The hover time pill sits left of the line, on one line.
#[gpui::test]
fn hover_time_label_is_one_line_left_of_the_line(cx: &mut TestAppContext) {
    let (_app, cx, _f) = setup(cx);
    let b = cx.debug_bounds("entry-a").expect("entry block");
    let at = point(b.center().x, b.origin.y + px(HOUR * 3.));
    cx.simulate_mouse_move(at, None, Modifiers::none());
    let label = cx.debug_bounds("hover-time").expect("hover label");
    assert!(label.size.height <= px(16.), "single line, got {:?}", label.size);
    assert!(label.size.width >= px(24.), "fits HH:MM, got {:?}", label.size);
}

fn visible_days(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext) -> Vec<NaiveDate> {
    cx.update(|w, cx| app.read(cx).calendar.read(cx).days(w, cx))
}

#[gpui::test]
fn visible_total_counts_only_shown_days(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    let days = visible_days(&app, cx);
    let total = |app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext, days: &[NaiveDate]| app.read_with(cx, |a, cx| a.calendar.read(cx).visible_total_minutes(days));
    assert_eq!(total(&app, cx, &days), 60, "only entry a (12th) is in the shown week");
    insert_entry(&f.db(), "late", at(12, 23, 0), at(13, 0, 0), None, "深夜");
    insert_entry(&f.db(), "before", at(8, 23, 0), at(9, 0, 0), None, "前週");
    app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.reload(cx)));
    wait_io(cx);
    assert_eq!(total(&app, cx, &days), 120, "an entry ending at midnight counts on its day; the day before the range does not");
}

#[gpui::test]
fn selection_label_shows_title_and_span(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).selection_label()), None);
    click(cx, "entry-a");
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).selection_label()), Some("作業a 10:00–11:00（1:00）".into()));
    cx.simulate_keystrokes("escape");
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).selection_label()), None);
}

#[gpui::test]
fn status_bar_shows_calendar_total(cx: &mut TestAppContext) {
    let (_app, cx, _f) = setup(cx);
    let bar = cx.debug_bounds("status-bar").expect("status bar");
    let total = cx.debug_bounds("status-total").expect("calendar total in the status bar");
    assert!(bar.contains(&total.center()));
}

#[gpui::test]
fn selection_leaves_the_status_bar_when_off_screen(cx: &mut TestAppContext) {
    let (_app, cx, _f) = setup(cx);
    click(cx, "entry-a");
    assert!(cx.debug_bounds("status-selection").is_some());
    cx.simulate_keystrokes("secondary-]");
    wait_io(cx);
    assert!(cx.debug_bounds("status-selection").is_none(), "the selected entry is not on screen any more");
}

/// At the default (middle) zoom a 15-minute entry shows one full line: border 2 + padding 8 + line 15.
#[gpui::test]
fn fifteen_minute_entry_fits_one_line_at_default_zoom(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    insert_entry(&f.db(), "q", at(12, 14, 0), at(12, 14, 15), None, "短い作業");
    app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.reload(cx)));
    wait_io(cx);
    let h = cx.debug_bounds("entry-q").expect("15-minute entry").size.height;
    assert!(h >= px(25.), "one line needs 25px, got {h:?}");
}

/// Title with the duration at its right end, then project below, left-aligned; no time range.
#[gpui::test]
fn entry_block_puts_duration_beside_title_and_project_below(cx: &mut TestAppContext) {
    let (_app, cx, _f) = setup(cx);
    let get = |cx: &mut gpui::VisualTestContext, s: &'static str| cx.debug_bounds(s).unwrap_or_else(|| panic!("{s}"));
    let (title, dur, project) = (get(cx, "entry-a-title"), get(cx, "entry-a-duration"), get(cx, "entry-a-project"));
    let block = get(cx, "entry-a");
    assert!((dur.center().y - title.center().y).abs() <= px(2.), "duration on the title's line: {title:?} {dur:?}");
    assert!(dur.origin.x >= title.origin.x + title.size.width - px(1.), "duration right of the title");
    assert!(block.origin.x + block.size.width - (dur.origin.x + dur.size.width) <= px(12.), "duration at the right end");
    assert!(project.origin.y >= title.origin.y + title.size.height - px(1.), "project below the title");
    assert!((project.origin.x - title.origin.x).abs() <= px(1.), "project left-aligned with the title");
    assert!(cx.debug_bounds("entry-a-span").is_none(), "no start–end time in the block");
}

#[gpui::test]
fn calendar_durations_follow_the_report_style(cx: &mut TestAppContext) {
    use crate::persist::DurationStyle;
    let (app, cx, _f) = setup(cx);
    for (style, want) in [(DurationStyle::Decimal, "1.5h"), (DurationStyle::HoursMinutes, "1h 30m")] {
        app.update(cx, |a, cx| a.state.update(cx, |s, _| s.update_persist(|p| p.duration_style = style)));
        assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).duration(90, cx)), want);
    }
}

#[gpui::test]
fn the_day_header_is_one_row_and_zoom_sits_in_the_toolbar(cx: &mut TestAppContext) {
    let (_app, cx, _f) = setup(cx);
    let header = cx.debug_bounds("day-header").expect("day header");
    assert!(header.size.height <= px(40.), "{:?}", header.size.height);
    let zoom = cx.debug_bounds("zoom-in").expect("zoom button");
    assert!(zoom.bottom() <= header.top(), "zoom is in the toolbar above the header");
}

#[gpui::test]
fn a_narrow_short_block_still_shows_its_title(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    // Three 15-minute entries side by side on Thursday: each is narrow.
    for id in ["n-a", "n-b", "n-c"] {
        insert_entry(&f.db(), id, at(12, 10, 0), at(12, 10, 15), Some("p1"), "狭いエントリー");
    }
    app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.reload(cx)));
    wait_io(cx);
    let title = cx.debug_bounds("entry-n-b-title").expect("title rendered");
    assert!(title.size.height >= px(10.), "{:?}", title.size);
}

/// A line under the title that does not fit is left out, never cut (`entry-…-project` used to be
/// squeezed to its letters' tops), at every zoom and however far the calendar is scrolled.
#[gpui::test]
fn lines_under_a_title_are_whole_or_left_out(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    // Wednesday, one under another: 15 minutes to 2 hours, all with a tag.
    let ids = [("w15", "entry-w15", 9, 15), ("w30", "entry-w30", 10, 30), ("w45", "entry-w45", 11, 45), ("w60", "entry-w60", 12, 60), ("w90", "entry-w90", 13, 90), ("w120", "entry-w120", 15, 120)];
    for (id, _, hour, minutes) in ids {
        insert_entry(&f.db(), id, at(11, hour, 0), at(11, hour, 0) + chrono::Duration::minutes(minutes), Some("p1"), "作業");
        f.db().conn().execute(r#"INSERT INTO "TagOnEntry"(id, tagId, entryId) VALUES ('l-' || ?1, 't1', ?1)"#, [id]).unwrap();
    }
    app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.reload(cx)));
    wait_io(cx);
    let bounds = |cx: &mut gpui::VisualTestContext, s: String| cx.debug_bounds(Box::leak(s.into_boxed_str()));
    for zoom in 0..crate::core::geometry::ZOOM_LEVELS.len() {
        app.update(cx, |a, cx| a.state.update(cx, |s, _| s.update_persist(|p| p.zoom_index = zoom)));
        // From the morning, then a little further each time, so titles are pushed down in their blocks.
        for scrolled in (0..180).step_by(7) {
            app.update(cx, |a, cx| {
                a.calendar.update(cx, |c, cx| {
                    c.pin_daytime_scroll(cx);
                    c.scroll_down(px(scrolled as f32));
                    cx.notify();
                })
            });
            cx.run_until_parked();
            for (id, block, _, minutes) in ids {
                let Some(b) = cx.debug_bounds(block) else { continue };
                for (part, height) in [("project", 14.), ("tags", 13.)] {
                    let Some(line) = bounds(cx, format!("{block}-{part}")) else { continue };
                    assert!((line.size.height - px(height)).abs() <= px(1.), "{id}, zoom {zoom}, scrolled {scrolled}: {part} is cut to {:?}", line.size.height);
                    assert!(line.bottom() <= b.bottom(), "{id}, zoom {zoom}, scrolled {scrolled}: {part} runs out of its block");
                }
                if scrolled > 0 {
                    continue;
                }
                let shown = |cx: &mut gpui::VisualTestContext, part: &str| bounds(cx, format!("{block}-{part}")).is_some();
                if zoom == 0 && minutes == 60 {
                    assert!(shown(cx, "tags"), "the tag has the one line there is");
                    assert!(!shown(cx, "project"), "no strip of the project's name");
                }
                if zoom > 0 && minutes >= 30 {
                    assert!(shown(cx, "project") && shown(cx, "tags"), "{id}, zoom {zoom}: room for all the lines");
                }
            }
        }
    }
}

fn click_id(cx: &mut gpui::VisualTestContext, id: String) {
    let sel: &'static str = Box::leak(id.into_boxed_str());
    let b = cx.debug_bounds(sel).unwrap_or_else(|| panic!("{sel} not rendered"));
    cx.simulate_click(b.center(), Modifiers::none());
}

#[gpui::test]
fn choosing_full_leave_marks_the_day(cx: &mut TestAppContext) {
    let (_app, cx, f) = setup(cx);
    click_id(cx, "day-menu-2026-11-12".into());
    click_id(cx, "day-leave-full".into());
    wait_io(cx);
    let leaves = f.db().leaves(day(12), day(13)).unwrap();
    assert_eq!(leaves.first().map(|l| l.kind), Some(track_core::model::LeaveKind::Full));
    assert!(cx.debug_bounds("day-mark-2026-11-12").is_some(), "the header says 休暇");
}

/// A leave that could not be saved is told in a notice (the day just looked unchanged).
#[gpui::test]
fn a_failed_leave_save_is_told(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    f.data.fail_ops(&["set_leave"]);
    click_id(cx, "day-menu-2026-11-12".into());
    click_id(cx, "day-leave-full".into());
    wait_io(cx);
    let (text, error) = app.read_with(cx, |a, cx| a.state.read(cx).history.items.iter().next().map(|i| (i.text.clone(), i.error))).expect("a notice");
    assert!(error && text.starts_with("休暇・終日を保存できませんでした"), "{text}");
    assert!(cx.debug_bounds("status-history-error-0").is_some(), "shown in the panel");
}

/// The day menu's 「予定」 has a 「終日」 button: it closes the menu, frames the work hours on that
/// day and opens the same picker new entries use.
fn start_all_day(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext) {
    click_id(cx, "day-menu-2026-11-12".into());
    assert!(cx.debug_bounds("project-p1").is_none(), "no project list in the menu any more");
    click_id(cx, "day-allday".into());
    assert!(cx.debug_bounds("day-allday").is_none(), "the menu closes");
    assert!(cx.debug_bounds("project-picker").is_some(), "the picker opens");
    let drag = app.read_with(cx, |a, cx| a.calendar.read(cx).drag.clone());
    let DragState::Picking { day_index, start_min, end_min } = drag else { panic!("expected Picking, got {drag:?}") };
    assert_eq!((day_index, start_min, end_min), (3, 10 * 60, 18 * 60 + 30), "the 12th's work hours");
}

#[gpui::test]
fn all_day_is_made_through_the_picker_and_counts_once(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    let days = visible_days(&app, cx);
    let before = app.read_with(cx, |a, cx| a.calendar.read(cx).visible_total_minutes(&days));
    start_all_day(&app, cx);
    click(cx, "project-p1");
    wait_io(cx);
    cx.simulate_input("客先");
    cx.simulate_keystrokes("secondary-enter");
    wait_io(cx);
    let e = f.db().direct_entry(day(12)).unwrap().expect("an all-day entry");
    assert_eq!(e.project_id.as_deref(), Some("p1"));
    assert_eq!(e.title.as_deref(), Some("客先"), "the picker's title");
    assert_eq!(e.tags.iter().map(|t| t.tag_id.as_str()).collect::<Vec<_>>(), vec!["t1"], "and its tags");
    assert!(cx.debug_bounds(Box::leak(format!("entry-{}", e.id).into_boxed_str())).is_some(), "a block in the time grid");
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).visible_total_minutes(&days)), before + 450);
    assert!(cx.debug_bounds("day-mark-2026-11-12").is_some(), "the header says 終日");
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).drag.clone()), DragState::Idle);
}

#[gpui::test]
fn all_day_can_be_made_without_a_project(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    start_all_day(&app, cx);
    click(cx, "project-none");
    wait_io(cx);
    cx.simulate_keystrokes("secondary-enter");
    wait_io(cx);
    let e = f.db().direct_entry(day(12)).unwrap().expect("an all-day entry");
    assert_eq!(e.project_id, None);
}

/// Escape in the picker makes nothing.
#[gpui::test]
fn all_day_can_be_cancelled(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    start_all_day(&app, cx);
    cx.simulate_keystrokes("escape");
    wait_io(cx);
    assert!(f.db().direct_entry(day(12)).unwrap().is_none());
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).drag.clone()), DragState::Idle);
}

#[gpui::test]
fn holiday_none_option_cancels_the_holiday_leave(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| {
        c.anchor = day(3);
        cx.notify();
    }));
    wait_io(cx);
    click_id(cx, "day-menu-2026-11-03".into());
    click_id(cx, "day-leave-none".into());
    wait_io(cx);
    assert_eq!(f.db().leave_minutes(day(3), day(4)).unwrap()[0].1, 0);
}

#[test]
fn work_band_leaves_out_leave() {
    use crate::calendar::work_band;
    use track_core::model::LeaveKind;
    let s = track_core::model::Settings { work_start: 600, work_end: 1110, work_days: vec![1, 2, 3, 4, 5], weekly_report_template: String::new(), report_copy_formats: vec![], candidate_title_guide: String::new(), candidate_memo_guide: String::new() };
    let d = |m: u32, day: u32| NaiveDate::from_ymd_opt(2026, m, day).unwrap();
    assert_eq!(work_band(&s, d(11, 12), None), Some((600, 1110)), "a plain work day");
    assert_eq!(work_band(&s, d(11, 15), None), None, "Sunday");
    assert_eq!(work_band(&s, d(11, 12), Some(LeaveKind::Full)), None, "full leave");
    // Half a day of work is half of 7h30m (no break): 3h45m.
    assert_eq!(work_band(&s, d(11, 12), Some(LeaveKind::Am)), Some((885, 1110)), "前半休: 14:45–18:30");
    assert_eq!(work_band(&s, d(11, 12), Some(LeaveKind::Pm)), Some((600, 825)), "後半休: 10:00–13:45");
    assert_eq!(work_band(&s, d(11, 3), None), None, "a holiday is leave");
    assert_eq!(work_band(&s, d(11, 3), Some(LeaveKind::None)), Some((600, 1110)), "「休暇にしない」 on a holiday");
}

/// Off hours darken toward midnight only outside the work hours (0:00 → work start upward, work
/// end → 24:00 downward). Inside the work hours, a part that is not worked (a day off, a half day)
/// is one flat shade, the lightest.
#[test]
fn off_hours_darken_toward_midnight() {
    use crate::calendar::{Shade, off_hours_spans};
    let hours = (600, 1110);
    assert_eq!(off_hours_spans(hours, Some((600, 1110))), vec![(0, 600, Shade::DarkTop), (1110, 1440, Shade::DarkBottom)]);
    assert_eq!(
        off_hours_spans(hours, None),
        vec![(0, 600, Shade::DarkTop), (600, 1110, Shade::Flat), (1110, 1440, Shade::DarkBottom)],
        "a day off: flat through the work hours"
    );
    assert_eq!(
        off_hours_spans(hours, Some((855, 1110))),
        vec![(0, 600, Shade::DarkTop), (600, 855, Shade::Flat), (1110, 1440, Shade::DarkBottom)],
        "前半休: the morning is flat"
    );
    assert_eq!(
        off_hours_spans(hours, Some((600, 855))),
        vec![(0, 600, Shade::DarkTop), (855, 1110, Shade::Flat), (1110, 1440, Shade::DarkBottom)],
        "後半休: the afternoon is flat"
    );
}

/// The grid lines darken with the background: none in worked hours, the lightest step next to the
/// work hours and through a day off, the darkest at midnight, in proportion between.
#[test]
fn off_hours_alpha_follows_the_gradient() {
    use crate::calendar::{OFF_HOURS_DARKEST as D, OFF_HOURS_LIGHTEST as L, off_hours_alpha};
    let (hours, band) = ((600, 1110), Some((600, 1110)));
    assert_eq!(off_hours_alpha(800, hours, band), 0.);
    assert_eq!(off_hours_alpha(0, hours, band), D);
    assert_eq!(off_hours_alpha(1440, hours, band), D);
    assert_eq!(off_hours_alpha(600, hours, band), L);
    assert_eq!(off_hours_alpha(1110, hours, band), L);
    assert!((off_hours_alpha(300, hours, band) - (L + D) / 2.).abs() < 1e-6);
    assert_eq!(off_hours_alpha(800, hours, None), L, "a day off is flat in the work hours");
    assert_eq!(off_hours_alpha(300, hours, None), off_hours_alpha(300, hours, band), "same gradient as a work day");
    use crate::calendar::grid::{LINE_TINT, off_hours_line_alpha};
    assert!(off_hours_line_alpha(L) > LINE_TINT && off_hours_line_alpha(D) > off_hours_line_alpha(L), "lines deepen with the background");
}

/// In both themes the work hours are the lightest part of the calendar: off hours get darker
/// toward midnight, and their grid lines darker with them while staying apart from the background.
#[test]
fn off_hours_get_darker_in_both_themes() {
    use crate::calendar::grid::{off_hours_bg, off_hours_line};
    use crate::calendar::{OFF_HOURS_DARKEST as D, OFF_HOURS_LIGHTEST as L};
    use crate::ui::theme::Palette;
    let lum = |c: gpui::Hsla| { let r = gpui::Rgba::from(c); 0.2126 * r.r + 0.7152 * r.g + 0.0722 * r.b };
    for (name, p) in [("light", Palette::light()), ("dark", Palette::dark())] {
        let (bg_l, bg_d) = (off_hours_bg(&p, L), off_hours_bg(&p, D));
        assert!(lum(bg_l) < lum(p.work_hours) && lum(bg_d) < lum(bg_l), "{name}: background darkens toward midnight");
        let (line_l, line_d) = (off_hours_line(&p, L), off_hours_line(&p, D));
        assert!(lum(line_d) < lum(line_l), "{name}: lines darken toward midnight");
        assert!((lum(line_d) - lum(bg_d)).abs() > 0.02, "{name}: lines stay visible at midnight");
    }
}

/// Drags one hour on empty space in the 12th's column, `columns` to the left, and opens the picker.
fn drag_one_hour(columns: f32, cx: &mut gpui::VisualTestContext) {
    let b = cx.debug_bounds("entry-a").expect("entry block");
    let from = point(b.center().x - (b.size.width + px(6.)) * columns, b.origin.y + px(HOUR * 1.5));
    let to = point(from.x, from.y + px(HOUR));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    assert!(cx.debug_bounds("project-picker").is_some(), "the picker opens");
}

/// The entries on the 8th to the 20th other than "a": day, minutes, kind.
fn made(f: &Fixture) -> Vec<(NaiveDate, i64, track_core::model::EntryKind)> {
    let entries = f.db().entries(at(8, 0, 0), at(20, 0, 0)).unwrap();
    entries.into_iter().filter(|e| e.id != "a").map(|e| (e.start.with_timezone(&Local).date_naive(), (e.end - e.start).num_minutes(), e.kind)).collect()
}

/// 終日's picker closed by moving to another period: the next entry is an ordinary one.
#[gpui::test]
fn moving_on_from_the_all_day_picker_forgets_all_day(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    start_all_day(&app, cx);
    cx.simulate_keystrokes("secondary-]");
    wait_io(cx);
    assert!(cx.debug_bounds("project-picker").is_none(), "the picker closes");
    click(cx, "nav-prev");
    wait_io(cx);
    drag_one_hour(0., cx);
    click(cx, "project-p2");
    wait_io(cx);
    cx.simulate_keystrokes("secondary-enter");
    wait_io(cx);
    assert_eq!(made(&f), vec![(day(12), 60, track_core::model::EntryKind::Normal)]);
}

/// Narrowing the window (5 days → 3) with the picker open: a day still shown keeps its pick.
#[gpui::test]
fn the_picker_stays_on_its_day_when_the_window_narrows(cx: &mut TestAppContext) {
    let (_app, cx, f) = setup(cx);
    cx.simulate_resize(gpui::size(px(1200.), px(800.)));
    cx.run_until_parked();
    drag_one_hour(0., cx);
    cx.simulate_resize(gpui::size(px(700.), px(800.)));
    cx.run_until_parked();
    click(cx, "project-p2");
    wait_io(cx);
    cx.simulate_keystrokes("secondary-enter");
    wait_io(cx);
    assert_eq!(made(&f), vec![(day(12), 60, track_core::model::EntryKind::Normal)]);
}

/// ... and one no longer shown (Monday, when the 12th comes first) closes the picker.
#[gpui::test]
fn the_picker_closes_when_its_day_is_no_longer_shown(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    cx.simulate_resize(gpui::size(px(1200.), px(800.)));
    cx.run_until_parked();
    drag_one_hour(3., cx);
    cx.simulate_resize(gpui::size(px(700.), px(800.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("project-picker").is_none());
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).drag.clone()), DragState::Idle);
    assert!(made(&f).is_empty());
    let days = visible_days(&app, cx);
    cx.simulate_keystrokes("secondary-]");
    assert_ne!(visible_days(&app, cx), days, "the keys still work");
}

/// A 終日 on the 13th (made through core, like the day menu does), with its block's selector.
fn direct_block(f: &Fixture, cx: &mut gpui::VisualTestContext) -> (track_core::model::TimeEntry, &'static str) {
    let e = f.db().set_direct(day(13), Some("p1")).unwrap();
    cx.update(|_, cx| cx.refresh_windows());
    wait_io(cx);
    (e.clone(), Box::leak(format!("entry-{}", e.id).into_boxed_str()))
}

#[gpui::test]
fn direct_blocks_never_move(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.reload(cx)));
    let (e, sel) = direct_block(&f, cx);
    app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.reload(cx)));
    wait_io(cx);
    let b = cx.debug_bounds(sel).expect("direct block");
    // Drag the middle.
    cx.simulate_mouse_down(b.center(), MouseButton::Left, Modifiers::none());
    let to = point(b.center().x, b.center().y + px(HOUR));
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    wait_io(cx);
    // Drag the bottom edge.
    let edge = point(b.center().x, b.origin.y + b.size.height - px(2.));
    cx.simulate_mouse_down(edge, MouseButton::Left, Modifiers::none());
    let to = point(edge.x, edge.y + px(HOUR));
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    wait_io(cx);
    // The arrow keys.
    cx.simulate_click(b.center(), Modifiers::none());
    cx.simulate_keystrokes("down");
    cx.simulate_keystrokes("shift-down");
    wait_io(cx);
    let now = stored(&f, &e.id).unwrap();
    assert_eq!((now.start, now.end), (e.start, e.end));
}

/// Deleting a holiday's 終日 with the key shows the day as leave again; ⌘Z brings the 終日 back
/// as a 終日.
#[gpui::test]
fn deleting_and_undoing_a_holidays_all_day(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| {
        c.anchor = day(24);
        cx.notify();
    }));
    let e = f.db().set_direct(day(23), Some("p1")).unwrap();
    app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.reload(cx)));
    wait_io(cx);
    let leave = |f: &Fixture| f.db().leave_minutes(day(23), day(24)).unwrap()[0].1;
    let shown = |app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext| app.read_with(cx, |a, cx| a.calendar.read(cx).leaves.get(&day(23)).copied());
    assert_eq!((leave(&f), shown(&app, cx)), (0, Some(track_core::model::LeaveKind::None)));
    click_id(cx, format!("entry-{}", e.id));
    cx.simulate_keystrokes("delete");
    wait_io(cx);
    assert!(f.db().direct_entry(day(23)).unwrap().is_none());
    assert_eq!((leave(&f), shown(&app, cx)), (450, None), "勤労感謝の日 is leave again");
    cx.simulate_keystrokes("secondary-z");
    wait_io(cx);
    let back = f.db().direct_entry(day(23)).unwrap().expect("a 終日 again");
    assert_eq!((back.start, back.end, back.project_id), (e.start, e.end, e.project_id));
    assert_eq!((leave(&f), shown(&app, cx)), (0, Some(track_core::model::LeaveKind::None)));
}

#[gpui::test]
fn direct_edit_dialog_has_no_times(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    let (e, sel) = direct_block(&f, cx);
    app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.reload(cx)));
    wait_io(cx);
    let b = cx.debug_bounds(sel).expect("direct block");
    cx.simulate_mouse_move(b.center(), None, Modifiers::none());
    cx.simulate_event(gpui::MouseDownEvent { button: MouseButton::Left, position: b.center(), modifiers: Modifiers::none(), click_count: 2, first_mouse: false });
    cx.simulate_event(gpui::MouseUpEvent { button: MouseButton::Left, position: b.center(), modifiers: Modifiers::none(), click_count: 2 });
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).editing.clone()), Some(e.id.clone()));
    assert!(cx.debug_bounds("edit-times").is_none(), "no start, end or break for a direct visit");
}

#[gpui::test]
fn normal_edit_dialog_has_times(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let b = cx.debug_bounds("entry-a").expect("entry block");
    cx.simulate_mouse_move(b.center(), None, Modifiers::none());
    cx.simulate_event(gpui::MouseDownEvent { button: MouseButton::Left, position: b.center(), modifiers: Modifiers::none(), click_count: 2, first_mouse: false });
    cx.simulate_event(gpui::MouseUpEvent { button: MouseButton::Left, position: b.center(), modifiers: Modifiers::none(), click_count: 2 });
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).editing.clone()), Some("a".into()));
    assert!(cx.debug_bounds("edit-times").is_some());
}

#[gpui::test]
fn today_is_marked_by_a_line_on_top_of_its_header(cx: &mut TestAppContext) {
    use chrono::Datelike;
    // The current week (setup() moves to another one).
    let (_app, cx) = crate::testing::open_app(cx);
    let today = chrono::Local::now().date_naive();
    let bar = cx.debug_bounds("today-bar");
    if today.weekday().num_days_from_monday() >= 5 {
        assert!(bar.is_none(), "the default view hides weekends");
        return;
    }
    let bar = bar.expect("today's line");
    let header = cx.debug_bounds("day-header").unwrap();
    assert_eq!(bar.top(), header.top(), "on the top edge");
    assert!(bar.size.height >= gpui::px(2.) && bar.size.height <= gpui::px(3.));
    assert!(bar.size.width > gpui::px(50.), "spans the day's column");
}

#[gpui::test]
fn saving_an_entry_reshuffles_the_header_dots(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let seed = |cx: &mut gpui::VisualTestContext| app.read_with(cx, |a, cx| a.state.read(cx).header_seed);
    let shuffles = |cx: &mut gpui::VisualTestContext| app.read_with(cx, |a, cx| a.state.read(cx).header_shuffles);
    let before = seed(cx);
    let body = track_core::model::NewEntry { start: at(13, 9, 0), end: at(13, 10, 0), title: Some("新規".into()), ..Default::default() };
    cx.update(|window, cx| app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.create(body, window, cx))));
    wait_io(cx);
    sparkle_out(cx);
    let created = seed(cx);
    assert_ne!(before, created, "creating changes the pattern");
    assert_eq!(shuffles(cx), crate::app::SPARKLE_STEPS, "it flickers through several patterns");
    cx.update(|window, cx| app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.commit_times("a", at(12, 11, 0), at(12, 12, 0), window, cx))));
    wait_io(cx);
    sparkle_out(cx);
    assert_ne!(created, seed(cx), "updating changes it too");
}

#[gpui::test]
fn deleting_or_changing_leave_sparkles_too(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let shuffles = |cx: &mut gpui::VisualTestContext| app.read_with(cx, |a, cx| a.state.read(cx).header_shuffles);
    cx.update(|window, cx| app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.delete(&["a".to_string()], window, cx))));
    wait_io(cx);
    sparkle_out(cx);
    assert_eq!(shuffles(cx), crate::app::SPARKLE_STEPS, "deleting");
    let api = app.read_with(cx, |a, cx| a.state.read(cx).api.clone());
    gpui::block_on(api.set_leave(day(13), Some(track_core::model::LeaveKind::Full))).unwrap();
    wait_io(cx);
    sparkle_out(cx);
    assert_eq!(shuffles(cx), 2 * crate::app::SPARKLE_STEPS, "leave");
}

/// Runs the header's sparkle to the end (its timer runs on the test clock).
fn sparkle_out(cx: &mut gpui::VisualTestContext) {
    cx.executor().advance_clock(std::time::Duration::from_secs(1));
    cx.run_until_parked();
}

fn scroll_y(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext) -> f32 {
    app.read_with(cx, |a, cx| a.calendar.read(cx).scroll_offset_y())
}

fn moving_start(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext) -> i64 {
    match app.read_with(cx, |a, cx| a.calendar.read(cx).drag.clone()) {
        DragState::Moving { start_min, .. } => start_min,
        other => panic!("expected Moving, got {other:?}"),
    }
}

/// Holding a dragged entry near the bottom of the grid keeps scrolling and carries the entry along,
/// even with the mouse still; letting go saves and stops the scrolling.
#[gpui::test]
fn dragging_to_the_bottom_edge_scrolls_and_carries_the_entry(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    let view = cx.debug_bounds("calendar-scroll").expect("scroll area");
    let b = cx.debug_bounds("entry-a").expect("entry block");
    cx.simulate_mouse_down(b.center(), MouseButton::Left, Modifiers::none());
    let edge = point(b.center().x, view.bottom() - px(5.));
    cx.simulate_mouse_move(edge, Some(MouseButton::Left), Modifiers::none());
    let (y0, s0) = (scroll_y(&app, cx), moving_start(&app, cx));
    cx.executor().advance_clock(std::time::Duration::from_millis(500));
    let (y1, s1) = (scroll_y(&app, cx), moving_start(&app, cx));
    assert!(y1 < y0 - 100., "scrolled down: {y0} -> {y1}");
    assert!(s1 > s0, "entry follows the scroll: {s0} -> {s1}");
    cx.simulate_mouse_up(edge, MouseButton::Left, Modifiers::none());
    wait_io(cx);
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).drag.clone()), DragState::Idle);
    assert_ne!(stored(&f, "a").unwrap().start, at(12, 10, 0), "saved where it was dropped");
    let y2 = scroll_y(&app, cx);
    cx.executor().advance_clock(std::time::Duration::from_millis(500));
    assert_eq!(scroll_y(&app, cx), y2, "no scrolling after letting go");
}

#[gpui::test]
fn dragging_to_the_top_edge_scrolls_up(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let view = cx.debug_bounds("calendar-scroll").expect("scroll area");
    let b = cx.debug_bounds("entry-a").expect("entry block");
    let y0 = scroll_y(&app, cx);
    assert!(y0 < -100., "starts scrolled into the day: {y0}");
    cx.simulate_mouse_down(b.center(), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(point(b.center().x, view.top() + px(5.)), Some(MouseButton::Left), Modifiers::none());
    cx.executor().advance_clock(std::time::Duration::from_secs(5));
    assert_eq!(scroll_y(&app, cx), 0., "stops at the top");
    cx.simulate_mouse_up(point(b.center().x, view.top() + px(5.)), MouseButton::Left, Modifiers::none());
}

/// Zooms in (or out) one level the way `how` says: the toolbar's button, the shortcut or the menu's action.
fn zoom_by(cx: &mut gpui::VisualTestContext, how: &str, zoom_in: bool) {
    match (how, zoom_in) {
        ("button", true) => click(cx, "zoom-in"),
        ("button", false) => click(cx, "zoom-out"),
        ("shortcut", true) => cx.simulate_keystrokes("secondary-="),
        ("shortcut", false) => cx.simulate_keystrokes("secondary--"),
        ("menu", true) => cx.dispatch_action(crate::actions::ZoomIn),
        ("menu", false) => cx.dispatch_action(crate::actions::ZoomOut),
        _ => unreachable!("{how}"),
    }
    cx.run_until_parked();
}

/// The time of day (in hours) drawn in the middle of the view, told from entry "a" (10:00–11:00).
fn middle_hour(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext) -> f32 {
    let view = cx.debug_bounds("calendar-scroll").expect("scroll area");
    let ten = cx.debug_bounds("entry-a").expect("entry block").top();
    10. + (view.center().y - ten) / px(hour_px(app, cx))
}

fn hour_px(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext) -> f32 {
    crate::core::geometry::ZOOM_LEVELS[app.read_with(cx, |a, cx| a.state.read(cx).persist.zoom_index)]
}

/// Scrolls so that `y` px of the day are above the view, and draws it.
fn scroll_to(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext, y: f32) {
    let now = -scroll_y(app, cx);
    app.update(cx, |a, cx| {
        a.calendar.update(cx, |c, cx| {
            c.scroll_down(px(y - now));
            cx.notify();
        })
    });
    cx.run_until_parked();
}

/// Zooming keeps the time in the middle of the view there, however it is done (the scroll used to
/// stay where it was in pixels: zooming out from 9:00 showed 15:00 on).
#[gpui::test]
fn zooming_keeps_the_time_in_the_middle_of_the_view(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    scroll_to(&app, cx, 32. + 9. * HOUR);
    let start = middle_hour(&app, cx);
    for how in ["button", "shortcut", "menu"] {
        for zoom_in in [false, true, true, false] {
            let before = hour_px(&app, cx);
            zoom_by(cx, how, zoom_in);
            let hour = hour_px(&app, cx);
            assert_eq!(hour > before, zoom_in, "{how} zooms");
            let middle = middle_hour(&app, cx);
            // The entry's top sits within 2px of its time.
            assert!((middle - start).abs() * hour <= 2., "{how}, {before} -> {hour}px an hour: {start} in the middle became {middle}");
        }
    }
}

/// Near the day's start and end the view stops at the edge, and zooming back returns to the time
/// it was at; scrolling in between makes the new time the one to keep.
#[gpui::test]
fn zooming_at_the_ends_of_the_day_stops_there_and_comes_back(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let view_h = f32::from(cx.debug_bounds("calendar-scroll").expect("scroll area").size.height);
    let end = |hour: f32| 32. * 2. + 24. * hour + 1. - view_h;
    for (at, edge) in [(0., 0.), (end(HOUR), end(48.))] {
        scroll_to(&app, cx, at);
        assert_eq!(-scroll_y(&app, cx), at, "within the day");
        zoom_by(cx, "shortcut", false);
        assert!((-scroll_y(&app, cx) - edge).abs() <= 1., "stops at the edge: {} / {edge}", -scroll_y(&app, cx));
        // Already the smallest: nothing moves.
        zoom_by(cx, "shortcut", false);
        assert!((-scroll_y(&app, cx) - edge).abs() <= 1., "stays at the edge");
        zoom_by(cx, "shortcut", true);
        assert!((-scroll_y(&app, cx) - at).abs() <= 1., "back to {at}: {}", -scroll_y(&app, cx));
    }
    // From the end of the day, out, then scrolled up a little.
    zoom_by(cx, "shortcut", false);
    scroll_to(&app, cx, end(48.) - 100.);
    let middle = middle_hour(&app, cx);
    zoom_by(cx, "shortcut", true);
    assert!((middle_hour(&app, cx) - middle).abs() * HOUR <= 3., "keeps {middle}, not the end of the day: {}", middle_hour(&app, cx));
}

/// The project picker opened on a slot stays under that slot when the calendar is zoomed.
#[gpui::test]
fn an_open_picker_follows_its_slot_when_zooming(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    // Wednesday 9:00–9:30, high enough that the picker fits under it.
    let b = cx.debug_bounds("entry-a").expect("entry block");
    let from = point(b.center().x - b.size.width - px(6.), b.top() - px(HOUR));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(point(from.x, from.y + px(HOUR / 2.)), Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(point(from.x, from.y + px(HOUR / 2.)), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let gap = |cx: &mut gpui::VisualTestContext| {
        let DragState::Picking { end_min, .. } = app.read_with(cx, |a, cx| a.calendar.read(cx).drag.clone()) else { panic!("picker open") };
        let slot_end = cx.debug_bounds("entry-a").expect("entry block").top() + px((end_min as f32 / 60. - 10.) * hour_px(&app, cx));
        f32::from(cx.debug_bounds("project-picker").expect("picker").top() - slot_end)
    };
    let before = gap(cx);
    zoom_by(cx, "menu", false);
    let after = gap(cx);
    assert!((after - before).abs() <= 2., "{before}px under its slot became {after}px");
}

/// Each day's total sits in a footer under the grid, in line with that day's column.
#[gpui::test]
fn day_totals_sit_in_a_footer_under_their_columns(cx: &mut TestAppContext) {
    let (_app, cx, _f) = setup(cx);
    let grid = cx.debug_bounds("calendar-scroll").expect("scroll area");
    let footer = cx.debug_bounds("day-footer").expect("day footer");
    assert!(footer.top() >= grid.bottom() - px(1.), "footer under the grid: {footer:?} / {grid:?}");
    let total = cx.debug_bounds("day-total-2026-11-12").expect("total of the 12th");
    let entry = cx.debug_bounds("entry-a").expect("entry block");
    assert!(footer.top() <= total.top() && total.bottom() <= footer.bottom(), "in the footer");
    assert!(total.left() < entry.right() && entry.left() < total.right(), "under the 12th's column");
    let empty = cx.debug_bounds("day-total-2026-11-11").expect("an empty day says 0 too");
    assert!(empty.size.width > px(0.));
    // 「a」 is an hour of the 12th's 7h30m: one dot, at the left of the column.
    let dot = cx.debug_bounds("day-dot-2026-11-12-0").expect("a filled dot");
    assert!(dot.left() < total.left(), "the dots sit left of the total");
    assert!(cx.debug_bounds("day-dot-2026-11-12-1").is_none(), "only one");
    assert!(cx.debug_bounds("day-dot-2026-11-11-0").is_none(), "none on an empty day");
}

/// A move that saves says nothing: the calendar already shows it and the header sparkles.
#[gpui::test]
fn a_successful_save_leaves_the_status_bar_quiet(cx: &mut TestAppContext) {
    let (_app, cx, f) = setup(cx);
    drag_entry_one_column_right_and_30_minutes_down(cx);
    wait_io(cx);
    assert_eq!(stored(&f, "a").unwrap().start, at(13, 10, 30));
    assert!(cx.debug_bounds("status-history-list").is_none(), "no notice for a plain save");
}

/// Deleting opens the notice panel (nothing in the status bar), whose 「元に戻す」 brings the
/// entry back.
#[gpui::test]
fn deleting_is_undone_from_the_history(cx: &mut TestAppContext) {
    let (_app, cx, f) = setup(cx);
    let b = cx.debug_bounds("entry-a").expect("entry block");
    cx.simulate_click(b.center(), Modifiers::none());
    cx.simulate_keystrokes("backspace");
    wait_io(cx);
    assert!(stored(&f, "a").is_none());
    assert!(cx.debug_bounds("status-flash").is_none(), "nothing in the status bar");
    assert!(cx.debug_bounds("status-history-list").is_some(), "the deletion opens the notice panel");
    click(cx, "status-history-undo-0");
    wait_io(cx);
    let back: Vec<_> = f.db().entries(at(12, 0, 0), at(13, 0, 0)).unwrap().into_iter().filter(|e| e.title.as_deref() == Some("作業a")).collect();
    assert_eq!(back.len(), 1, "the entry is made again");
    assert_eq!((back[0].start, back[0].end), (at(12, 10, 0), at(12, 11, 0)));
    assert!(cx.debug_bounds("status-history-done-0").is_some(), "the row says it was undone");
}

/// A failed save opens the notice panel, the failure in red.
#[gpui::test]
fn a_failed_save_is_told_in_the_status_bar(cx: &mut TestAppContext) {
    let (_app, cx, f) = setup(cx);
    f.data.fail_ops(&["update_entry"]);
    drag_entry_one_column_right_and_30_minutes_down(cx);
    wait_io(cx);
    assert!(cx.debug_bounds("status-history-list").is_some(), "the panel opens");
    assert!(cx.debug_bounds("status-history-error-0").is_some(), "the failure is shown in red");
}

/// A deletion lands in the history, opened from the bell (which carries no unread mark).
#[gpui::test]
fn deleting_is_listed_in_the_history(cx: &mut TestAppContext) {
    let (_app, cx, _f) = setup(cx);
    assert!(cx.debug_bounds("status-history").is_some(), "the bell is in the status bar");
    let b = cx.debug_bounds("entry-a").expect("entry block");
    cx.simulate_click(b.center(), Modifiers::none());
    cx.simulate_keystrokes("backspace");
    wait_io(cx);
    assert!(cx.debug_bounds("status-history-dot").is_none(), "no unread mark");
    let list = cx.debug_bounds("status-history-list").expect("the list opens by itself");
    let bell = cx.debug_bounds("status-history").unwrap();
    assert!(list.bottom() <= bell.top(), "it opens above the bell");
    assert!(cx.debug_bounds("status-history-item-0").is_some(), "the deletion is listed");
}

/// Pressing and dragging on the open notice history stays in the history: nothing is made in the
/// calendar under it.
#[gpui::test]
fn the_history_panel_does_not_pass_clicks_to_the_calendar(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    click(cx, "status-history");
    let panel = cx.debug_bounds("status-history-list").expect("history open");
    let at = point(panel.center().x, panel.top() + px(16.));
    let grid = cx.debug_bounds("calendar-scroll").unwrap();
    assert!(grid.contains(&at), "the press is over the calendar grid");
    cx.simulate_mouse_move(at, None, Modifiers::none());
    assert!(cx.debug_bounds("hover-time").is_none(), "the calendar under the panel is not hovered");
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(point(at.x, at.y - px(30.)), Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(point(at.x, at.y - px(30.)), MouseButton::Left, Modifiers::none());
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).drag.clone()), DragState::Idle, "no drag in the calendar");
    assert!(cx.debug_bounds("status-history-list").is_some(), "the history stays open");
}

/// Two entries in the shown week (12th and 13th), for picking several.
fn setup_two(cx: &mut TestAppContext) -> (gpui::Entity<crate::app::TrackApp>, &mut gpui::VisualTestContext, Fixture) {
    let (app, vcx, f) = open_app_db(cx, |db| {
        insert_entry(db, "a", at(12, 10, 0), at(12, 11, 0), Some("p1"), "作業a");
        insert_entry(db, "b", at(13, 10, 30), at(13, 11, 30), Some("p1"), "作業b");
        insert_entry(db, "far", local_day(2, 9), local_day(2, 10), Some("p1"), "別の週");
    });
    app.update(vcx, |a, cx| {
        a.calendar.update(cx, |c, cx| {
            c.anchor = day(12);
            cx.notify();
        })
    });
    wait_io(vcx);
    (app, vcx, f)
}

fn selection(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext) -> Vec<String> {
    let mut s = app.read_with(cx, |a, cx| a.calendar.read(cx).selected.clone());
    s.sort();
    s
}

fn shift_click(cx: &mut gpui::VisualTestContext, selector: &'static str) {
    let b = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} not rendered"));
    cx.simulate_click(b.center(), Modifiers::shift());
}

/// Shift-click adds an entry to the selection, and takes a selected one out again.
#[gpui::test]
fn shift_click_adds_and_removes_entries(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup_two(cx);
    click(cx, "entry-a");
    shift_click(cx, "entry-b");
    assert_eq!(selection(&app, cx), vec!["a".to_string(), "b".to_string()]);
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).selection_label()), Some("2件選択中".into()));
    shift_click(cx, "entry-a");
    assert_eq!(selection(&app, cx), vec!["b".to_string()], "a second shift-click takes it out");
    click(cx, "entry-a");
    assert_eq!(selection(&app, cx), vec!["a".to_string()], "a plain click selects just that one");
}

/// ⌘A selects every entry shown (not those of other weeks).
#[gpui::test]
fn cmd_a_selects_the_shown_entries(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup_two(cx);
    click(cx, "entry-a");
    cx.simulate_keystrokes("secondary-a");
    assert_eq!(selection(&app, cx), vec!["a".to_string(), "b".to_string()]);
}

/// Delete removes all the selected entries as one notice; its 「元に戻す」 brings them all back.
#[gpui::test]
fn deleting_several_is_one_notice_undone_together(cx: &mut TestAppContext) {
    let (app, cx, f) = setup_two(cx);
    click(cx, "entry-a");
    shift_click(cx, "entry-b");
    cx.simulate_keystrokes("backspace");
    wait_io(cx);
    assert!(stored(&f, "a").is_none() && stored(&f, "b").is_none(), "both deleted");
    assert!(stored(&f, "far").is_some());
    let items = app.read_with(cx, |a, cx| a.state.read(cx).history.items.clone());
    assert_eq!(items.len(), 1, "one notice");
    assert_eq!(items[0].text, "2件削除しました");
    click(cx, "status-history-undo-0");
    wait_io(cx);
    let titles = |f: &Fixture| {
        let mut t: Vec<_> = f.db().entries(at(12, 0, 0), at(14, 0, 0)).unwrap().into_iter().filter_map(|e| e.title).collect();
        t.sort();
        t
    };
    assert_eq!(titles(&f), vec!["作業a".to_string(), "作業b".to_string()], "both made again");
}

/// ⌘Z brings back the last deletion, however many entries it took.
#[gpui::test]
fn cmd_z_undoes_the_last_deletion(cx: &mut TestAppContext) {
    let (app, cx, f) = setup_two(cx);
    click(cx, "entry-a");
    cx.simulate_keystrokes("secondary-a");
    cx.simulate_keystrokes("backspace");
    wait_io(cx);
    assert_eq!(f.db().entries(at(12, 0, 0), at(14, 0, 0)).unwrap().len(), 0);
    cx.simulate_keystrokes("secondary-z");
    wait_io(cx);
    assert_eq!(f.db().entries(at(12, 0, 0), at(14, 0, 0)).unwrap().len(), 2, "both back");
    assert!(app.read_with(cx, |a, cx| a.state.read(cx).history.items[0].undo == crate::app::UndoState::Done), "the notice says it was undone");
    cx.simulate_keystrokes("secondary-z");
    wait_io(cx);
    assert_eq!(f.db().entries(at(12, 0, 0), at(14, 0, 0)).unwrap().len(), 2, "nothing more to undo");
}

fn shown_count(f: &Fixture) -> usize {
    f.db().entries(at(12, 0, 0), at(14, 0, 0)).unwrap().len()
}

/// ⌘⇧Z deletes again what ⌘Z brought back; ⌘Z then brings it back once more.
#[gpui::test]
fn cmd_shift_z_redoes_the_deletion(cx: &mut TestAppContext) {
    let (app, cx, f) = setup_two(cx);
    click(cx, "entry-a");
    cx.simulate_keystrokes("secondary-a");
    cx.simulate_keystrokes("backspace");
    wait_io(cx);
    cx.simulate_keystrokes("secondary-z");
    wait_io(cx);
    assert_eq!(shown_count(&f), 2);
    cx.simulate_keystrokes("secondary-shift-z");
    wait_io(cx);
    assert_eq!(shown_count(&f), 0, "deleted again");
    assert_eq!(app.read_with(cx, |a, cx| a.state.read(cx).history.items[0].text.clone()), "2件削除しました", "a new notice");
    cx.simulate_keystrokes("secondary-shift-z");
    wait_io(cx);
    cx.simulate_keystrokes("secondary-z");
    wait_io(cx);
    assert_eq!(shown_count(&f), 2, "back once more");
}

/// A 「元に戻す」 that fails keeps the entries: the row says so and ⌘Z tries again.
#[gpui::test]
fn a_failed_undo_can_be_tried_again(cx: &mut TestAppContext) {
    let (app, cx, f) = setup_two(cx);
    click(cx, "entry-a");
    cx.simulate_keystrokes("backspace");
    wait_io(cx);
    f.data.fail_ops(&["create_entry"]);
    cx.simulate_keystrokes("secondary-z");
    wait_io(cx);
    assert_eq!(shown_count(&f), 1);
    let failed = app.read_with(cx, |a, cx| a.state.read(cx).history.items.iter().any(|i| matches!(i.undo, crate::app::UndoState::Failed(_))));
    assert!(failed, "the deletion's row says it could not be undone");
    f.data.fail_ops(&[]);
    cx.simulate_keystrokes("secondary-z");
    wait_io(cx);
    assert_eq!(shown_count(&f), 2, "a is back");
}

/// A tag deleted after the entry does not stand in the way: the entry comes back without it.
#[gpui::test]
fn undo_brings_an_entry_back_without_a_tag_deleted_since(cx: &mut TestAppContext) {
    let (app, cx, f) = setup_two(cx);
    f.db().update_entry("a", track_core::model::EntryPatch { tag_ids: Some(vec!["t1".into()]), ..Default::default() }).unwrap();
    app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.reload(cx)));
    wait_io(cx);
    click(cx, "entry-a");
    cx.simulate_keystrokes("backspace");
    wait_io(cx);
    f.db().delete_tag("t1").unwrap();
    app.update(cx, |a, cx| a.state.update(cx, |s, cx| s.refresh_all(cx)));
    wait_io(cx);
    cx.simulate_keystrokes("secondary-z");
    wait_io(cx);
    let back = f.db().entries(at(12, 0, 0), at(13, 0, 0)).unwrap().into_iter().find(|e| e.title.as_deref() == Some("作業a")).expect("a is back");
    assert!(back.tags.is_empty());
}

/// 「元に戻す」 in the notice panel can be redone too.
#[gpui::test]
fn undo_from_the_panel_can_be_redone(cx: &mut TestAppContext) {
    let (_app, cx, f) = setup_two(cx);
    click(cx, "entry-a");
    cx.simulate_keystrokes("backspace");
    wait_io(cx);
    click(cx, "status-history-undo-0");
    wait_io(cx);
    assert_eq!(shown_count(&f), 2);
    let b = cx.debug_bounds("entry-b").unwrap();
    cx.simulate_click(b.center(), Modifiers::none());
    cx.simulate_keystrokes("escape");
    cx.simulate_keystrokes("secondary-shift-z");
    wait_io(cx);
    assert_eq!(shown_count(&f), 1, "a deleted again");
    assert!(f.db().entries(at(12, 0, 0), at(14, 0, 0)).unwrap().iter().all(|e| e.title.as_deref() == Some("作業b")));
}

/// A new deletion after an undo leaves nothing to redo.
#[gpui::test]
fn a_new_deletion_clears_the_redo(cx: &mut TestAppContext) {
    let (_app, cx, f) = setup_two(cx);
    click(cx, "entry-a");
    cx.simulate_keystrokes("backspace");
    wait_io(cx);
    cx.simulate_keystrokes("secondary-z");
    wait_io(cx);
    click(cx, "entry-b");
    cx.simulate_keystrokes("backspace");
    wait_io(cx);
    cx.simulate_keystrokes("secondary-shift-z");
    wait_io(cx);
    assert_eq!(shown_count(&f), 1, "the restored a stays");
}

/// The day menu is a narrow list like a Mac menu: leave rows with a check on the current one,
/// a line, then 「終日の予定を入れる…」 (or the day's 終日 with 「外す」).
#[gpui::test]
fn the_day_menu_is_a_narrow_checked_list(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    click_id(cx, "day-menu-2026-11-12".into());
    let menu = cx.debug_bounds("day-menu-list").expect("the menu");
    assert!(menu.size.width <= px(240.), "narrow: {:?}", menu.size.width);
    assert!(cx.debug_bounds("day-leave-none-check").is_some(), "no leave yet: なし is checked");
    assert!(cx.debug_bounds("day-leave-full-check").is_none());
    let (full, allday) = (cx.debug_bounds("day-leave-full").unwrap(), cx.debug_bounds("day-allday").unwrap());
    assert!(full.bottom() < allday.top(), "終日 comes after the leave rows");
    assert_eq!(full.size.width, allday.size.width, "rows span the menu");
    cx.simulate_keystrokes("escape");

    f.db().set_direct(day(12), Some("p1")).unwrap();
    app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.reload(cx)));
    wait_io(cx);
    click_id(cx, "day-menu-2026-11-12".into());
    wait_io(cx);
    assert!(cx.debug_bounds("day-allday").is_none(), "already has one");
    assert!(cx.debug_bounds("day-direct-remove").is_some(), "the day's 終日 with 外す");
}

fn right_click(cx: &mut gpui::VisualTestContext, selector: &str) {
    let sel: &'static str = Box::leak(selector.to_string().into_boxed_str());
    let b = cx.debug_bounds(sel).unwrap_or_else(|| panic!("{sel} not rendered"));
    cx.simulate_mouse_move(b.center(), None, Modifiers::none());
    cx.simulate_mouse_down(b.center(), MouseButton::Right, Modifiers::none());
    cx.simulate_mouse_up(b.center(), MouseButton::Right, Modifiers::none());
}

/// Right-clicking an entry selects it and opens 編集… / 複製 / 削除 there.
#[gpui::test]
fn right_click_opens_the_entry_menu(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let entry = cx.debug_bounds("entry-a").unwrap();
    right_click(cx, "entry-a");
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).selected.clone()), vec!["a".to_string()]);
    let (edit, dup, del) = (cx.debug_bounds("entry-menu-edit").expect("編集…"), cx.debug_bounds("entry-menu-duplicate").expect("複製"), cx.debug_bounds("entry-menu-delete").expect("削除"));
    assert!(edit.top() < dup.top() && dup.top() < del.top(), "in that order");
    assert!(entry.contains(&edit.origin) || (edit.left() - entry.center().x).abs() < px(4.), "at the pointer");
    click(cx, "entry-menu-edit");
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).editing.clone()), Some("a".into()), "the edit dialog");
}

/// 複製 makes the same entry right after it, the same length, and selects the copy.
#[gpui::test]
fn duplicate_goes_right_after(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    right_click(cx, "entry-a");
    click(cx, "entry-menu-duplicate");
    wait_io(cx);
    let copies = created_on_12th(&f);
    assert_eq!(copies.len(), 1);
    let (c, a) = (&copies[0], stored(&f, "a").unwrap());
    assert_eq!((c.start, c.end), (at(12, 11, 0), at(12, 12, 0)));
    assert_eq!((c.title.clone(), c.project_id.clone(), c.break_minutes), (a.title.clone(), a.project_id.clone(), a.break_minutes));
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).selected.clone()), vec![c.id.clone()], "the copy is selected");
    assert!(cx.debug_bounds("entry-menu-duplicate").is_none(), "the menu closes");
}

/// A copy that would run past midnight ends at 24:00 instead.
#[test]
fn a_late_copy_ends_at_midnight() {
    use crate::calendar::duplicate_span;
    assert_eq!(duplicate_span(600, 660), (660, 720));
    assert_eq!(duplicate_span(22 * 60, 23 * 60 + 30), (24 * 60 - 90, 24 * 60), "clamped to end at 24:00");
}

/// 削除 deletes like the Delete key (undoable from the notice).
#[gpui::test]
fn delete_from_the_menu(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    right_click(cx, "entry-a");
    click(cx, "entry-menu-delete");
    wait_io(cx);
    assert!(stored(&f, "a").is_none());
    assert!(app.read_with(cx, |a, cx| a.state.read(cx).last_undoable_deletion().is_some()), "undoable");
}

/// With several selected, the menu only deletes them all.
#[gpui::test]
fn several_selected_only_delete(cx: &mut TestAppContext) {
    let (app, cx, f) = setup_two(cx);
    click(cx, "entry-a");
    shift_click(cx, "entry-b");
    right_click(cx, "entry-b");
    assert_eq!(selection(&app, cx), vec!["a".to_string(), "b".to_string()], "the selection stays");
    assert!(cx.debug_bounds("entry-menu-edit").is_none() && cx.debug_bounds("entry-menu-duplicate").is_none());
    click(cx, "entry-menu-delete");
    wait_io(cx);
    assert!(stored(&f, "a").is_none() && stored(&f, "b").is_none());
}

/// A 終日 has no 複製 (one per day).
#[gpui::test]
fn all_day_has_no_duplicate(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    let (_e, sel) = direct_block(&f, cx);
    app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.reload(cx)));
    wait_io(cx);
    right_click(cx, sel);
    assert!(cx.debug_bounds("entry-menu-edit").is_some());
    assert!(cx.debug_bounds("entry-menu-duplicate").is_none());
}

/// The footer's dots go twenty to a row: the twenty-first starts a new row under the first.
#[gpui::test]
fn footer_dots_wrap_after_twenty(cx: &mut TestAppContext) {
    let (app, cx, _f) = open_app_db(cx, |db| {
        insert_entry(db, "long", at(12, 6, 0), at(12, 22, 0), Some("p1"), "長い日");
    });
    app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| {
        c.anchor = day(12);
        cx.notify();
    }));
    wait_io(cx);
    // 16 hours = 960 of 450 minutes → 21 dots: rows of 20 and 1.
    let first = cx.debug_bounds("day-dot-2026-11-12-0").unwrap();
    let twentieth = cx.debug_bounds("day-dot-2026-11-12-19").unwrap();
    let last = cx.debug_bounds("day-dot-2026-11-12-20").unwrap();
    assert_eq!(twentieth.top(), first.top(), "twenty in the first row");
    assert!(last.top() > first.bottom(), "the twenty-first on the next row");
    assert_eq!(last.left(), first.left(), "under the first");
    assert!(cx.debug_bounds("day-dot-2026-11-12-20").is_some() && cx.debug_bounds("day-dot-2026-11-12-21").is_none());
    let footer = cx.debug_bounds("day-footer").unwrap();
    let last = cx.debug_bounds("day-dot-2026-11-12-20").unwrap();
    assert!(footer.top() <= first.top() && last.bottom() <= footer.bottom(), "all inside the footer");
}

/// A narrow window keeps each day's total inside its own column: with no room for a row of
/// dots beside the total, the dots are left out on every day and only the totals show (#6).
/// The calendar's own 「1.5h ／ 1h 30m」 buttons change its blocks and footer, and the reports follow.
#[gpui::test]
fn calendar_toolbar_toggles_the_duration_style(cx: &mut TestAppContext) {
    use crate::persist::DurationStyle;
    let (app, cx, f) = setup(cx);
    insert_entry(&f.db(), "h", at(13, 10, 0), at(13, 11, 30), Some("p1"), "一時間半");
    app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.reload(cx)));
    wait_io(cx);
    let width = |cx: &mut gpui::VisualTestContext, s: &'static str| cx.debug_bounds(s).unwrap_or_else(|| panic!("{s}")).size.width;
    let (block, total) = (width(cx, "entry-h-duration"), width(cx, "day-total-2026-11-13"));
    click(cx, "duration-hm");
    assert_eq!(app.read_with(cx, |a, cx| a.state.read(cx).persist.duration_style), DurationStyle::HoursMinutes);
    assert!(width(cx, "entry-h-duration") > block, "「1h 30m」 is wider than 「1.5h」 in the block");
    assert!(width(cx, "day-total-2026-11-13") > total, "and in the footer");
    // The reports show the same choice.
    app.update(cx, |a, cx| {
        a.page = crate::app::Page::Reports;
        cx.notify();
    });
    wait_io(cx);
    assert_eq!(app.read_with(cx, |a, cx| a.reports.read(cx).duration(90, cx)), "1h 30m");
    click(cx, "duration-decimal");
    app.update(cx, |a, cx| {
        a.page = crate::app::Page::Calendar;
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(width(cx, "entry-h-duration"), block, "back to 「1.5h」 in the calendar");
}

/// Below 640px the calendar has room for little: the style buttons are left to the reports.
#[gpui::test]
fn duration_style_buttons_hide_when_narrow(cx: &mut TestAppContext) {
    let (_app, cx, _f) = setup(cx);
    assert!(cx.debug_bounds("duration-hm").is_some(), "shown at the default width");
    cx.simulate_resize(gpui::size(px(600.), px(700.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("duration-hm").is_none(), "hidden below 640px");
}

#[gpui::test]
fn footer_drops_the_dots_when_the_columns_are_narrow(cx: &mut TestAppContext) {
    let (app, cx, _f) = open_app_db(cx, |db| {
        insert_entry(db, "long", at(12, 6, 0), at(12, 22, 0), Some("p1"), "長い日");
    });
    cx.simulate_resize(gpui::size(px(800.), px(700.)));
    app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| {
        c.anchor = day(12);
        cx.notify();
    }));
    wait_io(cx);
    for d in 9..=13 {
        let date = day(d);
        let cell = cx.debug_bounds(Box::leak(format!("day-foot-{date}").into_boxed_str())).expect("footer cell");
        let total = cx.debug_bounds(Box::leak(format!("day-total-{date}").into_boxed_str())).expect("total");
        assert!(cell.size.width < px(180.), "the column is narrow: {cell:?}");
        assert!(cell.left() <= total.left() && total.right() <= cell.right(), "{date}: total {total:?} inside its column {cell:?}");
        assert!(cell.top() <= total.top() && total.bottom() <= cell.bottom(), "{date}: total {total:?} inside its cell {cell:?}");
    }
    assert!(cx.debug_bounds("day-dot-2026-11-12-0").is_none(), "no dots in a narrow column");
    // Widened again, the dots come back twenty to a row, inside the cell and left of the total.
    cx.simulate_resize(gpui::size(px(1600.), px(700.)));
    cx.run_until_parked();
    let cell = cx.debug_bounds("day-foot-2026-11-12").unwrap();
    let total = cx.debug_bounds("day-total-2026-11-12").unwrap();
    let first = cx.debug_bounds("day-dot-2026-11-12-0").expect("dots in a wide column");
    for i in 0..21 {
        let dot = cx.debug_bounds(Box::leak(format!("day-dot-2026-11-12-{i}").into_boxed_str())).expect("dot");
        assert!(cell.left() <= dot.left() && dot.right() <= total.left(), "dot {i} {dot:?} left of the total {total:?}");
        assert!(cell.top() <= dot.top() && dot.bottom() <= cell.bottom(), "dot {i} {dot:?} inside the cell {cell:?}");
    }
    assert_eq!(cx.debug_bounds("day-dot-2026-11-12-19").unwrap().top(), first.top(), "twenty in the first row");
}

/// The footer shows dots only when a full row of twenty fits beside the widest total.
#[test]
fn footer_dots_fit_beside_the_total() {
    use crate::calendar::footer_dots_fit;
    // 1 + 16 (border, padding) + 118 (dots) + 8 (gap) = 143, then about 7.8px a character.
    assert!(footer_dots_fit(200., 4), "「7.5h」 in a wide column");
    assert!(!footer_dots_fit(150., 4), "「7.5h」 in a narrow column");
    assert!(footer_dots_fit(180., 4), "「7.5h」 just fits");
    assert!(!footer_dots_fit(180., 7), "「7h 30m」 is wider");
    assert!(!footer_dots_fit(0., 0));
}

/// The arrows move the selection: → / ← to the nearest block beside, ↓ / ↑ in time order. They
/// no longer move the entry itself.
#[gpui::test]
fn arrow_keys_move_the_selection(cx: &mut TestAppContext) {
    let (app, cx, f) = setup_two(cx);
    let sel = |cx: &mut gpui::VisualTestContext| app.read_with(cx, |a, cx| a.calendar.read(cx).selected.clone());
    click(cx, "entry-a");
    cx.simulate_keystrokes("right");
    assert_eq!(sel(cx), vec!["b".to_string()], "the 13th's block beside it");
    cx.simulate_keystrokes("left");
    assert_eq!(sel(cx), vec!["a".to_string()]);
    cx.simulate_keystrokes("down");
    assert_eq!(sel(cx), vec!["b".to_string()], "next in time order");
    cx.simulate_keystrokes("shift-down");
    wait_io(cx);
    assert_eq!((stored(&f, "b").unwrap().start, stored(&f, "b").unwrap().end), (at(13, 10, 30), at(13, 11, 30)), "nothing moved or resized");
    cx.simulate_keystrokes("escape");
    assert!(sel(cx).is_empty());
    cx.simulate_keystrokes("down");
    assert_eq!(sel(cx), vec!["a".to_string()], "from nothing: the first shown");
}

/// Shift with an arrow adds the entry it moves to, keeping the ones already selected.
#[gpui::test]
fn shift_arrows_add_to_the_selection(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup_two(cx);
    click(cx, "entry-a");
    cx.simulate_keystrokes("shift-right");
    assert_eq!(selection(&app, cx), vec!["a".to_string(), "b".to_string()]);
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).selected.last().cloned()), Some("b".into()), "b is where the next arrow starts");
    cx.simulate_keystrokes("shift-left");
    assert_eq!(selection(&app, cx), vec!["a".to_string(), "b".to_string()], "going back keeps both");
    cx.simulate_keystrokes("right");
    assert_eq!(selection(&app, cx), vec!["b".to_string()], "without Shift: just the one");
}

/// On a half day the ten dots stand for the half worked (3h45m), so an hour fills three.
#[gpui::test]
fn footer_dots_count_half_days_as_half(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    assert!(cx.debug_bounds("day-dot-2026-11-12-0").is_some() && cx.debug_bounds("day-dot-2026-11-12-1").is_none(), "a full day: one dot");
    f.db().set_leave(day(12), Some(track_core::model::LeaveKind::Pm)).unwrap();
    app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.reload(cx)));
    wait_io(cx);
    // 60 of 225 minutes × 10 = 2.7 → 3 dots.
    assert!(cx.debug_bounds("day-dot-2026-11-12-2").is_some() && cx.debug_bounds("day-dot-2026-11-12-3").is_none(), "a half day: three dots");
}

// --- candidates from AI conversations ---

fn candidate(id: Option<&str>, session: &str, from: (u32, u32), to: (u32, u32)) -> track_core::model::Candidate {
    track_core::model::Candidate {
        id: id.map(String::from),
        source: "claude".into(),
        session_id: session.into(),
        start: at(12, from.0, from.1),
        end: at(12, to.0, to.1),
        folder: Some("/w/app".into()),
        provisional_title: Some("仮の題".into()),
        project_id: None,
        more_ids: vec![],
        name: None,
        naming_failures: 0,
        more_sessions: vec![],
    }
}

/// Puts `candidates` in the state as a finished read of the logs would.
fn show_candidates(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext, candidates: Vec<track_core::model::Candidate>) {
    app.update(cx, |a, cx| {
        a.state.update(cx, |s, cx| {
            s.candidates = candidates;
            cx.emit(crate::app::StateEvent::CandidatesChanged);
        })
    });
    cx.run_until_parked();
}

#[gpui::test]
fn candidates_are_drawn_in_their_day_column(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let entry = cx.debug_bounds("entry-a").expect("entry block");
    show_candidates(&app, cx, vec![candidate(Some("c1"), "s1", (13, 0), (14, 0)), candidate(None, "s2", (15, 0), (15, 30))]);
    let c = cx.debug_bounds("candidate-c1").expect("saved candidate");
    // Three hours below the 10:00 entry, as tall and as wide as it: the same column, the same scale.
    assert!((c.top() - entry.top() - px(HOUR * 3.)).abs() < px(1.), "{c:?} / {entry:?}");
    assert!((c.size.height - entry.size.height).abs() < px(1.));
    assert!((c.left() - entry.left()).abs() < px(1.) && (c.size.width - entry.size.width).abs() < px(1.));
    // The conversation's title is what the block says; the tool and folder are left out.
    assert!(cx.debug_bounds("candidate-c1-title").is_some());
    assert!(cx.debug_bounds("candidate-c1-label").is_none());
    assert!(cx.debug_bounds("candidate-c1-open").is_none(), "a saved candidate is not 作業中");
    let open = cx.debug_bounds("candidate-open-s2-1500").expect("open candidate");
    assert!((open.top() - entry.top() - px(HOUR * 5.)).abs() < px(1.));
    assert!(cx.debug_bounds("candidate-open-s2-1500-open").is_some(), "作業中");
    // Another day's column has none of them.
    show_candidates(&app, cx, vec![]);
    assert!(cx.debug_bounds("candidate-c1").is_none());
}

#[gpui::test]
fn a_candidate_beside_an_entry_shares_the_column(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let alone = cx.debug_bounds("entry-a").unwrap();
    show_candidates(&app, cx, vec![candidate(Some("c1"), "s1", (10, 0), (11, 0))]);
    let (entry, c) = (cx.debug_bounds("entry-a").unwrap(), cx.debug_bounds("candidate-c1").unwrap());
    assert!(entry.size.width < alone.size.width * 0.6 && c.size.width < alone.size.width * 0.6, "half each: {entry:?} / {c:?}");
    assert!(c.left() >= entry.right() || entry.left() >= c.right(), "side by side: {entry:?} / {c:?}");
    assert!((c.top() - entry.top()).abs() < px(1.));
}

#[gpui::test]
fn candidates_do_not_count_in_the_totals_and_cannot_be_dragged(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    show_candidates(&app, cx, vec![candidate(Some("c1"), "s1", (13, 0), (14, 0))]);
    let total = app.read_with(cx, |a, cx| a.calendar.read(cx).visible_total_minutes(&[day(12)]));
    assert_eq!(total, 60, "the entry's hour only");
    // Pressing one neither selects anything nor starts drawing a new entry under it.
    let c = cx.debug_bounds("candidate-c1").unwrap();
    cx.simulate_mouse_down(c.center(), MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(c.center() + point(px(0.), px(HOUR)), MouseButton::Left, Modifiers::none());
    let (selected, idle) = app.read_with(cx, |a, cx| {
        let c = a.calendar.read(cx);
        (c.selected.clone(), matches!(c.drag, DragState::Idle))
    });
    cx.simulate_mouse_up(c.center() + point(px(0.), px(HOUR)), MouseButton::Left, Modifiers::none());
    assert!(selected.is_empty() && idle, "{selected:?}");
}

#[test]
fn candidate_labels_name_the_tool_and_folder() {
    use crate::calendar::candidate_block::candidate_label;
    let mut c = candidate(Some("c1"), "s1", (13, 0), (14, 0));
    c.folder = Some("/Users/a/app".into());
    assert_eq!(candidate_label(&c), "Claude Code · app");
    c.source = "codex".into();
    c.folder = Some(r"C:\Users\a\app".into());
    assert_eq!(candidate_label(&c), "Codex · app");
    c.folder = None;
    assert_eq!(candidate_label(&c), "Codex");
}

// --- registering and discarding a candidate ---

/// `setup`, plus one saved candidate on the 12th, 13:00–14:00 (Claude Code in /w/app, whose
/// candidates were last registered to Alpha). The app reads an empty log folder, so what it
/// shows is what the DB holds. Returns the candidate's id.
fn setup_with_candidate<'a>(cx: &'a mut TestAppContext, title: Option<&str>) -> (gpui::Entity<crate::app::TrackApp>, &'a mut gpui::VisualTestContext, Fixture, String) {
    let (app, cx, f) = setup(cx);
    {
        let mut db = f.db();
        db.set_folder_project("/w/app", "p1").unwrap();
        db.save_group(&[track_core::repo::candidates::NewCandidateWindow {
            source: "claude".into(),
            session_id: "s1".into(),
            window_start: at(12, 13, 0),
            window_end: at(12, 14, 0),
            folder: Some("/w/app".into()),
            provisional_title: title.map(String::from),
            slices: vec![(at(12, 13, 0), at(12, 14, 0))],
        }])
        .unwrap();
    }
    let logs = tempfile::tempdir().unwrap().keep();
    app.update(cx, |a, cx| {
        a.state.update(cx, |s, cx| {
            s.data.as_mut().unwrap().config.candidates_enabled = true;
            s.scan_env = Some(track_core::prepare::PrepareEnv { now: 0, codex_root: logs.join("codex"), codex_archived_root: None, claude_root: logs.join("claude"), cwd: logs.clone(), codex_thread_id: None });
            s.refresh_candidates(cx);
        })
    });
    wait_io(cx);
    let id = app.read_with(cx, |a, cx| a.state.read(cx).candidates[0].id.clone().unwrap());
    (app, cx, f, id)
}

/// (start, end) of the candidates the state holds.
fn candidate_spans(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext) -> Vec<(chrono::DateTime<chrono::Utc>, chrono::DateTime<chrono::Utc>)> {
    app.read_with(cx, |a, cx| a.state.read(cx).candidates.iter().map(|c| (c.start, c.end)).collect())
}

#[gpui::test]
fn entries_made_moved_or_deleted_here_take_their_time_from_the_candidates(cx: &mut TestAppContext) {
    let (app, cx, _f, _id) = setup_with_candidate(cx, None);
    let body = track_core::model::NewEntry { start: at(12, 13, 0), end: at(12, 13, 30), ..Default::default() };
    cx.update(|window, cx| app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.create(body, window, cx))));
    wait_io(cx);
    assert_eq!(candidate_spans(&app, cx), vec![(at(12, 13, 30), at(12, 14, 0))], "an entry made on it");
    let made = entries_on_the_12th(&_f).into_iter().find(|e| e.start == at(12, 13, 0)).unwrap().id;
    cx.update(|window, cx| app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.commit_times(&made, at(12, 13, 30), at(12, 14, 0), window, cx))));
    wait_io(cx);
    assert_eq!(candidate_spans(&app, cx), vec![(at(12, 13, 0), at(12, 13, 30))], "the entry moved to its other half");
    cx.update(|window, cx| app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.delete(&[made], window, cx))));
    wait_io(cx);
    assert_eq!(candidate_spans(&app, cx), vec![(at(12, 13, 0), at(12, 14, 0))], "the entry deleted");
}

fn press(cx: &mut gpui::VisualTestContext, selector: String) {
    let b = cx.debug_bounds(Box::leak(selector.clone().into_boxed_str())).unwrap_or_else(|| panic!("{selector} not rendered"));
    cx.simulate_click(b.center(), Modifiers::none());
}

fn entries_on_the_12th(f: &Fixture) -> Vec<track_core::model::TimeEntry> {
    f.db().entries(at(12, 0, 0), at(13, 0, 0)).unwrap()
}

fn slice_state(f: &Fixture, id: &str) -> String {
    f.db().conn().query_row(r#"SELECT state FROM "CandidateSlice" WHERE id = ?1"#, [id], |r| r.get(0)).unwrap()
}

#[gpui::test]
fn registering_a_candidate_turns_it_into_an_entry(cx: &mut TestAppContext) {
    let (app, cx, f, id) = setup_with_candidate(cx, Some("仮の題"));
    press(cx, format!("candidate-{id}"));
    assert!(cx.debug_bounds("candidate-register").is_some() && cx.debug_bounds("candidate-discard").is_some());
    assert!(cx.debug_bounds("edit-save").is_none() && cx.debug_bounds("edit-delete").is_none(), "a candidate is registered or discarded, not saved or deleted");
    // The conversation's title is there to start from, and the folder's project.
    cx.simulate_keystrokes("secondary-a");
    cx.simulate_input("設計の見直し");
    click(cx, "candidate-register");
    wait_io(cx);
    let made: Vec<_> = entries_on_the_12th(&f).into_iter().filter(|e| e.id != "a").collect();
    assert_eq!(made.len(), 1);
    assert_eq!((made[0].title.as_deref(), made[0].project_id.as_deref(), made[0].start, made[0].end), (Some("設計の見直し"), Some("p1"), at(12, 13, 0), at(12, 14, 0)));
    assert_eq!(slice_state(&f, &id), "registered");
    assert!(cx.debug_bounds("candidate-register").is_none(), "the dialog closed");
    assert!(app.read_with(cx, |a, cx| a.state.read(cx).candidates.is_empty()));
    assert!(cx.debug_bounds(Box::leak(format!("entry-{}", made[0].id).into_boxed_str())).is_some(), "drawn as an entry now");
}

#[gpui::test]
fn a_candidate_opens_with_its_conversation_title(cx: &mut TestAppContext) {
    let (_app, cx, f, id) = setup_with_candidate(cx, Some("仮の題"));
    press(cx, format!("candidate-{id}"));
    click(cx, "candidate-register");
    wait_io(cx);
    let made: Vec<_> = entries_on_the_12th(&f).into_iter().filter(|e| e.id != "a").collect();
    assert_eq!((made[0].title.as_deref(), made[0].note.clone(), made[0].break_minutes), (Some("仮の題"), None, 0));
}

#[gpui::test]
fn register_needs_a_title(cx: &mut TestAppContext) {
    let (app, cx, f, id) = setup_with_candidate(cx, None);
    press(cx, format!("candidate-{id}"));
    click(cx, "candidate-register");
    wait_io(cx);
    assert_eq!(entries_on_the_12th(&f).len(), 1, "nothing registered without a title");
    assert!(cx.debug_bounds("candidate-register").is_some(), "still open");
    // (Typed into the title field itself: the press on 登録 took the focus.)
    let title = app.read_with(cx, |a, cx| a.calendar.read(cx).candidate_form.clone().unwrap().read(cx).title_state());
    cx.update(|w, cx| title.update(cx, |t, cx| t.set_value("調査", w, cx)));
    cx.run_until_parked();
    click(cx, "candidate-register");
    wait_io(cx);
    let made: Vec<_> = entries_on_the_12th(&f).into_iter().filter(|e| e.id != "a").collect();
    assert_eq!(made.iter().map(|e| e.title.as_deref()).collect::<Vec<_>>(), vec![Some("調査")]);
}

#[gpui::test]
fn overlap_error_stays_in_the_dialog(cx: &mut TestAppContext) {
    let (app, cx, f, id) = setup_with_candidate(cx, Some("仮の題"));
    press(cx, format!("candidate-{id}"));
    // Meanwhile an entry lands on the same time (from the CLI, say).
    insert_entry(&f.db(), "late", at(12, 13, 0), at(12, 14, 0), None, "会議");
    click(cx, "candidate-register");
    wait_io(cx);
    assert!(cx.debug_bounds("candidate-error").is_some(), "この時間には、すでに稼働があります。");
    assert!(cx.debug_bounds("candidate-register").is_some(), "the dialog stays open");
    assert_eq!(slice_state(&f, &id), "candidate");
    assert!(!app.read_with(cx, |a, cx| a.state.read(cx).history.items.iter().any(|i| i.error)), "said in the dialog, not in the status bar");
}

#[gpui::test]
fn discarding_removes_the_candidate_for_good(cx: &mut TestAppContext) {
    let (app, cx, f, id) = setup_with_candidate(cx, Some("仮の題"));
    press(cx, format!("candidate-{id}"));
    click(cx, "candidate-discard");
    wait_io(cx);
    assert_eq!(slice_state(&f, &id), "discarded");
    assert!(cx.debug_bounds("candidate-discard").is_none(), "the dialog closed");
    app.update(cx, |a, cx| a.state.update(cx, |s, cx| s.refresh_candidates(cx)));
    wait_io(cx);
    assert!(app.read_with(cx, |a, cx| a.state.read(cx).candidates.is_empty()));
    assert_eq!(entries_on_the_12th(&f).len(), 1, "no entry was made");
    let said = app.read_with(cx, |a, cx| a.state.read(cx).history.items.front().map(|i| (i.text.clone(), i.error, i.action.is_none())));
    assert_eq!(said, Some(("候補を捨てました：Claude Code · app".to_string(), false, true)));
}

#[gpui::test]
fn a_running_conversation_can_be_registered_from_its_candidate(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    let mut running = candidate(None, "s2", (13, 0), (14, 0));
    running.project_id = Some("p1".into());
    show_candidates(&app, cx, vec![running]);
    click(cx, "candidate-open-s2-1300");
    cx.run_until_parked();
    assert!(cx.debug_bounds("candidate-register").is_some(), "作業中 opens too");
    assert!(cx.debug_bounds("candidate-discard").is_none(), "nothing of it is saved yet, so nothing to discard");
    click(cx, "candidate-register");
    wait_io(cx);
    let made: Vec<_> = entries_on_the_12th(&f).into_iter().filter(|e| e.id != "a").collect();
    assert_eq!(made.len(), 1);
    assert_eq!((made[0].start, made[0].end, made[0].title.as_deref(), made[0].project_id.as_deref()), (at(12, 13, 0), at(12, 14, 0), Some("仮の題"), Some("p1")));
    assert_eq!(f.db().ai_coverage("claude", "s2").unwrap().len(), 1, "recorded as that conversation's, so it is not offered again");
    assert_eq!(f.db().folder_project("/w/app").unwrap().as_deref(), Some("p1"));
    assert!(cx.debug_bounds("candidate-register").is_none(), "the dialog closed");
}

#[gpui::test]
fn the_edited_time_is_what_gets_registered(cx: &mut TestAppContext) {
    let (app, cx, f, id) = setup_with_candidate(cx, Some("仮の題"));
    press(cx, format!("candidate-{id}"));
    let form = app.read_with(cx, |a, cx| a.calendar.read(cx).candidate_form.clone()).expect("the open form");
    cx.update(|w, cx| form.update(cx, |f, cx| f.end.update(cx, |s, cx| s.set_time(jiff::civil::time(13, 30, 0, 0), w, cx))));
    click(cx, "candidate-register");
    wait_io(cx);
    let made: Vec<_> = entries_on_the_12th(&f).into_iter().filter(|e| e.id != "a").collect();
    assert_eq!((made[0].start, made[0].end), (at(12, 13, 0), at(12, 13, 30)));
    // The half hour cut off does not come back as a candidate.
    app.update(cx, |a, cx| a.state.update(cx, |s, cx| s.refresh_candidates(cx)));
    wait_io(cx);
    assert!(app.read_with(cx, |a, cx| a.state.read(cx).candidates.is_empty()));
}

#[gpui::test]
fn a_candidate_without_a_title_says_where_it_comes_from(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let mut untitled = candidate(Some("c1"), "s1", (13, 0), (14, 0));
    untitled.provisional_title = None;
    show_candidates(&app, cx, vec![untitled]);
    // Nothing else to tell it by: the tool and folder stand in for the title.
    assert!(cx.debug_bounds("candidate-c1-label").is_some());
    assert!(cx.debug_bounds("candidate-c1-title").is_none());
}

#[gpui::test]
fn a_candidate_shows_its_folders_project(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let mut known = candidate(Some("c1"), "s1", (13, 0), (14, 0));
    known.project_id = Some("p1".into());
    show_candidates(&app, cx, vec![known, candidate(Some("c2"), "s2", (14, 0), (15, 0))]);
    assert!(cx.debug_bounds("candidate-c1-project").is_some(), "Alpha");
    assert!(cx.debug_bounds("candidate-c2-project").is_none(), "none known: nothing to show");
}

#[gpui::test]
fn a_merged_candidate_registers_every_slice_as_one_entry(cx: &mut TestAppContext) {
    let (app, cx, f, id) = setup_with_candidate(cx, Some("仮の題"));
    // A second conversation in the same folder, right after the first.
    f.db()
        .save_group(&[track_core::repo::candidates::NewCandidateWindow {
            source: "claude".into(),
            session_id: "s2".into(),
            window_start: at(12, 14, 0),
            window_end: at(12, 14, 30),
            folder: Some("/w/app".into()),
            provisional_title: Some("続き".into()),
            slices: vec![(at(12, 14, 0), at(12, 14, 30))],
        }])
        .unwrap();
    app.update(cx, |a, cx| a.state.update(cx, |s, cx| s.refresh_candidates(cx)));
    wait_io(cx);
    let shown = app.read_with(cx, |a, cx| a.state.read(cx).candidates.clone());
    assert_eq!((shown.len(), shown[0].more_ids.len(), shown[0].end), (1, 1, at(12, 14, 30)));
    press(cx, format!("candidate-{id}"));
    click(cx, "candidate-register");
    wait_io(cx);
    let made: Vec<_> = entries_on_the_12th(&f).into_iter().filter(|e| e.id != "a").collect();
    assert_eq!(made.len(), 1);
    assert_eq!((made[0].start, made[0].end, made[0].title.as_deref()), (at(12, 13, 0), at(12, 14, 30), Some("仮の題／続き")));
    let waiting: i64 = f.db().conn().query_row(r#"SELECT count(*) FROM "CandidateSlice" WHERE state = 'candidate'"#, [], |r| r.get(0)).unwrap();
    assert_eq!(waiting, 0);
}

// --- names from the AI ---

fn named(title: &str, memo: Option<&str>, guessed: Option<&str>, flagged: bool) -> Option<track_core::model::CandidateName> {
    Some(track_core::model::CandidateName { title: title.into(), memo: memo.map(String::from), guessed_project_id: guessed.map(String::from), flagged })
}

#[gpui::test]
fn a_named_candidate_shows_the_ai_title(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let mut c1 = candidate(Some("c1"), "s1", (13, 0), (14, 0));
    c1.name = named("設計の見直し", None, None, false);
    show_candidates(&app, cx, vec![c1, candidate(Some("c2"), "s2", (14, 0), (15, 0))]);
    assert!(cx.debug_bounds("candidate-c1-title").is_some());
    assert!(cx.debug_bounds("candidate-c1-provisional").is_none(), "the AI's title");
    assert!(cx.debug_bounds("candidate-c2-title").is_some());
    assert!(cx.debug_bounds("candidate-c2-provisional").is_some(), "still the conversation's title");
}

#[gpui::test]
fn a_guessed_project_is_marked(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let mut guessed = candidate(Some("c1"), "s1", (13, 0), (14, 0));
    guessed.name = named("設計の見直し", None, Some("p1"), false);
    let mut known = candidate(Some("c2"), "s2", (14, 0), (15, 0));
    known.project_id = Some("p2".into());
    known.name = named("見出し", None, Some("p1"), false);
    show_candidates(&app, cx, vec![guessed, known]);
    assert!(cx.debug_bounds("candidate-c1-project").is_some() && cx.debug_bounds("candidate-c1-guess").is_some(), "Alpha ？");
    assert!(cx.debug_bounds("candidate-c2-project").is_some(), "the folder's Beta");
    assert!(cx.debug_bounds("candidate-c2-guess").is_none(), "the folder's project is not a guess");
}

#[gpui::test]
fn a_flagged_candidate_is_marked_and_warned_about(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let mut flagged = candidate(Some("c1"), "s1", (13, 0), (14, 0));
    flagged.name = named("鍵 sk-xxxx を入れた", None, None, true);
    let mut clean = candidate(Some("c2"), "s2", (14, 0), (15, 0));
    clean.name = named("見出し", None, None, false);
    show_candidates(&app, cx, vec![flagged, clean]);
    assert!(cx.debug_bounds("candidate-c1-flag").is_some());
    assert!(cx.debug_bounds("candidate-c2-flag").is_none());
    click(cx, "candidate-c1");
    cx.run_until_parked();
    assert!(cx.debug_bounds("candidate-flag-note").is_some());
}

/// `setup_with_candidate`, with the folder's project forgotten and `name` saved for the candidate.
fn setup_with_named_candidate(cx: &mut TestAppContext, name: track_core::candidates::Name) -> (gpui::Entity<crate::app::TrackApp>, &mut gpui::VisualTestContext, Fixture, String) {
    let (app, cx, f, id) = setup_with_candidate(cx, Some("仮の題"));
    {
        let mut db = f.db();
        db.conn().execute(r#"DELETE FROM "FolderProject""#, []).unwrap();
        db.save_candidate_name(&id, &name).unwrap();
    }
    app.update(cx, |a, cx| a.state.update(cx, |s, cx| s.refresh_candidates(cx)));
    wait_io(cx);
    (app, cx, f, id)
}

#[gpui::test]
fn the_dialog_starts_from_the_ai_name(cx: &mut TestAppContext) {
    let name = track_core::candidates::Name { title: "設計の見直し".into(), memo: Some("・A\n・B".into()), project_id: Some("p2".into()), flagged: false };
    let (_app, cx, f, id) = setup_with_named_candidate(cx, name);
    press(cx, format!("candidate-{id}"));
    assert!(cx.debug_bounds("candidate-guess-note").is_some(), "プロジェクトは AI の推測です");
    assert!(cx.debug_bounds("candidate-flag-note").is_none());
    click(cx, "candidate-register");
    wait_io(cx);
    let made: Vec<_> = entries_on_the_12th(&f).into_iter().filter(|e| e.id != "a").collect();
    assert_eq!(made.len(), 1);
    assert_eq!((made[0].title.as_deref(), made[0].note.as_deref(), made[0].project_id.as_deref()), (Some("設計の見直し"), Some("・A\n・B"), Some("p2")));
}

#[gpui::test]
fn registering_a_guess_teaches_the_folder(cx: &mut TestAppContext) {
    let name = track_core::candidates::Name { title: "設計の見直し".into(), memo: None, project_id: Some("p2".into()), flagged: false };
    let (_app, cx, f, id) = setup_with_named_candidate(cx, name);
    assert_eq!(f.db().folder_project("/w/app").unwrap(), None, "a guess alone teaches nothing");
    press(cx, format!("candidate-{id}"));
    click(cx, "candidate-register");
    wait_io(cx);
    assert_eq!(f.db().folder_project("/w/app").unwrap().as_deref(), Some("p2"));
}

/// A closed Claude Code conversation `s1` in /w/app on the 12th, 13:00–13:20, with three messages.
fn write_log_on_the_12th(root: &std::path::Path) {
    let dir = root.join("claude").join("-w-app");
    std::fs::create_dir_all(&dir).unwrap();
    let rows = [(0, "user", "設定画面を直して"), (10, "assistant", "直しました"), (20, "user", "ありがとう")].map(|(m, kind, text)| {
        let t = at(12, 13, m).with_timezone(&Local).to_rfc3339();
        let message = if kind == "user" { serde_json::json!({"role": "user", "content": text}) } else { serde_json::json!({"role": "assistant", "content": [{"type": "text", "text": text}]}) };
        serde_json::json!({"sessionId": "s1", "cwd": "/w/app", "timestamp": t, "type": kind, "message": message}).to_string()
    });
    std::fs::write(dir.join("s1.jsonl"), rows.join("\n")).unwrap();
}

/// `setup`, naming on, the AI answering `answer`, and the candidate read from a log (saved,
/// unnamed). Returns its id.
fn setup_with_logged_candidate<'a>(cx: &'a mut TestAppContext, answer: &str) -> (gpui::Entity<crate::app::TrackApp>, &'a mut gpui::VisualTestContext, Fixture, String) {
    let (app, cx, f) = setup(cx);
    crate::testing::fake_ai(&f.dir, answer);
    let logs = tempfile::tempdir().unwrap().keep();
    write_log_on_the_12th(&logs);
    app.update(cx, |a, cx| {
        a.state.update(cx, |s, cx| {
            let config = &mut s.data.as_mut().unwrap().config;
            config.candidates_enabled = true;
            config.candidate_naming = true;
            s.scan_env = Some(track_core::prepare::PrepareEnv { now: 0, codex_root: logs.join("codex"), codex_archived_root: None, claude_root: logs.join("claude"), cwd: logs.clone(), codex_thread_id: None });
            s.refresh_candidates(cx);
        })
    });
    wait_io(cx);
    let id = app.read_with(cx, |a, cx| a.state.read(cx).candidates[0].id.clone().expect("saved"));
    (app, cx, f, id)
}

fn form_text(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext) -> (String, String) {
    app.read_with(cx, |a, cx| {
        let form = a.calendar.read(cx).candidate_form.clone().expect("the open form");
        form.read(cx).texts(cx)
    })
}

fn names_stored(f: &Fixture) -> i64 {
    f.db().conn().query_row(r#"SELECT count(*) FROM "CandidateName" WHERE title IS NOT NULL"#, [], |r| r.get(0)).unwrap()
}

const ANSWER: &str = r#"{"title":"設計の見直し","memo":["A","B"],"projectId":"p2"}"#;

#[gpui::test]
fn name_with_ai_fills_the_form(cx: &mut TestAppContext) {
    let (app, cx, f, _id) = setup_with_logged_candidate(cx, ANSWER);
    // The same conversation, still running: nothing of it is saved.
    let mut running = candidate(None, "s1", (13, 0), (13, 30));
    running.provisional_title = None;
    show_candidates(&app, cx, vec![running]);
    click(cx, "candidate-open-s1-1300");
    wait_io(cx);
    click(cx, "candidate-name-with-ai");
    wait_io(cx);
    assert_eq!(form_text(&app, cx), ("設計の見直し".to_string(), "・A\n・B".to_string()));
    assert!(cx.debug_bounds("candidate-guess-note").is_some(), "the project field was empty: the guess goes in");
    assert_eq!(names_stored(&f), 0, "a running candidate's name is not saved");
    click(cx, "candidate-register");
    wait_io(cx);
    let made: Vec<_> = entries_on_the_12th(&f).into_iter().filter(|e| e.id != "a").collect();
    assert_eq!((made[0].title.as_deref(), made[0].project_id.as_deref()), (Some("設計の見直し"), Some("p2")));
}

#[gpui::test]
fn name_with_ai_without_a_memo_keeps_the_memo_written_by_hand(cx: &mut TestAppContext) {
    let (app, cx, _f, _id) = setup_with_logged_candidate(cx, r#"{"title":"設計の見直し","memo":[],"projectId":null}"#);
    let mut running = candidate(None, "s1", (13, 0), (13, 30));
    running.provisional_title = None;
    show_candidates(&app, cx, vec![running]);
    click(cx, "candidate-open-s1-1300");
    wait_io(cx);
    let note = app.read_with(cx, |a, cx| a.calendar.read(cx).candidate_form.clone().unwrap().read(cx).note_state());
    cx.update(|w, cx| note.update(cx, |t, cx| t.set_value("手で書いたメモ", w, cx)));
    cx.run_until_parked();
    click(cx, "candidate-name-with-ai");
    wait_io(cx);
    assert_eq!(form_text(&app, cx), ("設計の見直し".to_string(), "手で書いたメモ".to_string()));
}

#[gpui::test]
fn name_with_ai_saves_for_a_saved_candidate(cx: &mut TestAppContext) {
    let (app, cx, f, id) = setup_with_logged_candidate(cx, ANSWER);
    press(cx, format!("candidate-{id}"));
    wait_io(cx);
    click(cx, "candidate-name-with-ai");
    wait_io(cx);
    assert_eq!(form_text(&app, cx).0, "設計の見直し");
    assert_eq!(names_stored(&f), 1);
    let shown = app.read_with(cx, |a, cx| a.state.read(cx).candidates[0].name.clone());
    assert_eq!(shown.map(|n| n.title), Some("設計の見直し".to_string()), "the block shows it too");
}

/// The AI's name stays with the candidate, so only what was typed by hand is asked about.
#[gpui::test]
fn closing_a_candidate_asks_only_about_what_was_typed(cx: &mut TestAppContext) {
    let (app, cx, _f, id) = setup_with_logged_candidate(cx, ANSWER);
    press(cx, format!("candidate-{id}"));
    wait_io(cx);
    click(cx, "candidate-name-with-ai");
    wait_io(cx);
    let is_open = |cx: &mut gpui::VisualTestContext| app.read_with(cx, |a, cx| a.calendar.read(cx).candidate_form.is_some());
    cx.simulate_keystrokes("escape");
    assert!(!is_open(cx), "the name alone is not lost");
    wait_io(cx);
    press(cx, format!("candidate-{id}"));
    wait_io(cx);
    assert_eq!(form_text(&app, cx).0, "設計の見直し");
    cx.simulate_input("題");
    cx.simulate_keystrokes("escape");
    assert!(is_open(cx) && cx.debug_bounds("edit-leave-popover").is_some());
    click(cx, "edit-leave-confirm");
    assert!(!is_open(cx));
}

#[gpui::test]
fn a_failed_request_is_said_in_the_dialog(cx: &mut TestAppContext) {
    let (app, cx, f, _id) = setup_with_logged_candidate(cx, "だめ");
    let mut running = candidate(None, "s1", (13, 0), (13, 30));
    running.project_id = Some("p1".into());
    show_candidates(&app, cx, vec![running]);
    click(cx, "candidate-open-s1-1300");
    wait_io(cx);
    click(cx, "candidate-name-with-ai");
    wait_io(cx);
    assert!(cx.debug_bounds("candidate-error").is_some());
    assert_eq!(form_text(&app, cx), ("仮の題".to_string(), String::new()), "the fields are as they were");
    click(cx, "candidate-register");
    wait_io(cx);
    let made: Vec<_> = entries_on_the_12th(&f).into_iter().filter(|e| e.id != "a").collect();
    assert_eq!(made.iter().map(|e| e.title.as_deref()).collect::<Vec<_>>(), vec![Some("仮の題")], "登録 still works");
}

#[gpui::test]
fn name_with_ai_is_not_offered_when_the_ai_cannot_run(cx: &mut TestAppContext) {
    // No AI is set up (the data folder has no config): the button is not there.
    let (app, cx, f, id) = setup_with_candidate(cx, Some("仮の題"));
    app.update(cx, |a, cx| a.state.update(cx, |s, _| s.data.as_mut().unwrap().config.candidate_naming = true));
    let config = serde_json::json!({ "aiProvider": "custom-command", "aiCommandExecutable": "/no/such/command" });
    std::fs::write(f.dir.join(track_core::config::FILE), config.to_string()).unwrap();
    press(cx, format!("candidate-{id}"));
    wait_io(cx);
    assert!(cx.debug_bounds("candidate-register").is_some());
    assert!(cx.debug_bounds("candidate-name-with-ai").is_none());
}

#[gpui::test]
fn the_day_menu_offers_naming_only_when_there_is_something_to_name(cx: &mut TestAppContext) {
    let (app, cx, f, id) = setup_with_logged_candidate(cx, "だめ");
    click_id(cx, "day-menu-2026-11-12".into());
    wait_io(cx);
    assert!(cx.debug_bounds("day-menu-name-candidates").is_some(), "an unnamed saved candidate on the 12th");
    // Another day has nothing to name.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    click_id(cx, "day-menu-2026-11-11".into());
    wait_io(cx);
    assert!(cx.debug_bounds("day-menu-name-candidates").is_none());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    // Pressing it names the day (here the AI fails, which is counted) and closes the menu.
    click_id(cx, "day-menu-2026-11-12".into());
    wait_io(cx);
    click(cx, "day-menu-name-candidates");
    wait_io(cx);
    assert!(cx.debug_bounds("day-menu-list").is_none(), "the menu closed");
    assert_eq!(app.read_with(cx, |a, cx| a.state.read(cx).candidates[0].naming_failures), 1);
    // Named now: nothing left to name.
    f.db().save_candidate_name(&id, &track_core::candidates::Name { title: "済み".into(), memo: None, project_id: None, flagged: false }).unwrap();
    app.update(cx, |a, cx| a.state.update(cx, |s, cx| s.refresh_candidates(cx)));
    wait_io(cx);
    click_id(cx, "day-menu-2026-11-12".into());
    wait_io(cx);
    assert!(cx.debug_bounds("day-menu-list").is_some());
    assert!(cx.debug_bounds("day-menu-name-candidates").is_none());
}

#[gpui::test]
fn the_day_menu_does_not_offer_naming_when_the_ai_cannot_run(cx: &mut TestAppContext) {
    let (_app, cx, f, _id) = setup_with_logged_candidate(cx, ANSWER);
    let config = serde_json::json!({ "aiProvider": "custom-command", "aiCommandExecutable": f.dir.join("no-such-command") });
    std::fs::write(f.dir.join(track_core::config::FILE), config.to_string()).unwrap();
    click_id(cx, "day-menu-2026-11-12".into());
    wait_io(cx);
    assert!(cx.debug_bounds("day-menu-list").is_some());
    assert!(cx.debug_bounds("day-menu-name-candidates").is_none());
}

#[gpui::test]
fn name_with_ai_is_held_while_another_request_runs(cx: &mut TestAppContext) {
    let (app, cx, f, id) = setup_with_logged_candidate(cx, ANSWER);
    press(cx, format!("candidate-{id}"));
    wait_io(cx);
    // The background naming is asking the AI: only one request at a time.
    app.update(cx, |a, cx| a.state.update(cx, |s, cx| {
        s.naming = true;
        cx.notify();
    }));
    cx.run_until_parked();
    click(cx, "candidate-name-with-ai");
    wait_io(cx);
    assert!(cx.debug_bounds("candidate-naming").is_none());
    assert!(!f.dir.join("ai-input.txt").exists(), "nothing was sent");
    assert_eq!(form_text(&app, cx).0, "", "the fields are as they were");
    // Once it is done, the button works.
    app.update(cx, |a, cx| a.state.update(cx, |s, cx| {
        s.naming = false;
        cx.notify();
    }));
    cx.run_until_parked();
    click(cx, "candidate-name-with-ai");
    wait_io(cx);
    assert_eq!(form_text(&app, cx).0, "設計の見直し");
}

// --- registering the ready candidates in one go ---

/// `setup`, plus three saved candidates on the 12th in /w/app (registered to Alpha before):
/// 13:00–14:00 named 「設計」, 15:00–16:30 named 「実装」, 17:00–17:30 without a name. Returns
/// their ids in that order.
fn setup_with_ready(cx: &mut TestAppContext) -> (gpui::Entity<crate::app::TrackApp>, &mut gpui::VisualTestContext, Fixture, Vec<String>) {
    let (app, cx, f) = setup(cx);
    let ids: Vec<String> = {
        let mut db = f.db();
        db.set_folder_project("/w/app", "p1").unwrap();
        let window = |session: &str, from: (u32, u32), to: (u32, u32)| track_core::repo::candidates::NewCandidateWindow {
            source: "claude".into(),
            session_id: session.into(),
            window_start: at(12, from.0, from.1),
            window_end: at(12, to.0, to.1),
            folder: Some("/w/app".into()),
            provisional_title: Some("仮の題".into()),
            slices: vec![(at(12, from.0, from.1), at(12, to.0, to.1))],
        };
        db.save_group(&[window("s1", (13, 0), (14, 0)), window("s2", (15, 0), (16, 30)), window("s3", (17, 0), (17, 30))]).unwrap();
        let ids: Vec<String> = db.saved_candidates(at(12, 0, 0), at(13, 0, 0)).unwrap().into_iter().map(|c| c.id.unwrap()).collect();
        for (id, title) in ids.iter().zip(["設計", "実装"]) {
            db.save_candidate_name(id, &track_core::candidates::Name { title: title.into(), memo: Some(format!("{title}のメモ")), project_id: None, flagged: false }).unwrap();
        }
        ids
    };
    let logs = tempfile::tempdir().unwrap().keep();
    app.update(cx, |a, cx| {
        a.state.update(cx, |s, cx| {
            s.data.as_mut().unwrap().config.candidates_enabled = true;
            s.scan_env = Some(track_core::prepare::PrepareEnv { now: 0, codex_root: logs.join("codex"), codex_archived_root: None, claude_root: logs.join("claude"), cwd: logs.clone(), codex_thread_id: None });
            s.refresh_candidates(cx);
        })
    });
    wait_io(cx);
    assert_eq!(app.read_with(cx, |a, cx| a.state.read(cx).candidates.len()), 3);
    (app, cx, f, ids)
}

fn register_all_texts(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext) -> Option<(String, String, Option<String>)> {
    let app = app.clone();
    cx.update(|window, cx| app.read(cx).calendar.read(cx).register_all_texts(window, cx))
}

fn hours(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext, minutes: i64) -> String {
    let style = app.read_with(cx, |a, cx| a.state.read(cx).persist.duration_style);
    crate::core::time::format_duration(minutes, style)
}

fn errors_told(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext) -> Vec<String> {
    app.read_with(cx, |a, cx| a.state.read(cx).history.items.iter().filter(|i| i.error).map(|i| i.text.clone()).collect())
}

#[gpui::test]
fn the_button_shows_only_with_something_to_register(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    assert!(cx.debug_bounds("candidates-register-all").is_none(), "no candidates");
    let mut unnamed = candidate(Some("c1"), "s1", (13, 0), (14, 0));
    unnamed.project_id = Some("p1".into());
    let mut guessed = candidate(Some("c2"), "s2", (14, 0), (15, 0));
    guessed.name = named("推測だけ", None, Some("gone"), false);
    let mut no_project = candidate(Some("c6"), "s6", (18, 0), (18, 30));
    no_project.name = named("プロジェクトなし", None, None, false);
    let mut flagged = candidate(Some("c3"), "s3", (15, 0), (16, 0));
    flagged.project_id = Some("p1".into());
    flagged.name = named("鍵 sk-xxxx", None, None, true);
    show_candidates(&app, cx, vec![unnamed.clone(), guessed.clone(), no_project.clone(), flagged.clone()]);
    assert!(cx.debug_bounds("candidates-register-all").is_none(), "nothing ready as it stands");
    assert_eq!(register_all_texts(&app, cx), None);
    let ready = |id: &str, session: &str, from: (u32, u32), to: (u32, u32)| {
        let mut c = candidate(Some(id), session, from, to);
        c.project_id = Some("p1".into());
        c.name = named("設計", None, None, false);
        c
    };
    let mut guessed_live = candidate(Some("c7"), "s7", (19, 0), (19, 30));
    guessed_live.name = named("推測", None, Some("p2"), false);
    show_candidates(&app, cx, vec![unnamed, guessed, no_project, flagged, ready("c4", "s4", (16, 0), (17, 0)), ready("c5", "s5", (17, 0), (17, 30)), guessed_live]);
    assert!(cx.debug_bounds("candidates-register-all").is_some());
    assert_eq!(register_all_texts(&app, cx).unwrap().0, "まとめて登録（3）", "the guess of a project in the list counts");
}

#[gpui::test]
fn confirming_registers_them_all(cx: &mut TestAppContext) {
    let (app, cx, f, ids) = setup_with_ready(cx);
    click(cx, "candidates-register-all");
    assert!(cx.debug_bounds("candidates-register-all-popover").is_some());
    let message = register_all_texts(&app, cx).unwrap().1;
    assert_eq!(message, format!("2件・{}を登録します", hours(&app, cx, 150)));
    click(cx, "candidates-register-all-confirm");
    wait_io(cx);
    let made: Vec<_> = entries_on_the_12th(&f).into_iter().filter(|e| e.id != "a").collect();
    let got: Vec<_> = made.iter().map(|e| (e.title.as_deref(), e.note.as_deref(), e.project_id.as_deref(), e.start, e.end)).collect();
    assert_eq!(
        got,
        vec![
            (Some("設計"), Some("設計のメモ"), Some("p1"), at(12, 13, 0), at(12, 14, 0)),
            (Some("実装"), Some("実装のメモ"), Some("p1"), at(12, 15, 0), at(12, 16, 30)),
        ]
    );
    assert!(cx.debug_bounds("candidates-register-all-popover").is_none(), "the popover closed");
    for id in &ids[..2] {
        assert!(cx.debug_bounds(Box::leak(format!("candidate-{id}").into_boxed_str())).is_none(), "{id} is an entry now");
    }
    assert!(cx.debug_bounds(Box::leak(format!("candidate-{}", ids[2]).into_boxed_str())).is_some(), "the unnamed one stays");
    assert!(cx.debug_bounds("candidates-register-all").is_none(), "nothing left to register");
    assert!(errors_told(&app, cx).is_empty(), "success says nothing");
}

#[gpui::test]
fn other_days_are_not_registered(cx: &mut TestAppContext) {
    let (app, cx, f, _ids) = setup_with_ready(cx);
    // A ready candidate of the next week is in the state too (as a stale read would leave it).
    let other = {
        let mut db = f.db();
        db.save_group(&[track_core::repo::candidates::NewCandidateWindow {
            source: "claude".into(),
            session_id: "s9".into(),
            window_start: at(19, 13, 0),
            window_end: at(19, 14, 0),
            folder: Some("/w/app".into()),
            provisional_title: None,
            slices: vec![(at(19, 13, 0), at(19, 14, 0))],
        }])
        .unwrap();
        let mut c = db.saved_candidates(at(19, 0, 0), at(20, 0, 0)).unwrap();
        db.save_candidate_name(c[0].id.as_ref().unwrap(), &track_core::candidates::Name { title: "来週".into(), memo: None, project_id: None, flagged: false }).unwrap();
        db.attach_names(&mut c).unwrap();
        c.remove(0)
    };
    let mut all = app.read_with(cx, |a, cx| a.state.read(cx).candidates.clone());
    all.push(other.clone());
    show_candidates(&app, cx, all);
    assert_eq!(register_all_texts(&app, cx).unwrap().0, "まとめて登録（2）", "only the shown week's");
    click(cx, "candidates-register-all");
    click(cx, "candidates-register-all-confirm");
    wait_io(cx);
    assert_eq!(entries_on_the_12th(&f).len(), 3, "the 12th's two, beside 「a」");
    assert!(f.db().entries(at(19, 0, 0), at(20, 0, 0)).unwrap().is_empty());
    assert_eq!(slice_state(&f, other.id.as_ref().unwrap()), "candidate");
}

#[gpui::test]
fn the_ones_that_fail_are_told_in_red(cx: &mut TestAppContext) {
    let (app, cx, f, ids) = setup_with_ready(cx);
    // An entry lands on 「設計」's time after the candidates were read.
    insert_entry(&f.db(), "late", at(12, 13, 15), at(12, 13, 45), None, "会議");
    click(cx, "candidates-register-all");
    click(cx, "candidates-register-all-confirm");
    wait_io(cx);
    assert_eq!(slice_state(&f, &ids[0]), "candidate");
    assert_eq!(slice_state(&f, &ids[1]), "registered");
    let told = errors_told(&app, cx);
    assert_eq!(told.len(), 1);
    assert!(told[0].starts_with("1件は登録できませんでした："), "{told:?}");
}

// --- naming the unnamed ones from 「まとめて登録」 ---

/// A closed Claude Code conversation `session` in /w/app on the 12th, `hour`:00–`hour`:20.
fn write_log_at(root: &std::path::Path, session: &str, hour: u32, said: &str) {
    let dir = root.join("claude").join("-w-app");
    std::fs::create_dir_all(&dir).unwrap();
    let rows = [(0, "user", said), (10, "assistant", "直しました"), (20, "user", "ありがとう")].map(|(m, kind, text)| {
        let t = at(12, hour, m).with_timezone(&Local).to_rfc3339();
        let message = if kind == "user" { serde_json::json!({"role": "user", "content": text}) } else { serde_json::json!({"role": "assistant", "content": [{"type": "text", "text": text}]}) };
        serde_json::json!({"sessionId": session, "cwd": "/w/app", "timestamp": t, "type": kind, "message": message}).to_string()
    });
    std::fs::write(dir.join(format!("{session}.jsonl")), rows.join("\n")).unwrap();
}

/// `setup`, /w/app registered to Alpha, the AI (counting its calls) answering `answer`, naming
/// on (`naming`), and three conversations on the 12th read from the logs: 13:00 (named 「設計」
/// here), 15:00 and 17:00 (unnamed). Returns their ids in that order.
fn setup_to_name<'a>(cx: &'a mut TestAppContext, answer: &str, naming: bool) -> (gpui::Entity<crate::app::TrackApp>, &'a mut gpui::VisualTestContext, Fixture, Vec<String>) {
    let (app, cx, f) = setup(cx);
    f.db().set_folder_project("/w/app", "p1").unwrap();
    counting_ai(&f.dir, answer);
    let logs = tempfile::tempdir().unwrap().keep();
    write_log_at(&logs, "s1", 13, "設計を考えて");
    write_log_at(&logs, "s2", 15, "画面を直して");
    write_log_at(&logs, "s3", 17, "見出しを整えて");
    let refresh = |app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext| {
        app.update(cx, |a, cx| {
            a.state.update(cx, |s, cx| {
                let config = &mut s.data.as_mut().unwrap().config;
                config.candidates_enabled = true;
                config.candidate_naming = naming;
                s.scan_env = Some(track_core::prepare::PrepareEnv { now: 0, codex_root: logs.join("codex"), codex_archived_root: None, claude_root: logs.join("claude"), cwd: logs.clone(), codex_thread_id: None });
                s.refresh_candidates(cx);
            })
        });
        wait_io(cx);
    };
    refresh(&app, cx);
    let mut got = app.read_with(cx, |a, cx| a.state.read(cx).candidates.clone());
    got.sort_by_key(|c| c.start);
    let ids: Vec<String> = got.iter().map(|c| c.id.clone().expect("saved")).collect();
    assert_eq!(ids.len(), 3);
    f.db().save_candidate_name(&ids[0], &track_core::candidates::Name { title: "設計".into(), memo: Some("設計のメモ".into()), project_id: None, flagged: false }).unwrap();
    refresh(&app, cx);
    (app, cx, f, ids)
}

/// `fake_ai` that also counts its calls in `ai-calls.txt`.
fn counting_ai(dir: &std::path::Path, text: &str) {
    crate::testing::fake_ai(dir, text);
    #[cfg(unix)]
    std::fs::write(dir.join("fake-ai.sh"), "#!/bin/sh\nd=$(dirname \"$0\")\ncat > \"$d/ai-input.txt\"\necho x >> \"$d/ai-calls.txt\"\ncat \"$d/ai-answer.txt\"\n").unwrap();
    #[cfg(windows)]
    std::fs::write(dir.join("fake-ai.cmd"), "@echo off\r\nfindstr \"^\" > \"%~dp0ai-input.txt\"\r\necho x>> \"%~dp0ai-calls.txt\"\r\ntype \"%~dp0ai-answer.txt\"\r\n").unwrap();
}

fn ai_calls(f: &Fixture) -> usize {
    std::fs::read_to_string(f.dir.join("ai-calls.txt")).map(|s| s.lines().count()).unwrap_or(0)
}

/// Waits until the button is done naming and registering (bounded).
fn settle_registering(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext) {
    for _ in 0..50 {
        wait_io(cx);
        let busy = app.read_with(cx, |a, cx| a.calendar.read(cx).registering.is_some() || a.state.read(cx).naming);
        if !busy {
            wait_io(cx);
            return;
        }
    }
    panic!("registering did not finish");
}

const AI_NAME: &str = r#"{"title":"設計の見直し","memo":["A","B"],"projectId":null}"#;

#[gpui::test]
fn the_button_counts_candidates_still_to_be_named(cx: &mut TestAppContext) {
    let (app, cx, _f, _ids) = setup_to_name(cx, AI_NAME, true);
    let (label, message, note) = register_all_texts(&app, cx).expect("something to register");
    assert_eq!(label, "まとめて登録（3）");
    assert_eq!(message, format!("3件・{}を登録します", hours(&app, cx, 90)));
    assert_eq!(note.as_deref(), Some("うち2件は、AI が名前を付けてから登録します。"));
    click(cx, "candidates-register-all");
    assert!(cx.debug_bounds("candidates-register-all-naming-note").is_some());
}

#[gpui::test]
fn confirming_names_the_unnamed_and_registers_them(cx: &mut TestAppContext) {
    let (app, cx, f, ids) = setup_to_name(cx, AI_NAME, true);
    click(cx, "candidates-register-all");
    click(cx, "candidates-register-all-confirm");
    settle_registering(&app, cx);
    let made: Vec<_> = entries_on_the_12th(&f).into_iter().filter(|e| e.id != "a").collect();
    let got: Vec<_> = made.iter().map(|e| (e.title.as_deref(), e.note.as_deref(), e.project_id.as_deref(), e.start)).collect();
    assert_eq!(
        got,
        vec![
            (Some("設計"), Some("設計のメモ"), Some("p1"), at(12, 13, 0)),
            (Some("設計の見直し"), Some("・A\n・B"), Some("p1"), at(12, 15, 0)),
            (Some("設計の見直し"), Some("・A\n・B"), Some("p1"), at(12, 17, 0)),
        ]
    );
    assert_eq!(ai_calls(&f), 2);
    for id in &ids {
        assert!(cx.debug_bounds(Box::leak(format!("candidate-{id}").into_boxed_str())).is_none(), "{id} is an entry now");
    }
    assert!(cx.debug_bounds("candidates-register-all").is_none(), "nothing left to register");
    assert!(errors_told(&app, cx).is_empty(), "success says nothing");
}

#[gpui::test]
fn a_candidate_that_cannot_be_named_is_left(cx: &mut TestAppContext) {
    let (app, cx, f, ids) = setup_to_name(cx, "だめ", true);
    click(cx, "candidates-register-all");
    click(cx, "candidates-register-all-confirm");
    settle_registering(&app, cx);
    assert_eq!(slice_state(&f, &ids[0]), "registered");
    assert_eq!((slice_state(&f, &ids[1]), slice_state(&f, &ids[2])), ("candidate".into(), "candidate".into()));
    assert_eq!(ai_calls(&f), 2, "each once");
    let left = app.read_with(cx, |a, cx| a.state.read(cx).candidates.clone());
    assert!(left.iter().all(|c| c.name.is_none() && c.naming_failures == 1), "{left:?}");
    assert_eq!(errors_told(&app, cx), vec!["2件は登録できませんでした：名前を付けられませんでした".to_string()]);
}

#[gpui::test]
fn a_flagged_name_is_not_registered(cx: &mut TestAppContext) {
    let (app, cx, f, ids) = setup_to_name(cx, r#"{"title":"token=abcDEF123456 を入れた","memo":[],"projectId":null}"#, true);
    click(cx, "candidates-register-all");
    click(cx, "candidates-register-all-confirm");
    settle_registering(&app, cx);
    assert_eq!(slice_state(&f, &ids[0]), "registered");
    assert_eq!((slice_state(&f, &ids[1]), slice_state(&f, &ids[2])), ("candidate".into(), "candidate".into()));
    let left = app.read_with(cx, |a, cx| a.state.read(cx).candidates.clone());
    assert_eq!(left.len(), 2);
    assert!(left.iter().all(|c| c.name.as_ref().is_some_and(|n| n.flagged)), "the names and their marks stay: {left:?}");
    assert_eq!(errors_told(&app, cx), vec!["2件は登録できませんでした：秘密の値かもしれない文字列があります".to_string()]);
}

/// `setup_to_name`, with the folder's project forgotten: no candidate has a project of its own.
fn setup_without_folder<'a>(cx: &'a mut TestAppContext, answer: &str, naming: bool) -> (gpui::Entity<crate::app::TrackApp>, &'a mut gpui::VisualTestContext, Fixture, Vec<String>) {
    let (app, cx, f, ids) = setup_to_name(cx, answer, naming);
    f.db().conn().execute(r#"DELETE FROM "FolderProject""#, []).unwrap();
    app.update(cx, |a, cx| a.state.update(cx, |s, cx| s.refresh_candidates(cx)));
    wait_io(cx);
    assert!(app.read_with(cx, |a, cx| a.state.read(cx).candidates.iter().all(|c| c.project_id.is_none())));
    (app, cx, f, ids)
}

#[gpui::test]
fn a_named_candidate_with_a_guessed_project_is_registered_to_it(cx: &mut TestAppContext) {
    let (app, cx, f, ids) = setup_without_folder(cx, AI_NAME, false);
    f.db().save_candidate_name(&ids[0], &track_core::candidates::Name { title: "設計".into(), memo: None, project_id: Some("p2".into()), flagged: false }).unwrap();
    app.update(cx, |a, cx| a.state.update(cx, |s, cx| s.refresh_candidates(cx)));
    wait_io(cx);
    let (label, _, note) = register_all_texts(&app, cx).unwrap();
    assert_eq!((label.as_str(), note), ("まとめて登録（1）", None));
    click(cx, "candidates-register-all");
    click(cx, "candidates-register-all-confirm");
    settle_registering(&app, cx);
    let made: Vec<_> = entries_on_the_12th(&f).into_iter().filter(|e| e.id != "a").map(|e| (e.title, e.project_id)).collect();
    assert_eq!(made, vec![(Some("設計".to_string()), Some("p2".to_string()))]);
    assert_eq!(f.db().folder_project("/w/app").unwrap(), None, "a guess is not learnt for the folder");
}

#[gpui::test]
fn a_guess_of_a_project_not_in_the_list_is_not_counted(cx: &mut TestAppContext) {
    let (app, cx, f, ids) = setup_without_folder(cx, AI_NAME, false);
    f.db().save_candidate_name(&ids[0], &track_core::candidates::Name { title: "設計".into(), memo: None, project_id: Some("p2".into()), flagged: false }).unwrap();
    // Beta is archived (and gone from the list the app holds).
    f.db().update_project("p2", track_core::model::ProjectPatch { archived: Some(true), ..Default::default() }).unwrap();
    app.update(cx, |a, cx| {
        a.state.update(cx, |s, cx| {
            s.data.as_mut().unwrap().projects.retain(|p| p.id != "p2");
            s.refresh_candidates(cx);
        })
    });
    wait_io(cx);
    assert_eq!(register_all_texts(&app, cx), None);
}

#[gpui::test]
fn the_unnamed_without_a_project_are_named_and_registered_to_the_guess(cx: &mut TestAppContext) {
    let (app, cx, f, ids) = setup_without_folder(cx, r#"{"title":"設計の見直し","memo":["A"],"projectId":"p2"}"#, true);
    // The named one (no project, no guess) is not counted; the two unnamed ones are.
    let (label, _, note) = register_all_texts(&app, cx).unwrap();
    assert_eq!((label.as_str(), note.as_deref()), ("まとめて登録（2）", Some("うち2件は、AI が名前を付けてから登録します。")));
    click(cx, "candidates-register-all");
    click(cx, "candidates-register-all-confirm");
    settle_registering(&app, cx);
    assert_eq!(ai_calls(&f), 2);
    let made: Vec<_> = entries_on_the_12th(&f).into_iter().filter(|e| e.id != "a").map(|e| (e.title, e.project_id)).collect();
    assert_eq!(made, vec![(Some("設計の見直し".to_string()), Some("p2".to_string())); 2]);
    assert_eq!(slice_state(&f, &ids[0]), "candidate");
    assert_eq!(f.db().folder_project("/w/app").unwrap(), None, "a guess is not learnt for the folder");
    assert!(errors_told(&app, cx).is_empty());
}

#[gpui::test]
fn the_unnamed_left_without_a_project_are_told(cx: &mut TestAppContext) {
    let (app, cx, f, ids) = setup_without_folder(cx, AI_NAME, true);
    click(cx, "candidates-register-all");
    click(cx, "candidates-register-all-confirm");
    settle_registering(&app, cx);
    assert_eq!(ai_calls(&f), 2);
    assert_eq!((slice_state(&f, &ids[1]), slice_state(&f, &ids[2])), ("candidate".into(), "candidate".into()));
    let left = app.read_with(cx, |a, cx| a.state.read(cx).candidates.clone());
    assert!(left.iter().filter(|c| c.id.as_deref() != Some(ids[0].as_str())).all(|c| c.name.is_some()), "the names stay");
    assert_eq!(errors_told(&app, cx), vec!["2件は登録できませんでした：プロジェクトが分かりませんでした".to_string()]);
}

#[gpui::test]
fn nothing_is_named_from_the_button_while_naming_is_off(cx: &mut TestAppContext) {
    let (app, cx, f, ids) = setup_to_name(cx, AI_NAME, false);
    let (label, _, note) = register_all_texts(&app, cx).unwrap();
    assert_eq!((label.as_str(), note), ("まとめて登録（1）", None));
    click(cx, "candidates-register-all");
    click(cx, "candidates-register-all-confirm");
    settle_registering(&app, cx);
    assert_eq!(ai_calls(&f), 0);
    assert_eq!(slice_state(&f, &ids[0]), "registered");
    assert_eq!((slice_state(&f, &ids[1]), slice_state(&f, &ids[2])), ("candidate".into(), "candidate".into()));
}

/// A naming request is running when 「登録」 is pressed: the named one goes in at once, the
/// others wait for that request to end (one at a time), and the button cannot be pressed meanwhile.
#[gpui::test]
fn naming_from_the_button_waits_for_the_running_request(cx: &mut TestAppContext) {
    let (app, cx, f, ids) = setup_to_name(cx, AI_NAME, true);
    app.update(cx, |a, cx| a.state.update(cx, |s, _| s.naming = true));
    click(cx, "candidates-register-all");
    click(cx, "candidates-register-all-confirm");
    wait_io(cx);
    assert_eq!(slice_state(&f, &ids[0]), "registered", "the named one at once");
    assert_eq!(ai_calls(&f), 0, "nothing sent while the other request runs");
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).registering), Some((0, 2)));
    click(cx, "candidates-register-all");
    assert!(cx.debug_bounds("candidates-register-all-popover").is_none(), "not pressable while busy");
    // The running request ends: the button's naming takes over.
    app.update(cx, |a, cx| a.state.update(cx, |s, cx| s.naming_done(crate::naming::Outcome::Stop, cx)));
    settle_registering(&app, cx);
    assert_eq!(ai_calls(&f), 2);
    assert_eq!((slice_state(&f, &ids[1]), slice_state(&f, &ids[2])), ("registered".into(), "registered".into()));
    assert!(!app.read_with(cx, |a, cx| a.state.read(cx).naming), "the request is let go");
}
