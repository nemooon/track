//! Naming a candidate: asks the AI for a title, a memo and maybe a project, then tidies what comes back.
use crate::CoreError;
use crate::ai::{AiMode, AiProvider};
use serde_json::Value;

/// Titles are cut to this many characters (the entry's title field).
pub const TITLE_CHARS: usize = 100;
/// Memos keep only the lines that fit in this many characters (the entry's memo field).
pub const MEMO_CHARS: usize = 500;

/// The AI answered, but no name could be read from the answer. Unlike an AI that could not be
/// asked (not logged in, timed out, offline), this is counted against the candidate.
pub const UNREADABLE: &str = "name_unreadable";

fn unreadable(message: &str) -> CoreError {
    CoreError::code_msg(UNREADABLE, message)
}

/// The raw result of one naming request.
#[derive(Debug, Clone, PartialEq)]
pub struct Name {
    pub title: String,
    pub memo: Option<String>,
    pub project_id: Option<String>,
    /// The title or the memo looks like it carries a secret value.
    pub flagged: bool,
}

pub struct NamingRequest<'a> {
    pub messages: &'a [String],
    pub title_guide: &'a str,
    /// Empty: no memo is made.
    pub memo_guide: &'a str,
    /// `Some`: the folder has no project yet, so the AI may pick one of these (id, "クライアント / プロジェクト").
    pub projects: Option<&'a [(String, String)]>,
}

const NO_MEMO: &str = "メモは作らない（memoは空の配列にする）";

/// Asks `provider` for a name. Apple Intelligence gets two plain-text calls (title, then memo) and
/// never picks a project; the others get one JSON call.
pub fn name_candidate(provider: &dyn AiProvider, req: &NamingRequest) -> Result<Name, CoreError> {
    let want_memo = req.messages.len() > 2 && !req.memo_guide.trim().is_empty();
    let excerpt = format!("会話の抜粋:\n{}", req.messages.join("\n"));
    let title_part = format!("タイトルの書き方:\n{}", req.title_guide.trim());
    let memo_part = format!("メモの書き方:\n{}", req.memo_guide.trim());
    if provider.id() == "apple-intelligence" {
        let raw = provider.generate(AiMode::CandidateTitle, &format!("{title_part}\n\n{excerpt}"), &mut |_| {})?;
        let title = tidy_title(&raw);
        if title.is_empty() {
            return Err(unreadable("AIの返事からタイトルを読み取れませんでした。"));
        }
        // A failed memo call still leaves a usable title.
        let memo = if want_memo {
            provider
                .generate(AiMode::CandidateMemo, &format!("{memo_part}\n\n{excerpt}"), &mut |_| {})
                .ok()
                .and_then(|raw| tidy_memo(&raw.lines().map(String::from).collect::<Vec<_>>()))
        } else {
            None
        };
        return Ok(finish(title, memo, None));
    }
    let mut input = vec![title_part, if want_memo { memo_part } else { format!("メモの書き方:\n{NO_MEMO}") }];
    if let Some(projects) = req.projects {
        let list: Vec<String> = projects.iter().map(|(id, label)| format!("- {id}: {label}")).collect();
        input.push(format!("プロジェクトの候補:\n{}", list.join("\n")));
    }
    input.push(excerpt);
    let raw = provider.generate(AiMode::CandidateName, &input.join("\n\n"), &mut |_| {})?;
    let known: Vec<String> = req.projects.unwrap_or_default().iter().map(|(id, _)| id.clone()).collect();
    let name = parse_name(&raw, &known)?;
    Ok(if want_memo { name } else { finish(name.title, None, name.project_id) })
}

fn finish(title: String, memo: Option<String>, project_id: Option<String>) -> Name {
    let flagged = looks_secret(&title) || memo.as_deref().is_some_and(looks_secret);
    Name { title, memo, project_id, flagged }
}

/// Reads the first `{ … }` in `raw` (text or code fences around it are ignored) and tidies it.
pub fn parse_name(raw: &str, known_projects: &[String]) -> Result<Name, CoreError> {
    let broken = || unreadable("AIの返事から名前を読み取れませんでした。");
    let json = first_object(raw).ok_or_else(broken)?;
    let v: Value = serde_json::from_str(json).map_err(|_| broken())?;
    let title = tidy_title(v["title"].as_str().ok_or_else(broken)?);
    if title.is_empty() {
        return Err(broken());
    }
    let lines: Vec<String> = match &v["memo"] {
        Value::Array(items) => items.iter().filter_map(|i| i.as_str()).flat_map(|s| s.lines()).map(String::from).collect(),
        Value::String(s) => s.lines().map(String::from).collect(),
        _ => Vec::new(),
    };
    let project_id = v["projectId"].as_str().filter(|id| known_projects.iter().any(|k| k == id)).map(String::from);
    Ok(finish(title, tidy_memo(&lines), project_id))
}

/// From the first `{` to its matching `}`, skipping braces inside strings.
fn first_object(raw: &str) -> Option<&str> {
    let start = raw.find('{')?;
    let (mut depth, mut in_str, mut escaped) = (0usize, false, false);
    for (i, c) in raw[start..].char_indices() {
        if in_str {
            match c {
                _ if escaped => escaped = false,
                '\\' => escaped = true,
                '"' => in_str = false,
                _ => {}
            }
            continue;
        }
        match c {
            '"' => in_str = true,
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&raw[start..start + i + 1]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Opening and closing quotes that may wrap a whole title.
const QUOTE_PAIRS: &[(char, char)] = &[('「', '」'), ('『', '』'), ('"', '"'), ('\'', '\''), ('“', '”'), ('‘', '’')];

/// Drops list markers, numbering, quotes around the whole title and the closing 。; joins lines;
/// cuts to 100 characters.
pub fn tidy_title(raw: &str) -> String {
    let joined = raw.lines().map(str::trim).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
    let mut s = strip_number(joined.trim_start_matches(['-', '*', '#']).trim_start()).trim();
    loop {
        let before = s;
        s = unwrap_quotes(s.trim_end_matches(['。', '．']).trim()).trim();
        if s == before {
            break;
        }
    }
    s.chars().take(TITLE_CHARS).collect::<String>().trim_end().to_string()
}

/// "「…」" → "…" when one pair wraps the whole title and neither quote occurs inside.
fn unwrap_quotes(s: &str) -> &str {
    let mut chars = s.chars();
    let (Some(first), Some(last)) = (chars.next(), chars.next_back()) else { return s };
    let inner = chars.as_str();
    match QUOTE_PAIRS.iter().find(|(open, close)| *open == first && *close == last) {
        Some((open, close)) if !inner.contains([*open, *close]) => inner,
        _ => s,
    }
}

/// "1. " / "2) " (ASCII marks need a space after them) or "3、" / "4．" / "5）" at the start.
fn strip_number(s: &str) -> &str {
    let rest = s.trim_start_matches(|c: char| c.is_ascii_digit());
    if rest.len() == s.len() {
        return s;
    }
    if let Some(r) = rest.strip_prefix(['、', '．', '）']) {
        return r;
    }
    match rest.strip_prefix(['.', ')']) {
        Some(r) if r.starts_with(char::is_whitespace) => r,
        _ => s,
    }
}

/// "・" + each non-empty line (leading "-", "*", "・" removed), as many lines as fit in 500 characters.
pub fn tidy_memo(lines: &[String]) -> Option<String> {
    let mut out = String::new();
    let mut count = 0;
    for line in lines.iter().flat_map(|l| l.lines()) {
        let body = line.trim().trim_start_matches(['-', '*', '・']).trim();
        if body.is_empty() {
            continue;
        }
        let item = format!("・{body}");
        let add = item.chars().count() + usize::from(count > 0);
        if count + add > MEMO_CHARS {
            break;
        }
        if count > 0 {
            out.push('\n');
        }
        out.push_str(&item);
        count += add;
    }
    (!out.is_empty()).then_some(out)
}

const SECRET_WORDS: &[&str] = &[
    "password", "passwd", "パスワード", "secret", "token", "トークン", "api key", "apikey", "api_key", "api-key", "access_key", "access-key", "accesskey", "secret_key", "secret-key",
    "secretkey", "秘密鍵",
];

/// Something that looks like a password, a key or a connection string with credentials.
pub fn looks_secret(text: &str) -> bool {
    labelled_value(&text.to_lowercase()) || url_credentials(text) || long_random(text)
}

/// `password: xxxxxx`, `token=xxxxxx`, `パスワードは xxxxxx` (6+ ASCII non-space characters). The
/// word may run on into a longer name and be quoted: `aws_secret_access_key=…`, `"password": "…"`.
fn labelled_value(lower: &str) -> bool {
    let quote = |c: char| c == '"' || c == '\'';
    SECRET_WORDS.iter().any(|word| {
        lower.match_indices(word).any(|(i, _)| {
            let rest = lower[i + word.len()..].trim_start_matches(|c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-');
            let rest = rest.trim_start_matches(quote).trim_start();
            let Some(sep) = rest.chars().next().filter(|c| [':', '=', 'は', 'が', '：', '＝'].contains(c)) else { return false };
            rest[sep.len_utf8()..].trim_start().trim_start_matches(quote).chars().take_while(|c| c.is_ascii_graphic()).count() >= 6
        })
    })
}

/// `scheme://user:pass@host`
fn url_credentials(text: &str) -> bool {
    text.match_indices("://").any(|(i, _)| {
        let authority = text[i + 3..].split(|c: char| c == '/' || c.is_whitespace()).next().unwrap_or("");
        let Some((userinfo, _)) = authority.rsplit_once('@') else { return false };
        userinfo.split_once(':').is_some_and(|(user, pass)| !user.is_empty() && !pass.is_empty())
    })
}

/// 32+ characters of letters, digits and `-_+=` with a digit, an uppercase and a lowercase letter.
/// `/` separates runs, so paths are not caught; a commit hash (lowercase hex) never qualifies.
fn long_random(text: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_alphanumeric() || "-_+=".contains(c))).any(|run| {
        run.len() >= 32
            && run.chars().any(|c| c.is_ascii_digit())
            && run.chars().any(|c| c.is_ascii_uppercase())
            && run.chars().any(|c| c.is_ascii_lowercase())
    })
}

#[cfg(test)]
#[path = "naming_tests.rs"]
mod tests;
