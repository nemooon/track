//! Names the candidates in the background, one AI request at a time: after each read of the logs
//! the newest unnamed candidate of the last few days gets a title and a memo, then the logs are
//! read again (which names the next). A failure is counted (twice and it is given up) and ends the
//! chain until the next read, which tries once more; an AI that cannot run does nothing. Nothing
//! is announced either way.
use crate::app::AppState;
use crate::data::{AI_UNAVAILABLE, NOT_SAVED};
use chrono::{Duration, Local, NaiveDate};
use gpui::{AppContext, Context, WeakEntity};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use track_core::candidates::{LogScanner, Name};
use track_core::model::Candidate;
use track_core::prepare::Source;
use track_core::repo::candidates::{NamingWindow, name_key};

/// A candidate is given up after this many failed requests (`next_to_name` skips it).
pub const MAX_FAILURES: u32 = 2;

/// The newest saved candidate without a name that started today or in the three days before and
/// has not failed twice.
pub fn next_to_name(candidates: &[Candidate], today: NaiveDate) -> Option<&Candidate> {
    let from = today - Duration::days(3);
    candidates
        .iter()
        .filter(|c| c.id.is_some() && c.name.is_none() && c.naming_failures < MAX_FAILURES)
        .filter(|c| (from..=today).contains(&c.start.with_timezone(&Local).date_naive()))
        .max_by_key(|c| c.start)
}

fn source_of(s: &str) -> Option<Source> {
    match s {
        "codex" => Some(Source::Codex),
        "claude" => Some(Source::Claude),
        _ => None,
    }
}

/// The log files of each window, as the latest read of the logs found them.
fn files_of(scanner: &Mutex<LogScanner>, windows: Vec<NamingWindow>) -> Vec<(NamingWindow, Vec<PathBuf>)> {
    let scanner = scanner.lock().unwrap_or_else(|e| e.into_inner());
    windows
        .into_iter()
        .map(|w| {
            let files = source_of(&w.source).map(|s| scanner.files_of(s, &w.session_id)).unwrap_or_default();
            (w, files)
        })
        .collect()
}

/// How one request ended, for what comes after it.
pub(crate) enum Outcome {
    /// A name was saved: reading again shows it (and names the next).
    Saved,
    /// A failure was counted: reading again shows it, but nothing more is named until the read
    /// after that (the design's 「次に読んだときにもう一度だけ試す」).
    Failed,
    /// The AI cannot run, or nothing could be written: stop here until the next read.
    Stop,
}

impl AppState {
    /// `id` is one of the projects offered (not archived): a guess of the AI for it is shown and
    /// registered in bulk.
    pub(crate) fn has_project(&self, id: &str) -> bool {
        self.data.as_ref().is_some_and(|d| d.projects.iter().any(|p| p.id == id))
    }

    /// The name saved for `c` since the candidates were last read (they do not show it yet).
    pub(crate) fn recent_name(&self, c: &Candidate) -> Option<&Name> {
        self.recent_names.get(&name_key(c)?)
    }

    /// Naming is on (and so are the candidates).
    pub(crate) fn naming_on(&self) -> bool {
        self.data.as_ref().is_some_and(|d| d.config.candidates_enabled && d.config.candidate_naming)
    }

    /// Names the next candidate (`next_to_name`) unless naming is off or a request is running;
    /// when it is done, reads the logs again, which calls this again.
    pub fn name_next(&mut self, cx: &mut Context<Self>) {
        if !self.naming_on() || self.naming {
            return;
        }
        let Some(next) = next_to_name(&self.candidates, Local::now().date_naive()).cloned() else { return };
        self.naming = true;
        cx.notify();
        let (api, scanner) = (self.api.clone(), self.scanner.clone());
        cx.spawn(async move |this, cx| {
            let outcome = name_one(&api, &scanner, &this, next, cx).await;
            let _ = this.update(cx, |this, cx| this.naming_done(outcome, cx));
        })
        .detach();
    }

    /// Names that day's saved candidates that have no name yet, one after another, whatever
    /// their failures (for days outside the last few). Waits for a running request first.
    pub fn name_day(&mut self, day: NaiveDate, cx: &mut Context<Self>) {
        if !self.naming_on() {
            return;
        }
        if self.naming {
            self.naming_day_queued = Some(day);
            return;
        }
        // (One named a moment ago, not read back yet, is not asked for again.)
        let todo: Vec<Candidate> =
            self.candidates.iter().filter(|c| c.id.is_some() && c.name.is_none() && self.recent_name(c).is_none() && c.start.with_timezone(&Local).date_naive() == day).cloned().collect();
        if todo.is_empty() {
            return;
        }
        self.naming = true;
        cx.notify();
        let (api, scanner) = (self.api.clone(), self.scanner.clone());
        cx.spawn(async move |this, cx| {
            let (mut outcome, mut failed) = (Outcome::Stop, false);
            for c in todo {
                // Switched off meanwhile: nothing more is sent (what was saved is still shown).
                if !this.read_with(cx, |this, _| this.naming_on()).unwrap_or(false) {
                    break;
                }
                // A failure does not stop the day (each candidate is asked once).
                outcome = name_one(&api, &scanner, &this, c, cx).await;
                match outcome {
                    Outcome::Stop => break,
                    Outcome::Failed => failed = true,
                    Outcome::Saved => {}
                }
            }
            if failed && matches!(outcome, Outcome::Saved) {
                outcome = Outcome::Failed;
            }
            let _ = this.update(cx, |this, cx| this.naming_done(outcome, cx));
        })
        .detach();
    }

    /// Whether a name can be asked for by hand now: naming is on and its AI can run (checked
    /// off the UI thread: finding the AI's program reads the disk).
    pub fn naming_ai_ready(&self, cx: &gpui::App) -> gpui::Task<bool> {
        if !self.naming_on() {
            return gpui::Task::ready(false);
        }
        let api = self.api.clone();
        cx.background_spawn(async move { track_core::ai::provider_from_config(&track_core::config::naming_config(&api.config())).status().available })
    }

    /// Names `c` now, for its dialog: a saved candidate's name is stored (and shown, once the
    /// logs are read again); one still running is named from its own time and nothing is kept.
    /// Counts as the one running request, so none other starts meanwhile. `None` while one runs.
    pub fn name_by_hand(&mut self, c: Candidate, cx: &mut Context<Self>) -> Option<gpui::Task<crate::data::DataResult<track_core::candidates::Name>>> {
        if self.naming {
            return None;
        }
        self.naming = true;
        cx.notify();
        let (api, scanner) = (self.api.clone(), self.scanner.clone());
        Some(cx.spawn(async move |this, cx| {
            let saved = c.id.is_some();
            let windows = if saved {
                let ids: Vec<String> = c.id.iter().chain(&c.more_ids).cloned().collect();
                api.naming_inputs(ids).await
            } else {
                // Still running: no windows are saved yet; its time as it stands now is the window,
                // in every conversation it is shown with (neighbours from the same folder).
                let sessions = std::iter::once((c.source.clone(), c.session_id.clone())).chain(c.more_sessions.iter().cloned());
                Ok(sessions.map(|(source, session_id)| NamingWindow { source, session_id, start: c.start, end: c.end }).collect())
            };
            let result = match windows {
                Ok(windows) => {
                    let scanner = scanner.clone();
                    let files = cx.background_spawn(async move { files_of(&scanner, windows) }).await;
                    let key = name_key(&c);
                    let result = api.name_candidate(c, files, saved).await;
                    if let (Some(key), Ok(name)) = (key, &result) {
                        let _ = this.update(cx, |this, _| this.recent_names.insert(key, name.clone()));
                    }
                    result
                }
                Err(e) => Err(e),
            };
            // A saved candidate's name (or counted failure) is read back with the candidates.
            let outcome = match &result {
                Err(e) if e.code == AI_UNAVAILABLE || e.code == NOT_SAVED => Outcome::Stop,
                _ if !saved => Outcome::Stop,
                Ok(_) => Outcome::Saved,
                Err(_) => Outcome::Failed,
            };
            let _ = this.update(cx, |this, cx| this.naming_done(outcome, cx));
            result
        }))
    }

    /// Takes the one running request for 「まとめて登録」: `None` when it is taken now, else a
    /// receiver that gets a message once the running request has ended and handed it over
    /// (before a queued day). Release it with `naming_done`.
    pub(crate) fn claim_naming(&mut self, cx: &mut Context<Self>) -> Option<async_channel::Receiver<()>> {
        if !self.naming {
            self.naming = true;
            cx.notify();
            return None;
        }
        let (tx, rx) = async_channel::bounded(1);
        self.naming_waiter = Some(tx);
        Some(rx)
    }

    pub(crate) fn naming_done(&mut self, outcome: Outcome, cx: &mut Context<Self>) {
        self.naming = false;
        cx.notify();
        // Held through a queued day as well: whatever reads next shows the failure, names nothing.
        if matches!(outcome, Outcome::Failed) {
            self.naming_held = true;
        }
        // 「まとめて登録」 is waiting: it takes the request over (still one at a time).
        if let Some(waiter) = self.naming_waiter.take()
            && waiter.try_send(()).is_ok()
        {
            self.naming = true;
            if matches!(outcome, Outcome::Saved | Outcome::Failed) {
                self.refresh_candidates(cx);
            }
            return;
        }
        if let Some(day) = self.naming_day_queued.take() {
            self.name_day(day, cx);
            if self.naming {
                return;
            }
        }
        if matches!(outcome, Outcome::Saved | Outcome::Failed) {
            self.refresh_candidates(cx);
        }
    }
}

/// One request: the candidate's windows, their files, then the AI; the result is saved.
async fn name_one(api: &crate::data::DataClient, scanner: &Arc<Mutex<LogScanner>>, state: &WeakEntity<AppState>, c: Candidate, cx: &mut gpui::AsyncApp) -> Outcome {
    name_saved(api, scanner, state, c, cx).await.0
}

/// `name_one`, with the name the AI gave (when it did). The name is also noted in `state`
/// (`recent_names`) until the candidates are read again.
pub(crate) async fn name_saved(api: &crate::data::DataClient, scanner: &Arc<Mutex<LogScanner>>, state: &WeakEntity<AppState>, c: Candidate, cx: &mut gpui::AsyncApp) -> (Outcome, Option<Name>) {
    let key = name_key(&c);
    let ids: Vec<String> = c.id.iter().chain(&c.more_ids).cloned().collect();
    let Ok(windows) = api.naming_inputs(ids).await else { return (Outcome::Stop, None) };
    let scanner = scanner.clone();
    let files = cx.background_spawn(async move { files_of(&scanner, windows) }).await;
    match api.name_candidate(c, files, true).await {
        Ok(name) => {
            if let Some(key) = key {
                let _ = state.update(cx, |s, _| s.recent_names.insert(key, name.clone()));
            }
            (Outcome::Saved, Some(name))
        }
        Err(e) if e.code == AI_UNAVAILABLE || e.code == NOT_SAVED => (Outcome::Stop, None),
        Err(_) => (Outcome::Failed, None),
    }
}
