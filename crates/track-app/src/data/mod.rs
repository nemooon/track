//! Data access for the app: the SQLite DB through track-core, on a dedicated worker thread
//! so the UI thread never blocks. Method names mirror the old HTTP client so views stay the same.
use std::collections::HashSet;
use std::future::Future;
use std::path::{Path, PathBuf};
#[cfg(not(target_family = "wasm"))]
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use track_core::guard::{data_dir_from_env, dev_guard};
use track_core::model::*;
use track_core::ai::{AiMode, provider_from_config};
use track_core::candidates::{EXCERPT_CHARS, EXCERPT_MESSAGES, Name, NamingRequest};
use track_core::repo::candidates::NamingWindow;
use track_core::{CoreError, Db};

/// `name_candidate`: no AI is chosen or it cannot run. Nothing was asked or saved.
pub const AI_UNAVAILABLE: &str = "ai_unavailable";
/// `name_candidate`: the settings could not be read, or the name (or the failure) could not be written.
pub const NOT_SAVED: &str = "naming_not_saved";
/// `name_candidate`: the conversation had nothing said in the candidate's time. Counted as a failure.
pub const NOTHING_SAID: &str = "nothing_said";

/// The failures that are the candidate's own (asking again would end the same way): counted, and
/// given up after two. An AI that could not be asked or did not answer (not logged in, timed out,
/// offline) is not: the candidate is tried again on a later read.
fn counts_as_failure(e: &DataError) -> bool {
    e.code == NOTHING_SAID || e.code == track_core::candidates::UNREADABLE
}

/// What an AI generation reports while it runs.
#[derive(Debug, Clone, PartialEq)]
pub enum AiStreamEvent {
    Progress { kind: String, message: String },
    Result { text: String, provider: String },
    Error { message: String },
}

#[derive(Debug, Clone, PartialEq)]
pub struct DataError {
    pub code: String,
    pub message: String,
}

impl From<CoreError> for DataError {
    fn from(e: CoreError) -> Self {
        DataError { code: e.code().to_string(), message: e.to_string() }
    }
}

impl std::fmt::Display for DataError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

pub type DataResult<T> = Result<T, DataError>;

type Job = Box<dyn FnOnce(Result<&mut Db, &DataError>) + Send>;

/// A DB that could not be opened is tried again on a later call (「再試行」), but not for every call
/// of the same moment: each try may wait for a lock.
const REOPEN_AFTER: std::time::Duration = std::time::Duration::from_millis(500);

#[derive(Clone)]
pub struct DataClient {
    #[cfg(not(target_family = "wasm"))]
    tx: mpsc::Sender<Job>,
    /// The browser demo has no threads: its in-memory DB answers on the spot.
    #[cfg(target_family = "wasm")]
    db: Arc<Mutex<Result<Db, DataError>>>,
    pub data_dir: PathBuf,
    /// Backups may only be written and restored under this folder while the dev guard is on
    /// (`~/.track-gpui`; tests use their temp data dir).
    pub dev_root: PathBuf,
    /// Test hook: operations named here fail with `test_failure`.
    failing: Arc<Mutex<HashSet<&'static str>>>,
    /// One message per operation that changed rows (see `changes`).
    changed_tx: async_channel::Sender<()>,
    changed_rx: async_channel::Receiver<()>,
}

impl DataClient {
    /// Production: `TRACK_DATA_DIR` (default `~/.track`) behind the development guard.
    pub fn from_env() -> Self {
        Self::open_guarded(&data_dir_from_env())
    }

    /// Opens `data_dir` behind the development guard.
    pub fn open_guarded(data_dir: &Path) -> Self {
        let guard = dev_guard(data_dir).err().map(DataError::from);
        let root = track_core::guard::allowed_root();
        // Seed gpui-config.json only where the guard lets us write (never the real ~/.track
        // while in development).
        if guard.is_none() {
            let _ = track_core::config::migrate_in(data_dir, &root);
        }
        Self::start(data_dir.to_path_buf(), root, guard)
    }

    /// Opens `data_dir` without the development guard (tests use temp dirs).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn open_unguarded(data_dir: &Path) -> Self {
        let _ = track_core::config::migrate_in(data_dir, data_dir);
        Self::start(data_dir.to_path_buf(), data_dir.to_path_buf(), None)
    }

    /// The browser demo: made-up data in memory, gone when the page is closed.
    #[cfg(target_family = "wasm")]
    pub fn demo() -> Self {
        let db = Db::open_in_memory()
            .and_then(|mut db| crate::demo::fill(&mut db, chrono::Local::now().date_naive()).map(|_| db))
            .map_err(DataError::from);
        crate::web::mark("track:data");
        let (changed_tx, changed_rx) = async_channel::unbounded();
        DataClient { db: Arc::new(Mutex::new(db)), data_dir: PathBuf::new(), dev_root: PathBuf::new(), failing: Arc::default(), changed_tx, changed_rx }
    }

    #[cfg(target_family = "wasm")]
    fn start(_: PathBuf, _: PathBuf, _: Option<DataError>) -> Self {
        Self::demo()
    }

    /// Hands `job` to whatever holds the DB; false when nothing is left to run it.
    fn run(&self, job: Job) -> bool {
        #[cfg(not(target_family = "wasm"))]
        return self.tx.send(job).is_ok();
        #[cfg(target_family = "wasm")]
        {
            job(self.db.lock().unwrap().as_mut().map_err(|e| &*e));
            true
        }
    }

    #[cfg(not(target_family = "wasm"))]
    fn start(data_dir: PathBuf, dev_root: PathBuf, preset_error: Option<DataError>) -> Self {
        let (tx, rx) = mpsc::channel::<Job>();
        let dir = data_dir.clone();
        std::thread::Builder::new()
            .name("track-db".into())
            .spawn(move || {
                // The guard's refusal stands; a DB that could not be opened is tried again.
                let guarded = preset_error.is_some();
                let mut db: Result<Db, DataError> = match preset_error {
                    Some(e) => Err(e),
                    None => Db::open(&dir).map_err(DataError::from),
                };
                let mut tried = std::time::Instant::now();
                for job in rx {
                    if db.is_err() && !guarded && tried.elapsed() >= REOPEN_AFTER {
                        db = Db::open(&dir).map_err(DataError::from);
                        tried = std::time::Instant::now();
                    }
                    match &mut db {
                        Ok(db) => job(Ok(db)),
                        Err(e) => job(Err(e)),
                    }
                }
            })
            .expect("db thread");
        let (changed_tx, changed_rx) = async_channel::unbounded();
        DataClient { tx, data_dir, dev_root, failing: Arc::default(), changed_tx, changed_rx }
    }

    /// Receives a message after every operation that inserted, updated or deleted rows through
    /// this client (the header's dots sparkle on it). One listener: clones share the queue.
    pub fn changes(&self) -> async_channel::Receiver<()> {
        self.changed_rx.clone()
    }

    /// Runs `f` on the DB thread. A closed DB (open failure, guard) answers every call with that error.
    pub fn call<T: Send + 'static>(
        &self,
        op: &'static str,
        f: impl FnOnce(&mut Db) -> Result<T, CoreError> + Send + 'static,
    ) -> impl Future<Output = DataResult<T>> + Send + 'static {
        let (tx, rx) = async_channel::bounded(1);
        let fail = self.failing.lock().unwrap().contains(op);
        let changed = self.changed_tx.clone();
        let pending = crate::pending::Pending::begin();
        let job: Job = Box::new(move |db| {
            let result = if fail {
                Err(DataError { code: "test_failure".into(), message: format!("{op} failed (test)") })
            } else {
                match db {
                    // A bug in one operation must not take the DB thread (and every later call) down with it.
                    Ok(db) => {
                        let before = db.conn().total_changes();
                        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(db)))
                            .unwrap_or_else(|_| Err(CoreError::code_msg("internal_error", format!("{op} で内部エラーが発生しました。"))))
                            .map_err(DataError::from);
                        if result.is_ok() && db.conn().total_changes() != before {
                            let _ = changed.try_send(());
                        }
                        result
                    }
                    Err(e) => Err(e.clone()),
                }
            };
            // One answer into an empty channel of one: this never waits.
            let _ = tx.try_send(result);
            drop(pending);
        });
        let sent = self.run(job);
        async move {
            if !sent {
                return Err(DataError { code: "closed".into(), message: "DB スレッドが終了しています。".into() });
            }
            rx.recv().await.unwrap_or_else(|_| Err(DataError { code: "closed".into(), message: "DB スレッドが終了しています。".into() }))
        }
    }

    /// Tests: save settings synchronously, bypassing the DB thread.
    #[cfg(test)]
    pub fn save_config_blocking(&self, patch: track_core::config::ConfigPatch) {
        track_core::config::save_config_in(&self.data_dir, patch, &self.dev_root).unwrap();
    }

    /// Tests: the operations that fail from now on (none: `&[]`).
    #[cfg(test)]
    pub fn fail_ops(&self, ops: &[&'static str]) {
        *self.failing.lock().unwrap() = ops.iter().copied().collect();
    }

    pub fn entries(&self, from: chrono::DateTime<chrono::Utc>, to: chrono::DateTime<chrono::Utc>) -> impl Future<Output = DataResult<Vec<TimeEntry>>> + Send + 'static {
        self.call("entries", move |db| db.entries(from, to))
    }

    /// `None` = entries without a project (like `?projectId=none`).
    pub fn entry_titles(&self, project_id: Option<&str>) -> impl Future<Output = DataResult<Vec<String>>> + Send + 'static {
        let p = project_id.unwrap_or("none").to_string();
        self.call("entry_titles", move |db| db.entry_titles(Some(&p)))
    }

    pub fn leaves(&self, from: chrono::NaiveDate, to: chrono::NaiveDate) -> impl Future<Output = DataResult<Vec<track_core::model::Leave>>> + Send + 'static {
        self.call("leaves", move |db| db.leaves(from, to))
    }

    /// `None` is 「なし」 (on a holiday, 「休暇にしない」).
    pub fn set_leave(&self, date: chrono::NaiveDate, kind: Option<track_core::model::LeaveKind>) -> impl Future<Output = DataResult<()>> + Send + 'static {
        self.call("set_leave", move |db| db.set_leave(date, kind))
    }

    /// `None` is 「プロジェクトなし」.
    /// The day's 終日 with the picker's project, title, note and tags (over the work hours).
    pub fn set_direct(&self, date: chrono::NaiveDate, body: NewEntry) -> impl Future<Output = DataResult<TimeEntry>> + Send + 'static {
        self.call("set_direct", move |db| db.set_direct_with(date, body))
    }

    pub fn remove_direct(&self, date: chrono::NaiveDate) -> impl Future<Output = DataResult<()>> + Send + 'static {
        self.call("remove_direct", move |db| db.remove_direct(date))
    }

    pub fn create_entry(&self, body: NewEntry) -> impl Future<Output = DataResult<TimeEntry>> + Send + 'static {
        self.call("create_entry", move |db| db.create_entry(body))
    }

    pub fn update_entry(&self, id: &str, patch: EntryPatch) -> impl Future<Output = DataResult<TimeEntry>> + Send + 'static {
        let id = id.to_string();
        self.call("update_entry", move |db| db.update_entry(&id, patch))
    }

    /// 「元に戻す」 for a deleted entry (see `Db::recreate_entry`).
    pub fn recreate_entry(&self, removed: TimeEntry) -> impl Future<Output = DataResult<TimeEntry>> + Send + 'static {
        self.call("create_entry", move |db| db.recreate_entry(removed))
    }

    pub fn delete_entry(&self, id: &str) -> impl Future<Output = DataResult<()>> + Send + 'static {
        let id = id.to_string();
        self.call("delete_entry", move |db| db.delete_entry(&id))
    }

    /// Saves the groups that have closed and returns the candidates of `days`, earliest first.
    /// The logs were read elsewhere (`LogScanner`): nothing here touches a file.
    /// `folders` (every conversation's work folder, once per run) first teaches the folders their
    /// projects from earlier registrations.
    /// `cuts` are the midnights of the computer's clock: no candidate runs across one.
    pub fn sync_candidates(&self, days: Vec<(String, Vec<track_core::prepare::DailySession>)>, folders: Option<Vec<(String, String, String)>>, now: i64, cuts: Vec<i64>) -> impl Future<Output = DataResult<Vec<track_core::model::Candidate>>> + Send + 'static {
        self.call("sync_candidates", move |db| {
            if let Some(folders) = &folders {
                db.learn_folder_projects(folders)?;
            }
            let mut out = Vec::new();
            for (day, sessions) in &days {
                out.extend(track_core::candidates::sync_day_cut(db, sessions, day, now, crate::candidates::IDLE_MINUTES, &cuts)?);
            }
            out.sort_by_key(|c| c.start);
            Ok(out)
        })
    }

    /// `ids`: the candidate's slice and the ones merged into it.
    pub fn register_candidate(&self, ids: Vec<String>, body: NewEntry) -> impl Future<Output = DataResult<TimeEntry>> + Send + 'static {
        self.call("register_candidate", move |db| db.register_candidate(&ids, body))
    }

    /// `register_candidate`; with `teach` false the folder does not learn the project (see
    /// `Db::register_candidate_as`).
    pub fn register_candidate_as(&self, ids: Vec<String>, body: NewEntry, teach: bool) -> impl Future<Output = DataResult<TimeEntry>> + Send + 'static {
        self.call("register_candidate", move |db| db.register_candidate_as(&ids, body, teach))
    }

    /// Registers the named candidates with a known project in one go (see
    /// `Db::register_ready_candidates`): the entries made, and (title, reason) for each that failed.
    pub fn register_ready_candidates(&self, candidates: Vec<Candidate>) -> impl Future<Output = DataResult<track_core::repo::candidates::BulkRegistration>> + Send + 'static {
        self.call("register_ready_candidates", move |db| db.register_ready_candidates(&candidates))
    }

    /// Registers part of a conversation that is still going (see `Db::register_open_candidate`).
    pub fn register_open_candidate(&self, source: String, session_id: String, more: Vec<(String, String)>, folder: Option<String>, body: NewEntry) -> impl Future<Output = DataResult<TimeEntry>> + Send + 'static {
        self.call("register_open_candidate", move |db| db.register_open_candidate(&source, &session_id, &more, folder.as_deref(), body))
    }

    pub fn discard_candidate(&self, ids: Vec<String>) -> impl Future<Output = DataResult<()>> + Send + 'static {
        self.call("discard_candidate", move |db| db.discard_candidates(&ids))
    }

    pub fn projects(&self) -> impl Future<Output = DataResult<Vec<Project>>> + Send + 'static {
        self.call("projects", |db| db.projects(false))
    }

    pub fn clients(&self) -> impl Future<Output = DataResult<Vec<Client>>> + Send + 'static {
        self.call("clients", |db| db.clients())
    }

    pub fn tags(&self) -> impl Future<Output = DataResult<Vec<Tag>>> + Send + 'static {
        self.call("tags", |db| db.tags())
    }

    pub fn settings(&self) -> impl Future<Output = DataResult<Settings>> + Send + 'static {
        self.call("settings", |db| db.settings())
    }

    pub fn latest_operation_id(&self) -> impl Future<Output = DataResult<i64>> + Send + 'static {
        self.call("latest_operation_id", |db| db.latest_operation_id())
    }

    pub fn operations_after(&self, id: i64) -> impl Future<Output = DataResult<Vec<track_core::ops::Operation>>> + Send + 'static {
        self.call("operations_after", move |db| db.operations_after(id))
    }

    /// Which of `ids` can still be undone (not undone, not pruned).
    pub fn pending_operations(&self, ids: Vec<i64>) -> impl Future<Output = DataResult<Vec<i64>>> + Send + 'static {
        self.call("pending_operations", move |db| {
            let mut out = Vec::new();
            for id in ids {
                if db.operation(id)?.is_some_and(|o| o.undone_at.is_none()) {
                    out.push(id);
                }
            }
            Ok(out)
        })
    }

    /// Undoes `ids` in the given order (newest first), stopping at the first that fails.
    /// Returns the ids that are no longer pending (undone now or already) and that failure.
    pub fn undo_operations(&self, ids: Vec<i64>) -> impl Future<Output = DataResult<(Vec<i64>, Option<DataError>)>> + Send + 'static {
        self.call("undo_operations", move |db| {
            let mut done = Vec::new();
            for id in ids {
                match db.undo_operation(Some(id)) {
                    Ok(_) => done.push(id),
                    Err(e) if matches!(e.code(), "already_undone" | "not_found") => done.push(id),
                    Err(e) => return Ok((done, Some(DataError::from(e)))),
                }
            }
            Ok((done, None))
        })
    }

    pub fn projects_all(&self) -> impl Future<Output = DataResult<Vec<Project>>> + Send + 'static {
        self.call("projects_all", |db| db.projects(true))
    }

    pub fn create_client(&self, name: String) -> impl Future<Output = DataResult<String>> + Send + 'static {
        self.call("create_client", move |db| db.create_client(&name))
    }

    pub fn update_client(&self, id: String, patch: ClientPatch) -> impl Future<Output = DataResult<Client>> + Send + 'static {
        self.call("update_client", move |db| db.update_client(&id, patch))
    }

    pub fn create_project(&self, client_id: String, name: String, color: String, tag_ids: Vec<String>) -> impl Future<Output = DataResult<String>> + Send + 'static {
        self.call("create_project", move |db| db.create_project_with_tags(&client_id, &name, &color, &tag_ids))
    }

    pub fn update_project(&self, id: String, patch: ProjectPatch) -> impl Future<Output = DataResult<Project>> + Send + 'static {
        self.call("update_project", move |db| db.update_project(&id, patch))
    }

    pub fn recent_projects(&self, limit: usize) -> impl Future<Output = DataResult<Vec<String>>> + Send + 'static {
        self.call("recent_projects", move |db| db.recent_projects(limit))
    }

    pub fn projects_with_entries(&self) -> impl Future<Output = DataResult<Vec<String>>> + Send + 'static {
        self.call("projects_with_entries", |db| db.projects_with_entries())
    }

    /// Refused (`project_has_entries`) while any entry uses the project.
    pub fn delete_project(&self, id: String) -> impl Future<Output = DataResult<()>> + Send + 'static {
        self.call("delete_project", move |db| db.delete_project(&id))
    }

    /// Deletes the client and its projects; refused (`client_has_entries`) while any of those
    /// projects has entries.
    pub fn delete_client(&self, id: String) -> impl Future<Output = DataResult<()>> + Send + 'static {
        self.call("delete_client", move |db| db.delete_client(&id))
    }

    pub fn tag_usage(&self) -> impl Future<Output = DataResult<Vec<track_core::model::TagUsage>>> + Send + 'static {
        self.call("tag_usage", |db| db.tag_usage())
    }

    pub fn create_tag(&self, name: String, color: String) -> impl Future<Output = DataResult<String>> + Send + 'static {
        self.call("create_tag", move |db| db.create_tag(&name, &color))
    }

    pub fn update_tag(&self, id: String, patch: TagPatch) -> impl Future<Output = DataResult<Tag>> + Send + 'static {
        self.call("update_tag", move |db| db.update_tag(&id, patch))
    }

    pub fn delete_tag(&self, id: String) -> impl Future<Output = DataResult<()>> + Send + 'static {
        self.call("delete_tag", move |db| db.delete_tag(&id))
    }

    pub fn update_settings(&self, patch: SettingsPatch) -> impl Future<Output = DataResult<Settings>> + Send + 'static {
        self.call("update_settings", move |db| db.update_settings(patch))
    }

    /// Saves `gpui-config.json` (off the UI thread; the DB is not involved).
    pub fn save_config(&self, patch: track_core::config::ConfigPatch) -> impl Future<Output = DataResult<track_core::config::Config>> + Send + 'static {
        let (dir, root) = (self.data_dir.clone(), self.dev_root.clone());
        self.call("save_config", move |_| track_core::config::save_config_in(&dir, patch, &root))
    }

    /// Snapshots in the configured backup folder, newest first.
    pub fn snapshots(&self) -> Vec<track_core::backup::SnapshotInfo> {
        track_core::backup::list_snapshots(&self.full_config().export_dir)
    }

    pub fn backup_now(&self) -> impl Future<Output = DataResult<track_core::backup::SnapshotInfo>> + Send + 'static {
        let (dir, root) = (self.full_config().export_dir, self.dev_root.clone());
        self.call("backup_now", move |db| db.snapshot(&dir, false, &root))
    }

    pub fn maybe_auto_backup(&self) -> impl Future<Output = DataResult<Option<track_core::backup::SnapshotInfo>>> + Send + 'static {
        let (cfg, root) = (self.full_config(), self.dev_root.clone());
        self.call("maybe_auto_backup", move |db| db.maybe_auto_backup(&cfg, &root))
    }

    /// Replaces the DB with `path` on the DB thread (the current DB is saved first).
    pub fn restore(&self, path: PathBuf) -> impl Future<Output = DataResult<track_core::backup::RestoreResult>> + Send + 'static {
        let (dir, root) = (self.full_config().export_dir, self.dev_root.clone());
        self.call("restore", move |db| db.restore(&path, &dir, &root))
    }

    pub fn full_config(&self) -> track_core::config::Config {
        track_core::config::load_config(&self.data_dir)
    }

    pub fn config(&self) -> AppConfig {
        track_core::config::load_config(&self.data_dir).app_config()
    }

    /// Each day's time and what it went to, over `weeks` weeks around the query's period (`track_core::reports::heatmap_range`).
    pub fn heatmap(&self, q: &ReportQuery, weeks: i64) -> impl Future<Output = DataResult<Vec<track_core::reports::HeatDay>>> + Send + 'static {
        let q = q.clone();
        self.call("heatmap", move |db| db.heatmap(&q, weeks))
    }

    pub fn report(&self, q: &ReportQuery) -> impl Future<Output = DataResult<ReportResponse>> + Send + 'static {
        let q = q.clone();
        self.call("report", move |db| db.report(&q))
    }

    pub fn weekly_copy(&self, q: &ReportQuery) -> impl Future<Output = DataResult<String>> + Send + 'static {
        let q = q.clone();
        self.call("weekly_copy", move |db| db.weekly_copy(&q))
    }

    /// The 休暇 row's days (empty when the row is not shown).
    pub fn report_leave(&self, q: &ReportQuery) -> impl Future<Output = DataResult<Vec<track_core::model::LeaveDay>>> + Send + 'static {
        let q = q.clone();
        self.call("report_leave", move |db| db.report_leave(&q))
    }

    pub fn report_entries(&self, q: &ReportQuery) -> impl Future<Output = DataResult<ReportEntriesResponse>> + Send + 'static {
        let q = q.clone();
        self.call("report_entries", move |db| db.report_entries(&q))
    }

    pub fn data_version(&self) -> impl Future<Output = DataResult<i64>> + Send + 'static {
        self.call("data_version", |db| db.data_version())
    }

    /// The conversation windows the given slices draw on (what `name_candidate` reads the logs for).
    pub fn naming_inputs(&self, slice_ids: Vec<String>) -> impl Future<Output = DataResult<Vec<NamingWindow>>> + Send + 'static {
        self.call("naming_inputs", move |db| db.candidate_windows(&slice_ids))
    }

    /// Asks the naming AI (`naming_config`) for the candidate's title and memo, on an AI thread
    /// that reads the excerpt from `files`. The projects to pick from are offered only when the
    /// candidate's folder has none. With `save`, the name, or one more failure, is stored under
    /// the candidate's key; only a failure of the candidate's own is counted (`counts_as_failure`).
    pub fn name_candidate(&self, c: Candidate, files: Vec<(NamingWindow, Vec<PathBuf>)>, save: bool) -> impl Future<Output = DataResult<Name>> + Send + 'static {
        let config = track_core::config::naming_config(&self.config());
        // The file is what the settings saved last (the app's state follows it a moment later):
        // once it says naming is off, nothing is read or sent (and nothing counted).
        let switched_off = !(config.candidates_enabled && config.candidate_naming);
        let want_projects = c.project_id.is_none();
        let inputs = (!switched_off).then(|| {
            self.call("naming_settings", move |db| {
                let settings = db.settings()?;
                let projects = if want_projects { Some(db.projects(false)?.into_iter().map(|p| (p.id, format!("{} / {}", p.client.name, p.name))).collect::<Vec<_>>()) } else { None };
                Ok((settings, projects))
            })
        });
        let this = self.clone();
        // The whole request counts as one piece of work in flight (the AI thread included).
        let pending = crate::pending::Pending::begin();
        async move {
            let _pending = pending;
            let Some(inputs) = inputs else {
                return Err(DataError { code: AI_UNAVAILABLE.into(), message: "候補の名前付けは切られています。".into() });
            };
            // Nothing read means nothing saved either: the caller stops rather than asking again.
            let (settings, projects) = inputs.await.map_err(|e| DataError { code: NOT_SAVED.into(), message: e.message })?;
            let (tx, rx) = async_channel::bounded(1);
            let spawned = std::thread::Builder::new().name("track-ai".into()).spawn(move || {
                let _ = tx.try_send(run_naming(&config, &settings, projects.as_deref(), &files));
            });
            let result = match spawned {
                Ok(_) => rx.recv().await.unwrap_or_else(|_| Err(DataError { code: "generation_failed".into(), message: "AI のスレッドが終了しました。".into() })),
                Err(e) => Err(DataError { code: "generation_failed".into(), message: e.to_string() }),
            };
            let key = track_core::repo::candidates::name_key(&c);
            let Some(key) = key.filter(|_| save && result.as_ref().map_or_else(counts_as_failure, |_| true)) else { return result };
            let outcome = result.clone();
            let saved = this
                .call("save_candidate_name", move |db| match &outcome {
                    Ok(name) => db.save_candidate_name(&key, name),
                    Err(_) => db.note_naming_failure(&key),
                })
                .await;
            match saved {
                Ok(()) => result,
                Err(e) => Err(DataError { code: NOT_SAVED.into(), message: e.message }),
            }
        }
    }

    /// Runs the configured AI provider on its own thread, streaming progress then one result or error.
    pub fn generate_stream(&self, mode: AiMode, input: String) -> async_channel::Receiver<AiStreamEvent> {
        let (tx, rx) = async_channel::unbounded();
        #[cfg(target_family = "wasm")]
        {
            let _ = (mode, input);
            let _ = tx.try_send(AiStreamEvent::Error { message: "デモ版では AI の生成は使えません。".into() });
        }
        #[cfg(not(target_family = "wasm"))]
        self.spawn_generation(mode, input, tx);
        rx
    }

    #[cfg(not(target_family = "wasm"))]
    fn spawn_generation(&self, mode: AiMode, input: String, tx: async_channel::Sender<AiStreamEvent>) {
        let config = self.config();
        let pending = crate::pending::Pending::begin();
        std::thread::Builder::new()
            .name("track-ai".into())
            .spawn(move || {
                let provider = provider_from_config(&config);
                let result = provider.generate(mode, &input, &mut |p| {
                    let _ = tx.send_blocking(AiStreamEvent::Progress { kind: p.kind.to_string(), message: p.message });
                });
                let _ = tx.send_blocking(match result {
                    Ok(text) => AiStreamEvent::Result { text, provider: provider.id().to_string() },
                    Err(e) => AiStreamEvent::Error { message: e.to_string() },
                });
                drop(pending);
            })
            .expect("ai thread");
    }
}

/// One naming request on the AI thread: refuses an AI that cannot run, and an excerpt with
/// nothing said in it (a failure: the AI is not asked about nothing).
fn run_naming(config: &AppConfig, settings: &Settings, projects: Option<&[(String, String)]>, files: &[(NamingWindow, Vec<PathBuf>)]) -> DataResult<Name> {
    let provider = provider_from_config(config);
    let status = provider.status();
    if !status.available {
        return Err(DataError { code: AI_UNAVAILABLE.into(), message: status.detail });
    }
    let messages = track_core::candidates::excerpt(files, EXCERPT_MESSAGES, EXCERPT_CHARS);
    if messages.is_empty() {
        return Err(DataError { code: NOTHING_SAID.into(), message: "会話の発言が見つかりませんでした。".into() });
    }
    let req = NamingRequest { messages: &messages, title_guide: &settings.candidate_title_guide, memo_guide: &settings.candidate_memo_guide, projects };
    track_core::candidates::name_candidate(provider.as_ref(), &req).map_err(DataError::from)
}

#[cfg(test)]
mod change_tests {
    use super::*;

    fn client() -> DataClient {
        let dir = tempfile::tempdir().unwrap().keep();
        DataClient::open_unguarded(&dir)
    }

    #[test]
    fn a_write_signals_a_change_and_a_read_does_not() {
        let api = client();
        let rx = api.changes();
        gpui::block_on(api.projects()).unwrap();
        assert!(rx.try_recv().is_err(), "reading changes nothing");
        gpui::block_on(api.create_tag("定例".into(), "#22c55e".into())).unwrap();
        assert!(rx.try_recv().is_ok(), "writing signals");
    }
}
