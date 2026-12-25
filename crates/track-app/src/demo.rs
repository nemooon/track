//! The browser demo's made-up data: the clients and projects of `scripts/seed-demo.py`, with the
//! days up to today filled, so the calendar opens on something. No real data.
use chrono::{Datelike, Duration, NaiveDate};
use track_core::model::NewEntry;
use track_core::{Db, error::Result};

const TAGS: [(&str, &str); 4] = [("打合せ", "#8b5cf6"), ("開発", "#0ea5e9"), ("デザイン", "#f97316"), ("事務", "#64748b")];
const CLIENTS: [&str; 3] = ["アオバ製作所", "ミナト商事", "社内"];
/// (client, name, color)
const PROJECTS: [(usize, &str, &str); 4] = [
    (0, "コーポレートサイト改修", "#2563eb"),
    (1, "受発注システム保守", "#16a34a"),
    (1, "採用サイト", "#ea580c"),
    (2, "定例・事務", "#7c3aed"),
];

/// (start, end, project, title, tag), the times in minutes from midnight.
type Row = (i64, i64, usize, &'static str, Option<usize>);
const DAYS: [&[Row]; 5] = [
    &[
        (600, 630, 3, "朝会", Some(0)),
        (630, 750, 0, "トップページのワイヤー作成", Some(2)),
        (810, 900, 0, "お知らせ一覧のコーディング", Some(1)),
        (900, 960, 1, "問い合わせ対応", None),
        (960, 1080, 1, "発注 CSV の取込み修正", Some(1)),
    ],
    &[
        (600, 630, 3, "朝会", Some(0)),
        (630, 720, 2, "採用サイトの構成案", Some(2)),
        (780, 840, 2, "採用担当者と打合せ", Some(0)),
        (840, 1050, 0, "お知らせ一覧のコーディング", Some(1)),
        (1050, 1110, 3, "経費精算", Some(3)),
    ],
    &[
        (600, 630, 3, "朝会", Some(0)),
        (630, 780, 1, "在庫画面の検索を速くする", Some(1)),
        (840, 900, 0, "デザインレビュー", Some(0)),
        (900, 1110, 2, "募集要項ページのデザイン", Some(2)),
    ],
    &[
        (600, 630, 3, "朝会", Some(0)),
        (630, 750, 1, "在庫画面の検索を速くする", Some(1)),
        (810, 930, 0, "フォームの入力チェック", Some(1)),
        (930, 990, 2, "写真の選定", Some(2)),
    ],
    &[
        (600, 630, 3, "朝会", Some(0)),
        (630, 720, 0, "公開前の確認", Some(1)),
        (780, 900, 1, "帳票の修正", Some(1)),
        (900, 960, 3, "週報", Some(3)),
    ],
];

/// How many weeks before this one are filled (the reports' heatmap).
const PAST_WEEKS: i64 = 26;

/// Fills an empty DB with the days up to `today` (local dates).
pub fn fill(db: &mut Db, today: NaiveDate) -> Result<()> {
    let tags = TAGS.iter().map(|(name, color)| db.create_tag(name, color)).collect::<Result<Vec<_>>>()?;
    let clients = CLIENTS.iter().map(|name| db.create_client(name)).collect::<Result<Vec<_>>>()?;
    let projects = PROJECTS.iter().map(|(client, name, color)| db.create_project_with_tags(&clients[*client], name, color, &[])).collect::<Result<Vec<_>>>()?;
    let mut day = track_core::dates::week_start(today) - Duration::weeks(PAST_WEEKS);
    while day <= today {
        let weekday = day.weekday().num_days_from_monday() as usize;
        if let Some(rows) = DAYS.get(weekday) {
            // Earlier weeks leave out a row here and there, so the heatmap has light and dark days.
            let this_week = day >= track_core::dates::week_start(today);
            let skip = (day.ordinal() as usize * 7) % 6;
            for (i, (start, end, project, title, tag)) in rows.iter().enumerate() {
                if !this_week && i == skip {
                    continue;
                }
                let at = |minutes: i64| track_core::dates::local_at(day.and_hms_opt(0, 0, 0).unwrap() + Duration::minutes(minutes)).to_utc();
                db.create_entry(NewEntry {
                    project_id: Some(projects[*project].clone()),
                    start: at(*start),
                    end: at(*end),
                    title: Some(title.to_string()),
                    tag_ids: tag.iter().map(|t| tags[*t].clone()).collect(),
                    ..Default::default()
                })?;
            }
        }
        day += Duration::days(1);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_demo_fills_this_week_up_to_today() {
        let mut db = Db::open_in_memory().unwrap();
        let thursday = NaiveDate::from_ymd_opt(2026, 12, 24).unwrap();
        fill(&mut db, thursday).unwrap();
        let at = |d: NaiveDate| track_core::dates::local_midnight(d);
        let week = db.entries(at(thursday - Duration::days(4)), at(thursday + Duration::days(3))).unwrap();
        assert_eq!(week.len(), DAYS[..4].iter().map(|d| d.len()).sum::<usize>());
        assert_eq!(db.projects(false).unwrap().len(), PROJECTS.len());
    }
}
