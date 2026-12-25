use crate::reports::Children;
use crate::testing::{Fixture, fake_ai, insert_entry, local, open_app_db, wait_io};
use chrono::Local;
use gpui::{Modifiers, TestAppContext};
use track_core::Db;
use track_core::model::GroupBy;

/// This week: Alpha 「定例」 30 + 60 min (e1, e2) and one 30 min entry without a project (n1).
fn seed_week(db: &mut Db) {
    let today = Local::now().date_naive();
    insert_entry(db, "e1", local(today, 0, 0), local(today, 0, 30), Some("p1"), "定例");
    insert_entry(db, "e2", local(today, 1, 0), local(today, 2, 0), Some("p1"), "定例");
    insert_entry(db, "n1", local(today, 3, 0), local(today, 3, 30), None, "メモ整理");
}

fn setup(cx: &mut TestAppContext) -> (gpui::Entity<crate::app::TrackApp>, &mut gpui::VisualTestContext, Fixture) {
    let (app, cx, f) = open_app_db(cx, seed_week);
    cx.simulate_keystrokes("secondary-2");
    wait_io(cx);
    (app, cx, f)
}

fn click(cx: &mut gpui::VisualTestContext, selector: &'static str) {
    let b = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} not rendered"));
    cx.simulate_click(b.center(), Modifiers::none());
}

#[gpui::test]
fn loads_report_and_expands_row(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let rows = app.read_with(cx, |a, cx| a.reports.read(cx).data.as_ref().map(|d| d.rows.iter().map(|r| (r.key.clone(), r.total_minutes)).collect::<Vec<_>>()));
    assert_eq!(rows, Some(vec![("p1".to_string(), 90), ("__none__".to_string(), 30)]));
    click(cx, "row-p1");
    wait_io(cx);
    let loaded = app.read_with(cx, |a, cx| a.reports.read(cx).children.get("project:p1").cloned());
    assert!(matches!(loaded, Some(Children::Loaded(ref v)) if v.len() == 2), "{loaded:?}");
    // expanded state is persisted per groupBy
    assert_eq!(app.read_with(cx, |a, cx| a.state.read(cx).persist.reports_expanded.get("project").cloned()), Some(vec!["project:p1".to_string()]));
}

#[gpui::test]
fn toggle_all_expands_every_row_then_collapses(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    click(cx, "toggle-all");
    wait_io(cx);
    assert_eq!(app.read_with(cx, |a, cx| a.reports.read(cx).expanded.len()), 2);
    click(cx, "toggle-all");
    assert!(app.read_with(cx, |a, cx| a.reports.read(cx).expanded.is_empty()));
}

#[gpui::test]
fn project_filter_requery_and_client_change_drops_projects(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    click(cx, "filter-プロジェクト");
    click(cx, "filter-option-p2");
    wait_io(cx);
    assert_eq!(app.read_with(cx, |a, cx| a.reports.read(cx).project_ids.clone()), vec!["p2".to_string()]);
    assert_eq!(app.read_with(cx, |a, cx| a.reports.read(cx).data.as_ref().map(|d| d.rows.len())), Some(0), "Beta has no entries");
    app.update(cx, |a, cx| a.reports.update(cx, |r, cx| r.set_selected(crate::reports::FilterKind::Client, vec!["zz".into()], cx)));
    assert!(app.read_with(cx, |a, cx| a.reports.read(cx).project_ids.is_empty()));
}

/// The search field with the focus goes away with the popover; the shortcuts go on working.
#[gpui::test]
fn shortcuts_work_after_escape_closes_a_filter(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let before = app.read_with(cx, |a, cx| a.reports.read(cx).anchor);
    click(cx, "filter-プロジェクト");
    cx.simulate_keystrokes("escape");
    assert!(app.read_with(cx, |a, cx| a.reports.read(cx).open_filter.is_none()));
    cx.simulate_keystrokes("secondary-[");
    assert_eq!(app.read_with(cx, |a, cx| a.reports.read(cx).anchor), before - chrono::Duration::days(7));
}

#[gpui::test]
fn group_by_switch_and_same_titles_toggle(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    app.update(cx, |a, cx| a.reports.update(cx, |r, cx| r.set_group_by(GroupBy::Tag, cx)));
    wait_io(cx);
    let keys = app.read_with(cx, |a, cx| a.reports.read(cx).data.as_ref().map(|d| d.rows.iter().map(|r| r.key.clone()).collect::<Vec<_>>()));
    assert_eq!(keys, Some(vec!["t1".to_string(), "__none__".to_string()]));
    click(cx, "group-same-titles");
    assert!(app.read_with(cx, |a, cx| a.state.read(cx).persist.group_same_titles));
}

fn ai_setup<'a>(cx: &'a mut TestAppContext, ai_text: &'static str) -> (gpui::Entity<crate::app::TrackApp>, &'a mut gpui::VisualTestContext, Fixture) {
    let formats = serde_json::json!([
        {"id": "plain", "name": "標準", "target": "ai-aggregation", "delimiter": "tab", "includeHeader": true, "aiPrompt": "",
         "columns": [{"id": "c", "kind": "field", "field": "category"}, {"id": "n", "kind": "field", "field": "entryCount"}]},
        {"id": "ai", "name": "AI", "target": "ai-aggregation", "delimiter": "comma", "includeHeader": false, "aiPrompt": "目的別",
         "columns": [{"id": "c", "kind": "field", "field": "category"}, {"id": "s", "kind": "field", "field": "summary"}]}
    ])
    .to_string();
    let (app, cx, f) = open_app_db(
        cx,
        move |db| {
            seed_week(db);
            db.conn()
                .execute(r#"UPDATE "Settings" SET reportCopyFormats = ?1, weeklyReportTemplate = ?2"#, [formats.as_str(), "## 主な作業\n（ここ）\n\n## 課題\n- {{期間}}"])
                .unwrap();
        },
    );
    fake_ai(&f.dir, ai_text);
    cx.simulate_keystrokes("secondary-2");
    wait_io(cx);
    (app, cx, f)
}

fn output(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext) -> gpui::Entity<crate::reports::CustomOutputView> {
    app.read_with(cx, |a, cx| a.reports.read(cx).output.clone().expect("output dialog"))
}

#[gpui::test]
fn custom_output_without_ai_uses_report_rows_and_copies_tsv(cx: &mut TestAppContext) {
    let (app, cx, _f) = ai_setup(cx, "");
    click(cx, "output-open");
    wait_io(cx);
    click(cx, "output-create");
    wait_io(cx);
    let out = output(&app, cx);
    let rows = out.read_with(cx, |o, _| o.result.clone());
    assert_eq!(rows.iter().map(|r| (r.label.as_str(), r.entry_count)).collect::<Vec<_>>(), vec![("Alpha", 2), ("プロジェクトなし", 1)]);
    click(cx, "output-copy");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()), Some("集計名\t件数\nAlpha\t2\nプロジェクトなし\t1".into()));
    assert!(out.read_with(cx, |o, _| o.copied));
}

#[gpui::test]
fn custom_output_with_ai_streams_and_restores_from_cache(cx: &mut TestAppContext) {
    let (app, cx, f) = ai_setup(cx, r#"{"groups":[{"label":"定例","summary":"会議","entryIds":["e1","e2"]}]}"#);
    click(cx, "output-open");
    wait_io(cx);
    click(cx, "format-select");
    click(cx, "format-ai");
    click(cx, "output-create");
    wait_io(cx);
    let out = output(&app, cx);
    let rows = out.read_with(cx, |o, _| o.result.clone());
    assert_eq!((rows[0].label.as_str(), rows[0].minutes, rows[0].summary.as_str()), ("定例", 90, "会議"));
    // The configured command received the aggregation prompt on stdin.
    let prompt = std::fs::read_to_string(f.dir.join("ai-input.txt")).expect("ai command ran");
    assert!(prompt.starts_with("入力には、工数記録と集計の観点が含まれます。"));
    assert!(prompt.contains("目的別"));
    // Re-open: the cached result for the same format and data is restored.
    cx.update(gpui_component::WindowExt::close_dialog);
    click(cx, "output-open");
    wait_io(cx);
    click(cx, "format-select");
    click(cx, "format-ai");
    wait_io(cx);
    let out = output(&app, cx);
    assert!(out.read_with(cx, |o, _| o.restored_at.is_some()));
    assert_eq!(out.read_with(cx, |o, _| o.result.len()), 2, "定例 + その他");
}

#[gpui::test]
fn weekly_report_replaces_main_work_with_fixed_text(cx: &mut TestAppContext) {
    let (app, cx, _f) = ai_setup(cx, "## 主な作業\n- AIの文章\n\n## 課題\n- なし");
    click(cx, "weekly-open");
    wait_io(cx);
    let weekly = app.read_with(cx, |a, cx| a.reports.read(cx).weekly.clone().unwrap());
    let text = weekly.read_with(cx, |w, cx| w.editor.read(cx).value().to_string());
    assert_eq!(text, "## 主な作業\n\n- **Acme / Alpha**（1時間30分）：定例\n- **プロジェクトなし**（30分）：メモ整理\n\n## 課題\n- なし");
    click(cx, "weekly-copy");
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()), Some(text));
}

#[gpui::test]
fn weekly_report_requires_template(cx: &mut TestAppContext) {
    let (app, cx, _f) = ai_setup(cx, "x");
    app.update(cx, |a, cx| a.state.update(cx, |s, _| s.data.as_mut().unwrap().settings.weekly_report_template = "  ".into()));
    click(cx, "weekly-open");
    wait_io(cx);
    let weekly = app.read_with(cx, |a, cx| a.reports.read(cx).weekly.clone().unwrap());
    assert_eq!(weekly.read_with(cx, |w, _| w.error.clone()), Some("設定の「レポート」で出力テンプレートを保存してください。".into()));
}

#[gpui::test]
fn the_copy_button_writes_clipboard(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    // Grouped by tag on screen; the copy is still per project.
    app.update(cx, |a, cx| a.reports.update(cx, |r, cx| r.set_group_by(GroupBy::Tag, cx)));
    wait_io(cx);
    click(cx, "copy-totals");
    wait_io(cx);
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()), Some("Alpha\t1.5\nプロジェクトなし\t0.5".into()));
}

/// The month's report on screen.
fn show_month(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext) {
    app.update(cx, |a, cx| {
        a.reports.update(cx, |r, cx| {
            r.range = track_core::model::ReportRange::Month;
            cx.notify();
        })
    });
    wait_io(cx);
}

#[gpui::test]
fn the_output_buttons_are_alike_and_stay_put(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let at = |cx: &mut gpui::VisualTestContext, id: &'static str| cx.debug_bounds(id).unwrap_or_else(|| panic!("{id} not rendered"));
    let [weekly, copy, output] = ["weekly-open", "copy-totals", "output-open"].map(|id| at(cx, id));
    assert!(weekly.right() < copy.left() && copy.right() < output.left(), "{weekly:?} {copy:?} {output:?}");
    for b in [weekly, copy] {
        assert_eq!((b.top(), b.size.height), (output.top(), output.size.height), "one line, one height");
    }
    // 「コピーしました」 is shorter than the label it stands in for.
    click(cx, "copy-totals");
    wait_io(cx);
    assert_eq!(["weekly-open", "copy-totals", "output-open"].map(|id| at(cx, id)), [weekly, copy, output], "nothing moves while it says so");
    show_month(&app, cx);
    assert!(cx.debug_bounds("weekly-open").is_none(), "a month has no weekly report");
    assert_eq!(["copy-totals", "output-open"].map(|id| at(cx, id)), [copy, output], "the same places in the month");
}

fn clipboard(cx: &mut gpui::VisualTestContext) -> Option<String> {
    cx.read_from_clipboard().and_then(|c| c.text())
}

fn copied(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext) -> Option<String> {
    app.read_with(cx, |a, cx| a.reports.read(cx).copied.clone())
}

#[gpui::test]
fn the_month_copies_its_totals(cx: &mut TestAppContext) {
    // The 1st to the 28th are in the month whatever the day; the middle keeps clear of its ends.
    let mid = chrono::Datelike::with_day(&Local::now().date_naive(), 15).unwrap();
    let (app, cx, _f) = open_app_db(cx, |db| {
        insert_entry(db, "a", local(mid, 1, 0), local(mid, 2, 0), Some("p1"), "定例");
        let other = mid - chrono::Duration::days(8);
        insert_entry(db, "b", local(other, 1, 0), local(other, 1, 45), Some("p1"), "定例");
    });
    cx.simulate_keystrokes("secondary-2");
    wait_io(cx);
    show_month(&app, cx);
    click(cx, "copy-totals");
    wait_io(cx);
    assert_eq!(clipboard(cx), Some("Alpha\t1.75".into()), "both weeks");
}

#[gpui::test]
fn pressing_a_time_copies_it_and_says_so(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    click(cx, "time-p1");
    assert_eq!((clipboard(cx), copied(&app, cx)), (Some("1.5".into()), Some("time-p1".into())));
    assert!(app.read_with(cx, |a, cx| a.reports.read(cx).expanded.is_empty()), "the row did not open");
    click(cx, "time-total");
    assert_eq!((clipboard(cx), copied(&app, cx)), (Some("2".into()), Some("time-total".into())));
    // Said for two seconds from the last copy.
    cx.executor().advance_clock(std::time::Duration::from_millis(1900));
    assert!(copied(&app, cx).is_some());
    cx.executor().advance_clock(std::time::Duration::from_millis(200));
    assert_eq!(copied(&app, cx), None);
}

#[gpui::test]
fn an_entrys_time_copies_in_decimal_hours_either_way_it_is_shown(cx: &mut TestAppContext) {
    let (_app, cx, _f) = setup(cx);
    click(cx, "duration-hm");
    click(cx, "row-p1");
    wait_io(cx);
    click(cx, "time-p1-e1");
    assert_eq!(clipboard(cx), Some("0.5".into()));
    click(cx, "group-same-titles");
    cx.run_until_parked();
    click(cx, "time-p1-定例");
    assert_eq!(clipboard(cx), Some("1.5".into()), "the group's sum");
}

#[test]
fn a_share_is_of_the_whole_and_a_little_is_not_nothing() {
    use crate::reports::share_text;
    assert_eq!([share_text(30, 120), share_text(120, 120), share_text(0, 120)], ["25%", "100%", "0%"]);
    assert_eq!([share_text(15, 9600), share_text(48, 9600), share_text(0, 0)], ["<1%", "1%", "0%"]);
}

#[gpui::test]
fn long_times_stay_in_their_column(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    click(cx, "row-p1");
    wait_io(cx);
    click(cx, "duration-hm");
    let (usual, before) = (cx.debug_bounds("time-column").unwrap(), cx.debug_bounds("time-total").unwrap());
    app.update(cx, |a, cx| {
        a.reports.update(cx, |r, cx| {
            r.data.as_mut().unwrap().total_minutes = 1_234_567 * 60 + 45;
            cx.notify();
        })
    });
    cx.run_until_parked();
    let (column, total) = (cx.debug_bounds("time-column").unwrap(), cx.debug_bounds("time-total").unwrap());
    assert!(column.size.width > usual.size.width, "wider for a long time: {column:?} / {usual:?}");
    // The cell has 4px around the figure, outside the column's text.
    let inside = |c: gpui::Bounds<gpui::Pixels>, t: gpui::Bounds<gpui::Pixels>| t.left() + gpui::px(4.) >= c.left() && t.right() - gpui::px(4.) <= c.right();
    assert!(inside(usual, before) && inside(column, total), "{total:?} in {column:?}");
    for sel in ["time-p1", "time-p1-e1"] {
        let time = cx.debug_bounds(sel).unwrap();
        assert!((time.right() - total.right()).abs() < gpui::px(1.), "every row's times end together: {sel}");
    }
}

#[gpui::test]
fn open_all_looks_at_the_rows_on_screen(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let label = |app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext| app.read_with(cx, |a, cx| a.reports.read(cx).toggle_all_label());
    // Left open in another period: nothing on this screen is.
    app.update(cx, |a, cx| a.reports.update(cx, |r, _| r.expanded.insert("project:p2".into())));
    assert_eq!(label(&app, cx), "すべて開く");
    click(cx, "toggle-all");
    wait_io(cx);
    assert!(cx.debug_bounds("time-p1-e1").is_some(), "opened, not closed");
    assert_eq!(label(&app, cx), "すべて閉じる");
    click(cx, "toggle-all");
    cx.run_until_parked();
    assert!(cx.debug_bounds("time-p1-e1").is_none());
}

#[gpui::test]
fn pressing_an_entrys_row_shows_it_in_the_calendar(cx: &mut TestAppContext) {
    use crate::app::Page;
    // Three weeks back, late in the day: neither loaded nor in view.
    let day = track_core::dates::week_start(Local::now().date_naive()) - chrono::Duration::days(19);
    let (app, cx, _f) = open_app_db(cx, move |db| {
        seed_week(db);
        insert_entry(db, "old", local(day, 22, 0), local(day, 23, 0), Some("p1"), "夜の対応");
    });
    app.update(cx, |a, cx| a.calendar.update(cx, |c, cx| c.pin_daytime_scroll(cx)));
    cx.simulate_keystrokes("secondary-2");
    app.update(cx, |a, cx| a.reports.update(cx, |r, cx| {
        r.anchor = day;
        cx.notify();
    }));
    wait_io(cx);
    click(cx, "row-p1");
    wait_io(cx);
    click(cx, "time-p1-old");
    assert!(app.read_with(cx, |a, _| a.page) == Page::Reports, "its time only copies");
    click(cx, "row-p1-old");
    wait_io(cx);
    let (page, anchor, selected) = app.read_with(cx, |a, cx| (a.page, a.calendar.read(cx).anchor, a.calendar.read(cx).selected.clone()));
    assert_eq!((page, anchor, selected), (Page::Calendar, day, vec!["old".to_string()]));
    let (grid, entry) = (cx.debug_bounds("calendar-scroll").unwrap(), cx.debug_bounds("entry-old").expect("the entry is drawn"));
    assert!(entry.top() >= grid.top() && entry.bottom() <= grid.bottom(), "scrolled to it: {entry:?} in {grid:?}");
    // The report is as it was left.
    cx.simulate_keystrokes("secondary-2");
    wait_io(cx);
    assert!(cx.debug_bounds("row-p1-old").is_some());
}

#[gpui::test]
fn work_on_a_day_off_opens_the_whole_week(cx: &mut TestAppContext) {
    use crate::core::time::DayCount;
    // Sunday is not a work day.
    let sunday = track_core::dates::week_start(Local::now().date_naive());
    let (app, cx, _f) = open_app_db(cx, move |db| insert_entry(db, "s", local(sunday, 10, 0), local(sunday, 11, 0), Some("p1"), "休日の対応"));
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).day_count), DayCount::Workdays);
    cx.simulate_keystrokes("secondary-2");
    wait_io(cx);
    click(cx, "row-p1");
    wait_io(cx);
    click(cx, "row-p1-s");
    wait_io(cx);
    assert_eq!(app.read_with(cx, |a, cx| a.calendar.read(cx).day_count), DayCount::Seven);
    assert!(cx.debug_bounds("entry-s").is_some());
}

#[gpui::test]
fn the_report_follows_what_was_changed_in_the_calendar(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    cx.simulate_keystrokes("secondary-1");
    wait_io(cx);
    app.update_in(cx, |a, window, cx| a.calendar.update(cx, |c, cx| c.delete(&["e2".into()], window, cx)));
    wait_io(cx);
    cx.simulate_keystrokes("secondary-2");
    wait_io(cx);
    assert_eq!(app.read_with(cx, |a, cx| a.reports.read(cx).data.as_ref().map(|d| d.total_minutes)), Some(60));
}

#[gpui::test]
fn only_a_cut_title_tells_itself_in_full(cx: &mut TestAppContext) {
    let today = Local::now().date_naive();
    let (_app, cx, _f) = open_app_db(cx, move |db| {
        insert_entry(db, "short", local(today, 0, 0), local(today, 1, 0), Some("p1"), "定例");
        insert_entry(db, "long", local(today, 1, 0), local(today, 2, 0), Some("p1"), leak("とても長いタイトル".repeat(30)));
    });
    cx.simulate_keystrokes("secondary-2");
    wait_io(cx);
    click(cx, "row-p1");
    wait_io(cx);
    let hover = |cx: &mut gpui::VisualTestContext, sel: &'static str| {
        let b = cx.debug_bounds(sel).unwrap_or_else(|| panic!("{sel}"));
        cx.simulate_mouse_move(gpui::point(gpui::px(2.), gpui::px(2.)), None, Modifiers::none());
        cx.simulate_mouse_move(b.center(), None, Modifiers::none());
        cx.executor().advance_clock(std::time::Duration::from_secs(1));
        cx.run_until_parked();
        cx.debug_bounds("title-tooltip").is_some()
    };
    assert!(hover(cx, "title-p1-long"), "all of it");
    assert!(!hover(cx, "title-p1-short"), "it is already all there");
}

#[gpui::test]
fn duration_style_defaults_to_decimal_and_toggles(cx: &mut TestAppContext) {
    use crate::persist::DurationStyle;
    let (app, cx, _f) = setup(cx);
    assert_eq!(app.read_with(cx, |a, cx| a.reports.read(cx).duration(90, cx)), "1.5h");
    click(cx, "duration-hm");
    assert_eq!(app.read_with(cx, |a, cx| a.state.read(cx).persist.duration_style), DurationStyle::HoursMinutes);
    assert_eq!(app.read_with(cx, |a, cx| a.reports.read(cx).duration(90, cx)), "1h 30m");
    click(cx, "duration-decimal");
    assert_eq!(app.read_with(cx, |a, cx| a.reports.read(cx).duration(90, cx)), "1.5h");
}

fn row_keys(app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext) -> Vec<String> {
    app.read_with(cx, |a, cx| a.reports.read(cx).data.as_ref().map(|d| d.rows.iter().map(|r| r.key.clone()).collect()).unwrap_or_default())
}

#[gpui::test]
fn summary_column_is_gone(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    assert!(cx.debug_bounds("donut").is_none() && cx.debug_bounds("summary-toggle").is_none());
    let key = row_keys(&app, cx)[0].clone();
    let sel: &'static str = Box::leak(format!("row-{key}").into_boxed_str());
    let row = cx.debug_bounds(sel).expect("row");
    assert!(row.origin.x <= gpui::px(16.), "the table spans the full width: {row:?}");
}

#[gpui::test]
fn share_is_a_percentage_without_a_bar(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let keys = row_keys(&app, cx);
    assert_eq!(keys.len(), 2, "{keys:?}");
    for key in &keys {
        assert!(cx.debug_bounds(leak(format!("share-bar-{key}"))).is_none(), "no bar for {key}");
        assert!(cx.debug_bounds(leak(format!("share-{key}"))).is_some(), "a percentage for {key}");
    }
}

#[gpui::test]
fn reports_status_bar_shows_row_count_not_a_second_total(cx: &mut TestAppContext) {
    let (_app, cx, _f) = setup(cx);
    let bar = cx.debug_bounds("status-bar").expect("status bar");
    let rows = cx.debug_bounds("status-rows").expect("row count");
    assert!(bar.contains(&rows.center()));
    assert!(cx.debug_bounds("status-total").is_none(), "the table's 合計 row already shows the total");
}

#[gpui::test]
fn status_bar_hides_row_count_while_loading(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    assert!(cx.debug_bounds("status-rows").is_some());
    app.update(cx, |a, cx| a.reports.update(cx, |r, cx| {
        r.loading = true;
        cx.notify();
    }));
    cx.run_until_parked();
    assert!(cx.debug_bounds("status-rows").is_none(), "no stale count from the previous period");
}

fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

#[gpui::test]
fn heatmap_shows_a_year_between_the_filters_and_the_table(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let days = app.read_with(cx, |a, cx| a.reports.read(cx).heatmap.clone()).expect("heatmap loaded");
    assert!(days.len() >= 53 * 7, "at least 53 weeks, like GitHub's year");
    let today = Local::now().date_naive();
    assert_eq!(days.iter().find(|d| d.date == today).map(|d| d.minutes), Some(120), "today's 2h");
    assert!(cx.debug_bounds(leak(format!("heat-{today}"))).is_some());
    let heat = cx.debug_bounds("report-heatmap").expect("heatmap");
    assert!(heat.bottom() <= cx.debug_bounds("row-p1").expect("table row").top(), "above the table");
    assert!(heat.size.width > gpui::px(600.), "full width");
}

#[gpui::test]
fn clicking_a_heatmap_day_moves_to_its_period(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let first = app.read_with(cx, |a, cx| a.reports.read(cx).heatmap.clone()).unwrap()[0].date;
    click(cx, leak(format!("heat-{first}")));
    wait_io(cx);
    assert_eq!(app.read_with(cx, |a, cx| a.reports.read(cx).anchor), first);
}

#[test]
fn heatmap_dots_grow_with_the_hours() {
    use crate::reports::heatmap::dot_ratio;
    let sizes = [dot_ratio(0), dot_ratio(1), dot_ratio(120), dot_ratio(240), dot_ratio(480)];
    assert!(sizes.windows(2).all(|w| w[0] < w[1]), "{sizes:?}");
    assert_eq!(dot_ratio(480), dot_ratio(900), "full at 8h");
    assert!(dot_ratio(480) < 1., "dots never touch");
}

#[gpui::test]
fn a_day_with_time_has_a_larger_dot(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let first = app.read_with(cx, |a, cx| a.reports.read(cx).heatmap.clone()).unwrap()[0].date;
    let width = |cx: &mut gpui::VisualTestContext, d| cx.debug_bounds(leak(format!("heat-{d}"))).expect("dot").size.width;
    let (today, empty) = (width(cx, Local::now().date_naive()), width(cx, first));
    assert!(today > empty * 2., "{today:?} / {empty:?}");
}

#[test]
fn a_dot_takes_the_colour_of_what_the_day_went_to_most() {
    use crate::reports::heatmap::dot_color;
    use crate::ui::theme::Palette;
    use track_core::reports::{HeatDay, HeatShare};
    let share = |color: &str, minutes| HeatShare { key: color.into(), label: color.into(), color: color.into(), minutes };
    let day = |minutes, shares| HeatDay { date: Local::now().date_naive(), minutes, shares };
    let p = Palette::light();
    let blue = dot_color(&day(60, vec![share("#3b82f6", 60)]), &p);
    assert_eq!(dot_color(&day(240, vec![share("#3b82f6", 130), share("#f97316", 110)]), &p), blue, "the second is not mixed in");
    assert_ne!(dot_color(&day(60, vec![share("#f97316", 60)]), &p), blue);
    assert_eq!(dot_color(&day(0, vec![]), &p), p.heat_empty);
    assert_ne!(dot_color(&day(60, vec![]), &p), p.heat_empty, "time without a share still shows");
}

#[test]
fn the_band_rounds_only_its_outer_corners() {
    use crate::reports::heatmap::band_corners;
    let d = |m, day| chrono::NaiveDate::from_ymd_opt(2026, m, day).unwrap();
    let week = (d(11, 8), d(11, 15));
    assert_eq!(band_corners(d(11, 8), week), [true, true, false, false], "Sunday, the top");
    assert_eq!(band_corners(d(11, 11), week), [false; 4]);
    assert_eq!(band_corners(d(11, 14), week), [false, false, true, true], "Saturday, the bottom");
    // December 2026 starts on a Tuesday: a step at each end.
    let month = (d(12, 1), chrono::NaiveDate::from_ymd_opt(2027, 1, 1).unwrap());
    assert_eq!(band_corners(d(12, 1), month), [true, false, false, false]);
    assert_eq!(band_corners(d(12, 6), month), [true, false, false, false], "the 1st is not beside the 6th");
    assert_eq!(band_corners(d(12, 31), month), [false, false, true, false]);
}

#[gpui::test]
fn heatmap_labels_sit_on_the_grid(cx: &mut TestAppContext) {
    use crate::reports::heatmap::month_label;
    let (app, cx, _f) = setup(cx);
    let days = app.read_with(cx, |a, cx| a.reports.read(cx).heatmap.clone()).unwrap();
    let center = |cx: &mut gpui::VisualTestContext, sel: String| cx.debug_bounds(leak(sel.clone())).unwrap_or_else(|| panic!("{sel}")).center();
    let near = |a: gpui::Pixels, b: gpui::Pixels| (a - b).abs() <= gpui::px(1.);
    let (first, below) = (center(cx, format!("heat-{}", days[0].date)), center(cx, format!("heat-{}", days[1].date)));
    let slot = below.y - first.y;
    for (day, name) in days.iter().zip(["日", "月", "火", "水", "木", "金", "土"]) {
        let (label, dot) = (center(cx, format!("heat-weekday-{name}")), center(cx, format!("heat-{}", day.date)));
        assert!(near(label.y, dot.y) && near(label.x, dot.x - slot), "{name}: {label:?} / {dot:?}");
    }
    let named: Vec<_> = days.chunks(7).map(|w| w[0].date).filter(|d| month_label(*d).is_some()).collect();
    assert!(named.len() >= 12);
    for d in named {
        let (label, dot) = (center(cx, format!("heat-month-{d}")), center(cx, format!("heat-{d}")));
        assert!(near(label.x, dot.x) && near(label.y, dot.y - slot), "{d}: {label:?} / {dot:?}");
    }
}

#[test]
fn a_wide_window_fits_more_weeks() {
    use crate::reports::heatmap::weeks_for_width;
    assert_eq!([weeks_for_width(360.), weeks_for_width(940.)], [53, 53]);
    assert_eq!(weeks_for_width(1200.), 68, "68 weeks and the weekday names, 17px each, in 1176px");
}

#[gpui::test]
fn the_heatmap_fills_the_window_as_it_is_resized(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let centre = |cx: &mut gpui::VisualTestContext| {
        app.read_with(cx, |a, cx| a.reports.read(cx).heatmap.as_ref().map(|d| (d[d.len() / 7 / 2 * 7].date, d.len() as i64 / 7))).unwrap()
    };
    let (week, _) = centre(cx);
    for width in [2560., 1300., 1900.] {
        cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(900.)));
        wait_io(cx);
        assert_eq!(centre(cx), (week, crate::reports::heatmap::weeks_for_width(width)), "the period stays in the middle");
        let (heat, grid) = (cx.debug_bounds("report-heatmap").unwrap(), cx.debug_bounds("report-heatmap-grid").unwrap());
        assert!(heat.right() - grid.right() < gpui::px(12. + 17.), "{width}: {grid:?} in {heat:?}");
    }
    assert_eq!(app.read_with(cx, |a, cx| a.reports.read(cx).heat_shift), 0, "resizing does not slide");
}

#[gpui::test]
fn a_narrow_window_keeps_the_weekday_names(cx: &mut TestAppContext) {
    let (_app, cx, _f) = setup(cx);
    cx.simulate_resize(gpui::size(gpui::px(360.), gpui::px(480.)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("heat-weekday-日").expect("weekday").left() >= gpui::px(0.));
}

#[test]
fn the_background_dots_leave_room_for_the_days_and_labels() {
    use crate::reports::heatmap::has_backdrop_dot;
    let dot = |col, row| has_backdrop_dot(col, row, 53, &[4], 17., 0.);
    assert!(!dot(0, 0) && !dot(52, 6), "the days draw their own");
    assert!(!dot(-1, 3), "a weekday name");
    assert!(dot(-2, 3) && dot(53, 3), "beside the graph");
    assert!(!dot(4, -1), "a month name");
    assert!(dot(3, -1) && dot(5, -1) && dot(-1, -1), "beside a month name");
    assert!(dot(4, 7), "below the days");
    assert!(!has_backdrop_dot(5, -1, 53, &[4], 9., 0.), "a name covers its neighbours in a narrow window");
}

#[test]
fn the_background_moves_with_the_sliding_days() {
    use crate::reports::heatmap::has_backdrop_dot;
    // Three weeks right of its place: the days left a gap of three weeks behind them.
    let dot = |col, row| has_backdrop_dot(col, row, 53, &[4], 17., 3.);
    assert!(dot(-1, 3) && dot(-3, 3), "the gap is filled");
    assert!(!dot(-4, 3), "the weekday names stay where they are");
    assert!(!dot(0, 3) && !dot(49, 3), "the days on screen");
    assert!(dot(50, 3), "days past the edge are cut off, so the background goes on there");
    assert!(!dot(4, -1), "month names take their room along");
}

#[test]
fn a_heatmap_tooltip_names_three_shares() {
    use track_core::reports::{HeatDay, HeatShare};
    let share = |label: &str, minutes| HeatShare { key: label.into(), label: label.into(), color: "#3b82f6".into(), minutes };
    let mut day = HeatDay { date: Local::now().date_naive(), minutes: 240, shares: vec![share("A", 180), share("B", 60)] };
    assert_eq!(crate::reports::heatmap::share_lines(&day), vec!["A 75%", "B 25%"]);
    day.shares.extend([share("C", 30), share("D", 20), share("E", 10)]);
    assert_eq!(crate::reports::heatmap::share_lines(&day).last().unwrap(), "ほか2件");
}

#[gpui::test]
fn heatmap_dots_are_round(cx: &mut TestAppContext) {
    let (_app, cx, _f) = setup(cx);
    let today = Local::now().date_naive();
    let cell = cx.debug_bounds(leak(format!("heat-{today}"))).expect("today's cell").size;
    assert!((cell.width - cell.height).abs() < gpui::px(0.5), "{cell:?}");
}

#[gpui::test]
fn heatmap_stays_low_in_a_wide_window(cx: &mut TestAppContext) {
    let (_app, cx, _f) = setup(cx);
    cx.simulate_resize(gpui::size(gpui::px(2560.), gpui::px(1400.)));
    cx.run_until_parked();
    let today = Local::now().date_naive();
    let cell = cx.debug_bounds(leak(format!("heat-{today}"))).expect("today's cell").size;
    assert!(cell.height <= gpui::px(crate::reports::heatmap::MAX_SIDE), "{cell:?}");
    assert!((cell.width - cell.height).abs() < gpui::px(0.5), "still square: {cell:?}");
    let heat = cx.debug_bounds("report-heatmap").expect("heatmap");
    let grid = cx.debug_bounds("report-heatmap-grid").expect("grid");
    let (left, right) = (grid.left() - heat.left(), heat.right() - grid.right());
    assert!((left - right).abs() < gpui::px(30.), "centered: {left:?} / {right:?}");
}

#[test]
fn heatmap_labels_the_week_that_holds_a_months_first_day() {
    use crate::reports::heatmap::month_label;
    let d = |m, day| chrono::NaiveDate::from_ymd_opt(2026, m, day).unwrap();
    assert_eq!(month_label(d(11, 1)), Some("11月".to_string()), "starts on the 1st");
    assert_eq!(month_label(d(11, 29)), Some("12月".to_string()), "holds 12/1");
    assert_eq!(month_label(d(11, 8)), None);
}

#[test]
fn a_heatmap_day_picks_its_week_or_month() {
    use crate::reports::heatmap::pick_range;
    use track_core::model::ReportRange;
    let d = |m, day| chrono::NaiveDate::from_ymd_opt(2026, m, day).unwrap();
    assert_eq!(pick_range(ReportRange::Week, d(11, 11)), (d(11, 8), d(11, 15)), "Sunday-start week");
    assert_eq!(pick_range(ReportRange::Month, d(11, 11)), (d(11, 1), d(12, 1)));
}

#[gpui::test]
fn hovering_a_heatmap_day_marks_what_a_click_would_pick(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let first = app.read_with(cx, |a, cx| a.reports.read(cx).heatmap.clone()).unwrap()[0].date;
    let b = cx.debug_bounds(leak(format!("heat-{first}"))).expect("cell");
    cx.simulate_mouse_move(b.center(), None, Modifiers::none());
    assert_eq!(app.read_with(cx, |a, cx| a.reports.read(cx).heat_hover), Some(first));
    cx.simulate_mouse_move(gpui::point(gpui::px(5.), gpui::px(5.)), None, Modifiers::none());
    assert_eq!(app.read_with(cx, |a, cx| a.reports.read(cx).heat_hover), None, "leaving the cell clears it");
}

#[gpui::test]
fn the_gap_beside_a_heatmap_cell_clicks_that_cell(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let first = app.read_with(cx, |a, cx| a.reports.read(cx).heatmap.clone()).unwrap()[0].date;
    let cell = cx.debug_bounds(leak(format!("heat-{first}"))).expect("cell");
    // Just right of the square, in the gap before the next week's cell.
    let gap = gpui::point(cell.right() + gpui::px(1.), cell.center().y);
    cx.simulate_click(gap, Modifiers::none());
    wait_io(cx);
    assert_eq!(app.read_with(cx, |a, cx| a.reports.read(cx).anchor), first);
}

#[gpui::test]
fn moving_period_remembers_the_one_to_fade_from(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    let shown = app.read_with(cx, |a, cx| a.reports.read(cx).heat_shown);
    assert!(shown.is_some(), "the shown period is remembered");
    let first = app.read_with(cx, |a, cx| a.reports.read(cx).heatmap.clone()).unwrap()[0].date;
    click(cx, leak(format!("heat-{first}")));
    wait_io(cx);
    assert_eq!(app.read_with(cx, |a, cx| a.reports.read(cx).heat_from), shown, "cells fade from the previous period");
}

#[gpui::test]
fn the_heatmap_slides_by_the_weeks_it_moved(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    assert_eq!(app.read_with(cx, |a, cx| a.reports.read(cx).heat_shift), 0, "nothing to slide at first");
    let first = app.read_with(cx, |a, cx| a.reports.read(cx).heatmap.clone()).unwrap()[0].date;
    click(cx, leak(format!("heat-{first}")));
    wait_io(cx);
    // The first column's week is now the middle one: the range moved half its weeks back.
    let half = app.read_with(cx, |a, cx| a.reports.read(cx).heat_weeks) / 2;
    assert_eq!(app.read_with(cx, |a, cx| a.reports.read(cx).heat_shift), -half);
    let now_first = app.read_with(cx, |a, cx| a.reports.read(cx).heatmap.clone()).unwrap()[0].date;
    assert_eq!((first - now_first).num_weeks(), half);
}

#[test]
fn the_band_marks_the_period_and_the_hovered_range() {
    use crate::reports::heatmap::band_opacity;
    assert_eq!(band_opacity(true, false), 1.0, "the report's period");
    assert_eq!(band_opacity(true, true), 1.0, "hovering the period changes nothing");
    assert_eq!(band_opacity(false, false), 0., "nothing elsewhere");
    let hover = band_opacity(false, true);
    assert!(hover > 0. && hover < 1., "{hover}");
}

#[gpui::test]
fn moving_the_period_keeps_the_table_until_the_new_one_is_ready(cx: &mut TestAppContext) {
    let (app, cx, _f) = setup(cx);
    click(cx, "row-p1");
    wait_io(cx);
    app.update(cx, |a, cx| {
        a.reports.update(cx, |r, cx| {
            r.anchor -= chrono::Duration::days(7);
            r.ensure_loaded(cx);
            assert!(r.data.is_some(), "the old table stays while the new one loads");
            assert!(matches!(r.children.get("project:p1"), Some(Children::Loaded(_))), "and so do the open row's entries");
        })
    });
    wait_io(cx);
    let (rows, child) = app.read_with(cx, |a, cx| {
        let r = a.reports.read(cx);
        (r.data.as_ref().map(|d| d.rows.len()), r.children.get("project:p1").cloned())
    });
    assert_eq!(rows, Some(0), "last week has no entries");
    assert!(child.is_none() || matches!(child, Some(Children::Loaded(_))), "never left loading: {child:?}");
}

#[gpui::test]
fn include_leave_toggle_adds_the_leave_row(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    f.db().set_leave(Local::now().date_naive(), Some(track_core::model::LeaveKind::Full)).unwrap();
    let has_leave = |app: &gpui::Entity<crate::app::TrackApp>, cx: &mut gpui::VisualTestContext| row_keys(app, cx).iter().any(|k| k == track_core::reports::LEAVE_KEY);
    assert!(!has_leave(&app, cx));
    click(cx, "include-leave");
    wait_io(cx);
    assert!(app.read_with(cx, |a, cx| a.state.read(cx).persist.include_leave));
    assert!(has_leave(&app, cx), "{:?}", row_keys(&app, cx));
    click(cx, "include-leave");
    wait_io(cx);
    assert!(!has_leave(&app, cx));
}

#[gpui::test]
fn leave_row_opens_to_its_days(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    let today = Local::now().date_naive();
    f.db().set_leave(today, Some(track_core::model::LeaveKind::Am)).unwrap();
    click(cx, "include-leave");
    wait_io(cx);
    click(cx, "row-__leave__");
    wait_io(cx);
    let child = app.read_with(cx, |a, cx| a.reports.read(cx).children.get("project:__leave__").cloned());
    match child {
        Some(Children::Leave(days)) => {
            assert_eq!(days.len(), 1);
            assert_eq!((days[0].date, days[0].kind.clone()), (today, track_core::model::LeaveDayKind::Am));
        }
        other => panic!("expected the leave days, got {other:?}"),
    }
}

#[gpui::test]
fn custom_outputs_never_get_leave(cx: &mut TestAppContext) {
    let (app, cx, f) = setup(cx);
    f.db().set_leave(Local::now().date_naive(), Some(track_core::model::LeaveKind::Full)).unwrap();
    click(cx, "include-leave");
    wait_io(cx);
    let (ctx, shown_total) = app.read_with(cx, |a, cx| {
        let r = a.reports.read(cx);
        (r.output_context(), r.data.as_ref().unwrap().total_minutes)
    });
    assert!(ctx.rows.iter().all(|r| r.key != track_core::reports::LEAVE_KEY), "no 休暇 row");
    assert_eq!(ctx.total, shown_total - 450, "the total without leave");
    assert!(!ctx.query.include_leave);
}

fn with_leave_on(cx: &mut TestAppContext) -> (gpui::Entity<crate::app::TrackApp>, &mut gpui::VisualTestContext, Fixture) {
    let (app, cx, f) = setup(cx);
    f.db().set_leave(Local::now().date_naive(), Some(track_core::model::LeaveKind::Full)).unwrap();
    click(cx, "include-leave");
    wait_io(cx);
    (app, cx, f)
}

#[gpui::test]
fn the_row_count_leaves_out_leave(cx: &mut TestAppContext) {
    let (app, cx, _f) = with_leave_on(cx);
    let (rows, count) = app.read_with(cx, |a, cx| {
        let r = a.reports.read(cx);
        (r.data.as_ref().unwrap().rows.len(), r.row_count())
    });
    assert_eq!(count, Some(rows - 1), "休暇 is not a project");
}

#[gpui::test]
fn expanding_all_opens_leave_too(cx: &mut TestAppContext) {
    let (app, cx, _f) = with_leave_on(cx);
    click(cx, "toggle-all");
    wait_io(cx);
    let (expanded, child) = app.read_with(cx, |a, cx| {
        let r = a.reports.read(cx);
        (r.expanded.clone(), r.children.get("project:__leave__").cloned())
    });
    assert!(expanded.contains("project:__leave__"), "{expanded:?}");
    assert!(matches!(child, Some(Children::Leave(ref d)) if d.len() == 1), "{child:?}");
}

#[test]
fn grouped_leave_days_count_by_kind() {
    use track_core::model::{LeaveDay, LeaveDayKind};
    let d = |day: u32, kind: LeaveDayKind, minutes: i64| LeaveDay { date: chrono::NaiveDate::from_ymd_opt(2026, 11, day).unwrap(), kind, minutes };
    let days = [
        d(3, LeaveDayKind::Holiday("文化の日".into()), 450),
        d(10, LeaveDayKind::Am, 225),
        d(12, LeaveDayKind::Full, 450),
        d(13, LeaveDayKind::Am, 225),
        d(23, LeaveDayKind::Holiday("勤労感謝の日".into()), 450),
    ];
    let groups = crate::reports::group_leave_days(&days);
    let got: Vec<(&str, usize, i64)> = groups.iter().map(|g| (g.label.as_str(), g.count, g.minutes)).collect();
    assert_eq!(got, vec![("祝日", 2, 900), ("前半休", 2, 450), ("休暇", 1, 450)]);
}

#[gpui::test]
fn custom_output_table_columns_line_up_with_long_text(cx: &mut TestAppContext) {
    let long = "とても長い集計名".repeat(12);
    let ai = format!(r#"{{"groups":[{{"label":"{long}","summary":"会議","entryIds":["e1"]}},{{"label":"定例","summary":"{long}","entryIds":["e2"]}}]}}"#);
    let (_app, cx, _f) = ai_setup(cx, Box::leak(ai.into_boxed_str()));
    click(cx, "output-open");
    wait_io(cx);
    click(cx, "format-select");
    click(cx, "format-ai");
    click(cx, "output-create");
    wait_io(cx);
    for col in 0..2 {
        let head = cx.debug_bounds(Box::leak(format!("output-head-{col}").into_boxed_str())).expect("header cell");
        for row in 0..2 {
            let cell = cx.debug_bounds(Box::leak(format!("output-cell-{row}-{col}").into_boxed_str())).expect("row cell");
            assert_eq!((cell.left(), cell.size.width), (head.left(), head.size.width), "row {row} column {col}");
        }
    }
    // The long text wraps inside its column instead of widening it.
    let long_cell = cx.debug_bounds("output-cell-0-0").unwrap();
    let short_cell = cx.debug_bounds("output-cell-1-0").unwrap();
    assert!(long_cell.size.height > short_cell.size.height, "{long_cell:?} {short_cell:?}");
}
