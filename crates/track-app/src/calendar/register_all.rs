//! 「まとめて登録」 in the toolbar: the shown days' candidates that are ready as they stand (named
//! by the AI, not flagged, their folder's project known) registered in one go, after a
//! confirmation in a popover from the button.
use super::CalendarView;
use crate::app::StatusNote;
use crate::core::time::format_duration;
use crate::settings::popover::Trigger;
use crate::ui::{controls, theme::*};
use chrono::Local;
use gpui::{AnyElement, Context, InteractiveElement, IntoElement, ParentElement, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px};
use gpui_component::popover::Popover;
use gpui_component::{Icon, IconName, v_flex};
use track_core::model::Candidate;
use track_core::repo::candidates::bulk_ready;

impl CalendarView {
    /// The candidates on the shown days that can be registered without being opened.
    fn ready_to_register(&self, window: &Window, cx: &gpui::App) -> Vec<Candidate> {
        let days = self.days(window, cx);
        self.state.read(cx).candidates.iter().filter(|c| bulk_ready(c) && days.contains(&c.start.with_timezone(&Local).date_naive())).cloned().collect()
    }

    /// The button's words 「まとめて登録（3）」 and the confirmation's 「3件・4h 30mを登録します」
    /// (the time as the candidates show theirs); `None` while nothing on the shown days is ready.
    pub(crate) fn register_all_texts(&self, window: &Window, cx: &gpui::App) -> Option<(String, String)> {
        let ready = self.ready_to_register(window, cx);
        if ready.is_empty() {
            return None;
        }
        let minutes: i64 = ready.iter().map(|c| (c.end - c.start).num_minutes()).sum();
        let duration = format_duration(minutes, self.state.read(cx).persist.duration_style);
        Some((format!("まとめて登録（{}）", ready.len()), format!("{}件・{duration}を登録します", ready.len())))
    }

    /// The button (only while something is ready) and its confirmation.
    pub(super) fn render_register_all(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (label, message) = self.register_all_texts(window, cx)?;
        let p = palette(cx);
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
                        .child(div().text_xs().text_color(p.text).child(message))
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

    /// Registers what is ready now, then reads the entries and the candidates again. Nothing is
    /// said when all went in; the ones that did not are told in red.
    fn register_all(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.register_all_open = false;
        cx.notify();
        let ready = self.ready_to_register(window, cx);
        if ready.is_empty() {
            return;
        }
        let fut = self.state.read(cx).api.register_ready_candidates(ready);
        cx.spawn(async move |this, cx| {
            let result = fut.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok((_, failed)) => {
                        if let Some((_, reason)) = failed.first() {
                            this.note(StatusNote::Error(format!("{}件は登録できませんでした：{reason}", failed.len())), cx);
                        }
                    }
                    Err(e) => this.note(StatusNote::Error(e.message), cx),
                }
                this.reload(cx);
                this.state.update(cx, |s, cx| s.refresh_candidates(cx));
            });
        })
        .detach();
    }
}
