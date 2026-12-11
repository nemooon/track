//! Saved candidates and the folder → project memory.
use crate::ai_registration::AiRegistrationInput;
use crate::error::{CoreError, Result};
use crate::candidates::Name;
use crate::model::{Candidate, CandidateName, NewEntry, TimeEntry};
use crate::prepare::{Interval, QUARTER_MS, subtract_coverage};
use crate::{Db, ids, time};
use chrono::{DateTime, Utc};
use rusqlite::{OptionalExtension, params};

/// One conversation window of a closed group, with its share of the time.
pub struct NewCandidateWindow {
    pub source: String,
    pub session_id: String,
    pub window_start: DateTime<Utc>,
    pub window_end: DateTime<Utc>,
    pub folder: Option<String>,
    pub provisional_title: Option<String>,
    pub slices: Vec<(DateTime<Utc>, DateTime<Utc>)>,
}

/// One conversation's stretch that a candidate draws on.
#[derive(Debug, Clone, PartialEq)]
pub struct NamingWindow {
    pub source: String,
    pub session_id: String,
    pub start: DateTime<Utc>,
    pub end: DateTime<Utc>,
}

/// The folder a project is remembered under: without a trailing separator, and with a Claude
/// worktree (`<repo>/.claude/worktrees/<name>`, a new one per conversation) folded back to `<repo>`.
pub fn normalize_folder(cwd: &str) -> String {
    let trimmed = cwd.trim_end_matches(['/', '\\']);
    for marker in ["/.claude/worktrees/", "\\.claude\\worktrees\\"] {
        if let Some(at) = trimmed.rfind(marker) {
            let name = &trimmed[at + marker.len()..];
            if !name.is_empty() && !name.contains(['/', '\\']) {
                return trimmed[..at].to_string();
            }
        }
    }
    trimmed.to_string()
}

/// The folder's own name (its last component, whichever separator the path uses).
pub fn folder_label(folder: &str) -> String {
    folder.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or_default().to_string()
}

/// Joins neighbours into one candidate: slices that touch, come from the same folder and are
/// both saved (or both still open). One piece of work spread over several conversations in a
/// repository reads as one block. It keeps the first one's conversation and lists the others in
/// `more_sessions`, each once; the titles are listed once each. `candidates` come earliest first.
pub fn merge_neighbours(candidates: Vec<Candidate>) -> Vec<Candidate> {
    merge_neighbours_within(candidates, &[])
}

/// `merge_neighbours`, leaving apart the neighbours that meet at one of `cuts` (see `sync_day_cut`).
pub fn merge_neighbours_within(candidates: Vec<Candidate>, cuts: &[i64]) -> Vec<Candidate> {
    let mut out: Vec<Candidate> = Vec::new();
    for c in candidates {
        match out.last_mut() {
            Some(prev) if prev.end == c.start && !cuts.contains(&c.start.timestamp_millis()) && prev.folder.is_some() && prev.folder == c.folder && prev.id.is_some() == c.id.is_some() => {
                prev.end = c.end;
                prev.more_ids.extend(c.id.into_iter().chain(c.more_ids));
                for other in std::iter::once((c.source, c.session_id)).chain(c.more_sessions) {
                    if (prev.source.as_str(), prev.session_id.as_str()) != (other.0.as_str(), other.1.as_str()) && !prev.more_sessions.contains(&other) {
                        prev.more_sessions.push(other);
                    }
                }
                let mut titles: Vec<&str> = prev.provisional_title.as_deref().map(|t| t.split('／').collect()).unwrap_or_default();
                if let Some(t) = c.provisional_title.as_deref().filter(|t| !t.trim().is_empty() && !titles.contains(t)) {
                    titles.push(t);
                    prev.provisional_title = Some(titles.join("／"));
                }
            }
            _ => out.push(c),
        }
    }
    out
}

/// The key a candidate's name is stored under: its slice ids, sorted and joined by `,`. `None`
/// while the candidate is still open (nothing is saved to key it by).
pub fn name_key(c: &Candidate) -> Option<String> {
    let first = c.id.as_ref()?;
    let mut ids: Vec<&str> = std::iter::once(first).chain(&c.more_ids).map(String::as_str).collect();
    ids.sort_unstable();
    Some(ids.join(","))
}

/// The project a candidate is registered to in bulk, and whether it is the AI's guess: its
/// folder's project, else the project the AI guessed when `live` (in the list, not archived) says
/// it is still there.
pub fn bulk_project(c: &Candidate, live: impl Fn(&str) -> bool) -> Option<(String, bool)> {
    if let Some(p) = &c.project_id {
        return Some((p.clone(), false));
    }
    let guess = c.name.as_ref()?.guessed_project_id.as_ref()?;
    live(guess).then(|| (guess.clone(), true))
}

/// Ready to be registered in bulk: saved, named, not flagged, and with a project (`bulk_project`:
/// the folder's, or the AI's guess of a live project).
pub fn bulk_ready(c: &Candidate, live: impl Fn(&str) -> bool) -> bool {
    c.id.is_some() && c.name.as_ref().is_some_and(|n| !n.flagged) && bulk_project(c, live).is_some()
}

/// What `Db::register_ready_candidates` did: the entries made, and (title, reason) for each
/// candidate that could not be registered.
pub type BulkRegistration = (Vec<TimeEntry>, Vec<(String, String)>);

fn gone() -> CoreError {
    CoreError::code_msg("candidate_gone", "この候補はもうありません。")
}

fn both(start: String, end: String) -> Option<(DateTime<Utc>, DateTime<Utc>)> {
    Some((time::from_db(&start)?, time::from_db(&end)?))
}

impl Db {
    /// The project last registered from `folder`; `None` when none is known.
    pub fn folder_project(&self, folder: &str) -> Result<Option<String>> {
        let row: Option<Option<String>> = self.conn().query_row(r#"SELECT projectId FROM "FolderProject" WHERE folder = ?1"#, [folder], |r| r.get(0)).optional()?;
        Ok(row.flatten())
    }

    /// The project a candidate from `folder` gets: `folder_project`, unless that project is
    /// archived (then none, as the projects shown for a candidate leave archived ones out).
    pub fn candidate_project(&self, folder: &str) -> Result<Option<String>> {
        let Some(id) = self.folder_project(folder)? else { return Ok(None) };
        let live: Option<i64> = self.conn().query_row(r#"SELECT 1 FROM "Project" WHERE id = ?1 AND archived = 0"#, [&id], |r| r.get(0)).optional()?;
        Ok(live.map(|_| id))
    }

    pub fn set_folder_project(&mut self, folder: &str, project_id: &str) -> Result<()> {
        self.ensure_writable()?;
        self.conn().execute(
            r#"INSERT INTO "FolderProject"(folder, projectId, updatedAt) VALUES (?1, ?2, ?3)
               ON CONFLICT(folder) DO UPDATE SET projectId = excluded.projectId, updatedAt = excluded.updatedAt"#,
            params![folder, project_id, time::to_db(Utc::now())],
        )?;
        Ok(())
    }

    /// Fills in the project of folders that have none yet from what was registered for their
    /// conversations before (the skill's registrations, and this app's): the newest such entry
    /// with a project decides. `sessions` are (source, conversation id, work folder). Returns
    /// how many folders learnt one. A folder that already has a project is left alone.
    pub fn learn_folder_projects(&mut self, sessions: &[(String, String, String)]) -> Result<usize> {
        self.ensure_writable()?;
        let mut newest: std::collections::HashMap<String, (String, String)> = std::collections::HashMap::new();
        for (source, session_id, folder) in sessions {
            let folder = normalize_folder(folder);
            let found: Option<(String, String)> = self
                .conn()
                .query_row(
                    r#"SELECT e.start, e.projectId FROM "AiRegistration" r JOIN "TimeEntry" e ON e.id = r.entryId
                       WHERE r.source = ?1 AND r.sessionId = ?2 AND e.projectId IS NOT NULL ORDER BY e.start DESC LIMIT 1"#,
                    [source, session_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?;
            if let Some((start, project)) = found
                && newest.get(&folder).is_none_or(|(known, _)| *known < start)
            {
                newest.insert(folder, (start, project));
            }
        }
        let mut learnt = 0;
        for (folder, (_, project)) in newest {
            if self.folder_project(&folder)?.is_none() {
                self.set_folder_project(&folder, &project)?;
                learnt += 1;
            }
        }
        Ok(learnt)
    }

    /// The windows the given slices belong to, each once, earliest first.
    pub fn candidate_windows(&self, slice_ids: &[String]) -> Result<Vec<NamingWindow>> {
        let mut st = self.conn().prepare(
            r#"SELECT w.source, w.sessionId, w.windowStart, w.windowEnd FROM "CandidateSlice" s JOIN "CandidateWindow" w ON w.id = s.windowId WHERE s.id = ?1"#,
        )?;
        let mut out: Vec<NamingWindow> = Vec::new();
        for id in slice_ids {
            let row: Option<(String, String, String, String)> = st.query_row([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).optional()?;
            if let Some((source, session_id, a, b)) = row
                && let (Some(start), Some(end)) = (time::from_db(&a), time::from_db(&b))
            {
                let w = NamingWindow { source, session_id, start, end };
                if !out.contains(&w) {
                    out.push(w);
                }
            }
        }
        out.sort_by(|a, b| (a.start, &a.source, &a.session_id).cmp(&(b.start, &b.source, &b.session_id)));
        Ok(out)
    }

    /// Keys of the windows already saved that start inside [from, to): (source, sessionId, windowStart).
    pub fn saved_windows(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<(String, String, DateTime<Utc>)>> {
        let mut st = self.conn().prepare(r#"SELECT source, sessionId, windowStart FROM "CandidateWindow" WHERE windowStart >= ?1 AND windowStart < ?2 ORDER BY windowStart"#)?;
        let rows: Vec<(String, String, String)> = st.query_map([time::to_db(from), time::to_db(to)], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<std::result::Result<_, _>>()?;
        Ok(rows.into_iter().filter_map(|(s, id, w)| Some((s, id, time::from_db(&w)?))).collect())
    }

    /// Every saved slice overlapping [from, to), whatever its state (its time is taken).
    pub fn saved_slice_spans(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<(DateTime<Utc>, DateTime<Utc>)>> {
        let mut st = self.conn().prepare(r#"SELECT start, "end" FROM "CandidateSlice" WHERE start < ?1 AND "end" > ?2 ORDER BY start"#)?;
        let rows: Vec<(String, String)> = st.query_map([time::to_db(to), time::to_db(from)], |r| Ok((r.get(0)?, r.get(1)?)))?.collect::<std::result::Result<_, _>>()?;
        Ok(rows.into_iter().filter_map(|(s, e)| both(s, e)).collect())
    }

    /// Stores the name for `key`, replacing any earlier one and clearing the failure count.
    pub fn save_candidate_name(&mut self, key: &str, name: &Name) -> Result<()> {
        self.ensure_writable()?;
        self.conn().execute(
            r#"INSERT INTO "CandidateName"(key, title, memo, guessedProjectId, flagged, failures, updatedAt) VALUES (?1, ?2, ?3, ?4, ?5, 0, ?6)
               ON CONFLICT(key) DO UPDATE SET title = excluded.title, memo = excluded.memo, guessedProjectId = excluded.guessedProjectId,
                 flagged = excluded.flagged, failures = 0, updatedAt = excluded.updatedAt"#,
            params![key, name.title, name.memo, name.project_id, name.flagged, time::to_db(Utc::now())],
        )?;
        Ok(())
    }

    /// Counts one failed naming request for `key`.
    pub fn note_naming_failure(&mut self, key: &str) -> Result<()> {
        self.ensure_writable()?;
        self.conn().execute(
            r#"INSERT INTO "CandidateName"(key, failures, updatedAt) VALUES (?1, 1, ?2)
               ON CONFLICT(key) DO UPDATE SET failures = failures + 1, updatedAt = excluded.updatedAt"#,
            params![key, time::to_db(Utc::now())],
        )?;
        Ok(())
    }

    /// Puts the stored name and failure count on each saved candidate that has them.
    pub fn attach_names(&self, candidates: &mut [Candidate]) -> Result<()> {
        let mut st = self.conn().prepare(r#"SELECT title, memo, guessedProjectId, flagged, failures FROM "CandidateName" WHERE key = ?1"#)?;
        for c in candidates {
            let Some(key) = name_key(c) else { continue };
            type Row = (Option<String>, Option<String>, Option<String>, bool, u32);
            let row: Option<Row> = st.query_row([&key], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?))).optional()?;
            if let Some((title, memo, guessed_project_id, flagged, failures)) = row {
                c.name = title.map(|title| CandidateName { title, memo, guessed_project_id, flagged });
                c.naming_failures = failures;
            }
        }
        Ok(())
    }

    /// What is taken of [start, end) for a slice of this conversation: the entries there now,
    /// and what was registered for the conversation before (that history stays when its entry
    /// is moved or deleted, so the same work is not offered twice). `from` stands in for a
    /// registration without a start, as in `sync_day`.
    fn taken_for_slice(&self, source: &str, session_id: &str, start: DateTime<Utc>, end: DateTime<Utc>, from: DateTime<Utc>) -> Result<Vec<Interval>> {
        let mut taken: Vec<Interval> = self.entries(start, end)?.iter().map(|e| Interval { start: e.start.timestamp_millis(), end: e.end.timestamp_millis() }).collect();
        taken.extend(self.ai_coverage(source, session_id)?.into_iter().map(|(f, until)| Interval { start: f.unwrap_or(from).timestamp_millis(), end: until.timestamp_millis() }));
        Ok(taken)
    }

    /// Saves the windows of a closed group with their slices. A window saved before is left as it is.
    pub fn save_group(&mut self, windows: &[NewCandidateWindow]) -> Result<()> {
        self.ensure_writable()?;
        let tx = self.conn_mut().transaction()?;
        for w in windows {
            let id = ids::cuid();
            let added = tx.execute(
                r#"INSERT OR IGNORE INTO "CandidateWindow"(id, source, sessionId, windowStart, windowEnd, folder, provisionalTitle, createdAt)
                   VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)"#,
                params![id, w.source, w.session_id, time::to_db(w.window_start), time::to_db(w.window_end), w.folder, w.provisional_title, time::to_db(Utc::now())],
            )?;
            if added == 0 {
                continue;
            }
            for (start, end) in &w.slices {
                tx.execute(r#"INSERT INTO "CandidateSlice"(id, windowId, start, "end") VALUES (?1, ?2, ?3, ?4)"#, params![ids::cuid(), id, time::to_db(*start), time::to_db(*end)])?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    /// Cuts the waiting slices in [from, to) where an entry (or a registration recorded for their
    /// conversation) now begins or ends inside them, so the part before it and the part after it
    /// are candidates of their own (registering one leaves the other). No time is dropped: the
    /// part under the entry stays a slice too, hidden while the entry is there.
    pub fn split_candidates_at_entries(&mut self, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<()> {
        self.ensure_writable()?;
        type Row = (String, String, String, String, String, String);
        let rows: Vec<Row> = {
            let mut st = self.conn().prepare(
                r#"SELECT s.id, s.windowId, s.start, s."end", w.source, w.sessionId
                   FROM "CandidateSlice" s JOIN "CandidateWindow" w ON w.id = s.windowId
                   WHERE s.state = 'candidate' AND s.start < ?1 AND s."end" > ?2"#,
            )?;
            st.query_map([time::to_db(to), time::to_db(from)], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?.collect::<std::result::Result<_, _>>()?
        };
        for (id, window_id, start, end, source, session_id) in rows {
            let Some((start, end)) = both(start, end) else { continue };
            let (s, e) = (start.timestamp_millis(), end.timestamp_millis());
            // The edges of what is taken, widened to the quarter hour as the candidates' own edges are.
            let cuts: Vec<i64> = self
                .taken_for_slice(&source, &session_id, start, end, from)?
                .iter()
                .flat_map(|x| [x.start.div_euclid(QUARTER_MS) * QUARTER_MS, -((-x.end).div_euclid(QUARTER_MS)) * QUARTER_MS])
                .filter(|t| s < *t && *t < e)
                .collect();
            self.cut_slice(&id, &window_id, end, cuts)?;
        }
        Ok(())
    }

    /// Cuts the waiting slices in [from, to) at the `cuts` (instants, ms) that fall inside them.
    pub fn split_candidates_at(&mut self, from: DateTime<Utc>, to: DateTime<Utc>, cuts: &[i64]) -> Result<()> {
        if cuts.is_empty() {
            return Ok(());
        }
        self.ensure_writable()?;
        let rows: Vec<(String, String, String, String)> = {
            let mut st = self.conn().prepare(r#"SELECT id, windowId, start, "end" FROM "CandidateSlice" WHERE state = 'candidate' AND start < ?1 AND "end" > ?2"#)?;
            st.query_map([time::to_db(to), time::to_db(from)], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?.collect::<std::result::Result<_, _>>()?
        };
        for (id, window_id, start, end) in rows {
            let Some((start, end)) = both(start, end) else { continue };
            let inside: Vec<i64> = cuts.iter().copied().filter(|t| start.timestamp_millis() < *t && *t < end.timestamp_millis()).collect();
            self.cut_slice(&id, &window_id, end, inside)?;
        }
        Ok(())
    }

    /// Makes the slice `id` (ending at `end`) end at the first of `cuts` and adds a slice for
    /// each stretch after it. `cuts` all lie inside the slice; none leaves it as it is.
    fn cut_slice(&mut self, id: &str, window_id: &str, end: DateTime<Utc>, mut cuts: Vec<i64>) -> Result<()> {
        if cuts.is_empty() {
            return Ok(());
        }
        cuts.sort();
        cuts.dedup();
        cuts.push(end.timestamp_millis());
        let tx = self.conn_mut().transaction()?;
        tx.execute(r#"UPDATE "CandidateSlice" SET "end" = ?1 WHERE id = ?2"#, params![time::to_db(DateTime::from_timestamp_millis(cuts[0]).unwrap_or(end)), id])?;
        for pair in cuts.windows(2) {
            let (Some(a), Some(b)) = (DateTime::from_timestamp_millis(pair[0]), DateTime::from_timestamp_millis(pair[1])) else { continue };
            tx.execute(r#"INSERT INTO "CandidateSlice"(id, windowId, start, "end") VALUES (?1, ?2, ?3, ?4)"#, params![ids::cuid(), window_id, time::to_db(a), time::to_db(b)])?;
        }
        tx.commit()?;
        Ok(())
    }

    /// The slices still waiting in [from, to), earliest first, with the folder's project filled in
    /// (`candidate_project`).
    /// Time an entry now covers, or that was registered for the slice's conversation, is cut
    /// away; a slice that splits in two shows its first part.
    pub fn saved_candidates(&self, from: DateTime<Utc>, to: DateTime<Utc>) -> Result<Vec<Candidate>> {
        let mut st = self.conn().prepare(
            r#"SELECT s.id, w.source, w.sessionId, s.start, s."end", w.folder, w.provisionalTitle
               FROM "CandidateSlice" s JOIN "CandidateWindow" w ON w.id = s.windowId
               WHERE s.state = 'candidate' AND s.start < ?1 AND s."end" > ?2 ORDER BY s.start, s.id"#,
        )?;
        type Row = (String, String, String, String, String, Option<String>, Option<String>);
        let rows: Vec<Row> = st
            .query_map([time::to_db(to), time::to_db(from)], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?, r.get(6)?)))?
            .collect::<std::result::Result<_, _>>()?;
        let mut out = Vec::new();
        for (id, source, session_id, start, end, folder, provisional_title) in rows {
            let Some((start, end)) = both(start, end) else { continue };
            let taken = self.taken_for_slice(&source, &session_id, start, end, from)?;
            let free = subtract_coverage(&[Interval { start: start.timestamp_millis(), end: end.timestamp_millis() }], &taken);
            let Some(first) = free.first() else { continue };
            let (Some(start), Some(end)) = (DateTime::from_timestamp_millis(first.start), DateTime::from_timestamp_millis(first.end)) else { continue };
            let project = match &folder {
                Some(f) => self.candidate_project(f)?,
                None => None,
            };
            out.push(Candidate { id: Some(id), more_ids: vec![], more_sessions: vec![], source, session_id, start, end, folder, provisional_title, project_id: project, name: None, naming_failures: 0 });
        }
        out.sort_by_key(|c| c.start);
        Ok(out)
    }

    /// Turns waiting candidates (one, or the slices merged into one) into a single entry with
    /// `input` as edited, and remembers its project for their folder. An entry already on that
    /// time refuses it; so does a slice that is no longer waiting. Either way nothing changes.
    pub fn register_candidate(&mut self, ids: &[String], input: NewEntry) -> Result<TimeEntry> {
        self.register_candidate_as(ids, input, true)
    }

    /// `register_candidate`; with `teach` false the folder does not learn the project (a guess
    /// of the AI registered in bulk, which nobody looked at).
    pub fn register_candidate_as(&mut self, ids: &[String], input: NewEntry, teach: bool) -> Result<TimeEntry> {
        self.ensure_writable()?;
        self.conn().execute_batch("BEGIN IMMEDIATE")?;
        let result = self.register_candidate_locked(ids, input, teach);
        let end = if result.is_ok() { "COMMIT" } else { "ROLLBACK" };
        if let Err(e) = self.conn().execute_batch(end) {
            let _ = self.conn().execute_batch("ROLLBACK");
            return Err(e.into());
        }
        result
    }

    fn register_candidate_locked(&mut self, ids: &[String], input: NewEntry, teach: bool) -> Result<TimeEntry> {
        let mut first: Option<(String, String, Option<String>)> = None;
        for id in ids {
            let row: Option<(String, String, Option<String>)> = self
                .conn()
                .query_row(
                    r#"SELECT w.source, w.sessionId, w.folder FROM "CandidateSlice" s JOIN "CandidateWindow" w ON w.id = s.windowId
                       WHERE s.id = ?1 AND s.state = 'candidate'"#,
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let Some(row) = row else { return Err(gone()) };
            first.get_or_insert(row);
        }
        let Some((source, session_id, folder)) = first else { return Err(gone()) };
        let project_id = input.project_id.clone();
        let reg = AiRegistrationInput { request_id: uuid::Uuid::new_v4().to_string(), source, session_id, allow_overlap: false };
        let (entry, _) = self.create_ai_entry(input, reg)?;
        for id in ids {
            self.conn().execute(r#"UPDATE "CandidateSlice" SET state = 'registered', entryId = ?1 WHERE id = ?2"#, params![entry.id, id])?;
        }
        // Registered without a project teaches nothing: the folder keeps what it knew.
        if let (true, Some(folder), Some(project)) = (teach, folder, project_id) {
            self.set_folder_project(&folder, &project)?;
        }
        Ok(entry)
    }

    /// Registers every `bulk_ready` candidate as it stands: the AI's title and memo, the folder's
    /// project (else the AI's guess, which the folder does not learn), the candidate's time. Each
    /// one is its own registration, so one that fails (an entry already on its time, a slice
    /// gone) leaves the others; those come back as (its title, the reason). Candidates that are
    /// not ready are passed over.
    pub fn register_ready_candidates(&mut self, candidates: &[Candidate]) -> Result<BulkRegistration> {
        let live: std::collections::HashSet<String> = self.projects(false)?.into_iter().map(|p| p.id).collect();
        let is_live = |id: &str| live.contains(id);
        let (mut made, mut failed) = (Vec::new(), Vec::new());
        for c in candidates.iter().filter(|c| bulk_ready(c, is_live)) {
            let (Some(name), Some((project, guessed))) = (&c.name, bulk_project(c, is_live)) else { continue };
            let ids: Vec<String> = c.id.iter().chain(&c.more_ids).cloned().collect();
            let input = NewEntry { project_id: Some(project), start: c.start, end: c.end, title: Some(name.title.clone()), note: name.memo.clone(), ..Default::default() };
            match self.register_candidate_as(&ids, input, !guessed) {
                Ok(entry) => made.push(entry),
                Err(e) => failed.push((name.title.clone(), e.to_string())),
            }
        }
        Ok((made, failed))
    }

    /// Registers part of a conversation that is still going (nothing of it is saved yet): the
    /// entry as edited, recorded as that conversation's so the time is not offered again, and
    /// its project remembered for the folder. `more` are the other conversations shown as part
    /// of the candidate (source, session id): the entry's time is recorded for each of them too.
    pub fn register_open_candidate(&mut self, source: &str, session_id: &str, more: &[(String, String)], folder: Option<&str>, input: NewEntry) -> Result<TimeEntry> {
        self.ensure_writable()?;
        self.conn().execute_batch("BEGIN IMMEDIATE")?;
        let project_id = input.project_id.clone();
        let reg = AiRegistrationInput { request_id: uuid::Uuid::new_v4().to_string(), source: source.into(), session_id: session_id.into(), allow_overlap: false };
        let result = self.create_ai_entry(input.clone(), reg).and_then(|(entry, _)| {
            for (other_source, other_session) in more {
                self.conn().execute(
                    r#"INSERT INTO "AiRegistration"(requestId, payloadHash, source, sessionId, recordedFrom, recordedUntil, entryId)
                       VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)"#,
                    params![
                        uuid::Uuid::new_v4().to_string(),
                        crate::ai_registration::payload_hash(&NewEntry { start: entry.start, end: entry.end, ..input.clone() }, other_source, other_session),
                        other_source,
                        other_session,
                        time::to_db(entry.start),
                        time::to_db(entry.end),
                        entry.id
                    ],
                )?;
            }
            if let (Some(folder), Some(project)) = (folder, project_id) {
                self.set_folder_project(&normalize_folder(folder), &project)?;
            }
            Ok(entry)
        });
        let end = if result.is_ok() { "COMMIT" } else { "ROLLBACK" };
        if let Err(e) = self.conn().execute_batch(end) {
            let _ = self.conn().execute_batch("ROLLBACK");
            return Err(e.into());
        }
        result
    }

    /// Drops waiting candidates for good (all of them or none). Their time is not handed to
    /// another conversation.
    pub fn discard_candidates(&mut self, ids: &[String]) -> Result<()> {
        self.ensure_writable()?;
        let tx = self.conn_mut().transaction()?;
        for id in ids {
            if tx.execute(r#"UPDATE "CandidateSlice" SET state = 'discarded' WHERE id = ?1 AND state = 'candidate'"#, [id])? == 0 {
                return Err(gone());
            }
        }
        if ids.is_empty() {
            return Err(gone());
        }
        tx.commit()?;
        Ok(())
    }
}
