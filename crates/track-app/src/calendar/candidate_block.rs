//! A candidate inside a day column: unregistered time found in an AI conversation log, drawn as
//! a dashed outline until it is registered or discarded.
use super::entry_block::BlockLook;
use crate::core::time::{DAY_MINUTES, format_duration};
use crate::ui::theme::*;
use chrono::{Local, NaiveDate, Timelike};
use gpui_component::{Icon, IconName};
use gpui::{Div, FontWeight, InteractiveElement, ParentElement, Stateful, Styled, div, prelude::FluentBuilder, px};
use track_core::model::{Candidate, Project};
use track_core::repo::candidates::folder_label;

/// 「Claude Code · track」: the tool, and the work folder's name where the log has one.
pub fn candidate_label(c: &Candidate) -> String {
    let tool = if c.source == "codex" { "Codex" } else { "Claude Code" };
    match c.folder.as_deref().map(folder_label).filter(|f| !f.is_empty()) {
        Some(folder) => format!("{tool} · {folder}"),
        None => tool.to_string(),
    }
}

/// What tells this candidate from the others on screen: its id once saved, else its
/// conversation and start time (it is still 作業中).
pub fn candidate_key(c: &Candidate) -> String {
    match &c.id {
        Some(id) => id.clone(),
        None => format!("open-{}-{}", c.session_id, c.start.with_timezone(&Local).format("%H%M")),
    }
}

/// The candidate's minutes within `day` (local time); `None` when it starts on another day.
pub fn candidate_span(c: &Candidate, day: NaiveDate) -> Option<(i64, i64)> {
    let start = c.start.with_timezone(&Local);
    if start.date_naive() != day {
        return None;
    }
    let from = (start.hour() * 60 + start.minute()) as i64;
    Some((from, (from + (c.end - c.start).num_minutes()).min(DAY_MINUTES)))
}

/// `project`: the one last registered from the candidate's folder, where one is known, else the
/// one the AI guessed (`guessed`, shown with 「？」).
pub fn render_candidate(p: Palette, c: &Candidate, project: Option<&Project>, guessed: bool, look: BlockLook) -> Stateful<Div> {
    let key = candidate_key(c);
    let sel = {
        let key = key.clone();
        move |part: &'static str| {
            let key = key.clone();
            move || format!("candidate-{key}-{part}")
        }
    };
    let open = c.id.is_none();
    let duration = format_duration((c.end - c.start).num_minutes(), look.style);
    // The AI's title once it has one; until then the conversation's own, fainter.
    let ai_title = c.name.as_ref().map(|n| n.title.clone()).filter(|t| !t.trim().is_empty());
    let provisional = ai_title.is_none();
    let title = ai_title.or_else(|| c.provisional_title.clone().filter(|t| !t.trim().is_empty()));
    let flagged = c.name.as_ref().is_some_and(|n| n.flagged);
    let whole = key.clone();
    div()
        .id(gpui::SharedString::from(format!("candidate-{key}")))
        .debug_selector(move || format!("candidate-{whole}"))
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(2.))
        .right(px(4.))
        .overflow_hidden()
        .rounded_md()
        .border_1()
        .border_dashed()
        .border_color(p.candidate_border)
        .bg(p.candidate_bg)
        .text_color(p.candidate_text)
        .px_2()
        .py_1()
        .text_xs()
        .cursor(gpui::CursorStyle::PointingHand)
        .child(
            div()
                .pt(px(look.title_top))
                .flex()
                .flex_col()
                .child(
                    div()
                        .flex()
                        .gap_1()
                        .when(!look.beside, |d| d.flex_col().gap_0())
                        // The conversation's title is what tells the work; the tool and folder
                        // only stand in when there is none.
                        // A title or memo that looks like it holds a secret: checked before registering.
                        .when(flagged, |d| {
                            d.child(div().debug_selector(sel("flag")).flex_shrink_0().text_color(p.danger).child(Icon::new(IconName::TriangleAlert).size(px(12.))))
                        })
                        .child(match title {
                            Some(t) => div()
                                .debug_selector(sel("title"))
                                .when(provisional, |d| {
                                    // (`-provisional` marks the conversation's title for the tests.)
                                    d.relative().text_color(p.candidate_text_provisional).child(div().debug_selector(sel("provisional")).absolute().top_0().left_0().size(px(1.)))
                                })
                                .child(t),
                            None => div().debug_selector(sel("label")).child(candidate_label(c)),
                        }
                        .min_w_0()
                        .flex_shrink_0()
                        .when(look.beside, |d| d.flex_1())
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD))
                        .when(open, |d| d.child(div().debug_selector(sel("open")).flex_shrink_0().text_color(p.text_muted).child("作業中")))
                        .child(div().debug_selector(sel("duration")).flex_shrink_0().text_size(px(11.)).line_height(px(15.)).font_family(MONO).text_color(p.text_muted).child(duration)),
                )
                // The project it will be registered to unless changed, with its colour as on entries.
                .when_some(project, |d, pr| {
                    d.child(
                        div()
                            .debug_selector(sel("project"))
                            .flex()
                            .items_center()
                            .gap_1()
                            .text_color(p.text_muted)
                            .child(div().flex_shrink_0().size(px(6.)).rounded_full().bg(hex(&pr.color)))
                            .child(div().min_w_0().truncate().child(pr.name.clone()))
                            // Only the AI's guess: not yet what the folder is known for.
                            .when(guessed, |d| d.child(div().debug_selector(sel("guess")).flex_shrink_0().child("？"))),
                    )
                }),
        )
}
