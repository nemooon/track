//! Pure helpers for ProjectPickerPopover / ProjectSelectPopover / EntryEditDialog.
use track_core::model::{Project, Tag};

/// Case-insensitive match on project or client name, grouped by client name in first-seen order.
pub fn filter_projects<'a>(projects: &'a [Project], query: &str) -> Vec<(String, Vec<&'a Project>)> {
    let q = query.to_lowercase();
    let mut groups: Vec<(String, Vec<&Project>)> = Vec::new();
    for p in projects.iter().filter(|p| !p.archived) {
        if !q.is_empty() && !p.name.to_lowercase().contains(&q) && !p.client.name.to_lowercase().contains(&q) {
            continue;
        }
        match groups.iter_mut().find(|(c, _)| *c == p.client.name) {
            Some((_, list)) => list.push(p),
            None => groups.push((p.client.name.clone(), vec![p])),
        }
    }
    groups
}

/// How many recently used projects lead the list.
pub const RECENT_PROJECTS: usize = 3;

/// The project list's sections: the recently used ones first while nothing is typed (unless the
/// whole list is hardly longer), then the matches by client.
pub fn project_sections<'a>(projects: &'a [Project], recent: &[String], query: &str) -> Vec<(String, Vec<&'a Project>)> {
    let mut sections = filter_projects(projects, query);
    if query.is_empty() && sections.iter().map(|(_, ps)| ps.len()).sum::<usize>() > RECENT_PROJECTS {
        let recent: Vec<&Project> = recent.iter().take(RECENT_PROJECTS).filter_map(|id| projects.iter().find(|p| &p.id == id && !p.archived)).collect();
        if !recent.is_empty() {
            sections.insert(0, (RECENT_HEADING.into(), recent));
        }
    }
    sections
}

pub const RECENT_HEADING: &str = "最近使ったもの";

/// Prefix matches (case-insensitive, exact match excluded), at most 8; all titles when empty.
pub fn title_suggestions(titles: &[String], input: &str) -> Vec<String> {
    let q = input.trim().to_lowercase();
    titles
        .iter()
        .filter(|t| q.is_empty() || (t.to_lowercase().starts_with(&q) && t.to_lowercase() != q))
        .take(8)
        .cloned()
        .collect()
}

/// The tags matching `query` (case-insensitive), the project's own (`locked`) first, and the
/// name a new tag would get: what was typed, unless a tag is called that already.
pub fn filter_tags<'a>(tags: &'a [Tag], locked: &[String], query: &str) -> (Vec<&'a Tag>, Option<String>) {
    let name = query.trim();
    let q = name.to_lowercase();
    let matching = |own: bool| tags.iter().filter(move |t| locked.contains(&t.id) == own).filter(|t| t.name.to_lowercase().contains(&q));
    let new = (!name.is_empty() && !tags.iter().any(|t| t.name.to_lowercase() == q)).then(|| name.to_string());
    (matching(true).chain(matching(false)).collect(), new)
}

/// `new Set([...locked, ...selected])`
pub fn merged_tag_ids(selected: &[String], locked: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for id in locked.iter().chain(selected) {
        if !out.contains(id) {
            out.push(id.clone());
        }
    }
    out
}

pub fn locked_tag_ids(project: Option<&Project>) -> Vec<String> {
    project.map(|p| p.tags.iter().map(|t| t.tag_id.clone()).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::fake_data;

    #[test]
    fn filter_projects_matches_client_or_project_name() {
        let ps = fake_data().projects;
        let all = filter_projects(&ps, "acme");
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].0, "Acme");
        assert_eq!(all[0].1.len(), 2);
        let beta = filter_projects(&ps, "BET");
        assert_eq!(beta[0].1.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), vec!["Beta"]);
        assert!(filter_projects(&ps, "zzz").is_empty());
    }

    #[test]
    fn project_sections_lead_with_the_recent_ones_until_something_is_typed() {
        let mut ps = fake_data().projects;
        for i in 3..6 {
            ps.push(Project { id: format!("p{i}"), name: format!("P{i}"), ..ps[1].clone() });
        }
        let recent = ["p5".to_string(), "gone".into(), "p2".into()];
        let ids = |s: &[(String, Vec<&Project>)]| s.iter().map(|(h, ps)| (h.clone(), ps.iter().map(|p| p.id.clone()).collect::<Vec<_>>())).collect::<Vec<_>>();
        let all = ids(&project_sections(&ps, &recent, ""));
        assert_eq!(all[0], (RECENT_HEADING.to_string(), vec!["p5".to_string(), "p2".into()]));
        assert_eq!(all[1].1.len(), 5, "they stay under their client too");
        assert_eq!(ids(&project_sections(&ps, &recent, "bet")), vec![("Acme".to_string(), vec!["p2".to_string()])]);
        assert_eq!(ids(&project_sections(&ps[..2], &recent, "")).len(), 1, "a short list needs no shortcut");
    }

    #[test]
    fn title_suggestions_prefix_limit_8() {
        let mut titles: Vec<String> = (0..10).map(|i| format!("定例{i}")).collect();
        titles.push("定例".into());
        titles.push("別件".into());
        let s = title_suggestions(&titles, " 定例 ");
        assert_eq!(s.len(), 8);
        assert!(!s.contains(&"定例".to_string()));
        assert_eq!(title_suggestions(&titles, "").len(), 8);
        assert_eq!(title_suggestions(&["Daily".into()], "dai"), vec!["Daily".to_string()]);
    }

    #[test]
    fn filter_tags_puts_the_projects_own_first_and_offers_a_new_name() {
        let tag = |id: &str, name: &str| Tag { id: id.into(), name: name.into(), color: "#000000".into() };
        let tags = [tag("1", "Review"), tag("2", "調査"), tag("3", "定例"), tag("4", "定例の準備")];
        let ids = |q: &str| {
            let (ts, new) = filter_tags(&tags, &["3".into()], q);
            (ts.iter().map(|t| t.id.as_str()).collect::<Vec<_>>().join(","), new)
        };
        assert_eq!(ids(""), ("3,1,2,4".into(), None));
        assert_eq!(ids(" 定例 "), ("3,4".into(), None), "there is a 定例 already");
        assert_eq!(ids("定"), ("3,4".into(), Some("定".into())));
        assert_eq!(ids("review"), ("1".into(), None), "whatever the case");
        assert_eq!(ids("設計"), ("".into(), Some("設計".into())));
    }

    #[test]
    fn merged_tag_ids_unions_locked() {
        assert_eq!(merged_tag_ids(&["b".into(), "a".into()], &["a".into(), "c".into()]), vec!["a", "c", "b"]);
    }
}
