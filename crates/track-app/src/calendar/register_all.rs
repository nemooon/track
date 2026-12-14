//! 「まとめて登録」 in the toolbar: the shown days' candidates that are ready as they stand (named
//! by the AI, not flagged, their folder's project known) registered in one go, after a
//! confirmation in a popover from the button. While naming is on and its AI can run, the ones
//! with a known project but no name yet are taken too: each is named there and then (through the
//! one running naming request) and registered once it has its name.
use super::CalendarView;
use crate::app::StatusNote;
use crate::core::time::format_duration;
use crate::naming::{MAX_FAILURES, Outcome, name_saved};
use crate::settings::popover::Trigger;
use crate::ui::{controls, theme::*};
use chrono::Local;
use gpui::{AnyElement, Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px};
use gpui_component::popover::Popover;
use gpui_component::{Icon, IconName, v_flex};
use track_core::model::{Candidate, NewEntry};
use track_core::repo::candidates::{bulk_ready, name_key};

/// Why a candidate taken to be named was not registered.
const NOT_NAMED: &str = "名前を付けられませんでした";
const FLAGGED: &str = "秘密の値かもしれない文字列があります";
const NO_PROJECT: &str = "プロジェクトが分かりませんでした";

impl CalendarView {
    /// The candidates on the shown days that can be registered without being opened.
    fn ready_to_register(&self, window: &Window, cx: &gpui::App) -> Vec<Candidate> {
        let days = self.days(window, cx);
        let state = self.state.read(cx);
        state.candidates.iter().filter(|c| bulk_ready(c, |id| state.has_project(id)) && days.contains(&c.start.with_timezone(&Local).date_naive())).cloned().collect()
    }

    /// The candidates on the shown days that are registered once the AI has named them: saved,
    /// no name yet and not given up, with or without a project (the AI may guess one). None while
    /// naming is off or its AI cannot run.
    fn to_name_first(&self, window: &Window, cx: &gpui::App) -> Vec<Candidate> {
        let state = self.state.read(cx);
        if !(self.naming_ready && state.naming_on()) {
            return Vec::new();
        }
        let days = self.days(window, cx);
        state
            .candidates
            .iter()
            .filter(|c| c.id.is_some() && c.name.is_none() && c.naming_failures < MAX_FAILURES)
            .filter(|c| days.contains(&c.start.with_timezone(&Local).date_naive()))
            .cloned()
            .collect()
    }

    /// The button's words 「まとめて登録（3）」, the confirmation's 「3件・4h 30mを登録します」
    /// (the time as the candidates show theirs) and, when some are named first, the line
    /// 「うち2件は、AI が名前を付けてから登録します。」; `None` while nothing on the shown days is ready.
    pub(crate) fn register_all_texts(&self, window: &Window, cx: &gpui::App) -> Option<(String, String, Option<String>)> {
        let ready = self.ready_to_register(window, cx);
        let to_name = self.to_name_first(window, cx);
        let count = ready.len() + to_name.len();
        if count == 0 {
            return None;
        }
        let minutes: i64 = ready.iter().chain(&to_name).map(|c| (c.end - c.start).num_minutes()).sum();
        let duration = format_duration(minutes, self.state.read(cx).persist.duration_style);
        let note = (!to_name.is_empty()).then(|| format!("うち{}件は、AI が名前を付けてから登録します。", to_name.len()));
        Some((format!("まとめて登録（{count}）"), format!("{count}件・{duration}を登録します"), note))
    }

    /// The button (only while something is ready, or while it is still naming) and its
    /// confirmation.
    pub(super) fn render_register_all(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = palette(cx);
        if let Some((done, all)) = self.registering {
            // Busy: not pressable until it is done.
            let button = controls::disabled(controls::button(&p, "candidates-register-all", false, false), true)
                .debug_selector(|| "candidates-register-all".into())
                .child(Icon::new(IconName::Check).size_3p5())
                .child(format!("名前を付けて登録中…（{done}/{all}）"));
            return Some(controls::group(&p).ml_auto().child(button).into_any_element());
        }
        let (label, message, naming_note) = self.register_all_texts(window, cx)?;
        let open = self.register_all_open;
        let button = controls::button(&p, "candidates-register-all", open, false)
            .debug_selector(|| "candidates-register-all".into())
            .child(Icon::new(IconName::Check).size_3p5())
            .child(label);
        let this = cx.entity().downgrade();
        let set_open = move |open: bool, cx: &mut gpui::App| {
            let _ = this.update(cx, |this, cx| {
                this.register_all_open = open;
                cx.notify();
            });
        };
        let (on_change, on_cancel) = (set_open.clone(), set_open);
        let this = cx.entity().downgrade();
        let pop = Popover::new("candidates-register-all-pop")
            .open(open)
            .on_open_change(move |open: &bool, _, cx| on_change(*open, cx))
            .trigger(Trigger::new(button))
            .when(open, |pop| {
                pop.w(px(260.)).child(
                    v_flex()
                        .debug_selector(|| "candidates-register-all-popover".into())
                        .gap_3()
                        .p_1()
                        .child(
                            v_flex()
                                .gap_1()
                                .child(div().text_xs().text_color(p.text).child(message))
                                .when_some(naming_note, |d, note| d.child(div().debug_selector(|| "candidates-register-all-naming-note".into()).text_xs().text_color(p.text_muted).child(note))),
                        )
                        .child(
                            div()
                                .flex()
                                .justify_end()
                                .gap_2()
                                .child(crate::settings::form::button(p, "candidates-register-all-cancel", "キャンセル", false, true).on_click(move |_, _, cx| on_cancel(false, cx)))
                                .child(crate::settings::form::button(p, "candidates-register-all-confirm", "登録", true, true).on_click(move |_, window, cx| {
                                    let _ = this.update(cx, |this, cx| this.register_all(window, cx));
                                })),
                        ),
                )
            });
        Some(controls::group(&p).ml_auto().child(pop).into_any_element())
    }

    /// Registers what is ready now, then names the unnamed ones one by one (after the naming
    /// request running now, if any) and registers each as it gets its name. The entries and the
    /// candidates are read again after each registration. Nothing is said when all went in; the
    /// ones that did not are told in red. What naming switched off meanwhile leaves is not sent,
    /// not registered and not told; candidates gone (or grouped otherwise) meanwhile are skipped.
    fn register_all(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.register_all_open = false;
        cx.notify();
        if self.registering.is_some() {
            return;
        }
        let ready = self.ready_to_register(window, cx);
        let to_name = self.to_name_first(window, cx);
        if ready.is_empty() && to_name.is_empty() {
            return;
        }
        if !to_name.is_empty() {
            self.registering = Some((0, to_name.len()));
        }
        let state = self.state.clone();
        let (api, scanner) = {
            let s = state.read(cx);
            (s.api.clone(), s.scanner.clone())
        };
        let first = (!ready.is_empty()).then(|| api.register_ready_candidates(ready.clone()));
        cx.spawn(async move |this, cx| {
            // Reasons, one for each candidate not registered.
            let mut failed: Vec<String> = Vec::new();
            if let Some(fut) = first {
                match fut.await {
                    Ok((_, f)) => failed.extend(f.into_iter().map(|(_, reason)| reason)),
                    Err(e) => failed.extend(std::iter::repeat_n(e.message, ready.len())),
                }
            }
            // Read again, and take the naming request in the same turn (before the read names the next).
            let claim = this.update(cx, |this, cx| {
                this.reload(cx);
                this.state.update(cx, |s, cx| {
                    s.refresh_candidates(cx);
                    (!to_name.is_empty()).then(|| s.claim_naming(cx))
                })
            });
            let held = match claim {
                Ok(Some(None)) => true,
                Ok(Some(Some(rx))) => rx.recv().await.is_ok(),
                Ok(None) | Err(_) => false,
            };
            if held {
                let all = to_name.len();
                let (mut named, mut not_named, mut stopped) = (false, false, false);
                for (i, c) in to_name.into_iter().enumerate() {
                    let key = name_key(&c);
                    // (A name saved a moment ago, by the request this one waited for, is not in the
                    // candidates yet: it is taken from `recent_names` rather than asked for again.)
                    let now = state.read_with(cx, |s, _| {
                        let current = s.candidates.iter().find(|x| name_key(x) == key).cloned();
                        let recent = current.as_ref().and_then(|c| s.recent_name(c)).cloned();
                        (s.naming_on(), current.map(|c| (c, recent)))
                    });
                    // Switched off meanwhile: nothing more is sent or registered.
                    let (true, current) = now else { break };
                    // Gone or grouped otherwise: skipped.
                    if let Some((current, recent)) = current {
                        let name = match &current.name {
                            Some(n) => Some((n.title.clone(), n.memo.clone(), n.flagged, n.guessed_project_id.clone())),
                            None if recent.is_some() => recent.map(|n| (n.title, n.memo, n.flagged, n.project_id)),
                            None if current.naming_failures >= MAX_FAILURES => {
                                failed.push(NOT_NAMED.into());
                                None
                            }
                            None => match name_saved(&api, &scanner, &state.downgrade(), current.clone(), cx).await {
                                (Outcome::Stop, _) => {
                                    stopped = true;
                                    break;
                                }
                                (Outcome::Failed, _) | (Outcome::Saved, None) => {
                                    not_named = true;
                                    failed.push(NOT_NAMED.into());
                                    None
                                }
                                (Outcome::Saved, Some(n)) => {
                                    named = true;
                                    Some((n.title, n.memo, n.flagged, n.project_id))
                                }
                            },
                        };
                        // The folder's project, else the AI's guess of a project in the list.
                        let project = |guess: Option<String>| match &current.project_id {
                            Some(p) => Some((p.clone(), false)),
                            None => guess.filter(|g| state.read_with(cx, |s, _| s.has_project(g))).map(|g| (g, true)),
                        };
                        match name {
                            Some((_, _, true, _)) => failed.push(FLAGGED.into()),
                            Some((title, memo, false, guess)) => {
                                let Some((project_id, guessed)) = project(guess) else {
                                    failed.push(NO_PROJECT.into());
                                    let _ = this.update(cx, |this, cx| {
                                        this.registering = Some((i + 1, all));
                                        cx.notify();
                                    });
                                    continue;
                                };
                                let ids: Vec<String> = current.id.iter().chain(&current.more_ids).cloned().collect();
                                let input = NewEntry { project_id: Some(project_id), start: current.start, end: current.end, title: Some(title), note: memo, ..Default::default() };
                                // A guess nobody looked at is not learnt for the folder.
                                if let Err(e) = api.register_candidate_as(ids, input, !guessed).await {
                                    failed.push(e.message);
                                }
                                let _ = this.update(cx, |this, cx| {
                                    this.reload(cx);
                                    this.state.update(cx, |s, cx| s.refresh_candidates(cx));
                                });
                            }
                            None => {}
                        }
                    }
                    let _ = this.update(cx, |this, cx| {
                        this.registering = Some((i + 1, all));
                        cx.notify();
                    });
                }
                let outcome = if stopped {
                    Outcome::Stop
                } else if not_named {
                    Outcome::Failed
                } else if named {
                    Outcome::Saved
                } else {
                    Outcome::Stop
                };
                state.update(cx, |s, cx| s.naming_done(outcome, cx));
            }
            let _ = this.update(cx, |this, cx| {
                this.registering = None;
                if let Some(reason) = failed.first() {
                    this.note(StatusNote::Error(format!("{}件は登録できませんでした：{reason}", failed.len())), cx);
                }
                cx.notify();
            });
        })
        .detach();
    }
}
