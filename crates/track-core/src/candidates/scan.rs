//! Reads the conversation logs for the candidates, off the DB thread.
use crate::prepare::{DailySession, FileFacts, PrepareEnv, Source, daily_windows, day_bounds, file_facts, session_folder, walk};
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::SystemTime;

struct Cached {
    len: u64,
    modified: SystemTime,
    source: Source,
    /// `None`: not a conversation log (or unreadable); remembered so it is not read again.
    facts: Option<FileFacts>,
}

/// Reads conversation logs off the DB thread. Keeps what it read per file and re-reads a file
/// only when its size or modified time changed.
#[derive(Default)]
pub struct LogScanner {
    files: HashMap<PathBuf, Cached>,
    folders_listed: bool,
}

impl LogScanner {
    /// The log files read so far for a conversation, in path order.
    pub fn files_of(&self, source: Source, session_id: &str) -> Vec<PathBuf> {
        let mut out: Vec<PathBuf> = self.files.iter().filter(|(_, c)| c.source == source && c.facts.as_ref().is_some_and(|f| f.id == session_id)).map(|(p, _)| p.clone()).collect();
        out.sort();
        out
    }

    /// (source, conversation id, work folder) of every log there is, whatever its age: what the
    /// folders' projects are learnt from (`Db::learn_folder_projects`). Answered the first time
    /// only (`None` after that): the past does not change while the app runs.
    pub fn session_folders(&mut self, env: &PrepareEnv) -> Option<Vec<(String, String, String)>> {
        if std::mem::replace(&mut self.folders_listed, true) {
            return None;
        }
        let mut out = Vec::new();
        for (source, root) in Self::roots(env) {
            for file in walk(&root) {
                if file.components().any(|c| c.as_os_str() == "subagents") {
                    continue;
                }
                if let Some((id, folder)) = session_folder(source, &file) {
                    out.push((source.as_str().to_string(), id, folder));
                }
            }
        }
        Some(out)
    }

    fn roots(env: &PrepareEnv) -> Vec<(Source, PathBuf)> {
        let mut roots = vec![(Source::Codex, env.codex_root.clone()), (Source::Claude, env.claude_root.clone())];
        if let Some(archived) = &env.codex_archived_root {
            roots.push((Source::Codex, archived.clone()));
        }
        roots
    }

    /// One walk of the log folders for all `days` (YYYY-MM-DD, JST). Files last modified before the
    /// earliest day are not opened. Automated sessions and subagents are left out.
    pub fn scan(&mut self, env: &PrepareEnv, days: &[String], idle_minutes: i64) -> HashMap<String, Vec<DailySession>> {
        let bounds: Vec<(&String, crate::prepare::Interval)> = days.iter().filter_map(|d| Some((d, day_bounds(d).ok()?))).collect();
        let Some(earliest) = bounds.iter().map(|(_, b)| b.start).min() else { return HashMap::new() };
        let mut seen: Vec<PathBuf> = Vec::new();
        for (source, root) in Self::roots(env) {
            for file in walk(&root) {
                if file.components().any(|c| c.as_os_str() == "subagents") {
                    continue;
                }
                let Ok(meta) = std::fs::metadata(&file) else { continue };
                let Ok(modified) = meta.modified() else { continue };
                let modified_ms = modified.duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0);
                if modified_ms < earliest {
                    continue;
                }
                let fresh = self.files.get(&file).is_some_and(|c| c.len == meta.len() && c.modified == modified);
                if !fresh {
                    let facts = file_facts(source, &file).ok().flatten();
                    self.files.insert(file.clone(), Cached { len: meta.len(), modified, source, facts });
                }
                seen.push(file);
            }
        }
        self.files.retain(|path, _| seen.contains(path));
        // In path order, so two scans of the same folders answer the same way.
        seen.sort();
        bounds
            .into_iter()
            .map(|(day, b)| {
                let mut order: Vec<(Source, String)> = Vec::new();
                let mut sessions: HashMap<(Source, String), DailySession> = HashMap::new();
                for path in &seen {
                    let cached = &self.files[path];
                    let Some(facts) = cached.facts.as_ref().filter(|f| !f.unattended) else { continue };
                    let today = |t: &&i64| **t >= b.start && **t < b.end && **t <= env.now;
                    let times: Vec<i64> = facts.times.iter().filter(today).copied().collect();
                    if times.is_empty() {
                        continue;
                    }
                    let key = (cached.source, facts.id.clone());
                    let s = sessions.entry(key.clone()).or_insert_with(|| {
                        order.push(key);
                        DailySession { id: facts.id.clone(), file: path.clone(), source: cached.source, cwd: None, messages: vec![], windows: vec![], times: vec![], user_times: vec![], title: None }
                    });
                    s.times.extend(times);
                    s.user_times.extend(facts.user_times.iter().filter(today));
                    s.cwd = s.cwd.take().or_else(|| facts.cwd.clone());
                    s.title = facts.title.clone().or(s.title.take());
                }
                let mut out: Vec<DailySession> = order
                    .into_iter()
                    .filter_map(|k| sessions.remove(&k))
                    .map(|mut s| {
                        s.times.sort();
                        s.times.dedup();
                        s.user_times.sort();
                        s.user_times.dedup();
                        s.windows = daily_windows(&s.times, b, env.now, idle_minutes);
                        s
                    })
                    .collect();
                out.sort_by_key(|s| s.windows.first().map(|w| w.start).unwrap_or(i64::MAX));
                (day.clone(), out)
            })
            .collect()
    }
}
