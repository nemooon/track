//! EntryEditDialog.tsx 「予定を編集」 form, shown inside a gpui-component Dialog.
use super::picker::{ListKey, ProjectList, project_list, tag_chip};
use track_core::model::{Candidate, EntryPatch, NewEntry, Project, Tag, TimeEntry};
use crate::core::picking::{filter_tags, locked_tag_ids, merged_tag_ids};
use crate::ui::theme::*;
use chrono::{DateTime, Local, NaiveTime, Timelike, Utc};
use gpui::{
    App, AppContext, Context, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, FontWeight, InteractiveElement, IntoElement, KeyBinding,
    KeyDownEvent, ParentElement, Render, ScrollHandle, StatefulInteractiveElement, Styled, Subscription, Window, anchored, deferred, div, prelude::FluentBuilder, px,
};
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::popover::Popover;
use gpui_component::time_field::{TimeField, TimeFieldState};
use gpui_component::{Icon, IconName};
use std::rc::Rc;
use crate::app::AppState;
use crate::settings::popover::Trigger;
use crate::ui::controls::{tab_stop, tab_stop_on};

gpui::actions!(edit_dialog, [AskDelete, NextField, PrevField]);

/// The form's key context, and the memo's inside it.
const CONTEXT: &str = "EditForm";
const MEMO_CONTEXT: &str = "EditMemo";

/// The form's own keys. ⌘⌫ asks to delete the entry, on macOS from a text field too (it would
/// clear the line there); elsewhere Ctrl+Backspace in a text field keeps deleting a word.
pub fn key_bindings(mac: bool) -> Vec<KeyBinding> {
    let mut keys = vec![
        // The dialog closes on Enter by itself, dropping what was typed. Here Enter belongs to
        // the focused button.
        KeyBinding::new("enter", gpui::NoAction, Some(CONTEXT)),
        KeyBinding::new(if mac { "cmd-backspace" } else { "ctrl-backspace" }, AskDelete, Some(CONTEXT)),
        // Tab leaves the memo like any other field (it would indent the text).
        KeyBinding::new("tab", NextField, Some("EditMemo > Input")),
        KeyBinding::new("shift-tab", PrevField, Some("EditMemo > Input")),
    ];
    if mac {
        keys.push(KeyBinding::new("cmd-backspace", AskDelete, Some("EditForm > Input")));
    }
    keys
}

/// The project list opens inside the dialog, whose surface paints at `POPUP_PRIORITY`.
/// GPUI paints deferred draws strictly by priority (nesting does not help), so the list
/// must rank above that or it is painted behind the dialog.
const PROJECT_SELECT_PRIORITY: usize = gpui_base::POPUP_PRIORITY + 1;

#[derive(Debug, Clone)]
pub enum EditEvent {
    Save(String, EntryPatch),
    Delete(String),
    Cancel,
    /// The candidate becomes this entry.
    Register(NewEntry),
    /// The candidate is dropped for good.
    Discard,
}

/// What the fields hold, as saving would take it (an edit undone by hand is no change).
#[derive(PartialEq)]
struct Typed {
    title: String,
    note: String,
    times: (jiff::civil::Time, jiff::civil::Time),
    break_minutes: i64,
    project_id: Option<String>,
    tag_ids: Vec<String>,
}

pub struct EditForm {
    entry: TimeEntry,
    projects: Vec<Project>,
    tags: Vec<Tag>,
    title: Entity<InputState>,
    pub start: Entity<TimeFieldState>,
    pub end: Entity<TimeFieldState>,
    break_min: Entity<InputState>,
    note: Entity<TextareaState>,
    /// This form registers a candidate (it does not edit an entry).
    candidate: bool,
    /// The candidate is saved, so it can be discarded (one still running cannot: nothing of it is kept yet).
    discardable: bool,
    /// Why the last 登録 was refused, shown above the buttons.
    pub error: Option<String>,
    /// A 登録 or 捨てる is on its way, or the AI is making a name.
    pub busy: bool,
    /// The candidate's name is being made by this dialog's 「AI で名前を付ける」.
    naming: bool,
    state: Entity<AppState>,
    /// The candidate this form registers, as it was opened.
    candidate_source: Option<Candidate>,
    /// Naming is on and its AI can run: 「AI で名前を付ける」 is offered.
    ai_ready: bool,
    /// The title or memo from the AI looks like it holds a secret value.
    flagged: bool,
    /// The project the AI guessed, while it is the one chosen in the form.
    guessed_project: Option<String>,
    project_id: Option<String>,
    /// The tags chosen by hand (not the project's own).
    tag_ids: Vec<String>,
    select_open: bool,
    select_query: Entity<InputState>,
    project_list: ProjectList,
    /// Narrows the tags, and names a new one.
    tag_query: Entity<InputState>,
    /// The highlighted tag, counted over those that can be pressed (「…を作成」 is the last).
    tag_active: Option<usize>,
    tag_scroll: ScrollHandle,
    /// A new tag is on its way.
    creating_tag: bool,
    /// The project button: gets the focus back when its list closes.
    project_focus: FocusHandle,
    /// The delete confirmation is open.
    deleting: bool,
    /// The confirmation's 「削除」, focused as it opens.
    confirm_focus: FocusHandle,
    /// The fields as they were opened: closing asks once they differ.
    opened: Option<Typed>,
    /// Asking whether to close without saving.
    leaving: bool,
    /// Its 「保存せずに閉じる」, focused as it opens.
    leave_focus: FocusHandle,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
}

impl EventEmitter<EditEvent> for EditForm {}

/// Start and end typed in the dialog, both on the local day the entry starts. An end of 00:00
/// is that day's 24:00 (the next midnight), since an entry never spans days.
pub fn edited_span(entry_start: DateTime<Utc>, start: NaiveTime, end: NaiveTime) -> (DateTime<Utc>, DateTime<Utc>) {
    let day = entry_start.with_timezone(&Local).date_naive();
    let local = |d: chrono::NaiveDate, t: NaiveTime| {
        let t = NaiveTime::from_hms_opt(t.hour(), t.minute(), 0).unwrap();
        track_core::dates::local_at(d.and_time(t)).to_utc()
    };
    let end_day = if end.hour() == 0 && end.minute() == 0 { day.succ_opt().unwrap_or(day) } else { day };
    (local(day, start), local(end_day, end))
}

/// The time field's (jiff) time as the chrono time the rest of Track uses.
fn naive(t: jiff::civil::Time) -> NaiveTime {
    NaiveTime::from_hms_opt(t.hour() as u32, t.minute() as u32, 0).unwrap_or_default()
}

/// Clamp like the React onChange: non-numbers become 0, then 0..=600.
pub fn parse_break(s: &str) -> i64 {
    s.trim().parse::<f64>().ok().filter(|n| n.is_finite()).map(|n| (n.floor() as i64).clamp(0, 600)).unwrap_or(0)
}

/// The project `id`: one of the list, else the entry's own (the list leaves archived ones out).
fn project_by_id<'a>(projects: &'a [Project], entry: &'a TimeEntry, id: Option<&str>) -> Option<&'a Project> {
    let id = id?;
    projects.iter().chain(entry.project.as_ref()).find(|p| p.id == id)
}

/// The minutes an entry over `span` is worked once saved (both ends go to the nearest quarter),
/// less the break, or why it cannot be saved.
pub fn worked_minutes((start, end): (DateTime<Utc>, DateTime<Utc>), break_minutes: i64) -> Result<i64, &'static str> {
    use track_core::validate::snap_to_quarter;
    if end < start {
        return Err("終了が開始より前");
    }
    let minutes = (snap_to_quarter(end) - snap_to_quarter(start)).num_minutes();
    if minutes <= 0 {
        return Err("15分より短い");
    }
    Ok((minutes - break_minutes).max(0))
}

/// The breaks offered beside the field.
const BREAKS: [i64; 3] = [0, 30, 60];

impl EditForm {
    pub fn new(entry: TimeEntry, projects: Vec<Project>, tags: Vec<Tag>, state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("タイトル（任意）").default_value(entry.title.clone().unwrap_or_default()));
        let t = |d: DateTime<Utc>| {
            let l = d.with_timezone(&Local);
            // The time field takes jiff's time; hours and minutes always fit.
            jiff::civil::time(l.hour() as i8, l.minute() as i8, 0, 0)
        };
        let (st, et) = (t(entry.start), t(entry.end));
        let start = cx.new(|cx| {
            let mut s = TimeFieldState::new(window, cx);
            s.set_time(st, window, cx);
            s
        });
        let end = cx.new(|cx| {
            let mut s = TimeFieldState::new(window, cx);
            s.set_time(et, window, cx);
            s
        });
        let break_min = cx.new(|cx| InputState::new(window, cx).default_value(entry.break_minutes.to_string()));
        let note = cx.new(|cx| TextareaState::new(window, cx).placeholder("メモ（任意）").rows(3).default_value(entry.note.clone().unwrap_or_default()));
        let select_query = cx.new(|cx| InputState::new(window, cx).placeholder("プロジェクトを検索"));
        let tag_query = cx.new(|cx| InputState::new(window, cx).placeholder("絞り込み・新しいタグ"));
        // The title decides whether a candidate can be registered, and the times and the break
        // what the time row says: redraw as they change.
        let subs = vec![
            cx.subscribe(&select_query, |this, query, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    let q = query.read(cx).value();
                    this.project_list.typed(&this.projects, &q);
                }
                cx.notify();
            }),
            cx.subscribe(&title, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.subscribe(&tag_query, |this, query, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    // The first match is highlighted, so Enter takes it.
                    this.tag_active = (!query.read(cx).value().trim().is_empty()).then_some(0);
                }
                cx.notify();
            }),
            cx.subscribe(&break_min, |_, _, _: &InputEvent, cx| cx.notify()),
            cx.observe(&start, |_, _, cx| cx.notify()),
            cx.observe(&end, |_, _, cx| cx.notify()),
        ];
        title.update(cx, |s, cx| s.focus(window, cx));
        // The project's own tags go with the project (saving adds the chosen one's): only the ones
        // chosen by hand stay when it changes.
        let own = locked_tag_ids(project_by_id(&projects, &entry, entry.project_id.as_deref()));
        let tag_ids = entry.tags.iter().map(|t| t.tag_id.clone()).filter(|id| !own.contains(id)).collect();
        ProjectList::load_recent(&state.read(cx).api.clone(), |this: &mut Self| &mut this.project_list, cx);
        let mut form = Self {
            project_id: entry.project_id.clone(),
            tag_ids,
            entry,
            projects,
            tags,
            title,
            start,
            end,
            break_min,
            note,
            candidate: false,
            discardable: false,
            error: None,
            busy: false,
            naming: false,
            state,
            candidate_source: None,
            ai_ready: false,
            flagged: false,
            guessed_project: None,
            select_open: false,
            select_query,
            project_list: ProjectList::default(),
            tag_query,
            tag_active: None,
            tag_scroll: ScrollHandle::new(),
            creating_tag: false,
            project_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            deleting: false,
            confirm_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            opened: None,
            leaving: false,
            leave_focus: cx.focus_handle().tab_index(0).tab_stop(true),
            focus: cx.focus_handle(),
            _subs: subs,
        };
        form.opened = Some(form.typed(cx));
        form
    }

    /// The same form for a candidate: its time, the AI's title and memo (else the conversation's
    /// own title) and the project last registered from its folder, else the one the AI guessed.
    /// It registers or discards instead of saving.
    pub fn for_candidate(c: &Candidate, projects: Vec<Project>, tags: Vec<Tag>, state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let known = |id: &Option<String>| id.clone().filter(|id| projects.iter().any(|p| &p.id == id));
        let folder_project = known(&c.project_id);
        let guessed = if folder_project.is_none() { c.name.as_ref().and_then(|n| known(&n.guessed_project_id)) } else { None };
        let project_id = folder_project.or_else(|| guessed.clone());
        let (title, note) = match &c.name {
            Some(n) => (Some(n.title.clone()), n.memo.clone()),
            None => (c.provisional_title.clone(), None),
        };
        let entry = TimeEntry {
            id: c.id.clone().unwrap_or_default(),
            project: project_id.as_ref().and_then(|id| projects.iter().find(|p| &p.id == id).cloned()),
            project_id,
            start: c.start,
            end: c.end,
            title,
            note,
            tags: vec![],
            external_event_id: None,
            external_event_source: None,
            break_minutes: 0,
            kind: track_core::model::EntryKind::Normal,
        };
        let mut form = Self::new(entry, projects, tags, state.clone(), window, cx);
        form.candidate = true;
        form.discardable = c.id.is_some();
        form.flagged = c.name.as_ref().is_some_and(|n| n.flagged);
        form.guessed_project = guessed;
        form.candidate_source = Some(c.clone());
        // A naming request running elsewhere holds 「AI で名前を付ける」 back: redraw as it ends.
        form._subs.push(cx.observe(&state, |_, _, cx| cx.notify()));
        let ready = state.read(cx).naming_ai_ready(cx);
        cx.spawn(async move |this, cx| {
            let ready = ready.await;
            let _ = this.update(cx, |this, cx| {
                this.ai_ready = ready;
                cx.notify();
            });
        })
        .detach();
        form
    }

    /// 「AI で名前を付ける」: names the candidate as it stands now (its latest read, else as
    /// opened) and puts the title and memo in their fields (the memo only when the AI wrote one);
    /// the project only where none is chosen. A failure is said in the dialog and the fields stay as they were.
    fn name_with_ai(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(opened) = self.candidate_source.clone() else { return };
        let state = self.state.clone();
        if self.busy || !self.ai_ready {
            return;
        }
        let key = super::candidate_block::candidate_key(&opened);
        let current = state.read(cx).candidates.iter().find(|c| super::candidate_block::candidate_key(c) == key).cloned().unwrap_or(opened);
        let Some(task) = state.update(cx, |s, cx| s.name_by_hand(current, cx)) else { return };
        self.naming = true;
        self.busy = true;
        self.error = None;
        cx.notify();
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.naming = false;
                this.busy = false;
                match result {
                    Ok(name) => {
                        let before = this.typed(cx);
                        this.title.update(cx, |s, cx| s.set_value(name.title.clone(), window, cx));
                        // No memo from the AI: the memo field keeps what is there.
                        if let Some(memo) = name.memo.clone().filter(|m| !m.trim().is_empty()) {
                            this.note.update(cx, |s, cx| s.set_value(memo, window, cx));
                        }
                        if this.project_id.is_none()
                            && let Some(id) = name.project_id.filter(|id| this.projects.iter().any(|p| &p.id == id))
                        {
                            this.project_id = Some(id.clone());
                            this.guessed_project = Some(id);
                        }
                        this.flagged = name.flagged;
                        // The AI's name is kept with the candidate, so closing does not lose it.
                        let now = this.typed(cx);
                        if let Some(opened) = &mut this.opened {
                            opened.title = now.title;
                            if now.note != before.note {
                                opened.note = now.note;
                            }
                            if now.project_id != before.project_id {
                                opened.project_id = now.project_id;
                            }
                        }
                    }
                    Err(e) => this.error = Some(e.message),
                }
                cx.notify();
            });
        })
        .detach();
    }

    /// The start and end as typed.
    fn span(&self, cx: &App) -> (DateTime<Utc>, DateTime<Utc>) {
        edited_span(self.entry.start, naive(self.start.read(cx).time()), naive(self.end.read(cx).time()))
    }

    fn typed_break(&self, cx: &App) -> i64 {
        parse_break(&self.break_min.read(cx).value())
    }

    /// 終日 keeps the work hours it was made with: its times are not shown nor saved.
    fn has_times(&self) -> bool {
        self.entry.kind != track_core::model::EntryKind::Direct
    }

    /// What the time row says at its right: the time worked, or why it cannot be saved.
    fn worked(&self, cx: &App) -> Result<i64, &'static str> {
        if self.has_times() { worked_minutes(self.span(cx), self.typed_break(cx)) } else { Ok(0) }
    }

    fn typed_title(&self, cx: &gpui::App) -> String {
        self.title.read(cx).value().trim().chars().take(100).collect()
    }

    /// 登録: the candidate as edited here. A title is required (it is what a reader outside sees).
    pub fn register(&mut self, cx: &mut Context<Self>) {
        let title = self.typed_title(cx);
        if !self.candidate || title.is_empty() || self.busy || self.worked(cx).is_err() {
            return;
        }
        let note = self.note.read(cx).value().trim().chars().take(500).collect::<String>();
        let locked = locked_tag_ids(self.selected_project());
        let mut tag_ids = merged_tag_ids(&locked, &self.tag_ids);
        tag_ids.sort_by_key(|id| self.tag_ids.iter().position(|t| t == id).unwrap_or(usize::MAX));
        let (start, end) = self.span(cx);
        let body = NewEntry {
            project_id: self.project_id.clone(),
            start,
            end,
            title: Some(title),
            note: (!note.is_empty()).then_some(note),
            tag_ids,
            break_minutes: self.typed_break(cx),
            ..Default::default()
        };
        self.busy = true;
        self.error = None;
        cx.emit(EditEvent::Register(body));
        cx.notify();
    }

    /// Tests: the title and memo as they stand in the fields.
    #[cfg(test)]
    pub fn texts(&self, cx: &App) -> (String, String) {
        (self.title.read(cx).value().to_string(), self.note.read(cx).value().to_string())
    }

    pub fn title_state(&self) -> Entity<InputState> {
        self.title.clone()
    }

    /// Tests: the memo field.
    #[cfg(test)]
    pub fn note_state(&self) -> Entity<TextareaState> {
        self.note.clone()
    }

    fn selected_project(&self) -> Option<&Project> {
        project_by_id(&self.projects, &self.entry, self.project_id.as_deref())
    }

    /// 「クライアント / プロジェクト」, as the project button says it.
    pub fn project_label(&self) -> String {
        self.selected_project().map(|p| format!("{} / {}", p.client.name, p.name)).unwrap_or_else(|| "プロジェクトなし".into())
    }

    pub fn save(&mut self, cx: &mut Context<Self>) {
        if self.worked(cx).is_err() {
            return;
        }
        let title = self.title.read(cx).value().trim().chars().take(100).collect::<String>();
        let note = self.note.read(cx).value().trim().chars().take(500).collect::<String>();
        let locked = locked_tag_ids(self.selected_project());
        // React: [...new Set([...tagIds, ...lockedTagIds])]
        let mut tag_ids = merged_tag_ids(&locked, &self.tag_ids);
        tag_ids.sort_by_key(|id| self.tag_ids.iter().position(|t| t == id).unwrap_or(usize::MAX));
        let span = self.span(cx);
        let times = self.has_times();
        let patch = EntryPatch {
            title: Some((!title.is_empty()).then_some(title)),
            start: times.then_some(span.0),
            end: times.then_some(span.1),
            project_id: Some(self.project_id.clone()),
            tag_ids: Some(tag_ids),
            note: Some((!note.is_empty()).then_some(note)),
            break_minutes: times.then(|| self.typed_break(cx)),
        };
        cx.emit(EditEvent::Save(self.entry.id.clone(), patch));
    }

    fn typed(&self, cx: &App) -> Typed {
        let mut tag_ids = self.tag_ids.clone();
        tag_ids.sort();
        Typed {
            title: self.title.read(cx).value().trim().to_string(),
            note: self.note.read(cx).value().trim().to_string(),
            times: (self.start.read(cx).time(), self.end.read(cx).time()),
            break_minutes: self.typed_break(cx),
            project_id: self.project_id.clone(),
            tag_ids,
        }
    }

    /// Esc, × or a press outside: whether the dialog may close now. With something changed it
    /// asks first. (「キャンセル」 says it already, and closes at once.)
    pub fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.opened.as_ref() == Some(&self.typed(cx)) {
            return true;
        }
        self.leaving = true;
        cx.notify();
        false
    }

    /// ⌘⌫: opens the delete confirmation (a candidate has nothing to delete).
    fn ask_delete(&mut self, cx: &mut Context<Self>) {
        if !self.candidate && !self.leaving {
            self.deleting = true;
            cx.notify();
        }
    }

    /// Opens the project list from the top with nothing typed, or closes it.
    fn toggle_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.select_open = !self.select_open;
        self.select_query.update(cx, |s, cx| {
            s.set_value("", window, cx);
            s.focus(window, cx);
        });
        self.project_list.typed(&self.projects, "");
        cx.notify();
    }

    fn pick_project(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.project_id = id;
        self.close_select(window, cx);
    }

    /// ↑↓ and Enter in the project search (runs before the text field; ignored during IME composition).
    fn on_select_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.select_query.update(cx, |s, cx| s.marked_text_range(window, cx)).is_some() {
            return;
        }
        let q = self.select_query.read(cx).value();
        match self.project_list.key(ev, &self.projects, &q) {
            ListKey::Ignored => return,
            ListKey::Moved => cx.notify(),
            ListKey::Pick(id) => self.pick_project(id, window, cx),
        }
        cx.stop_propagation();
    }

    fn close_select(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.select_open = false;
        self.project_focus.focus(window, cx);
        cx.notify();
    }

    /// The tags that can be pressed as narrowed now, and the name a new one would get.
    fn tag_choices(&self, cx: &App) -> (Vec<String>, Option<String>) {
        let locked = locked_tag_ids(self.selected_project());
        let (tags, new) = filter_tags(&self.tags, &locked, &self.tag_query.read(cx).value());
        (tags.into_iter().filter(|t| !locked.contains(&t.id)).map(|t| t.id.clone()).collect(), new)
    }

    /// In the tag search: ↑↓ move the highlight (round the ends), Enter turns that tag on or off,
    /// or makes the new one, and starts over (runs before the text field; ignored during IME
    /// composition).
    fn on_tag_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if ev.keystroke.modifiers.modified() || self.tag_query.update(cx, |s, cx| s.marked_text_range(window, cx)).is_some() {
            return;
        }
        let (ids, new) = self.tag_choices(cx);
        let count = ids.len() + usize::from(new.is_some());
        match (ev.keystroke.key.as_str(), self.tag_active) {
            ("down" | "up", _) if count == 0 => return,
            ("down", active) => self.tag_active = Some(active.map_or(0, |i| (i + 1) % count)),
            ("up", active) => self.tag_active = Some(active.map_or(count - 1, |i| (i + count - 1) % count)),
            ("enter", Some(i)) => {
                match (ids.get(i), new) {
                    (Some(id), _) => {
                        self.toggle_tag(id, cx);
                        self.clear_tag_query(window, cx);
                    }
                    (None, Some(name)) => self.create_tag(name, window, cx),
                    (None, None) => {}
                }
                cx.stop_propagation();
                return;
            }
            _ => return,
        }
        // The project's own tags are drawn before the ones the highlight goes through.
        let own = filter_tags(&self.tags, &locked_tag_ids(self.selected_project()), &self.tag_query.read(cx).value()).0.len() - ids.len();
        self.tag_scroll.scroll_to_item(own + self.tag_active.unwrap_or(0));
        cx.stop_propagation();
        cx.notify();
    }

    fn clear_tag_query(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tag_query.update(cx, |s, cx| s.set_value("", window, cx));
        self.tag_active = None;
        cx.notify();
    }

    /// Makes the tag (it stays, whatever becomes of this form) and turns it on here. A failure is
    /// said in the dialog, with the name still in the field.
    fn create_tag(&mut self, name: String, window: &mut Window, cx: &mut Context<Self>) {
        if self.creating_tag {
            return;
        }
        self.creating_tag = true;
        self.error = None;
        let color = track_core::edit::next_project_color(self.tags.len()).to_string();
        let fut = self.state.read(cx).api.create_tag(name.clone(), color.clone());
        cx.spawn_in(window, async move |this, cx| {
            let result = fut.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.creating_tag = false;
                match result {
                    Ok(id) => {
                        this.tags.push(Tag { id: id.clone(), name, color });
                        this.tag_ids.push(id);
                        this.clear_tag_query(window, cx);
                        this.state.update(cx, |s, cx| s.refresh_all(cx));
                    }
                    Err(e) => this.error = Some(crate::settings::tags::name_error(e)),
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn toggle_tag(&mut self, id: &str, cx: &mut Context<Self>) {
        if locked_tag_ids(self.selected_project()).iter().any(|l| l == id) {
            return;
        }
        if let Some(i) = self.tag_ids.iter().position(|t| t == id) {
            self.tag_ids.remove(i);
        } else {
            self.tag_ids.push(id.to_string());
        }
        cx.notify();
    }
}

impl EditForm {
    /// 「タイトル」, and on a candidate's form 「AI で名前を付ける」 at its right while the AI can be used
    /// (held back while another naming request runs; 「名前を作っています…」 while this one does).
    fn title_label(&self, p: Palette, cx: &mut Context<Self>) -> gpui::Div {
        let row = div().flex().items_center().justify_between().child(label(p, "タイトル"));
        if !self.candidate || !self.ai_ready {
            return row;
        }
        if self.naming {
            return row.child(div().debug_selector(|| "candidate-naming".into()).text_xs().text_color(p.text_muted).child("名前を作っています…"));
        }
        let elsewhere = self.state.read(cx).naming;
        let held = elsewhere || self.busy;
        row.child(
            crate::ui::controls::disabled(
                div()
                    .id("candidate-name-with-ai")
                    .debug_selector(|| "candidate-name-with-ai".into())
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded_md()
                    .px_2()
                    .py(px(2.))
                    .text_xs()
                    .text_color(p.text_muted)
                    .cursor_pointer()
                    .hover(move |s| s.bg(p.hover))
                    .child(Icon::new(IconName::Bot).size_3p5())
                    .child("AI で名前を付ける"),
                held,
            )
            .on_click(cx.listener(|this, _, window, cx| this.name_with_ai(window, cx))),
        )
    }
}

impl EditForm {
    /// The search over the tags, the matching ones, and a new one named as typed.
    fn tag_field(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let locked = locked_tag_ids(self.selected_project());
        let (tags, new) = filter_tags(&self.tags, &locked, &self.tag_query.read(cx).value());
        let own = tags.iter().filter(|t| locked.contains(&t.id)).count();
        let highlighted = self.tag_active.map(|i| i + own);
        let mark = move |d: gpui::Stateful<gpui::Div>, i: usize| d.when(highlighted == Some(i), |d| d.border_color(p.accent).child(div().absolute().debug_selector(|| "edit-tag-active".into())));
        let count = tags.len();
        let chips: Vec<_> = tags
            .into_iter()
            .enumerate()
            .map(|(i, tag)| {
                let is_locked = locked.contains(&tag.id);
                let on = is_locked || self.tag_ids.contains(&tag.id);
                let id = tag.id.clone();
                mark(tag_chip(p, format!("edit-tag-{}", tag.id).into(), tag, on, is_locked), i).on_click(cx.listener(move |this, _, _, cx| this.toggle_tag(&id, cx)))
            })
            .collect();
        let create = new.map(|name| {
            let label = format!("「{name}」を作成");
            mark(
                div()
                    .id("edit-tag-create")
                    .debug_selector(|| "edit-tag-create".into())
                    .flex()
                    .items_center()
                    .gap_1()
                    .rounded_full()
                    .border_1()
                    .border_dashed()
                    .border_color(p.border)
                    .px_2()
                    .py(px(2.))
                    .text_size(px(11.))
                    .text_color(p.text)
                    .cursor_pointer()
                    .hover(|s| s.bg(p.hover)),
                count,
            )
            .child(Icon::new(IconName::Plus).size(px(10.)))
            .child(label)
            .on_click(cx.listener(move |this, _, window, cx| this.create_tag(name.clone(), window, cx)))
        });
        field()
            .debug_selector(|| "edit-tag-field".into())
            .gap_2()
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, w, cx| this.on_tag_key(ev, w, cx)))
            // Esc empties the search first; with nothing typed it is the dialog's.
            .on_action(cx.listener(|this, _: &gpui_base::actions::Cancel, w, cx| {
                if this.tag_query.read(cx).value().is_empty() { cx.propagate() } else { this.clear_tag_query(w, cx) }
            }))
            .child(field().child(label(p, "タグ")).child(div().debug_selector(|| "edit-tag-query".into()).child(Input::new(&self.tag_query))))
            .when(count > 0 || create.is_some(), |d| {
                d.child(div().id("edit-tags").flex().flex_wrap().gap_1p5().max_h(px(108.)).overflow_y_scroll().track_scroll(&self.tag_scroll).children(chips).children(create))
            })
    }

    /// 開始, 終了, 休憩 (typed, or one of the usual ones) and the time worked, or in its place
    /// what is wrong with the times.
    fn time_row(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let worked = self.worked(cx);
        let typed_break = self.typed_break(cx);
        let breaks = crate::ui::controls::group(&p).children(BREAKS.map(|minutes| {
            let id = match minutes {
                0 => "edit-break-0",
                30 => "edit-break-30",
                _ => "edit-break-60",
            };
            tab_stop_on(crate::ui::controls::button(&p, id, typed_break == minutes, true), &p, if typed_break == minutes { p.bg } else { p.surface })
                .debug_selector(move || id.into())
                // The group's border and padding make up the rest of a control's height.
                .h(CONTROL_HEIGHT - px(6.))
                .child(minutes.to_string())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.break_min.update(cx, |s, cx| s.set_value(minutes.to_string(), window, cx));
                    cx.notify();
                }))
        }));
        div()
            .debug_selector(|| "edit-times".into())
            .flex()
            .gap_3()
            .child(field().w(px(80.)).child(label(p, "開始")).child(TimeField::new(&self.start)))
            .child(field().w(px(80.)).child(label(p, "終了")).child(TimeField::new(&self.end).invalid(worked.is_err())))
            .child(
                field().child(label(p, "休憩（分）")).child(
                    div().flex().items_center().gap_2().child(div().w(px(56.)).child(Input::new(&self.break_min))).child(breaks),
                ),
            )
            .child(field().flex_1().child(label(p, "稼働時間")).child(div().h(CONTROL_HEIGHT).flex().items_center().map(|d| match worked {
                Ok(minutes) => d
                    .debug_selector(|| "edit-worked".into())
                    .text_lg()
                    .font_family(MONO)
                    .text_color(p.text)
                    .child(crate::core::time::format_duration(minutes, self.state.read(cx).persist.duration_style)),
                Err(why) => d.debug_selector(|| "edit-times-error".into()).text_xs().text_color(p.danger).child(why),
            })))
    }

    /// 「削除」, which asks in a popover from the button before deleting.
    fn delete_button(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let button = tab_stop(
            footer_button("edit-delete")
                .border_1()
                .border_color(p.danger_border)
                .text_color(p.danger)
                .hover(|s| s.bg(p.danger_bg)) // keep: hover on 削除
                .child("削除"),
            &p,
        );
        Popover::new("edit-delete-pop")
            // Above the button: under it, the dialog reaches near the bottom of a small window.
            .anchor(gpui::Anchor::BottomLeft)
            .open(self.deleting)
            .on_open_change(move |open, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.deleting = *open;
                    cx.notify();
                });
            })
            .track_focus(&self.confirm_focus)
            .trigger(Trigger::new(button))
            .when(self.deleting, |pop| {
                let message = match self.entry.title.as_deref().filter(|t| !t.is_empty()) {
                    Some(t) => format!("「{t}」を削除します。"),
                    None => "この稼働を削除します。".into(),
                };
                pop.w(px(240.)).child(question(
                    p,
                    "edit-delete-popover",
                    message,
                    ("edit-delete-cancel", "キャンセル"),
                    cx.listener(|this, _, _, cx| {
                        this.deleting = false;
                        cx.notify();
                    }),
                    ("edit-delete-confirm", "削除"),
                    &self.confirm_focus,
                    cx.listener(|this, _, _, cx| {
                        this.deleting = false;
                        cx.emit(EditEvent::Delete(this.entry.id.clone()));
                    }),
                ))
            })
    }

    /// 「キャンセル」, which closes at once, and above it the question whether to close without
    /// saving (see `may_close`).
    fn cancel_button(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let this = cx.entity().downgrade();
        let ask = Popover::new("edit-leave-pop")
            .anchor(gpui::Anchor::BottomRight)
            .open(self.leaving)
            .on_open_change(move |open, _, cx| {
                let _ = this.update(cx, |this, cx| {
                    this.leaving = *open;
                    cx.notify();
                });
            })
            .track_focus(&self.leave_focus)
            .trigger(Trigger::new(div()))
            .when(self.leaving, |pop| {
                pop.w(px(270.)).child(question(
                    p,
                    "edit-leave-popover",
                    "変更はまだ保存されていません。".into(),
                    ("edit-leave-back", "編集に戻る"),
                    cx.listener(|this, _, _, cx| {
                        this.leaving = false;
                        cx.notify();
                    }),
                    ("edit-leave-confirm", "保存せずに閉じる"),
                    &self.leave_focus,
                    cx.listener(|_, _, _, cx| cx.emit(EditEvent::Cancel)),
                ))
            });
        div()
            .relative()
            .child(
                tab_stop(footer_button("edit-cancel"), &p)
                    .border_1()
                    .border_color(p.border)
                    .hover(|s| s.bg(p.hover))
                    .child("キャンセル")
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(EditEvent::Cancel))),
            )
            // Not the button itself, which does not open it: a line along its top.
            .child(div().absolute().top_0().right_0().child(ask))
    }
}

/// What a confirmation in this dialog holds: the message, the way back, and the button that goes
/// on, which has the focus.
#[allow(clippy::too_many_arguments)]
fn question(
    p: Palette,
    selector: &'static str,
    message: String,
    back: (&'static str, &'static str),
    on_back: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
    go: (&'static str, &'static str),
    focus: &FocusHandle,
    on_go: impl Fn(&gpui::ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .debug_selector(move || selector.into())
        .flex()
        .flex_col()
        .gap_3()
        .p_1()
        .child(div().text_xs().text_color(p.text).child(message))
        .child(
            div()
                .flex()
                .justify_end()
                .gap_2()
                .child(tab_stop(crate::settings::form::button(p, back.0, back.1, false, true), &p).on_click(on_back))
                .child(tab_stop_on(crate::settings::form::button(p, go.0, go.1, true, true), &p, p.primary).track_focus(focus).on_click(on_go)),
        )
}

fn label(p: Palette, text: &'static str) -> impl IntoElement {
    div().text_sm().font_weight(FontWeight::MEDIUM).text_color(p.text).child(text)
}

fn field() -> gpui::Div {
    div().flex().flex_col().gap_1p5()
}

/// The height of every control in the form (the text fields' own).
const CONTROL_HEIGHT: gpui::Pixels = px(32.);

fn footer_button(id: &'static str) -> gpui::Stateful<gpui::Div> {
    div().id(id).debug_selector(move || id.into()).rounded_md().px_3().py(px(6.)).text_sm().cursor_pointer()
}

impl Focusable for EditForm {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for EditForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let project = self.selected_project().cloned();
        let q = self.select_query.read(cx).value().to_string();
        div()
            .id("edit-form")
            .track_focus(&self.focus)
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &AskDelete, _, cx| this.ask_delete(cx)))
            .flex()
            .flex_col()
            .gap_5()
            .pt_2()
            .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                if ev.keystroke.key == "enter" && ev.keystroke.modifiers.secondary(cx) && !this.deleting {
                    cx.stop_propagation();
                    this.leaving = false;
                    if this.candidate { this.register(cx) } else { this.save(cx) }
                }
            }))
            .when(self.flagged, |d| {
                d.child(div().debug_selector(|| "candidate-flag-note".into()).text_sm().text_color(p.danger).child("パスワードや鍵のような文字列が入っていないか、確かめてください。"))
            })
            // A direct visit keeps the work hours it was made with.
            .when(self.has_times(), |d| d.child(self.time_row(p, cx)))
            .child(field().debug_selector(|| "edit-title".into()).child(self.title_label(p, cx)).child(Input::new(&self.title)))
            .child(
                field().child(label(p, "プロジェクト")).child(
                    tab_stop(div().id("edit-project-button"), &p)
                        .track_focus(&self.project_focus)
                        .debug_selector(|| "edit-project-button".into())
                        .flex()
                        .items_center()
                        .gap_2()
                        .rounded_md()
                        .border_1()
                        .border_color(p.border)
                        .h(CONTROL_HEIGHT)
                        .px(px(10.))
                        .text_sm()
                        .cursor_pointer()
                        .hover(|s| s.bg(p.hover))
                        .child(div().size(px(10.)).flex_shrink_0().rounded_full().bg(hex(project.as_ref().map(|p| p.color.as_str()).unwrap_or("#a3a3a3"))))
                        .child(
                            div()
                                .text_color(if project.is_some() { p.text } else { p.text_muted })
                                .child(self.project_label()),
                        )
                        .child(div().ml_auto().text_color(p.text_faint).child(Icon::new(IconName::ChevronDown).size_3p5()))
                        .on_click(cx.listener(|this, _, w, cx| this.toggle_select(w, cx)))
                        .when(self.select_open, |d| {
                            let on_pick: super::picker::PickFn<Self> = Rc::new(|this, id, w, cx| this.pick_project(id, w, cx));
                            d.relative().child(
                                div().absolute().top_full().left_0().child(deferred(
                                    anchored().snap_to_window_with_margin(px(8.)).child(
                                        div()
                                            .id("project-select")
                                            .mt_1()
                                            .w(px(280.))
                                            .rounded_md()
                                            .border_1()
                                            .border_color(p.border)
                                            .bg(p.bg)
                                            .shadow_lg()
                                            .occlude()
                                            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                                                this.select_open = false;
                                                cx.notify();
                                            }))
                                            // Esc closes the list, not the dialog around it.
                                            .on_action(cx.listener(|this, _: &gpui_base::actions::Cancel, w, cx| this.close_select(w, cx)))
                                            .child(
                                                div()
                                                    .border_b_1()
                                                    .border_color(p.border)
                                                    .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, w, cx| this.on_select_key(ev, w, cx)))
                                                    .child(Input::new(&self.select_query).appearance(false).px_3().py_2()),
                                            )
                                            .child(project_list(&self.project_list, |this| &mut this.project_list, &self.projects, &q, on_pick, cx)),
                                    ),
                                )
                                .with_priority(PROJECT_SELECT_PRIORITY)),
                            )
                        }),
                )
                .when(self.guessed_project.is_some() && self.project_id == self.guessed_project, |d| {
                    d.child(div().debug_selector(|| "candidate-guess-note".into()).text_xs().text_color(p.text_muted).child("プロジェクトは AI の推測です"))
                }),
            )
            .child(self.tag_field(p, cx))
            .child(
                field()
                    .debug_selector(|| "edit-note".into())
                    .key_context(MEMO_CONTEXT)
                    .on_action(cx.listener(|_, _: &NextField, window, cx| window.focus_next(cx)))
                    .on_action(cx.listener(|_, _: &PrevField, window, cx| window.focus_prev(cx)))
                    .child(label(p, "メモ"))
                    .child(Textarea::new(&self.note)),
            )
            .when_some(self.error.clone(), |d, e| d.child(div().debug_selector(|| "candidate-error".into()).text_sm().text_color(p.danger).child(e)))
            .child(if self.candidate {
                let ready = !self.busy && !self.typed_title(cx).is_empty() && self.worked(cx).is_ok();
                div()
                    .mt_2()
                    .flex()
                    .justify_between()
                    .child(if self.discardable {
                        tab_stop(footer_button("candidate-discard"), &p)
                            .border_1()
                            .border_color(p.border)
                            .hover(|s| s.bg(p.hover))
                            .child("捨てる")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if !this.busy {
                                    this.busy = true;
                                    cx.emit(EditEvent::Discard);
                                }
                            }))
                            .into_any_element()
                    } else {
                        // Keeps キャンセル and 登録 at the right.
                        div().into_any_element()
                    })
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(self.cancel_button(p, cx))
                            .child(
                                crate::ui::controls::disabled(
                                    tab_stop_on(footer_button("candidate-register"), &p, p.primary).bg(p.primary).text_color(p.on_color).hover(move |s| s.bg(p.primary_hover)).child("登録"),
                                    !ready,
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.register(cx))),
                            ),
                    )
            } else {
                div()
                    .mt_2()
                    .flex()
                    .justify_between()
                    .child(self.delete_button(p, cx))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .child(self.cancel_button(p, cx))
                            .child(
                                crate::ui::controls::disabled(
                                    tab_stop_on(footer_button("edit-save"), &p, p.primary).bg(p.primary).text_color(p.on_color).hover(move |s| s.bg(p.primary_hover)).child("保存"),
                                    self.worked(cx).is_err(),
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                            ),
                    )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn at(d: u32, h: u32, m: u32) -> DateTime<Utc> {
        Local.with_ymd_and_hms(2026, 11, d, h, m, 0).unwrap().to_utc()
    }

    fn hm(h: u32, m: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, 0).unwrap()
    }

    #[test]
    fn edited_span_moves_an_end_at_midnight_back_into_the_day() {
        // 23:00–24:00 → end 23:45: same day, not the next day's 23:45.
        assert_eq!(edited_span(at(12, 23, 0), hm(23, 0), hm(23, 45)), (at(12, 23, 0), at(12, 23, 45)));
    }

    #[test]
    fn edited_span_end_at_0000_means_midnight_after_the_start() {
        // 22:00–23:00 → end 00:00 is 24:00 of the same day.
        assert_eq!(edited_span(at(12, 22, 0), hm(22, 0), hm(0, 0)), (at(12, 22, 0), at(13, 0, 0)));
        // Unchanged 23:00–24:00 stays as it is.
        assert_eq!(edited_span(at(12, 23, 0), hm(23, 0), hm(0, 0)), (at(12, 23, 0), at(13, 0, 0)));
    }

    #[test]
    fn edited_span_start_at_0000_stays_on_its_day() {
        assert_eq!(edited_span(at(12, 0, 0), hm(0, 0), hm(1, 0)), (at(12, 0, 0), at(12, 1, 0)));
        assert_eq!(edited_span(at(12, 1, 0), hm(0, 0), hm(1, 0)), (at(12, 0, 0), at(12, 1, 0)));
    }

    #[test]
    fn worked_minutes_are_what_gets_saved() {
        assert_eq!(worked_minutes((at(12, 10, 0), at(12, 12, 0)), 30), Ok(90));
        assert_eq!(worked_minutes((at(12, 10, 0), at(12, 10, 50)), 0), Ok(45), "saved to the nearest quarter");
        assert_eq!(worked_minutes((at(12, 10, 0), at(12, 11, 0)), 90), Ok(0), "never below zero");
    }

    #[test]
    fn worked_minutes_refuse_times_that_cannot_be_saved() {
        assert_eq!(worked_minutes((at(12, 10, 0), at(12, 9, 0)), 0), Err("終了が開始より前"));
        assert_eq!(worked_minutes((at(12, 10, 0), at(12, 10, 0)), 0), Err("15分より短い"));
        assert_eq!(worked_minutes((at(12, 10, 0), at(12, 10, 5)), 0), Err("15分より短い"));
    }

    #[test]
    fn parse_break_clamps() {
        assert_eq!(parse_break("30"), 30);
        assert_eq!(parse_break("-5"), 0);
        assert_eq!(parse_break("9999"), 600);
        assert_eq!(parse_break("abc"), 0);
        assert_eq!(parse_break("15.9"), 15);
    }
}
