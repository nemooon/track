//! The excerpt of a conversation that is sent to an AI to name a candidate.
use crate::prepare::{Source, assistant_text, json_lines, timestamp_ms, user_utterance_text};
use crate::repo::candidates::NamingWindow;
use std::path::PathBuf;

pub const EXCERPT_MESSAGES: usize = 10;
pub const EXCERPT_CHARS: usize = 450;

/// "自分: …" / "AI: …" lines from the windows' own time, evenly picked, oldest first.
/// Tool results, injected text and empty messages are left out; one message is cut at `chars`.
pub fn excerpt(files: &[(NamingWindow, Vec<PathBuf>)], count: usize, chars: usize) -> Vec<String> {
    // (time, line); the same time and text in two files (or two windows) counts once.
    let mut said: Vec<(i64, String)> = Vec::new();
    for (window, paths) in files {
        let source = match window.source.as_str() {
            "codex" => Source::Codex,
            "claude" => Source::Claude,
            _ => continue,
        };
        let (from, to) = (window.start.timestamp_millis(), window.end.timestamp_millis());
        for path in paths {
            let Ok(records) = json_lines(path) else { continue };
            for item in &records {
                let Some(at) = timestamp_ms(item).filter(|t| *t >= from && *t < to) else { continue };
                let (who, text) = if let Some(t) = user_utterance_text(source, item) {
                    ("自分", t)
                } else if let Some(t) = assistant_text(source, item) {
                    ("AI", t)
                } else {
                    continue;
                };
                let text: String = text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(chars).collect();
                if text.is_empty() {
                    continue;
                }
                let line = format!("{who}: {text}");
                if !said.iter().any(|(t, l)| *t == at && *l == line) {
                    said.push((at, line));
                }
            }
        }
    }
    said.sort_by_key(|(t, _)| *t);
    let lines: Vec<String> = said.into_iter().map(|(_, l)| l).collect();
    pick_evenly(lines, count)
}

/// `count` of them, the first and last included, at `round(i * (n - 1) / (count - 1))`.
fn pick_evenly(lines: Vec<String>, count: usize) -> Vec<String> {
    let n = lines.len();
    if n <= count {
        return lines;
    }
    if count == 0 {
        return vec![];
    }
    if count == 1 {
        return lines.into_iter().take(1).collect();
    }
    (0..count).map(|i| lines[((i * (n - 1)) as f64 / (count - 1) as f64).round() as usize].clone()).collect()
}

#[cfg(test)]
#[path = "excerpt_tests.rs"]
mod tests;
