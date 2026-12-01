//! Installs the Codex skill and the Claude Code command (the same places the earlier Tauri app
//! used), with the text adapted to the direct-DB CLI. The development build
//! installs them as `track-dev` so the real `track` skill and command are never touched.
use crate::error::{CoreError, Result};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

const SKILL: &str = include_str!("../../../integrations/codex/track/SKILL.md");
const OPENAI_YAML: &str = include_str!("../../../integrations/codex/track/agents/openai.yaml");
const CLAUDE_COMMAND: &str = include_str!("../../../integrations/claude/track.md");
/// Editing and undo, added at install time (the shared texts in `integrations/` stay as they are).
const EDITING: &str = include_str!("integrations_edit.md");

/// Appends the editing section for one AI tool.
fn with_editing(text: &str, kind: IntegrationKind) -> String {
    let (source, confirm) = match kind {
        IntegrationKind::Claude => ("--source claude", "`AskUserQuestion`"),
        _ => ("--source codex", "`functions.request_user_input_async`のOK／NGダイアログ"),
    };
    let text = text
        .replace(
            "description: \"Trackへ当日の会話から稼働を記録する。",
            "description: \"Trackへ当日の会話から稼働を記録する。登録済みの稼働の修正・付け替え・削除、クライアント・プロジェクト・タグの作成と変更、AIの操作の取り消しも行う。",
        )
        .replace(
            "description: Trackに、その日の会話すべてから未記録の稼働を提案して記録する",
            "description: Trackに、その日の会話すべてから未記録の稼働を提案して記録する。登録済みの稼働の修正・付け替え・削除、クライアント・プロジェクト・タグの作成と変更、取り消しもできる",
        );
    format!("{}{}", text.trim_end(), EDITING.replace("<SOURCE>", source).replace("<CONFIRM>", confirm))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IntegrationKind {
    Codex,
    Claude,
    Both,
}

fn fail(message: String) -> CoreError {
    CoreError::code_msg("install_failed", message)
}

/// Rewrites the HTTP-era text for the CLI that reads the DB directly, for this platform's shell,
/// and for `dev` the names and paths.
pub fn adapt(text: &str, dev: bool) -> String {
    adapt_for(text, dev, cfg!(windows))
}

/// The bash line that finds the CLI on macOS (`plutil` reads `runtime.json`).
const MAC_FIND_CLI: &str = "TRACK_CLI=$(/usr/bin/plutil -extract cliPath raw ~/.track/runtime.json)";
/// The same in PowerShell, for `%APPDATA%\Track\runtime.json`.
const WINDOWS_FIND_CLI: &str = r#"$TRACK_CLI = (Get-Content -Raw "$env:APPDATA\Track\runtime.json" | ConvertFrom-Json).cliPath"#;

/// The texts' bash blocks as PowerShell, which both Codex and Claude Code run on Windows: the CLI
/// is found with `ConvertFrom-Json` instead of `plutil`, called with `&`, and long commands
/// continue with a backtick.
fn powershell(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut in_code = false;
    for line in text.split_inclusive('\n') {
        let (body, end) = match line.strip_suffix('\n') {
            Some(b) => (b, "\n"),
            None => (line, ""),
        };
        let trimmed = body.trim_start();
        if trimmed.starts_with("```") {
            in_code = !in_code && trimmed != "```";
            out.push_str(&body.replacen("```bash", "```powershell", 1));
            out.push_str(end);
            continue;
        }
        let mut body = body.replace(MAC_FIND_CLI, WINDOWS_FIND_CLI);
        if in_code && let Some(rest) = body.strip_suffix(" \\") {
            body = format!("{rest} `");
        }
        out.push_str(&body);
        out.push_str(end);
    }
    out.replace("\"$TRACK_CLI\" ", "& $TRACK_CLI ").replace("allowed-tools: Bash, AskUserQuestion", "allowed-tools: Bash, PowerShell, AskUserQuestion")
}

/// [`adapt`] for macOS (`windows: false`) or Windows texts, whichever platform runs the tests.
pub(crate) fn adapt_for(text: &str, dev: bool, windows: bool) -> String {
    let mut t = text
        .replace(
            "1. 読み取り専用の準備コマンドを実行する。ローカル通信がサンドボックスで遮断された場合は通信権限付きで再試行する。",
            "1. 読み取り専用の準備コマンドを実行する。CLIはTrackのデータベースを直接読み書きするため、Trackアプリを起動しておく必要はない。サンドボックスでデータベースや会話ログへのアクセスが拒否された場合は権限付きで再試行する。",
        )
        .replace("通信エラー時は同じ要求ID", "登録に失敗した場合は同じ要求ID")
        .replace("重複がAPIから報告されたら", "重複がCLIから報告されたら")
        .replace(
            "- `cliPath`がない: Trackを起動する。項目自体がなければTrackを更新する。",
            "- `runtime.json`や`cliPath`がない: Trackアプリを一度起動する（CLIの場所が記録される）。項目自体がなければTrackを更新する。",
        )
        .replace(
            "- `network_error`: 通信権限付きで一度再試行し、なお失敗したらTrackの起動と接続先を確認する。",
            "- `dev_guard` / `database_error`: データベースの場所（`TRACK_DATA_DIR`）とアクセス権限を確認する。",
        )
        .replace("- `unexpected_response`: APIとCLIのバージョンを確認し、Trackを更新する。", "- `schema_too_new`: CLIがデータベースより古い。Trackを更新する。");
    if windows {
        t = powershell(&t);
    }
    if dev {
        t = if windows {
            t.replace(r"$env:APPDATA\Track\runtime.json", r"$env:APPDATA\Track-gpui\runtime.json")
                .replace("& $TRACK_CLI ", r#"$env:TRACK_DATA_DIR = "$env:APPDATA\Track-gpui"; & $TRACK_CLI "#)
        } else {
            t.replace("~/.track/runtime.json", "\"$HOME/.track-gpui/runtime.json\"").replace("\"$TRACK_CLI\" ", "TRACK_DATA_DIR=\"$HOME/.track-gpui\" \"$TRACK_CLI\" ")
        };
        t = t
            .replace("name: track\n", "name: track-dev\n")
            .replace("$track", "$track-dev")
            .replace("# /track ", "# /track-dev ")
            .replace("display_name: \"Track 稼働記録\"", "display_name: \"Track 稼働記録（開発版）\"")
            .replace("description: Trackに", "description: 【開発版】Trackに");
    }
    t
}

fn skill_name(dev: bool) -> &'static str {
    if dev { "track-dev" } else { "track" }
}

fn is_track_skill(path: &Path, name: &str) -> bool {
    std::fs::read_to_string(path).map(|c| c.lines().any(|l| l.trim() == format!("name: {name}"))).unwrap_or(false)
}

fn is_track_command(path: &Path) -> bool {
    std::fs::read_to_string(path)
        .map(|c| {
            c.lines().any(|l| l.trim() == "<!-- track:claude-command:v1 -->")
                || (c.contains("# /track")
                    && (c.contains("個人用工数管理アプリ")
                        || (c.contains("Track (個人の工数管理アプリ)") && c.contains("~/.track/runtime.json") && c.contains("prepare --source claude"))))
        })
        .unwrap_or(false)
}

fn validate_codex(path: &Path, name: &str) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => Ok(()),
        Ok(m) if m.is_dir() => {
            let skill = path.join("SKILL.md");
            if skill.exists() {
                if !is_track_skill(&skill, name) {
                    return Err(fail(format!("同名のCodexスキルが既にあります: {}", path.display())));
                }
            } else if std::fs::read_dir(path)?.next().is_some() {
                return Err(fail(format!("空ではないCodexスキルフォルダが既にあります: {}", path.display())));
            }
            Ok(())
        }
        Ok(_) => Err(fail(format!("Codexスキルのインストール先にファイルがあります: {}", path.display()))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn validate_claude(path: &Path) -> Result<()> {
    match std::fs::symlink_metadata(path) {
        Ok(m) if m.file_type().is_symlink() => Ok(()),
        Ok(m) if m.is_file() => {
            if is_track_command(path) { Ok(()) } else { Err(fail(format!("同名のClaude Codeコマンドが既にあります: {}", path.display()))) }
        }
        Ok(_) => Err(fail(format!("Claude Codeコマンドのインストール先にフォルダがあります: {}", path.display()))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

fn replace_symlink(path: &Path) -> Result<()> {
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_symlink()) {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

fn write_atomic(destination: &Path, text: &str) -> Result<()> {
    let parent = destination.parent().ok_or_else(|| fail("インストール先が不正です".into()))?;
    std::fs::create_dir_all(parent)?;
    let name = destination.file_name().and_then(|n| n.to_str()).ok_or_else(|| fail("ファイル名が不正です".into()))?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let tmp = parent.join(format!(".{name}.{}-{stamp}.tmp", std::process::id()));
    let mut f = crate::fsx::with_mode(std::fs::OpenOptions::new().write(true).create_new(true), 0o644).open(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    drop(f);
    if let Err(e) = std::fs::rename(&tmp, destination) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

/// Installs into `home`. Every destination is validated before anything is written.
/// Returns the installed skill folder and/or command file.
pub fn install_integrations_in(home: &Path, kind: IntegrationKind, dev: bool) -> Result<Vec<PathBuf>> {
    let name = skill_name(dev);
    let codex = matches!(kind, IntegrationKind::Codex | IntegrationKind::Both).then(|| home.join(".codex/skills").join(name));
    let claude = matches!(kind, IntegrationKind::Claude | IntegrationKind::Both).then(|| home.join(".claude/commands").join(format!("{name}.md")));
    if let Some(p) = &codex {
        validate_codex(p, name)?;
    }
    if let Some(p) = &claude {
        validate_claude(p)?;
    }
    // Only the production install cleans up the old `~/.agents/skills/track` link.
    let legacy = home.join(".agents/skills/track");
    let remove_legacy = !dev && codex.is_some() && std::fs::symlink_metadata(&legacy).is_ok_and(|m| m.file_type().is_symlink() && is_track_skill(&legacy.join("SKILL.md"), "track"));
    let mut installed = Vec::new();
    if let Some(p) = codex {
        replace_symlink(&p)?;
        write_atomic(&p.join("SKILL.md"), &adapt(&with_editing(SKILL, IntegrationKind::Codex), dev))?;
        write_atomic(&p.join("agents/openai.yaml"), &adapt(OPENAI_YAML, dev))?;
        installed.push(p);
    }
    if let Some(p) = claude {
        replace_symlink(&p)?;
        write_atomic(&p, &adapt(&with_editing(CLAUDE_COMMAND, IntegrationKind::Claude), dev))?;
        installed.push(p);
    }
    if remove_legacy {
        std::fs::remove_file(&legacy)?;
    }
    Ok(installed)
}

/// Where one AI tool's integration lives in `home`.
fn integration_path(home: &Path, kind: IntegrationKind, dev: bool) -> PathBuf {
    let name = skill_name(dev);
    match kind {
        IntegrationKind::Claude => home.join(".claude/commands").join(format!("{name}.md")),
        _ => home.join(".codex/skills").join(name),
    }
}

/// How one AI tool's integration stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IntegrationStatus {
    NotInstalled,
    /// Ours, with the text this version would write.
    Installed,
    /// Ours, but an older text (installing again updates it).
    Outdated,
    /// Something else is there under the same name; it is never touched.
    Conflict(String),
}

/// The text this version installs for `kind` (the skill's SKILL.md, or the command).
#[cfg(test)]
pub(crate) fn claude_command_with_editing() -> String {
    with_editing(CLAUDE_COMMAND, IntegrationKind::Claude)
}

#[cfg(test)]
pub(crate) fn codex_skill_with_editing() -> String {
    with_editing(SKILL, IntegrationKind::Codex)
}

fn expected_text(kind: IntegrationKind, dev: bool) -> String {
    match kind {
        IntegrationKind::Claude => adapt(&with_editing(CLAUDE_COMMAND, IntegrationKind::Claude), dev),
        _ => adapt(&with_editing(SKILL, IntegrationKind::Codex), dev),
    }
}

/// The state of the Codex skill or the Claude Code command (not `Both`).
pub fn integration_status(home: &Path, kind: IntegrationKind, dev: bool) -> IntegrationStatus {
    let path = integration_path(home, kind, dev);
    let file = if kind == IntegrationKind::Claude { path.clone() } else { path.join("SKILL.md") };
    if std::fs::symlink_metadata(&path).is_err() {
        return IntegrationStatus::NotInstalled;
    }
    let ours = if kind == IntegrationKind::Claude { is_track_command(&file) } else { is_track_skill(&file, skill_name(dev)) };
    if !ours {
        return IntegrationStatus::Conflict(format!("同じ名前の別のものがあります: {}", path.display()));
    }
    match std::fs::read_to_string(&file) {
        Ok(text) if text == expected_text(kind, dev) => IntegrationStatus::Installed,
        _ => IntegrationStatus::Outdated,
    }
}

/// Removes the Codex skill folder or the Claude Code command, only when it is Track's.
pub fn uninstall_integration_in(home: &Path, kind: IntegrationKind, dev: bool) -> Result<PathBuf> {
    let path = integration_path(home, kind, dev);
    match integration_status(home, kind, dev) {
        IntegrationStatus::NotInstalled => Err(fail(format!("インストールされていません: {}", path.display()))),
        IntegrationStatus::Conflict(message) => Err(fail(message)),
        IntegrationStatus::Installed | IntegrationStatus::Outdated => {
            let meta = std::fs::symlink_metadata(&path)?;
            if meta.file_type().is_symlink() || meta.is_file() {
                std::fs::remove_file(&path)?;
            } else {
                std::fs::remove_dir_all(&path)?;
            }
            Ok(path)
        }
    }
}

/// The AI tools whose Track skill is installed but older than this version's text.
pub fn outdated_integrations(home: &Path, dev: bool) -> Vec<IntegrationKind> {
    [IntegrationKind::Codex, IntegrationKind::Claude].into_iter().filter(|&k| integration_status(home, k, dev) == IntegrationStatus::Outdated).collect()
}
