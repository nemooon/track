//! ProjectPickerPopover (create flow) and the shared project list used by the edit dialog.
use track_core::model::{Project, Tag};
use crate::data::DataClient;
use crate::core::picking::{RECENT_HEADING, RECENT_PROJECTS, locked_tag_ids, merged_tag_ids, project_sections, title_suggestions};
use crate::ui::theme::*;
use gpui::{
    AnyElement, App, AppContext, Context, Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, FontWeight, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, ScrollHandle, StatefulInteractiveElement, Styled, Subscription, Window, div,
    prelude::FluentBuilder, px,
};
use gpui_component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_component::{Icon, IconName};
use std::rc::Rc;

pub const PICKER_WIDTH: f32 = 280.;

/// Callback for a picked project (`None` = 「プロジェクトなし」).
pub type PickFn<V> = Rc<dyn Fn(&mut V, Option<String>, &mut Window, &mut Context<V>)>;

#[derive(Debug, Clone, PartialEq)]
pub enum PickerEvent {
    Submit { project_id: Option<String>, title: String, note: String, tag_ids: Vec<String> },
    Cancel,
}

#[derive(Clone)]
struct Picked {
    id: Option<String>,
    name: String,
    color: String,
    locked: Vec<String>,
}

pub struct ProjectPicker {
    projects: Vec<Project>,
    tags: Vec<Tag>,
    api: DataClient,
    picked: Option<Picked>,
    list: ProjectList,
    query: Entity<InputState>,
    title: Entity<InputState>,
    note: Entity<TextareaState>,
    selected_tags: Vec<String>,
    titles: Vec<String>,
    show_suggestions: bool,
    active: Option<usize>,
    focus: FocusHandle,
    _subs: Vec<Subscription>,
}

impl EventEmitter<PickerEvent> for ProjectPicker {}

impl ProjectPicker {
    pub fn new(projects: Vec<Project>, tags: Vec<Tag>, api: DataClient, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder("プロジェクトを検索"));
        let title = cx.new(|cx| InputState::new(window, cx).placeholder("タイトル（例: 定例ミーティング）"));
        let note = cx.new(|cx| TextareaState::new(window, cx).placeholder("メモ（任意）").rows(2));
        let subs = vec![
            cx.subscribe(&query, |this, query, ev: &InputEvent, cx| {
                if let InputEvent::Change = ev {
                    let q = query.read(cx).value();
                    this.list.typed(&this.projects, &q);
                }
                cx.notify();
            }),
            cx.subscribe_in(&title, window, |this, _, ev: &InputEvent, _, cx| match ev {
                InputEvent::Change => {
                    this.show_suggestions = true;
                    this.active = None;
                    cx.notify();
                }
                InputEvent::PressEnter { secondary: true, .. } => this.submit(cx),
                _ => {}
            }),
            cx.subscribe(&note, |this, _, ev: &InputEvent, cx| {
                if let InputEvent::PressEnter { secondary: true, .. } = ev {
                    this.submit(cx)
                }
            }),
        ];
        query.update(cx, |s, cx| s.focus(window, cx));
        ProjectList::load_recent(&api, |this: &mut Self| &mut this.list, cx);
        Self {
            projects,
            tags,
            api,
            picked: None,
            list: ProjectList::default(),
            query,
            title,
            note,
            selected_tags: Vec::new(),
            titles: Vec::new(),
            show_suggestions: false,
            active: None,
            focus: cx.focus_handle(),
            _subs: subs,
        }
    }

    pub fn pick(&mut self, project: Option<&Project>, window: &mut Window, cx: &mut Context<Self>) {
        self.picked = Some(match project {
            Some(p) => Picked { id: Some(p.id.clone()), name: p.name.clone(), color: p.color.clone(), locked: locked_tag_ids(Some(p)) },
            None => Picked { id: None, name: "プロジェクトなし".into(), color: "#a3a3a3".into(), locked: vec![] },
        });
        self.show_suggestions = true;
        self.active = None;
        self.titles.clear();
        let fut = self.api.entry_titles(project.map(|p| p.id.as_str()));
        cx.spawn(async move |this, cx| {
            if let Ok(t) = fut.await {
                let _ = this.update(cx, |this, cx| {
                    this.titles = t;
                    cx.notify();
                });
            }
        })
        .detach();
        self.title.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    #[cfg(test)]
    pub fn title_state(&self) -> Entity<InputState> {
        self.title.clone()
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.picked = None;
        self.query.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn matches(&self, cx: &App) -> Vec<String> {
        title_suggestions(&self.titles, &self.title.read(cx).value())
    }

    fn submit(&mut self, cx: &mut Context<Self>) {
        let Some(p) = self.picked.clone() else { return };
        let title: String = self.title.read(cx).value().trim().chars().take(100).collect();
        let note: String = self.note.read(cx).value().trim().chars().take(500).collect();
        cx.emit(PickerEvent::Submit { project_id: p.id, title, note, tag_ids: merged_tag_ids(&self.selected_tags, &p.locked) });
    }

    fn commit_title(&mut self, t: String, window: &mut Window, cx: &mut Context<Self>) {
        self.title.update(cx, |s, cx| s.set_value(t, window, cx));
        self.show_suggestions = false;
        self.active = None;
        cx.notify();
    }

    /// ↑↓ and Enter in the project search.
    fn on_query_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.query.update(cx, |s, cx| s.marked_text_range(window, cx)).is_some() {
            return;
        }
        let q = self.query.read(cx).value();
        match self.list.key(ev, &self.projects, &q) {
            ListKey::Ignored => return,
            ListKey::Moved => cx.notify(),
            ListKey::Pick(id) => {
                let project = id.and_then(|id| self.projects.iter().find(|p| p.id == id).cloned());
                self.pick(project.as_ref(), window, cx);
            }
        }
        cx.stop_propagation();
    }

    /// Runs before the text field handles the key (capture phase). Ignored during IME composition.
    fn on_title_key(&mut self, ev: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let composing = self.title.update(cx, |s, cx| s.marked_text_range(window, cx)).is_some();
        if composing {
            return;
        }
        let matches = self.matches(cx);
        let visible = self.show_suggestions && !matches.is_empty();
        let ks = &ev.keystroke;
        match ks.key.as_str() {
            "down" if !matches.is_empty() => {
                self.show_suggestions = true;
                self.active = Some(match self.active {
                    Some(i) if i + 1 < matches.len() => i + 1,
                    _ => 0,
                });
                cx.stop_propagation();
                cx.notify();
            }
            "up" if visible => {
                self.active = Some(match self.active {
                    Some(i) if i > 0 => i - 1,
                    _ => matches.len() - 1,
                });
                cx.stop_propagation();
                cx.notify();
            }
            "enter" if ks.modifiers.platform || ks.modifiers.control => {
                cx.stop_propagation();
                self.submit(cx);
            }
            "enter" if visible && self.active.is_some() => {
                cx.stop_propagation();
                let t = matches[self.active.unwrap().min(matches.len() - 1)].clone();
                self.commit_title(t, window, cx);
            }
            "escape" if visible => {
                cx.stop_propagation();
                self.show_suggestions = false;
                self.active = None;
                cx.notify();
            }
            _ => {}
        }
    }

    fn toggle_tag(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.picked.as_ref().is_some_and(|p| p.locked.iter().any(|l| l == id)) {
            return;
        }
        if let Some(i) = self.selected_tags.iter().position(|t| t == id) {
            self.selected_tags.remove(i);
        } else {
            self.selected_tags.push(id.to_string());
        }
        cx.notify();
    }
}

/// What the project list keeps between draws, in the picker and the edit dialog alike.
#[derive(Default)]
pub struct ProjectList {
    /// Recently used projects, newest first (read once, when the list is made).
    recent: Vec<String>,
    /// The highlighted row, counted from the top (「プロジェクトなし」 is the last).
    active: Option<usize>,
    scroll: ScrollHandle,
}

/// What a key in the search field did.
pub enum ListKey {
    Ignored,
    Moved,
    Pick(Option<String>),
}

impl ProjectList {
    /// Reads the recently used projects into the list `of` picks out of the view.
    pub fn load_recent<V: 'static>(api: &DataClient, of: fn(&mut V) -> &mut ProjectList, cx: &mut Context<V>) {
        let fut = api.recent_projects(RECENT_PROJECTS);
        cx.spawn(async move |this, cx| {
            // Without them the list is only longer to go through.
            let Ok(recent) = fut.await else { return };
            let _ = this.update(cx, |this, cx| {
                of(this).recent = recent;
                cx.notify();
            });
        })
        .detach();
    }

    /// Something was typed: the first match is highlighted, so Enter takes it.
    pub fn typed(&mut self, projects: &[Project], query: &str) {
        self.active = (!query.is_empty() && !project_sections(projects, &self.recent, query).is_empty()).then_some(0);
        self.scroll.set_offset(Default::default());
    }

    /// The rows from the top: each project's id, then `None` for 「プロジェクトなし」.
    fn rows(&self, projects: &[Project], query: &str) -> Vec<Option<String>> {
        project_sections(projects, &self.recent, query).iter().flat_map(|(_, ps)| ps).map(|p| Some(p.id.clone())).chain([None]).collect()
    }

    /// ↑↓ move the highlight (round the ends), Enter picks it. Ask only outside IME composition.
    pub fn key(&mut self, ev: &KeyDownEvent, projects: &[Project], query: &str) -> ListKey {
        let ks = &ev.keystroke;
        if ks.modifiers.modified() {
            return ListKey::Ignored;
        }
        let rows = self.rows(projects, query);
        let last = rows.len() - 1;
        self.active = match ks.key.as_str() {
            "down" => Some(self.active.map_or(0, |i| if i < last { i + 1 } else { 0 })),
            "up" => Some(self.active.map_or(last, |i| if i > 0 { i - 1 } else { last })),
            "enter" => return self.active.and_then(|i| rows.get(i).cloned()).map_or(ListKey::Ignored, ListKey::Pick),
            _ => return ListKey::Ignored,
        };
        // Headings and rows are the scrolled element's children in one line.
        let mut child = self.active.unwrap_or(0);
        let mut seen = 0;
        for (i, (_, ps)) in project_sections(projects, &self.recent, query).iter().enumerate() {
            child = self.active.unwrap_or(0) + i + 1;
            seen += ps.len();
            if self.active.unwrap_or(0) < seen {
                break;
            }
        }
        self.scroll.scroll_to_item(child);
        ListKey::Moved
    }
}

/// Client-grouped project list with a trailing 「プロジェクトなし」 row (ProjectPickerPopover /
/// ProjectSelectPopover). `of` picks the list out of the view.
pub fn project_list<V: 'static>(list: &ProjectList, of: fn(&mut V) -> &mut ProjectList, projects: &[Project], query: &str, on_pick: PickFn<V>, cx: &mut Context<V>) -> AnyElement {
    let p = palette(cx);
    let sections = project_sections(projects, &list.recent, query);
    let row = |index: usize, id: String, color: gpui::Hsla, label: String, pick: Option<String>, cx: &mut Context<V>| {
        let on_pick = on_pick.clone();
        let selector = id.clone();
        let active = list.active == Some(index);
        div()
            .id(gpui::SharedString::from(id))
            .debug_selector(move || selector.clone())
            .flex()
            .flex_shrink_0()
            .w_full()
            .items_center()
            .gap_2()
            .px_3()
            .py(px(6.))
            .text_sm()
            .cursor_pointer()
            .when(active, |d| d.bg(p.selected).child(div().absolute().debug_selector(|| "project-active".into())))
            // The mouse moves the same highlight.
            .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                if *over {
                    of(this).active = Some(index);
                    cx.notify();
                }
            }))
            .child(div().size(px(10.)).flex_shrink_0().rounded_full().bg(color))
            .child(label)
            .on_click(cx.listener(move |this, _, w, cx| on_pick(this, pick.clone(), w, cx)))
    };
    let mut items: Vec<AnyElement> = Vec::new();
    let mut index = 0;
    for (heading, ps) in &sections {
        items.push(div().flex_shrink_0().px_3().pb_1().pt_2().text_size(px(10.)).font_weight(FontWeight::MEDIUM).text_color(p.text_faint).child(heading.to_uppercase()).into_any_element());
        let recent = heading == RECENT_HEADING;
        for proj in ps {
            // Away from its client's heading, a project says whose it is.
            let client = recent.then(|| div().ml_auto().flex_shrink_0().text_xs().text_color(p.text_faint).child(proj.client.name.clone()));
            let id = format!("{}-{}", if recent { "project-recent" } else { "project" }, proj.id);
            items.push(row(index, id, hex(&proj.color).into(), proj.name.clone(), Some(proj.id.clone()), cx).children(client).into_any_element());
            index += 1;
        }
    }
    div()
        .id("project-list")
        .debug_selector(|| "project-list".into())
        .flex()
        .flex_col()
        .max_h(px(320.))
        .overflow_y_scroll()
        .track_scroll(&list.scroll)
        .py_1()
        .when(sections.is_empty(), |d| d.child(div().px_3().py_4().flex().justify_center().text_xs().text_color(p.text_faint).child("プロジェクトがありません")))
        .children(items)
        .child(row(index, "project-none".into(), p.text_faint, "プロジェクトなし".into(), None, cx).mt_1().border_t_1().border_color(p.border).text_color(p.text_muted))
        .into_any_element()
}

/// A tag. One that comes with the project (`locked`) is on for good: a pin says so.
pub fn tag_chip(p: Palette, id: gpui::SharedString, tag: &Tag, active: bool, locked: bool) -> gpui::Stateful<gpui::Div> {
    let selector = id.clone();
    div()
        .id(id)
        .debug_selector(move || selector.to_string())
        .flex()
        .items_center()
        .gap_1()
        .rounded_full()
        .border_1()
        .px_2()
        .py(px(2.))
        .text_size(px(11.))
        .map(|d| {
            if active {
                d.border_color(gpui::transparent_black()).bg(hex(&tag.color)).text_color(p.on_color)
            } else {
                d.border_color(p.border).bg(p.bg).text_color(p.text_muted).hover(|s| s.bg(p.hover))
            }
        })
        .map(|d| {
            if locked {
                d.cursor_default()
                    .child(crate::ui::icons::pin().size(px(10.)))
                    .tooltip(|window, cx| gpui_component::tooltip::Tooltip::new("プロジェクトに固定されたタグ").build(window, cx))
            } else {
                d.cursor_pointer()
            }
        })
        .child(tag.name.clone())
}

impl Focusable for ProjectPicker {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ProjectPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let shell = div()
            .id("project-picker")
            .debug_selector(|| "project-picker".into())
            .w(px(PICKER_WIDTH))
            .max_h(px(560.))
            .overflow_hidden()
            .rounded_md()
            .border_1()
            .border_color(p.border)
            .bg(p.bg)
            .shadow_lg()
            .occlude()
            .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(PickerEvent::Cancel)))
            .on_key_down(cx.listener(|_, ev: &KeyDownEvent, _, cx| {
                if ev.keystroke.key == "escape" {
                    cx.emit(PickerEvent::Cancel);
                }
            }));
        let Some(picked) = self.picked.clone() else {
            let q = self.query.read(cx).value().to_string();
            let projects = self.projects.clone();
            let on_pick: PickFn<Self> = Rc::new(move |this, id, w, cx| {
                let p = id.and_then(|id| this.projects.iter().find(|p| p.id == id).cloned());
                this.pick(p.as_ref(), w, cx);
            });
            return shell
                .child(
                    div()
                        .border_b_1()
                        .border_color(p.border)
                        .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, w, cx| this.on_query_key(ev, w, cx)))
                        .child(Input::new(&self.query).appearance(false).px_3().py_2()),
                )
                .child(project_list(&self.list, |this| &mut this.list, &projects, &q, on_pick, cx));
        };
        let matches = self.matches(cx);
        let visible = self.show_suggestions && !matches.is_empty();
        let _ = window;
        shell
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .border_b_1()
                    .border_color(p.border)
                    .bg(p.surface)
                    .px_2()
                    .py(px(6.))
                    .child(
                        crate::ui::controls::icon_button(&p, "picker-back", Icon::new(IconName::ChevronLeft), "戻る")
                            .on_click(cx.listener(|this, _, w, cx| this.back(w, cx))),
                    )
                    .child(div().size(px(10.)).flex_shrink_0().rounded_full().bg(hex(&picked.color)))
                    .child(div().truncate().text_sm().text_color(p.text).child(picked.name.clone())),
            )
            .child(
                div()
                    .border_b_1()
                    .border_color(p.border)
                    .capture_key_down(cx.listener(|this, ev: &KeyDownEvent, w, cx| this.on_title_key(ev, w, cx)))
                    .child(Input::new(&self.title).appearance(false).px_3().py_2()),
            )
            .when(visible, |d| {
                d.child(
                    div()
                        .id("title-suggestions")
                        .max_h(px(160.))
                        .overflow_y_scroll()
                        .border_b_1()
                        .border_color(p.border)
                        .bg(p.surface)
                        .py_1()
                        .children(matches.iter().enumerate().map(|(i, t)| {
                            let t2 = t.clone();
                            div()
                                .id(("suggestion", i))
                                .px_3()
                                .py_1()
                                .text_sm()
                                .truncate()
                                .cursor_pointer()
                                .map(|d| if self.active == Some(i) { d.bg(p.selected) } else { d.hover(|s| s.bg(p.hover)) })
                                .child(t.clone())
                                .on_hover(cx.listener(move |this, h: &bool, _, cx| {
                                    if *h {
                                        this.active = Some(i);
                                        cx.notify();
                                    }
                                }))
                                .on_click(cx.listener(move |this, _, w, cx| this.commit_title(t2.clone(), w, cx)))
                        })),
                )
            })
            .when(!self.tags.is_empty(), |d| {
                d.child(
                    div()
                        .border_b_1()
                        .border_color(p.border)
                        .px_3()
                        .py_2()
                        .child(div().mb_1().text_size(px(10.)).font_weight(FontWeight::MEDIUM).text_color(p.text_faint).child("タグ"))
                        .child(div().flex().flex_wrap().gap_1().children(self.tags.iter().map(|tag| {
                            let locked = picked.locked.contains(&tag.id);
                            let active = locked || self.selected_tags.contains(&tag.id);
                            let id = tag.id.clone();
                            tag_chip(p, format!("picker-tag-{}", tag.id).into(), tag, active, locked)
                                .on_click(cx.listener(move |this, _, _, cx| this.toggle_tag(&id, cx)))
                        }))),
                )
            })
            .child(div().px_3().py_2().border_b_1().border_color(p.border).child(Textarea::new(&self.note).appearance(false)))
            .child(
                div().flex().justify_end().px_3().py_2().child(
                    div()
                        .id("picker-submit")
                        .debug_selector(|| "picker-submit".into())
                        .rounded_md()
                        .bg(p.primary)
                        .px_3()
                        .py(px(6.))
                        .text_xs()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(p.on_color)
                        .cursor_pointer()
                        .hover(move |s| s.bg(p.primary_hover))
                        .child(format!("作成 ({})", crate::actions::key_label("⌘↵")))
                        .on_click(cx.listener(|this, _, _, cx| this.submit(cx))),
                ),
            )
    }
}
