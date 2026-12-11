//! The excerpt of a conversation that is sent to an AI to name a candidate.
use crate::prepare::{Source, assistant_text, json_lines, timestamp_ms, user_utterance_text};
use crate::repo::candidates::NamingWindow;
use std::path::PathBuf;

pub const EXCERPT_MESSAGES: usize = 10;
pub const EXCERPT_CHARS: usize = 450;
/// A Codex `event_msg` and `response_item` this close with the same text are one message.
const SAME_MESSAGE_MS: i64 = 10_000;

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
            let spoken = |item: &serde_json::Value| user_utterance_text(source, item).map(|t| ("自分", t)).or_else(|| assistant_text(source, item).map(|t| ("AI", t)));
            // Codex writes a message as `event_msg`, as `response_item`, or both (by version), a
            // moment apart: a `response_item` is left out when the same speaker's same text is
            // there as an `event_msg` within `SAME_MESSAGE_MS` (message by message: a log may
            // carry both shapes for some messages and one for others).
            let is_item = |item: &serde_json::Value| item.get("type").and_then(serde_json::Value::as_str) == Some("response_item");
            let events: Vec<(i64, &str, String)> = if source == Source::Codex {
                records.iter().filter(|r| !is_item(r)).filter_map(|r| Some((timestamp_ms(r)?, spoken(r)?))).map(|(t, (who, text))| (t, who, text)).collect()
            } else {
                Vec::new()
            };
            for item in &records {
                let Some(at) = timestamp_ms(item).filter(|t| *t >= from && *t < to) else { continue };
                let Some((who, text)) = spoken(item) else { continue };
                if is_item(item) && events.iter().any(|(t, w, said)| *w == who && (t - at).abs() <= SAME_MESSAGE_MS && *said == text) {
                    continue;
                }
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
