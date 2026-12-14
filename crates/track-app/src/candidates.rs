//! Keeps `AppState::candidates` current: reads the AI conversation logs off the UI and DB
//! threads, then lets the DB thread save what has closed and answer what to show.
use crate::app::{AppState, StateEvent, TrackApp};
use chrono::{Duration, NaiveDate};
use gpui::{AppContext, Context, Entity, Task};

/// How often the logs are read while the app is open.
pub const SCAN_EVERY: std::time::Duration = std::time::Duration::from_secs(5 * 60);
/// A conversation quiet for this long is over (the same as `track-cli prepare`).
pub const IDLE_MINUTES: i64 = 30;

/// The days to read: the ones the calendar shows (`range`, end exclusive), and today with the
/// three days before it (so Friday's are picked up on Monday whatever is shown).
pub fn scan_days(range: Option<(NaiveDate, NaiveDate)>, today: NaiveDate) -> Vec<NaiveDate> {
    let mut days: Vec<NaiveDate> = (0..4).map(|back| today - Duration::days(back)).collect();
    if let Some((from, to)) = range {
        days.extend(from.iter_days().take_while(|d| *d < to));
    }
    days.sort();
    days.dedup();
    days
}

/// Reads again every `SCAN_EVERY`, starting now.
pub fn watch(state: Entity<AppState>, cx: &mut Context<TrackApp>) -> Task<()> {
    cx.spawn(async move |_, cx| loop {
        cx.update(|cx| state.update(cx, |s, cx| s.refresh_candidates(cx)));
        cx.background_executor().timer(SCAN_EVERY).await;
    })
}

impl AppState {
    /// The calendar shows other days now.
    pub fn set_candidate_range(&mut self, range: Option<(NaiveDate, NaiveDate)>, cx: &mut Context<Self>) {
        if self.candidate_range != range {
            self.candidate_range = range;
            self.refresh_candidates(cx);
        }
    }

    fn set_candidates(&mut self, next: Vec<track_core::model::Candidate>, cx: &mut Context<Self>) {
        // A name saved meanwhile is kept only while this read still shows its candidate without it.
        self.recent_names.retain(|key, _| next.iter().any(|c| c.name.is_none() && track_core::repo::candidates::name_key(c).as_deref() == Some(key.as_str())));
        if self.candidates != next {
            self.candidates = next;
            cx.emit(StateEvent::CandidatesChanged);
            cx.notify();
        }
    }

    /// Reads the logs for the shown days and the last few, and replaces `candidates`. With the
    /// setting off (or no log folders to read) there are none. A call while one is running makes
    /// it run once more when it ends.
    pub fn refresh_candidates(&mut self, cx: &mut Context<Self>) {
        let enabled = self.data.as_ref().is_some_and(|d| d.config.candidates_enabled);
        let Some(env) = self.scan_env.clone().filter(|_| enabled) else {
            self.naming_held = false;
            self.set_candidates(Vec::new(), cx);
            return;
        };
        if self.scanning {
            self.scan_again = true;
            return;
        }
        self.scanning = true;
        let now = chrono::Utc::now().timestamp_millis();
        let env = track_core::prepare::PrepareEnv { now, ..env };
        // The calendar's days are the computer's; the logs are read by JST days.
        let local_days = scan_days(self.candidate_range, chrono::Local::now().date_naive());
        let midnights = |d: &NaiveDate| (track_core::dates::local_midnight(*d), track_core::dates::local_midnight(d.succ_opt().unwrap_or(*d)));
        let mut days: Vec<String> = local_days.iter().flat_map(|d| { let (from, to) = midnights(d); track_core::prepare::days_overlapping(from, to) }).collect();
        days.sort();
        days.dedup();
        // A candidate is shown and registered within one of the computer's days.
        let mut cuts: Vec<i64> = local_days.iter().flat_map(|d| { let (from, to) = midnights(d); [from.timestamp_millis(), to.timestamp_millis()] }).collect();
        cuts.sort();
        cuts.dedup();
        let scanner = self.scanner.clone();
        let api = self.api.clone();
        cx.spawn(async move |this, cx| {
            let scanned = cx
                .background_spawn(async move {
                    let mut scanner = scanner.lock().unwrap_or_else(|e| e.into_inner());
                    // Once per run: where every conversation worked, to learn the folders' projects.
                    let folders = scanner.session_folders(&env);
                    let mut found = scanner.scan(&env, &days, IDLE_MINUTES);
                    (days.into_iter().map(|d| (found.remove(&d).unwrap_or_default(), d)).map(|(sessions, d)| (d, sessions)).collect::<Vec<_>>(), folders)
                })
                .await;
            let (scanned, folders) = scanned;
            let result = api.sync_candidates(scanned, folders, now, cuts).await;
            let _ = this.update(cx, |this, cx| {
                this.scanning = false;
                // A closed DB (the development guard) or a failed read shows no candidates rather than stale ones.
                let still_on = this.data.as_ref().is_some_and(|d| d.config.candidates_enabled);
                this.set_candidates(result.ok().filter(|_| still_on).unwrap_or_default(), cx);
                if std::mem::take(&mut this.scan_again) {
                    this.refresh_candidates(cx);
                } else if !std::mem::take(&mut this.naming_held) {
                    // The next name; when it is done the logs are read again (and this comes back).
                    // After a failure the chain rests until the next read.
                    this.name_next(cx);
                }
            });
        })
        .detach();
    }
}
