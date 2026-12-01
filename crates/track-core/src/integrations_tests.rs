use crate::integrations::*;
use crate::runtime::write_runtime;

#[test]
fn runtime_written_atomically_0600() {
    let dir = tempfile::tempdir().unwrap();
    let cli = std::path::Path::new("/Applications/Track.app/Contents/MacOS/track-cli");
    let path = write_runtime(dir.path(), cli).unwrap();
    assert_eq!(path, dir.path().join("runtime.json"));
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(v["pid"], std::process::id());
    assert_eq!(v["cliPath"], cli.to_str().unwrap());
    assert_eq!(v["dbPath"], dir.path().join("track.db").to_str().unwrap());
    assert!(v["startedAt"].as_str().unwrap().ends_with('Z'));
    assert!(v.get("apiBase").is_none());
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
    }
    // Rewriting leaves no temporary files behind.
    write_runtime(dir.path(), cli).unwrap();
    let names: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, vec![std::ffi::OsString::from("runtime.json")]);
}

#[test]
fn installs_dev_skill_under_track_dev() {
    let home = tempfile::tempdir().unwrap();
    let paths = install_integrations_in(home.path(), IntegrationKind::Both, true).unwrap();
    let skill_dir = home.path().join(".codex/skills/track-dev");
    let command = home.path().join(".claude/commands/track-dev.md");
    assert_eq!(paths, vec![skill_dir.clone(), command.clone()]);
    let skill = std::fs::read_to_string(skill_dir.join("SKILL.md")).unwrap();
    assert!(skill.lines().any(|l| l == "name: track-dev"));
    assert!(skill.contains(&find_cli(true)), "{skill}");
    assert!(skill.contains(&call(true, "prepare")));
    assert!(!skill.contains("~/.track/runtime.json") && !skill.contains(r"\Track\runtime.json"), "only the copy DB's runtime.json");
    assert!(!skill.contains("network_error"), "HTTP-era errors are rewritten");
    let yaml = std::fs::read_to_string(skill_dir.join("agents/openai.yaml")).unwrap();
    assert!(yaml.contains("$track-dev を使って"));
    let cmd = std::fs::read_to_string(&command).unwrap();
    assert!(cmd.contains("# /track-dev"));
    assert!(cmd.contains("<!-- track:claude-command:v1 -->"));
    assert!(cmd.contains(&call(true, "create")));
    // Installing again replaces our own files.
    install_integrations_in(home.path(), IntegrationKind::Both, true).unwrap();
}

#[test]
fn production_text_keeps_track_names() {
    let home = tempfile::tempdir().unwrap();
    install_integrations_in(home.path(), IntegrationKind::Codex, false).unwrap();
    let skill = std::fs::read_to_string(home.path().join(".codex/skills/track/SKILL.md")).unwrap();
    assert!(skill.lines().any(|l| l == "name: track"));
    assert!(skill.contains(&format!("{}\n   {}", find_cli(false), call(false, "prepare"))), "{skill}");
    assert!(skill.contains("Trackアプリを起動しておく必要はない"));
    for stale in ["network_error", "unexpected_response", "通信エラー時", "APIから", "ローカル通信"] {
        assert!(!skill.contains(stale), "{stale} is rewritten");
        assert!(!adapt(include_str!("../../../integrations/claude/track.md"), false).contains(stale), "{stale} is rewritten in the command");
    }
    assert!(!home.path().join(".claude/commands/track.md").exists(), "only the chosen kind is installed");
}

#[test]
fn never_touches_real_track_skill_in_dev() {
    let home = tempfile::tempdir().unwrap();
    let real_skill = home.path().join(".codex/skills/track/SKILL.md");
    let real_cmd = home.path().join(".claude/commands/track.md");
    std::fs::create_dir_all(real_skill.parent().unwrap()).unwrap();
    std::fs::create_dir_all(real_cmd.parent().unwrap()).unwrap();
    std::fs::write(&real_skill, "---\nname: track\n---\n本物").unwrap();
    std::fs::write(&real_cmd, "<!-- track:claude-command:v1 -->\n本物").unwrap();
    install_integrations_in(home.path(), IntegrationKind::Both, true).unwrap();
    assert_eq!(std::fs::read_to_string(&real_skill).unwrap(), "---\nname: track\n---\n本物");
    assert_eq!(std::fs::read_to_string(&real_cmd).unwrap(), "<!-- track:claude-command:v1 -->\n本物");
}

#[test]
fn refuses_to_overwrite_unrelated_files() {
    let home = tempfile::tempdir().unwrap();
    let other = home.path().join(".codex/skills/track-dev/SKILL.md");
    std::fs::create_dir_all(other.parent().unwrap()).unwrap();
    std::fs::write(&other, "---\nname: something-else\n---\n").unwrap();
    let err = install_integrations_in(home.path(), IntegrationKind::Both, true).unwrap_err();
    assert!(err.to_string().contains("同名のCodexスキルが既にあります"), "{err}");
    assert_eq!(std::fs::read_to_string(&other).unwrap(), "---\nname: something-else\n---\n");
    assert!(!home.path().join(".claude/commands/track-dev.md").exists(), "nothing is written when validation fails");

    let home = tempfile::tempdir().unwrap();
    let cmd = home.path().join(".claude/commands/track-dev.md");
    std::fs::create_dir_all(cmd.parent().unwrap()).unwrap();
    std::fs::write(&cmd, "# my own command").unwrap();
    let err = install_integrations_in(home.path(), IntegrationKind::Claude, true).unwrap_err();
    assert!(err.to_string().contains("同名のClaude Codeコマンドが既にあります"), "{err}");

    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join(".codex/skills/track-dev");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("notes.txt"), "x").unwrap();
    assert!(install_integrations_in(home.path(), IntegrationKind::Codex, true).unwrap_err().to_string().contains("空ではないCodexスキルフォルダ"));
}

#[test]
fn installed_texts_include_editing_section() {
    let home = tempfile::tempdir().unwrap();
    install_integrations_in(home.path(), IntegrationKind::Both, true).unwrap();
    let skill = std::fs::read_to_string(home.path().join(".codex/skills/track-dev/SKILL.md")).unwrap();
    let cmd = std::fs::read_to_string(home.path().join(".claude/commands/track-dev.md")).unwrap();
    for text in [&skill, &cmd] {
        assert!(text.contains("## 稼働・プロジェクトの編集と取り消し"));
        assert!(text.contains(&call(true, "update")));
        assert!(text.contains(&call(true, "undo")));
        assert!(text.contains("--confirmed"));
        assert!(text.contains("付け替え"), "description mentions editing");
    }
    assert!(skill.contains("--source codex"));
    assert!(cmd.contains("--source claude"));
    let yaml = std::fs::read_to_string(home.path().join(".codex/skills/track-dev/agents/openai.yaml")).unwrap();
    assert!(!yaml.contains("## 稼働"), "not appended to the agent yaml");

    let prod = tempfile::tempdir().unwrap();
    install_integrations_in(prod.path(), IntegrationKind::Codex, false).unwrap();
    let skill = std::fs::read_to_string(prod.path().join(".codex/skills/track/SKILL.md")).unwrap();
    assert!(skill.contains(&call(false, "undo")) && !skill.contains(".track-gpui") && !skill.contains("Track-gpui"));
}

#[test]
fn status_follows_install_edit_and_uninstall() {
    let home = tempfile::tempdir().unwrap();
    for kind in [IntegrationKind::Codex, IntegrationKind::Claude] {
        assert_eq!(integration_status(home.path(), kind, true), IntegrationStatus::NotInstalled, "{kind:?}");
        install_integrations_in(home.path(), kind, true).unwrap();
        assert_eq!(integration_status(home.path(), kind, true), IntegrationStatus::Installed, "{kind:?}");
    }
    // An older text (ours, but not what this version would write) is out of date.
    let skill = home.path().join(".codex/skills/track-dev/SKILL.md");
    std::fs::write(&skill, "---\nname: track-dev\n---\n古い文面\n").unwrap();
    assert_eq!(integration_status(home.path(), IntegrationKind::Codex, true), IntegrationStatus::Outdated);
    // Uninstalling removes only ours.
    let removed = uninstall_integration_in(home.path(), IntegrationKind::Codex, true).unwrap();
    assert_eq!(removed, home.path().join(".codex/skills/track-dev"));
    assert!(!removed.exists());
    assert_eq!(integration_status(home.path(), IntegrationKind::Codex, true), IntegrationStatus::NotInstalled);
    uninstall_integration_in(home.path(), IntegrationKind::Claude, true).unwrap();
    assert!(!home.path().join(".claude/commands/track-dev.md").exists());
    assert!(home.path().join(".claude/commands").is_dir(), "the commands folder itself stays");
}

#[test]
fn someone_elses_files_are_reported_and_never_removed() {
    let home = tempfile::tempdir().unwrap();
    let cmd = home.path().join(".claude/commands/track-dev.md");
    std::fs::create_dir_all(cmd.parent().unwrap()).unwrap();
    std::fs::write(&cmd, "# 別のコマンド\n").unwrap();
    assert!(matches!(integration_status(home.path(), IntegrationKind::Claude, true), IntegrationStatus::Conflict(_)));
    assert!(uninstall_integration_in(home.path(), IntegrationKind::Claude, true).is_err());
    assert!(cmd.exists(), "left alone");
    assert!(uninstall_integration_in(home.path(), IntegrationKind::Codex, true).is_err(), "nothing to uninstall");
}

#[test]
fn outdated_lists_only_old_track_skills() {
    let home = tempfile::tempdir().unwrap();
    assert!(outdated_integrations(home.path(), true).is_empty(), "nothing installed");
    install_integrations_in(home.path(), IntegrationKind::Codex, true).unwrap();
    install_integrations_in(home.path(), IntegrationKind::Claude, true).unwrap();
    assert!(outdated_integrations(home.path(), true).is_empty(), "both current");
    std::fs::write(home.path().join(".claude/commands/track-dev.md"), "<!-- track:claude-command:v1 -->\n# /track-dev 古い文面\n").unwrap();
    assert_eq!(outdated_integrations(home.path(), true), vec![IntegrationKind::Claude]);
}

/// The line that finds the CLI in this platform's texts (`dev`: the copy's runtime.json).
fn find_cli(dev: bool) -> String {
    match (cfg!(windows), dev) {
        (true, false) => r#"$TRACK_CLI = (Get-Content -Raw "$env:APPDATA\Track\runtime.json" | ConvertFrom-Json).cliPath"#.into(),
        (true, true) => r#"$TRACK_CLI = (Get-Content -Raw "$env:APPDATA\Track-gpui\runtime.json" | ConvertFrom-Json).cliPath"#.into(),
        (false, false) => "TRACK_CLI=$(/usr/bin/plutil -extract cliPath raw ~/.track/runtime.json)".into(),
        (false, true) => "TRACK_CLI=$(/usr/bin/plutil -extract cliPath raw \"$HOME/.track-gpui/runtime.json\")".into(),
    }
}

/// A CLI call in this platform's texts (`dev`: pointed at the copy DB).
fn call(dev: bool, args: &str) -> String {
    match (cfg!(windows), dev) {
        (true, false) => format!("& $TRACK_CLI {args}"),
        (true, true) => format!(r#"$env:TRACK_DATA_DIR = "$env:APPDATA\Track-gpui"; & $TRACK_CLI {args}"#),
        (false, false) => format!("\"$TRACK_CLI\" {args}"),
        (false, true) => format!("TRACK_DATA_DIR=\"$HOME/.track-gpui\" \"$TRACK_CLI\" {args}"),
    }
}

/// Windows texts are PowerShell: no bash, plutil or `~/.track` left, `&` calls, backtick
/// continuations, and the Claude command may use the PowerShell tool.
#[test]
fn windows_texts_are_powershell() {
    let command = adapt_for(&super::integrations::claude_command_with_editing(), false, true);
    let skill = adapt_for(&super::integrations::codex_skill_with_editing(), false, true);
    for text in [&command, &skill] {
        for mac in ["```bash", "plutil", "~/.track", "\"$TRACK_CLI\""] {
            assert!(!text.contains(mac), "{mac} left in:\n{text}");
        }
        assert!(text.contains("```powershell"));
        assert!(text.contains(r#"$TRACK_CLI = (Get-Content -Raw "$env:APPDATA\Track\runtime.json" | ConvertFrom-Json).cliPath"#));
        assert!(text.contains("& $TRACK_CLI prepare"));
        assert!(text.contains("& $TRACK_CLI create `\n"), "continued with a backtick");
        assert!(!text.lines().any(|l| l.ends_with(" \\")), "no bash continuations");
    }
    assert!(command.contains("allowed-tools: Bash, PowerShell, AskUserQuestion"));
    assert!(skill.contains("```json"), "other code blocks stay");

    let dev = adapt_for(&super::integrations::codex_skill_with_editing(), true, true);
    assert!(dev.contains(r#"(Get-Content -Raw "$env:APPDATA\Track-gpui\runtime.json" | ConvertFrom-Json).cliPath"#));
    assert!(dev.contains(r#"$env:TRACK_DATA_DIR = "$env:APPDATA\Track-gpui"; & $TRACK_CLI undo"#));
    assert!(!dev.contains(r"\Track\runtime.json"));
}

/// The macOS texts don't change with the Windows work.
#[test]
fn mac_texts_stay_bash() {
    let skill = adapt_for(&super::integrations::codex_skill_with_editing(), false, false);
    assert!(skill.contains("```bash\n   TRACK_CLI=$(/usr/bin/plutil -extract cliPath raw ~/.track/runtime.json)\n   \"$TRACK_CLI\" prepare"));
    assert!(skill.contains("\"$TRACK_CLI\" create \\\n"), "continued with a backslash");
    assert!(!skill.contains("powershell") && !skill.contains("$env:"));
}
