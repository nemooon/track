//! Names the candidates in the background, one AI request at a time: after each read of the logs
//! the newest unnamed candidate of the last few days gets a title and a memo, then the logs are
//! read again (which names the next). A failure is only counted (twice and it is given up); an AI
//! that cannot run does nothing. Nothing is announced either way.
use crate::app::AppState;
use crate::data::{AI_UNAVAILABLE, NOT_SAVED};
use chrono::{Duration, Local, NaiveDate};
use gpui::{AppContext, Context};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use track_core::candidates::LogScanner;
use track_core::model::Candidate;
use track_core::prepare::Source;
use track_core::repo::candidates::NamingWindow;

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
enum Outcome {
    /// Saved (a name or a counted failure): reading again shows it.
    Saved,
    /// The AI cannot run, or nothing could be written: stop here until the next read.
    Stop,
}

impl AppState {
    /// Naming is on (and so are the candidates).
    fn naming_on(&self) -> bool {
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
        let (api, scanner) = (self.api.clone(), self.scanner.clone());
        cx.spawn(async move |this, cx| {
            let outcome = name_one(&api, &scanner, next, cx).await;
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
        let todo: Vec<Candidate> = self.candidates.iter().filter(|c| c.id.is_some() && c.name.is_none() && c.start.with_timezone(&Local).date_naive() == day).cloned().collect();
        if todo.is_empty() {
            return;
        }
        self.naming = true;
        let (api, scanner) = (self.api.clone(), self.scanner.clone());
        cx.spawn(async move |this, cx| {
            let mut outcome = Outcome::Stop;
            for c in todo {
                // Switched off meanwhile: nothing more is sent (what was saved is still shown).
                if !this.read_with(cx, |this, _| this.naming_on()).unwrap_or(false) {
                    break;
                }
                outcome = name_one(&api, &scanner, c, cx).await;
                if matches!(outcome, Outcome::Stop) {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| this.naming_done(outcome, cx));
        })
        .detach();
    }

    fn naming_done(&mut self, outcome: Outcome, cx: &mut Context<Self>) {
        self.naming = false;
        if let Some(day) = self.naming_day_queued.take() {
            self.name_day(day, cx);
            if self.naming {
                return;
            }
        }
        if matches!(outcome, Outcome::Saved) {
            self.refresh_candidates(cx);
        }
    }
}

/// One request: the candidate's windows, their files, then the AI; the result is saved.
async fn name_one(api: &crate::data::DataClient, scanner: &Arc<Mutex<LogScanner>>, c: Candidate, cx: &mut gpui::AsyncApp) -> Outcome {
    let ids: Vec<String> = c.id.iter().chain(&c.more_ids).cloned().collect();
    let Ok(windows) = api.naming_inputs(ids).await else { return Outcome::Stop };
    let scanner = scanner.clone();
    let files = cx.background_spawn(async move { files_of(&scanner, windows) }).await;
    match api.name_candidate(c, files, true).await {
        Ok(_) => Outcome::Saved,
        Err(e) if e.code == AI_UNAVAILABLE || e.code == NOT_SAVED => Outcome::Stop,
        Err(_) => Outcome::Saved,
    }
}
