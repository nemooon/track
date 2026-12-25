use crate::actions::*;
use crate::data::DataClient;
use track_core::model::{AppConfig, Client, Project, Settings, Tag};
use crate::calendar::CalendarView;
use crate::persist::PersistState;
use crate::reports::ReportsView;
use crate::ui::theme::*;
use gpui::{
    App, AppContext, Context, Entity, FocusHandle, Focusable, InteractiveElement, IntoElement, MouseButton, ParentElement,
    AnimationExt, Render, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};
use gpui_component::{Icon, IconName};
use std::path::PathBuf;

/// Reference data both pages need (`/projects`, `/clients`, `/tags`, `/settings`, `/config`).
#[derive(Clone)]
pub struct AppData {
    pub projects: Vec<Project>,
    pub clients: Vec<Client>,
    pub tags: Vec<Tag>,
    pub settings: Settings,
    pub config: AppConfig,
}

/// Emitted after `refresh_all` has re-read everything, so pages reload what they show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StateEvent {
    Reloaded,
    /// `AppState::candidates` changed: the calendar redraws (nothing is reloaded).
    CandidatesChanged,
}

/// A seed that differs from the last (the clock's nanoseconds).
fn fresh_seed() -> u64 {
    chrono::Utc::now().timestamp_nanos_opt().map(|n| n as u64).unwrap_or(1)
}

pub struct AppState {
    /// How many `refresh_all` rounds have finished (tests).
    pub reloads: u64,
    pub api: DataClient,
    pub data: Option<AppData>,
    pub error: Option<String>,
    pub loading: bool,
    pub persist: PersistState,
    persist_path: PathBuf,
    /// Newest AI operation already known; None until the startup baseline is read.
    pub ops_seen: Option<i64>,
    /// Every notice shown this session (deletions, failures, AI changes), for the status bar's
    /// bell; undo lives in its rows.
    pub history: NoticeHistory,
    /// How many notices have been raised this session; the main window opens its notice panel
    /// whenever this grows.
    pub notices: u64,
    /// The seed of the header's dot pattern; saving an entry changes it.
    pub header_seed: u64,
    /// The pattern the current one fades in from, and over how long.
    pub header_prev_seed: u64,
    pub header_fade: std::time::Duration,
    /// How many times the pattern has changed (tests; also keys the fade).
    pub header_shuffles: u64,
    sparkle: Option<gpui::Task<()>>,
    /// Unregistered time found in the AI conversation logs, for the days read last.
    pub candidates: Vec<track_core::model::Candidate>,
    /// The days the calendar shows (end exclusive); read along with today and the three days before.
    pub candidate_range: Option<(chrono::NaiveDate, chrono::NaiveDate)>,
    /// Where the conversation logs are. `None` (tests, unless they point at a folder): nothing is read.
    pub scan_env: Option<track_core::prepare::PrepareEnv>,
    pub(crate) scanner: std::sync::Arc<std::sync::Mutex<track_core::candidates::LogScanner>>,
    pub(crate) scanning: bool,
    pub(crate) scan_again: bool,
    /// A naming request is running (`name_next` / `name_day`); only one at a time.
    pub naming: bool,
    /// `name_day` asked while a request was running: named when it ends.
    pub(crate) naming_day_queued: Option<chrono::NaiveDate>,
    /// A naming request failed: the read that follows shows it but names nothing (the next
    /// read tries again).
    pub(crate) naming_held: bool,
    /// 「まとめて登録」 waits for the running request to end (`claim_naming`).
    pub(crate) naming_waiter: Option<async_channel::Sender<()>>,
    /// Names saved since the candidates were last read, by `name_key`: `candidates` does not show
    /// them yet, and what names next (a queued day, 「まとめて登録」) must not ask for them again.
    pub(crate) recent_names: std::collections::HashMap<String, track_core::candidates::Name>,
}

/// How many patterns one sparkle goes through.
pub const SPARKLE_STEPS: u64 = 10;

/// How long step `step` of a sparkle lasts (and fades in over): 30ms, slowing by a sixth each
/// step to about 120ms at the end (about 0.65s in all).
pub fn sparkle_every(step: u64) -> std::time::Duration {
    std::time::Duration::from_secs_f32(0.030 * 1.17f32.powi(step as i32))
}

/// The status bar's notice about the user's own change. Plain saves say nothing: the calendar
/// already shows them and the header sparkles.
#[derive(Debug, Clone, PartialEq)]
pub enum StatusNote {
    /// 「1件削除しました：<題名>」 (or 「3件削除しました」); 「元に戻す」 makes the same entries again.
    Deleted(Vec<track_core::model::TimeEntry>),
    /// A change that could not be saved, in red until closed.
    Error(String),
    /// Something done that the history cannot take back (a discarded candidate).
    Done(String),
}

impl StatusNote {
    /// The notice as one line of text (also its line in the history).
    pub fn text(&self) -> String {
        match self {
            StatusNote::Deleted(entries) => match entries.as_slice() {
                [e] => format!("1件削除しました：{}", e.title.clone().filter(|t| !t.is_empty()).unwrap_or_else(|| "タイトルなし".into())),
                all => format!("{}件削除しました", all.len()),
            },
            StatusNote::Error(msg) | StatusNote::Done(msg) => msg.clone(),
        }
    }
}

/// How many notices the history keeps: older ones are pushed out by new ones.
pub const HISTORY_LIMIT: usize = 10;

/// What 「元に戻す」 does for a history row.
#[derive(Debug, Clone, PartialEq)]
pub enum HistoryAction {
    /// Makes the deleted entry again.
    Restore(Vec<track_core::model::TimeEntry>),
    /// Undoes this AI operation alone.
    UndoAi(i64),
    /// Brings these AI tools' Track skills up to date (「更新」).
    UpdateSkills(Vec<track_core::integrations::IntegrationKind>),
}

/// Where a row's 「元に戻す」 stands.
#[derive(Debug, Clone, PartialEq)]
pub enum UndoState {
    Open,
    Busy,
    Done,
    /// Could not be undone, with the reason.
    Failed(String),
}

/// One line of the notice history.
#[derive(Debug, Clone, PartialEq)]
pub struct HistoryItem {
    pub id: u64,
    pub text: String,
    /// A failure, shown in red.
    pub error: bool,
    pub action: Option<HistoryAction>,
    pub undo: UndoState,
}

/// The notices shown while the app is open, newest first (not saved anywhere).
#[derive(Debug, Clone, Default)]
pub struct NoticeHistory {
    pub items: std::collections::VecDeque<HistoryItem>,
    next_id: u64,
}

impl NoticeHistory {
    /// Adds a notice on top and returns its id.
    #[cfg(test)]
    pub fn push(&mut self, text: String, error: bool) -> u64 {
        self.push_with(text, error, None)
    }

    pub fn push_with(&mut self, text: String, error: bool, action: Option<HistoryAction>) -> u64 {
        self.next_id += 1;
        self.items.push_front(HistoryItem { id: self.next_id, text, error, action, undo: UndoState::Open });
        self.items.truncate(HISTORY_LIMIT);
        self.next_id
    }

    fn get_mut(&mut self, id: u64) -> Option<&mut HistoryItem> {
        self.items.iter_mut().find(|i| i.id == id)
    }

    /// AI operations still offered for undo.
    fn open_ai_ops(&self) -> Vec<i64> {
        self.items
            .iter()
            .filter(|i| i.undo != UndoState::Done)
            .filter_map(|i| match i.action {
                Some(HistoryAction::UndoAi(op)) => Some(op),
                _ => None,
            })
            .collect()
    }

    /// How many AI rows can still be undone.
    #[cfg(test)]
    pub fn undoable_ai(&self) -> usize {
        self.open_ai_ops().len()
    }

    /// Rows whose operation is no longer pending (undone or pruned elsewhere) are done.
    fn settle_ai(&mut self, asked: &[i64], pending: &[i64]) {
        for i in self.items.iter_mut() {
            if let Some(HistoryAction::UndoAi(op)) = i.action
                && asked.contains(&op)
                && !pending.contains(&op)
                && i.undo != UndoState::Busy
            {
                i.undo = UndoState::Done;
            }
        }
    }

    /// After a restore the old operation ids mean other things: stop offering them.
    fn forget_ai(&mut self) {
        for i in self.items.iter_mut() {
            if matches!(i.action, Some(HistoryAction::UndoAi(_))) {
                i.action = None;
            }
        }
    }
}

impl AppState {
    /// When data changes the header's dots sparkle: SPARKLE_STEPS new patterns, each fading in
    /// from the last, quick at first and slowing down, ending on the last. A new change restarts it.
    pub fn reshuffle_header(&mut self, cx: &mut Context<Self>) {
        self.sparkle = Some(cx.spawn(async move |this, cx| {
            for step in 0..SPARKLE_STEPS {
                let every = sparkle_every(step);
                let ok = this.update(cx, |s, cx| {
                    let next = fresh_seed();
                    s.header_prev_seed = s.header_seed;
                    s.header_seed = if next == s.header_seed { next.wrapping_add(1) } else { next };
                    s.header_fade = every;
                    s.header_shuffles += 1;
                    cx.notify();
                });
                if ok.is_err() {
                    break;
                }
                cx.background_executor().timer(every).await;
            }
        }));
    }

    pub fn new(api: DataClient) -> Self {
        Self::with_path(api, PersistState::default_path())
    }

    pub fn with_path(api: DataClient, persist_path: PathBuf) -> Self {
        let seed = fresh_seed();
        Self { reloads: 0, api, data: None, error: None, loading: false, persist: PersistState::load(&persist_path), persist_path, ops_seen: None, history: NoticeHistory::default(), notices: 0, header_seed: seed, header_prev_seed: seed, header_fade: std::time::Duration::ZERO, header_shuffles: 0, sparkle: None, candidates: Vec::new(), candidate_range: None, scan_env: None, scanner: Default::default(), scanning: false, scan_again: false, naming: false, naming_day_queued: None, naming_held: false, naming_waiter: None, recent_names: Default::default() }
    }

    pub fn update_persist(&mut self, f: impl FnOnce(&mut PersistState)) {
        f(&mut self.persist);
        let _ = self.persist.save(&self.persist_path);
    }

    pub fn load(&mut self, cx: &mut Context<Self>) {
        self.loading = true;
        self.error = None;
        cx.notify();
        self.fetch(cx);
    }

    async fn read_all(api: DataClient) -> Result<AppData, crate::data::DataError> {
        Ok(AppData {
            projects: api.projects().await?,
            clients: api.clients().await?,
            tags: api.tags().await?,
            settings: api.settings().await?,
            config: api.config(),
        })
    }

    /// After the settings window saved something: re-read reference data, settings and config,
    /// then tell the pages to reload (same-connection writes do not change `data_version`).
    pub fn refresh_all(&mut self, cx: &mut Context<Self>) {
        let fut = Self::read_all(self.api.clone());
        let ops = self.ops_seen.map(|seen| self.api.operations_after(seen));
        let asked = self.history.open_ai_ops();
        let shown = (!asked.is_empty()).then(|| self.api.pending_operations(asked.clone()));
        cx.spawn(async move |this, cx| {
            let result = fut.await;
            let ops = match ops {
                Some(f) => f.await.ok(),
                None => None,
            };
            // Offered operations may have been undone (or pruned) from the CLI meanwhile.
            let pending = match shown {
                Some(f) => f.await.ok(),
                None => None,
            };
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(data) => this.data = Some(data),
                    Err(e) => this.error = Some(e.message),
                }
                if let Some(pending) = pending {
                    this.history.settle_ai(&asked, &pending);
                }
                if let Some(ops) = ops {
                    this.note_operations(ops, cx);
                }
                this.reloads += 1;
                cx.emit(StateEvent::Reloaded);
                cx.notify();
            });
        })
        .detach();
    }

    /// Startup baseline: operations made before the app opened are not offered for undo.
    pub fn read_ops_baseline(&mut self, cx: &mut Context<Self>) {
        let fut = self.api.latest_operation_id();
        cx.spawn(async move |this, cx| {
            if let Ok(id) = fut.await {
                let _ = this.update(cx, |this, _| this.ops_seen = Some(this.ops_seen.unwrap_or(0).max(id)));
            }
        })
        .detach();
    }

    /// After a restore the DB's operations (and their ids) are the snapshot's: start over from
    /// its newest one and drop a notice about an operation that no longer applies.
    pub fn reset_ops_baseline(&mut self, cx: &mut Context<Self>) {
        self.history.forget_ai();
        let fut = self.api.latest_operation_id();
        cx.spawn(async move |this, cx| {
            if let Ok(id) = fut.await {
                let _ = this.update(cx, |this, cx| {
                    this.ops_seen = Some(id);
                    cx.notify();
                });
            }
        })
        .detach();
        cx.notify();
    }

    /// New AI operations (newest first) each join the history (and open the notice panel).
    fn note_operations(&mut self, ops: Vec<track_core::ops::Operation>, cx: &mut Context<Self>) {
        if let Some(max) = ops.iter().map(|o| o.id).max() {
            self.ops_seen = Some(self.ops_seen.unwrap_or(0).max(max));
        }
        let known = self.history.open_ai_ops();
        for op in ops.iter().rev().filter(|o| o.undone_at.is_none() && !known.contains(&o.id)) {
            let text = format!("AI が {} 件変更しました：{}", op.count, op.summary);
            self.notice(text, false, Some(HistoryAction::UndoAi(op.id)), cx);
        }
    }

    /// Adds a notice to the history; the main window opens its notice panel to show it.
    fn notice(&mut self, text: String, error: bool, action: Option<HistoryAction>, cx: &mut Context<Self>) {
        self.history.push_with(text, error, action);
        self.notices += 1;
        cx.notify();
    }

    /// A change of the user's own: a deletion (undoable from the history) or a failure.
    pub fn set_note(&mut self, note: StatusNote, cx: &mut Context<Self>) {
        let text = note.text();
        match note {
            StatusNote::Deleted(entries) => self.notice(text, false, Some(HistoryAction::Restore(entries)), cx),
            StatusNote::Error(_) => self.notice(text, true, None, cx),
            StatusNote::Done(_) => self.notice(text, false, None, cx),
        }
    }

    /// Some installed skills are older than this version: tell, with 「更新」 in the history.
    /// Says nothing again while such a notice is still open.
    pub fn tell_skills_outdated(&mut self, kinds: Vec<track_core::integrations::IntegrationKind>, cx: &mut Context<Self>) {
        let open = self.history.items.iter().any(|i| matches!(i.action, Some(HistoryAction::UpdateSkills(_))) && i.undo != UndoState::Done);
        if kinds.is_empty() || open {
            return;
        }
        let names: Vec<&str> = kinds.iter().map(|k| if *k == track_core::integrations::IntegrationKind::Claude { "Claude Code" } else { "Codex" }).collect();
        self.notice(format!("スキルの新しい版があります：{}", names.join("・")), false, Some(HistoryAction::UpdateSkills(kinds)), cx);
    }

    /// Records how a history row's action went (done or the reason it failed).
    pub fn set_history_undo(&mut self, id: u64, state: UndoState, cx: &mut Context<Self>) {
        if let Some(item) = self.history.get_mut(id) {
            item.undo = state;
        }
        cx.notify();
    }

    /// 「履歴を消す」.
    pub fn clear_history(&mut self, cx: &mut Context<Self>) {
        self.history.items.clear();
        cx.notify();
    }

    /// The newest deletion that can still be undone (⌘Z).
    pub fn last_undoable_deletion(&self) -> Option<u64> {
        self.history.items.iter().find(|i| matches!(i.action, Some(HistoryAction::Restore(_))) && matches!(i.undo, UndoState::Open | UndoState::Failed(_))).map(|i| i.id)
    }

    /// 「元に戻す」 on a history row. A deletion's entries are handed back for the calendar to make
    /// again and tell how it went (`finish_restore`); an AI operation is undone here.
    pub fn undo_from_history(&mut self, id: u64, cx: &mut Context<Self>) -> Option<Vec<track_core::model::TimeEntry>> {
        let item = self.history.get_mut(id).filter(|i| matches!(i.undo, UndoState::Open | UndoState::Failed(_)))?;
        match item.action.clone()? {
            HistoryAction::Restore(entries) => {
                item.undo = UndoState::Busy;
                cx.notify();
                Some(entries)
            }
            HistoryAction::UpdateSkills(_) => None,
            HistoryAction::UndoAi(op) => {
                item.undo = UndoState::Busy;
                let fut = self.api.undo_operations(vec![op]);
                cx.notify();
                cx.spawn(async move |this, cx| {
                    let result = fut.await;
                    let _ = this.update(cx, |this, cx| {
                        let state = match result {
                            Ok((done, _)) if done.contains(&op) => UndoState::Done,
                            Ok((_, error)) => UndoState::Failed(error.map(|e| e.message).unwrap_or_else(|| "取り消せませんでした".into())),
                            Err(e) => UndoState::Failed(e.message),
                        };
                        if let Some(item) = this.history.get_mut(id) {
                            item.undo = state;
                        }
                        this.refresh_all(cx);
                        cx.notify();
                    });
                })
                .detach();
                None
            }
        }
    }

    /// How the 「元に戻す」 of a deletion went: `left` are the entries that could not be made again.
    /// The row keeps those, so they can be tried again.
    pub fn finish_restore(&mut self, id: u64, left: Vec<track_core::model::TimeEntry>, cx: &mut Context<Self>) {
        let Some(item) = self.history.get_mut(id) else { return };
        if left.is_empty() {
            item.undo = UndoState::Done;
        } else {
            item.undo = UndoState::Failed(format!("{}件を戻せませんでした", left.len()));
            item.action = Some(HistoryAction::Restore(left));
        }
        cx.notify();
    }

    /// Saves settings; on success everything is refreshed. The task resolves with the result.
    pub fn save_settings(&mut self, patch: track_core::model::SettingsPatch, cx: &mut Context<Self>) -> gpui::Task<crate::data::DataResult<track_core::model::Settings>> {
        let fut = self.api.update_settings(patch);
        cx.spawn(async move |this, cx| {
            let result = fut.await;
            if result.is_ok() {
                let _ = this.update(cx, |this, cx| this.refresh_all(cx));
            }
            result
        })
    }

    fn fetch(&mut self, cx: &mut Context<Self>) {
        let fut = Self::read_all(self.api.clone());
        cx.spawn(async move |this, cx| {
            let result = fut.await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Ok(data) => this.data = Some(data),
                    Err(e) => this.error = Some(e.message),
                }
                this.refresh_candidates(cx);
                cx.notify();
            });
        })
        .detach();
    }
}

impl gpui::EventEmitter<StateEvent> for AppState {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Calendar,
    Reports,
}

/// The main window, and the data it shows (kept when the window is closed, so reopening it is
/// instant and shares what the settings window works on).
pub struct MainWindow {
    pub window: gpui::AnyWindowHandle,
    pub view: gpui::WeakEntity<TrackApp>,
    pub state: Entity<AppState>,
}

impl gpui::Global for MainWindow {}

/// The open main window's view, if it is open.
pub fn main_window(cx: &App) -> Option<Entity<TrackApp>> {
    let m = cx.try_global::<MainWindow>()?;
    cx.windows().contains(&m.window).then(|| m.view.upgrade()).flatten()
}

/// The main window's options (size, title bar).
pub fn main_window_options(cx: &App) -> gpui::WindowOptions {
    // Dev/measurement: TRACK_GPUI_WINDOW=1440x900 sets the initial window size.
    let (w, h) = std::env::var("TRACK_GPUI_WINDOW")
        .ok()
        .and_then(|v| v.split_once('x').and_then(|(w, h)| Some((w.parse().ok()?, h.parse().ok()?))))
        .unwrap_or((1200., 800.));
    gpui::WindowOptions {
        window_bounds: Some(gpui::WindowBounds::Windowed(gpui::Bounds::centered(None, gpui::size(px(w), px(h)), cx))),
        titlebar: Some(gpui::TitlebarOptions { title: Some("Track".into()), appears_transparent: true, traffic_light_position: Some(app_traffic_light_position()) }),
        window_min_size: Some(gpui::size(px(360.), px(480.))),
        ..Default::default()
    }
}

/// Brings the main window forward (on `page` when given), opening it again with the same data
/// when it was closed (⌘1・⌘2, the Dock icon).
pub fn show_main_window(page: Option<Page>, cx: &mut App) {
    if let Some(view) = main_window(cx) {
        let handle = cx.global::<MainWindow>().window;
        let _ = handle.update(cx, |_, window, _| window.activate_window());
        if let Some(page) = page {
            view.update(cx, |a, cx| a.show(page, cx));
        }
        return;
    }
    let Some(state) = cx.try_global::<MainWindow>().map(|m| m.state.clone()) else { return };
    let options = main_window_options(cx);
    let opened = cx.open_window(options, move |window, cx| {
        let view = cx.new(|cx| {
            let mut app = TrackApp::with_state(state, window, cx);
            if let Some(page) = page {
                app.page = page;
            }
            app
        });
        cx.new(|cx| gpui_component::Root::new(view, window, cx))
    });
    crate::ui::caption::activate_when_opened(opened, cx);
    cx.activate(true);
}

pub struct TrackApp {
    pub state: Entity<AppState>,
    pub page: Page,
    pub calendar: Entity<CalendarView>,
    pub reports: Entity<ReportsView>,
    focus: FocusHandle,
    /// Where 「スキルのインストール…」 installs the skills (tests point it at a tempdir).
    pub integrations_home: PathBuf,
    /// The notice history list is open above the status bar's bell (a new notice opens it).
    pub history_open: bool,
    /// `AppState::notices` when last looked at: more means a new notice to open the panel for.
    notices_seen: u64,
    /// The header's 「…」 menu is open.
    pub app_menu_open: bool,
    /// Where the bell is, so a press on it is left to the bell (which toggles) instead of
    /// closing the list as a press outside it.
    pub bell_bounds: std::rc::Rc<std::cell::Cell<gpui::Bounds<gpui::Pixels>>>,
    _watcher: gpui::Task<()>,
    _backups: gpui::Task<()>,
    _new_day: gpui::Task<()>,
    _changes: gpui::Task<()>,
    _candidates: gpui::Task<()>,
}

/// The header's icons (tabs and settings): large enough for the day in the calendar icon.
pub const HEADER_ICON: gpui::Pixels = px(18.);

/// How long from `now` until just after the next local midnight (when the calendar tab's day
/// changes).
pub fn until_next_day(now: chrono::NaiveDateTime) -> std::time::Duration {
    let next = (now.date() + chrono::Duration::days(1)).and_hms_opt(0, 0, 1).unwrap();
    (next - now).to_std().unwrap_or_default()
}

/// The calendar icon with today's day in its body (Lucide `calendar` leaves the body empty).
fn calendar_day_icon(day: u32, side: f32) -> gpui::AnyElement {
    let unit = side / 24.;
    div()
        .debug_selector(|| "tab-calendar-icon".into())
        .relative()
        .size(px(side))
        .flex_none()
        .child(Icon::new(IconName::Calendar).size(px(side)))
        .child(
            div()
                .debug_selector(move || format!("tab-calendar-day-{day}"))
                .absolute()
                .left(px(3. * unit))
                .right(px(3. * unit))
                .top(px(9. * unit))
                .bottom(px(3. * unit))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(8.))
                .line_height(px(8.))
                .font_weight(gpui::FontWeight::BOLD)
                .child(day.to_string()),
        )
        .into_any_element()
}

/// How often the DB is checked for writes by other processes (track-cli, AI agents).
const EXTERNAL_POLL: std::time::Duration = std::time::Duration::from_secs(1);

impl TrackApp {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let data = DataClient::from_env();
        // Tell AI skills where the CLI is (it sits next to this binary). Kept after exit: the CLI
        // works without the app.
        if track_core::guard::dev_guard(&data.data_dir).is_ok()
            && let Some(cli) = std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.join(format!("track-cli{}", std::env::consts::EXE_SUFFIX))))
        {
            let _ = track_core::runtime::write_runtime(&data.data_dir, &cli);
        }
        let state = cx.new(|_| {
            let mut s = AppState::new(data);
            // A browser page has no conversation logs to read.
            s.scan_env = (!cfg!(target_family = "wasm")).then(track_core::prepare::PrepareEnv::from_env);
            s
        });
        state.update(cx, |s, cx| s.load(cx));
        // Dev/screenshots: TRACK_GPUI_SETTINGS=<calendar|reports|projects|ai|backup> opens settings too.
        if let Some(section) = std::env::var("TRACK_GPUI_SETTINGS").ok().and_then(|k| crate::settings::SettingsSection::from_key(&k)) {
            let state = state.clone();
            cx.defer(move |cx| {
                crate::settings::open_settings(state, cx);
                if let Some((_, view)) = crate::settings::settings_window(cx) {
                    view.update(cx, |v, cx| v.show(section, cx));
                }
            });
        }
        // Once the window is up: tell when an installed skill is out of date.
        #[cfg(not(target_family = "wasm"))]
        cx.spawn(async move |this, cx| {
            let _ = this.update(cx, |a, cx| a.check_skills(cx));
        })
        .detach();
        Self::with_state(state, window, cx)
    }

    pub fn with_state(state: Entity<AppState>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let view = cx.entity().downgrade();
        cx.set_global(MainWindow { window: window.window_handle(), view, state: state.clone() });
        // The page or popover with the focus left the screen: in the browser demo what was around it
        // takes it, or the shortcuts would have nowhere to go.
        #[cfg(target_family = "wasm")]
        cx.on_focus_lost(window, |this, window, cx| {
            let target = window.focus_lost_restore_target(cx).unwrap_or_else(|| this.focus.clone());
            window.focus(&target, cx);
            // GPUI doesn't draw again for a focus moved here, and would miss the next loss.
            window.defer(cx, |window, _| window.refresh());
        })
        .detach();
        cx.observe(&state, |this, state, cx| {
            let notices = state.read(cx).notices;
            if notices > this.notices_seen {
                this.notices_seen = notices;
                this.history_open = true;
            }
            cx.notify();
        })
        .detach();
        cx.subscribe(&state, |this, state, ev: &StateEvent, cx| match ev {
            StateEvent::Reloaded => {
                this.calendar.update(cx, |c, cx| c.reload(cx));
                this.reports.update(cx, |r, cx| r.reload_if_shown(cx));
                // Entries registered elsewhere take their time away from the candidates.
                state.update(cx, |s, cx| s.refresh_candidates(cx));
            }
            // Whether the AI can name them is looked at again too (「まとめて登録」 counts on it).
            StateEvent::CandidatesChanged => this.calendar.update(cx, |c, cx| {
                c.check_naming_ready(cx);
                cx.notify();
            }),
        })
        .detach();
        // Back in front: the conversations have moved on meanwhile.
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.state.update(cx, |s, cx| s.refresh_candidates(cx));
            }
        })
        .detach();
        let calendar = cx.new(|cx| CalendarView::new(state.clone(), window, cx));
        let reports = cx.new(|cx| ReportsView::new(state.clone(), window, cx));
        cx.subscribe(&reports, |this, _, ev: &crate::reports::ReportsEvent, cx| match ev {
            crate::reports::ReportsEvent::ShowEntry { id, start } => {
                this.calendar.update(cx, |c, cx| c.show_entry(id, *start, cx));
                this.show(Page::Calendar, cx);
            }
        })
        .detach();
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        cx.on_focus_lost(window, Self::keep_focus).detach();
        // Dev convenience: TRACK_GPUI_PAGE=reports opens the Reports screen first.
        let page = if std::env::var("TRACK_GPUI_PAGE").as_deref() == Ok("reports") { Page::Reports } else { Page::Calendar };
        state.update(cx, |s, cx| s.read_ops_baseline(cx));
        // macOS switched light/dark: follow it when the setting is 自動.
        cx.observe_window_appearance(window, |this, window, cx| this.on_system_appearance(is_dark(window.appearance()), cx)).detach();
        let watcher = Self::watch_external_changes(state.clone(), cx);
        let changes = Self::sparkle_on_changes(state.clone(), cx);
        let backups = Self::auto_backup(state.read(cx).api.clone(), cx);
        let candidates = crate::candidates::watch(state.clone(), cx);
        // Redraw just after midnight so the calendar tab shows the new day.
        let new_day = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(until_next_day(chrono::Local::now().naive_local())).await;
            if this.update(cx, |_, cx| cx.notify()).is_err() {
                break;
            }
        });
        let notices_seen = state.read(cx).notices;
        Self {
            state,
            page,
            calendar,
            reports,
            focus,
            integrations_home: dirs::home_dir().unwrap_or_default(),
            history_open: false,
            notices_seen,
            app_menu_open: false,
            bell_bounds: Default::default(),
            _watcher: watcher,
            _backups: backups,
            _new_day: new_day,
            _changes: changes,
            _candidates: candidates,
        }
    }

    /// The page or popover with the focus left the screen: what was around it takes the focus, or
    /// the shortcuts would have nowhere to go. A dialog is outside this view and gives the focus
    /// back itself once it has faded out.
    fn keep_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(target) = window.focus_lost_restore_target(cx).filter(|t| self.focus.contains(t, window)) else { return };
        window.focus(&target, cx);
        // GPUI doesn't draw again for a focus moved here, and would miss the next loss.
        window.defer(cx, |window, _| window.refresh());
    }

    /// Whenever an operation changes data: sparkles the header's dots and reads the candidates
    /// again (a burst of writes is one sparkle and one read).
    fn sparkle_on_changes(state: Entity<AppState>, cx: &mut Context<Self>) -> gpui::Task<()> {
        let rx = state.read(cx).api.changes();
        cx.spawn(async move |_, cx| {
            while rx.recv().await.is_ok() {
                while rx.try_recv().is_ok() {}
                cx.update(|cx| state.update(cx, |s, cx| {
                    s.reshuffle_header(cx);
                    // An entry made, moved or deleted here takes its time from the candidates, or
                    // gives it back. (`watch_external_changes` does not see this connection's writes.)
                    s.refresh_candidates(cx);
                }));
            }
        })
    }

    /// Automatic backups: at start and every hour, a
    /// snapshot when the newest automatic one is older than `backupIntervalHours`.
    fn auto_backup(api: DataClient, cx: &mut Context<Self>) -> gpui::Task<()> {
        if cfg!(target_family = "wasm") {
            return gpui::Task::ready(());
        }
        cx.spawn(async move |_, cx| loop {
            if let Err(e) = api.maybe_auto_backup().await {
                eprintln!("自動バックアップに失敗しました: {}", e.message);
            }
            cx.background_executor().timer(std::time::Duration::from_secs(60 * 60)).await;
        })
    }

    /// Polls `PRAGMA data_version`, which changes only when another connection commits,
    /// and reloads reference data plus whatever each page is showing.
    /// Pages and the settings window reload through `StateEvent::Reloaded`.
    fn watch_external_changes(state: Entity<AppState>, cx: &mut Context<Self>) -> gpui::Task<()> {
        // Nothing else can write to the browser demo's in-memory DB.
        if cfg!(target_family = "wasm") {
            return gpui::Task::ready(());
        }
        let api = state.read(cx).api.clone();
        cx.spawn(async move |_, cx| {
            // Baseline first, so a write right after startup is not mistaken for it.
            let mut last = api.data_version().await.ok();
            loop {
                cx.background_executor().timer(EXTERNAL_POLL).await;
                let Ok(v) = api.data_version().await else { continue };
                if last.is_some_and(|l| l != v) {
                    // The task belongs to TrackApp, so it stops when the window goes away.
                    // Changes from the CLI or an AI agent sparkle like the app's own.
                    cx.update(|cx| state.update(cx, |s, cx| {
                        s.refresh_all(cx);
                        s.reshuffle_header(cx);
                    }));
                }
                last = Some(v);
            }
        })
    }

    /// Tells when an installed skill is older than this version (at startup).
    pub fn check_skills(&mut self, cx: &mut Context<Self>) {
        let kinds = track_core::integrations::outdated_integrations(&self.integrations_home, crate::ui::integrations_window::DEV_NAMES);
        self.state.update(cx, |s, cx| s.tell_skills_outdated(kinds, cx));
    }

    /// 「更新」 on the skills notice: installs the current text for each tool.
    pub fn update_skills(&mut self, id: u64, kinds: Vec<track_core::integrations::IntegrationKind>, cx: &mut Context<Self>) {
        let home = self.integrations_home.clone();
        let result = kinds.iter().try_for_each(|&k| track_core::integrations::install_integrations_in(&home, k, crate::ui::integrations_window::DEV_NAMES).map(|_| ()));
        let state = match result {
            Ok(()) => UndoState::Done,
            Err(e) => UndoState::Failed(e.to_string()),
        };
        self.state.update(cx, |s, cx| s.set_history_undo(id, state, cx));
    }

    /// 「スキルのインストール…」: the window that installs and uninstalls the AI skills.
    pub fn open_integrations(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        crate::ui::integrations_window::open_integrations(self.integrations_home.clone(), cx);
    }

    pub fn show(&mut self, page: Page, cx: &mut Context<Self>) {
        // What the calendar saved meanwhile does not reload the report by itself.
        if page == Page::Reports && self.page != page {
            self.reports.update(cx, |r, cx| r.reload_if_shown(cx));
        }
        self.page = page;
        cx.notify();
    }

    fn render_header(&self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let tab = |id: &'static str, label: &'static str, icon: gpui::AnyElement, page: Page, active: bool| {
            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex()
                .items_center()
                .gap(px(6.))
                .h_full()
                .px(px(2.))
                .text_size(px(13.))
                .font_weight(gpui::FontWeight::MEDIUM)
                .cursor_pointer()
                // An underline on the header's edge marks the page. Every tab has it (clear when
                // inactive), so switching changes no size.
                .border_b_2()
                .border_color(gpui::transparent_black())
                // The same 2px on top, so the label stays on the header's midline.
                .pt(px(2.))
                .map(|d| {
                    if active {
                        d.text_color(p.text).border_color(p.text)
                    } else {
                        d.text_color(p.text_muted).hover(move |s| s.text_color(p.text))
                    }
                })
                .child(icon)
                .child(div().debug_selector(move || format!("{id}-label")).child(label))
                // Clickable inside the header's drag area (Windows).
                .occlude()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(move |this, _, _, cx| this.show(page, cx)))
        };
        let fullscreen = window.is_fullscreen();
        let (from, seed, fade, shuffles) = {
            let s = self.state.read(cx);
            (s.header_prev_seed, s.header_seed, s.header_fade, s.header_shuffles)
        };
        let dot_color = p.text;
        let dots = move |t: f32| {
            gpui::canvas(|_, _, _| (), move |bounds, _, window, _| crate::ui::header_dots::paint(bounds, (from, seed, t), dot_color, window)).size_full()
        };
        // macOS keeps room on the left for the traffic lights; Windows has its caption buttons
        // flush with the right edge instead.
        let traffic_lights = cfg!(target_os = "macos") && !fullscreen;
        crate::ui::caption::drag_area(div().id("header"))
            .debug_selector(|| "app-header".into())
            .relative()
            .flex()
            .flex_shrink_0()
            .items_center()
            .h(APP_HEADER_HEIGHT)
            .map(|d| if crate::ui::caption::SHOWN { d.pr_0() } else { d.pr_3() })
            .pl(px(if traffic_lights { 92. } else { 12. }))
            .bg(p.surface)
            .border_b_1()
            .border_color(p.border)
            .on_mouse_down(MouseButton::Left, |ev, window, _| {
                if ev.click_count == 2 {
                    window.titlebar_double_click();
                } else {
                    window.start_window_move();
                }
            })
            // The dot pattern behind everything (it takes no clicks). A new pattern fades in
            // from the last over `fade`.
            .child({
                let layer = div().absolute().top_0().left_0().size_full();
                if fade.is_zero() || from == seed {
                    layer.child(dots(1.)).into_any_element()
                } else {
                    layer
                        .with_animation(gpui::SharedString::from(format!("header-dots-{shuffles}")), gpui::Animation::new(fade), move |d, t| d.child(dots(t)))
                        .into_any_element()
                }
            })
            .child(
                // Page tabs, not a toolbar group: navigation looks different from view settings.
                div()
                    .flex()
                    .h_full()
                    .gap(px(14.))
                    .child(tab("tab-calendar", "カレンダー", calendar_day_icon(chrono::Datelike::day(&chrono::Local::now()), f32::from(HEADER_ICON)), Page::Calendar, self.page == Page::Calendar))
                    .child(tab("tab-reports", "レポート", div().debug_selector(|| "tab-reports-icon".into()).size(HEADER_ICON).child(crate::ui::icons::clipboard_list().size(HEADER_ICON)).into_any_element(), Page::Reports, self.page == Page::Reports)),
            )
            .child(crate::ui::app_menu::render(self, cx))
            .when(crate::ui::caption::SHOWN, |d| d.child(div().w(px(8.)).flex_shrink_0()).child(crate::ui::caption::buttons(crate::ui::caption::Buttons::ALL, window, cx)))
    }

    fn render_body(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let p = palette(cx);
        let state = self.state.read(cx);
        if state.data.is_none() {
            let error = state.error.clone();
            let loading = state.loading;
            return div()
                .flex_1()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .text_sm()
                .text_color(p.text_muted)
                .map(|d| match error {
                    Some(e) if !loading => d
                        .child(div().font_weight(gpui::FontWeight::SEMIBOLD).text_color(p.text).child("データを読み込めません"))
                        .child(div().text_xs().text_color(p.text_muted).child(e))
                        .child(
                            div()
                                .id("retry")
                                .debug_selector(|| "retry".into())
                                .px_3()
                                .py_1()
                                .rounded_md()
                                .bg(p.primary)
                                .text_color(p.on_color)
                                .text_xs()
                                .cursor_pointer()
                                .child("再試行")
                                .on_click(cx.listener(|this, _, _, cx| this.state.update(cx, |s, cx| s.load(cx)))),
                        ),
                    _ => d.child("読み込み中…"),
                })
                .into_any_element();
        }
        match self.page {
            Page::Calendar => self.calendar.clone().into_any_element(),
            Page::Reports => self.reports.clone().into_any_element(),
        }
    }
}

impl Focusable for TrackApp {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for TrackApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        div()
            .id("track-app")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .bg(p.bg)
            .text_color(p.text)
            .font_family(crate::ui::theme::UI_FONT)
            .on_action(cx.listener(|this, _: &ShowCalendar, _, cx| this.show(Page::Calendar, cx)))
            .on_action(cx.listener(|this, _: &InstallIntegrations, w, cx| this.open_integrations(w, cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, _, cx| crate::settings::open_settings(this.state.clone(), cx)))
            .on_action(cx.listener(|_, _: &ShowAbout, _, cx| crate::ui::about::open_about(cx)))
            .on_action(cx.listener(|_, _: &CheckForUpdates, _, cx| crate::ui::update::open_update(cx)))
            .on_action(cx.listener(|this, _: &ShowReports, _, cx| this.show(Page::Reports, cx)))
            .on_action(cx.listener(|this, _: &PrevPeriod, w, cx| this.forward(crate::ui::date_nav::NavEvent::Prev, w, cx)))
            .on_action(cx.listener(|this, _: &NextPeriod, w, cx| this.forward(crate::ui::date_nav::NavEvent::Next, w, cx)))
            .on_action(cx.listener(|this, _: &Today, w, cx| this.forward(crate::ui::date_nav::NavEvent::Today, w, cx)))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.calendar.update(cx, |c, cx| c.zoom(1, cx))))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.calendar.update(cx, |c, cx| c.zoom(-1, cx))))
            .child(self.render_header(window, cx))
            .child(div().flex_1().min_h_0().flex().flex_col().child(self.render_body(cx)))
            .child({
                let left = self.status_left(window, cx);
                crate::ui::status_bar::render(self, left, cx)
            })
    }
}

impl TrackApp {
    /// The platform appearance changed (or tests simulate it): re-resolve with the saved setting.
    pub fn on_system_appearance(&mut self, system_dark: bool, cx: &mut Context<Self>) {
        let setting = self.state.read(cx).api.full_config().appearance;
        apply_setting(setting, system_dark, cx);
    }

    /// Page facts for the status bar.
    fn status_left(&self, window: &Window, cx: &mut Context<Self>) -> Vec<gpui::AnyElement> {
        let p = palette(cx);
        let mono = |s: String| div().font_family(MONO).text_color(p.text).child(s);
        match self.page {
            Page::Calendar => {
                let cal = self.calendar.read(cx);
                let days = cal.days(window, cx);
                let total = cal.visible_total_minutes(&days);
                let mut items = vec![div()
                    .debug_selector(|| "status-total".into())
                    .flex()
                    .gap_1()
                    .child("合計")
                    .child(mono(cal.duration(total, cx)))
                    .into_any_element()];
                if let Some(label) = cal.selection_label() {
                    items.push(div().debug_selector(|| "status-selection".into()).min_w_0().truncate().child(format!("選択: {label}")).into_any_element());
                }
                items
            }
            Page::Reports => {
                // The period total is already the table's 合計 row; only the row count goes here.
                let reports = self.reports.read(cx);
                let Some(count) = reports.row_count() else { return vec![] };
                let unit = match reports.group_by {
                    track_core::model::GroupBy::Client => "クライアント",
                    track_core::model::GroupBy::Project => "プロジェクト",
                    track_core::model::GroupBy::Tag => "タグ",
                };
                vec![div().debug_selector(|| "status-rows".into()).child(format!("{count} {unit}")).into_any_element()]
            }
        }
    }

    fn forward(&mut self, ev: crate::ui::date_nav::NavEvent, window: &mut Window, cx: &mut Context<Self>) {
        use crate::ui::date_nav::HasDateNav;
        match self.page {
            Page::Calendar => self.calendar.update(cx, |c, cx| c.on_nav(ev, window, cx)),
            Page::Reports => self.reports.update(cx, |r, cx| r.on_nav(ev, window, cx)),
        }
    }
}
