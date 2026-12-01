// SPDX-License-Identifier: GPL-3.0-only

//! The AI coding assistants' usage limits, as CodexBar shows them: Claude
//! Code's and Codex's session and weekly windows. Read only from what the
//! tools themselves write on this computer: no sign-in of theirs is read,
//! nothing is asked of their makers' servers.
//!
//! - Codex writes its limits into its session logs as it works.
//! - Claude Code hands them to its status line command; one line in its
//!   settings keeps a copy for Orbit (see the README):
//!   `tee ~/.claude/orbit-status.json | <the status line as it was>`.

use std::process::Stdio;

use jiff::Timestamp;
use serde_json::Value;
use tokio::io::AsyncWriteExt;

pub const CLAUDE_COMMAND: &str = "umask 077; tee ~/.claude/orbit-status.json >/dev/null";

pub const CLAUDE_SNIPPET: &str = r#""statusLine": {
  "type": "command",
  "command": "umask 077; tee ~/.claude/orbit-status.json >/dev/null"
}"#;

#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub claude: ClaudeStatus,
    pub codex: CodexStatus,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ClaudeStatus {
    Active(Provider),
    Configured,
    NeedsSetup { has_existing_status_line: bool },
    NotFound,
}

#[derive(Debug, Clone, PartialEq)]
pub enum CodexStatus {
    Active(Provider),
    Waiting,
    NotFound,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Window {
    /// The rolling few hours (5 for both).
    Session,
    Weekly,
    /// A weekly allowance for one model ("Opus").
    Model(String),
}

#[derive(Debug, Clone, PartialEq)]
pub struct Limit {
    pub window: Window,
    /// 0..100
    pub percent: f32,
    pub resets: Option<Timestamp>,
    /// Near the limit.
    pub severe: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Provider {
    pub name: &'static str,
    pub limits: Vec<Limit>,
}

impl Provider {
    /// What the panel shows: the session window, or else the first.
    pub fn headline(&self) -> Option<&Limit> {
        self.limits.iter().find(|l| l.window == Window::Session).or(self.limits.first())
    }
}

/// The output of a script run on the host, in the user's home (a Flatpak
/// doesn't see it); nothing for no output.
async fn home(script: &str, arg: &str) -> Option<String> {
    crate::host::output("sh", &["-c", script, "sh", arg], 5).await.ok().filter(|t| !t.trim().is_empty())
}

/// Every assistant that has told its limits, with them.
pub async fn read() -> Vec<Provider> {
    let (claude, codex) = tokio::join!(claude(), codex());
    claude.into_iter().chain(codex).filter(|p| !p.limits.is_empty()).collect()
}

/// Inspects Claude Code and Codex state on the host.
pub async fn probe() -> Status {
    let (claude, codex) = tokio::join!(probe_claude(), probe_codex());
    Status { claude, codex }
}

async fn probe_claude() -> ClaudeStatus {
    if let Some(p) = claude().await
        && !p.limits.is_empty()
    {
        return ClaudeStatus::Active(p);
    }
    let script = r#"if [ -f "$HOME/.claude/settings.json" ]; then printf 'FILE\n'; cat "$HOME/.claude/settings.json"; elif [ -d "$HOME/.claude" ]; then printf 'DIR\n'; fi"#;
    match home(script, "").await {
        Some(out) if out.starts_with("FILE\n") => claude_settings_state(&out["FILE\n".len()..]),
        Some(out) if out.starts_with("DIR") => ClaudeStatus::NeedsSetup { has_existing_status_line: false },
        _ => ClaudeStatus::NotFound,
    }
}

fn claude_settings_state(raw: &str) -> ClaudeStatus {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return ClaudeStatus::NeedsSetup { has_existing_status_line: false };
    };
    match val["statusLine"]["command"].as_str() {
        Some(cmd) if cmd.contains("orbit-status.json") => ClaudeStatus::Configured,
        Some(cmd) if !cmd.trim().is_empty() => ClaudeStatus::NeedsSetup { has_existing_status_line: true },
        _ => ClaudeStatus::NeedsSetup { has_existing_status_line: false },
    }
}

async fn probe_codex() -> CodexStatus {
    if let Some(p) = codex().await
        && !p.limits.is_empty()
    {
        return CodexStatus::Active(p);
    }
    if home(r#"test -d "$HOME/.codex" && echo YES"#, "").await.is_some() {
        CodexStatus::Waiting
    } else {
        CodexStatus::NotFound
    }
}

/// Safely adds or wraps Orbit's status line copy command in `~/.claude/settings.json`.
pub async fn setup_claude() -> Result<(), String> {
    // Told apart: no file yet, and a file that couldn't be read (no right to,
    // or too slow), which must never be taken for none and written over.
    let read = r#"f="$HOME/.claude/settings.json"; if [ -e "$f" ]; then printf 'FILE\n'; cat "$f"; else printf 'NONE\n'; fi"#;
    let out = home(read, "").await.ok_or("~/.claude/settings.json could not be read; add the snippet manually.")?;
    let existing = match out.split_once('\n') {
        Some(("FILE", rest)) => Some(rest),
        Some(("NONE", _)) | None if out.trim() == "NONE" => None,
        _ => return Err("~/.claude/settings.json could not be read; add the snippet manually.".into()),
    };
    let patched = patch_claude_settings(existing)?;
    write_claude_settings(&patched).await
}

fn patch_claude_settings(existing: Option<&str>) -> Result<String, String> {
    let mut root = match existing.map(str::trim).filter(|s| !s.is_empty()) {
        None => serde_json::json!({}),
        Some(s) => serde_json::from_str::<Value>(s)
            .map_err(|err| format!("~/.claude/settings.json is not valid JSON ({err}); add the snippet manually."))?,
    };
    let obj = root
        .as_object_mut()
        .ok_or_else(|| "~/.claude/settings.json is not a JSON object; add the snippet manually.".to_string())?;
    match obj.get_mut("statusLine") {
        None | Some(Value::Null) => {
            obj.insert(
                "statusLine".into(),
                serde_json::json!({ "type": "command", "command": CLAUDE_COMMAND }),
            );
        }
        Some(Value::Object(sl)) => {
            if let Some(kind) = sl.get("type").and_then(Value::as_str)
                && kind != "command"
            {
                return Err(format!("Unsupported statusLine type \"{kind}\" in ~/.claude/settings.json; add the snippet manually."));
            }
            let cmd = sl.get("command").and_then(Value::as_str).unwrap_or("").trim().to_string();
            if !cmd.contains("orbit-status.json") {
                let next_cmd = if cmd.is_empty() {
                    CLAUDE_COMMAND.to_string()
                } else if !cmd.contains([';', '&', '|', '\n']) {
                    format!("umask 077; tee ~/.claude/orbit-status.json | {cmd}")
                } else {
                    format!("umask 077; tee ~/.claude/orbit-status.json | ( {cmd} )")
                };
                sl.insert("type".into(), Value::String("command".into()));
                sl.insert("command".into(), Value::String(next_cmd));
            }
        }
        Some(_) => {
            return Err("Unexpected statusLine format in ~/.claude/settings.json; add the snippet manually.".to_string());
        }
    }
    let mut out = serde_json::to_string_pretty(&root).map_err(|err| err.to_string())?;
    out.push('\n');
    Ok(out)
}

async fn write_claude_settings(content: &str) -> Result<(), String> {
    // Into the file a link points to (dotfiles), not over the link; next to
    // it first, then moved in whole.
    let script = r#"mkdir -p "$HOME/.claude" && f=$(readlink -f "$HOME/.claude/settings.json") && tmp=$(mktemp "$f.orbit.XXXXXX") && { cat > "$tmp" && chmod 600 "$tmp" && mv -f "$tmp" "$f" || { rm -f "$tmp"; exit 1; }; }"#;
    let mut child = crate::host::command("sh")
        .args(["-c", script])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .map_err(|err| format!("sh: {err}"))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin.write_all(content.as_bytes()).await.map_err(|err| format!("write: {err}"))?;
        stdin.shutdown().await.map_err(|err| format!("write: {err}"))?;
    }
    match tokio::time::timeout(std::time::Duration::from_secs(5), child.wait_with_output()).await {
        Ok(Ok(out)) if out.status.success() => Ok(()),
        Ok(Ok(out)) => {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            Err(if err.is_empty() { "Failed to write ~/.claude/settings.json".into() } else { err })
        }
        Ok(Err(err)) => Err(format!("sh: {err}")),
        Err(_) => Err("Timed out writing ~/.claude/settings.json".into()),
    }
}

/// A window as last told; one whose reset has passed since starts over.
fn limit(window: Window, percent: f64, resets: Option<Timestamp>) -> Limit {
    let over = resets.is_some_and(|r| r <= Timestamp::now());
    let percent = if over { 0.0 } else { percent.clamp(0.0, 100.0) as f32 };
    Limit { window, percent, resets: resets.filter(|_| !over), severe: percent >= 90.0 }
}

fn title(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

// ---------------------------------------------------------------- Claude

async fn claude() -> Option<Provider> {
    let status = home(r#"test -f "$HOME/$1" && head -c 65536 "$HOME/$1""#, ".claude/orbit-status.json").await?;
    let status: Value = serde_json::from_str(&status).ok()?;
    Some(Provider { name: "Claude", limits: claude_limits(&status["rate_limits"]) })
}

/// The status line's `rate_limits`: {"five_hour", "seven_day", (a model's
/// own week) "seven_day_opus"…: {"used_percentage", "resets_at" (Unix
/// seconds)}}; a window is left out until used.
fn claude_limits(limits: &Value) -> Vec<Limit> {
    let mut found: Vec<Limit> = limits
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, w)| {
            let window = match key.as_str() {
                "five_hour" => Window::Session,
                "seven_day" => Window::Weekly,
                other => Window::Model(title(other.strip_prefix("seven_day_")?)),
            };
            let resets = w["resets_at"].as_i64().and_then(|s| Timestamp::from_second(s).ok());
            Some(limit(window, w["used_percentage"].as_f64()?, resets))
        })
        .collect();
    found.sort_by_key(|l| match l.window {
        Window::Session => 0,
        Window::Weekly => 1,
        Window::Model(_) => 2,
    });
    found
}

// ---------------------------------------------------------------- Codex

async fn codex() -> Option<Provider> {
    // The latest of the recent sessions that has told its limits.
    let script = r#"for f in $(ls -t "$HOME"/.codex/sessions/*/*/*/rollout-*.jsonl 2>/dev/null | head -n 5); do
        line=$(grep -F '"rate_limits":{' "$f" | tail -n 1)
        [ -n "$line" ] && { printf '%s' "$line" | head -c 65536; exit 0; }
    done"#;
    let line: Value = serde_json::from_str(&home(script, "").await?).ok()?;
    Some(Provider { name: "Codex", limits: codex_limits(&line) })
}

/// A session log's line: {"timestamp", "payload": {"rate_limits":
/// {"primary", "secondary": {"used_percent", "window_minutes", "resets_at"
/// (Unix seconds), or before that "resets_in_seconds" (from the line's
/// time)}}}}.
fn codex_limits(line: &Value) -> Vec<Limit> {
    let at = line["timestamp"].as_str().and_then(|t| t.parse::<Timestamp>().ok());
    ["primary", "secondary"]
        .iter()
        .filter_map(|key| {
            let w = &line["payload"]["rate_limits"][key];
            let percent = w["used_percent"].as_f64()?;
            // Up to a day long: the session; longer: the week.
            let window = if w["window_minutes"].as_i64().unwrap_or(0) <= 1440 { Window::Session } else { Window::Weekly };
            let resets = match w["resets_at"].as_i64() {
                Some(s) => Timestamp::from_second(s).ok(),
                None => at.zip(w["resets_in_seconds"].as_i64()).and_then(|(at, s)| at.checked_add(jiff::SignedDuration::from_secs(s)).ok()),
            };
            Some(limit(window, percent, resets))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_claude() {
        let status: Value = serde_json::from_str(
            r#"{"model":{"id":"x"},"rate_limits":{"seven_day":{"used_percentage":91.5,"resets_at":4102444800},
                "five_hour":{"used_percentage":23.5,"resets_at":4102444800},
                "seven_day_opus":{"used_percentage":38,"resets_at":1000},
                "spend_limit":{"used_percentage":62.8,"resets_at":4102444800}}}"#,
        )
        .unwrap();
        let limits = claude_limits(&status["rate_limits"]);
        assert_eq!(limits.iter().map(|l| l.window.clone()).collect::<Vec<_>>(), [Window::Session, Window::Weekly, Window::Model("Opus".into())]);
        assert_eq!((limits[0].percent, limits[0].severe, limits[1].severe), (23.5, false, true));
        // Its reset long past: started over.
        assert_eq!((limits[2].percent, limits[2].resets), (0.0, None));
        assert!(claude_limits(&Value::Null).is_empty());
    }

    #[test]
    fn reads_codex() {
        let line: Value = serde_json::from_str(
            r#"{"timestamp":"2099-01-01T00:00:00Z","type":"event_msg","payload":{"type":"token_count","rate_limits":{
                "primary":{"used_percent":12,"window_minutes":300,"resets_in_seconds":600},
                "secondary":{"used_percent":95,"window_minutes":10080,"resets_at":4102444800}}}}"#,
        )
        .unwrap();
        let limits = codex_limits(&line);
        assert_eq!(limits.iter().map(|l| l.window.clone()).collect::<Vec<_>>(), [Window::Session, Window::Weekly]);
        assert_eq!(limits[0].resets, Some("2099-01-01T00:10:00Z".parse().unwrap()));
        assert!(limits[1].severe && !limits[0].severe);
    }

    #[test]
    fn patches_claude_settings() {
        let fresh: Value = serde_json::from_str(&patch_claude_settings(None).unwrap()).unwrap();
        assert_eq!(fresh["statusLine"]["type"], "command");
        assert_eq!(fresh["statusLine"]["command"], CLAUDE_COMMAND);

        let without: Value = serde_json::from_str(&patch_claude_settings(Some(r#"{"theme":"dark"}"#)).unwrap()).unwrap();
        assert_eq!(without["theme"], "dark");
        assert_eq!(without["statusLine"]["command"], CLAUDE_COMMAND);

        let simple: Value = serde_json::from_str(
            &patch_claude_settings(Some(r#"{"statusLine":{"type":"command","command":"my-status","padding":0}}"#)).unwrap(),
        )
        .unwrap();
        assert_eq!(simple["statusLine"]["padding"], 0);
        assert_eq!(simple["statusLine"]["command"], "umask 077; tee ~/.claude/orbit-status.json | my-status");

        let compound: Value = serde_json::from_str(
            &patch_claude_settings(Some(r#"{"statusLine":{"type":"command","command":"foo && bar"}}"#)).unwrap(),
        )
        .unwrap();
        assert_eq!(compound["statusLine"]["command"], "umask 077; tee ~/.claude/orbit-status.json | ( foo && bar )");

        let already: Value = serde_json::from_str(
            &patch_claude_settings(Some(r#"{"statusLine":{"type":"command","command":"tee ~/.claude/orbit-status.json | my-status"}}"#))
                .unwrap(),
        )
        .unwrap();
        assert_eq!(already["statusLine"]["command"], "tee ~/.claude/orbit-status.json | my-status");

        assert!(patch_claude_settings(Some("{bad json")).is_err());
        assert!(patch_claude_settings(Some(r#"{"statusLine":{"type":"script","command":"x"}}"#)).is_err());
    }

    #[test]
    fn classifies_claude_settings_state() {
        assert_eq!(
            claude_settings_state(r#"{"statusLine":{"type":"command","command":"umask 077; tee ~/.claude/orbit-status.json >/dev/null"}}"#),
            ClaudeStatus::Configured
        );
        assert_eq!(
            claude_settings_state(r#"{"statusLine":{"type":"command","command":"my-status"}}"#),
            ClaudeStatus::NeedsSetup { has_existing_status_line: true }
        );
        assert_eq!(
            claude_settings_state(r#"{"theme":"dark"}"#),
            ClaudeStatus::NeedsSetup { has_existing_status_line: false }
        );
        assert_eq!(
            claude_settings_state("{bad json"),
            ClaudeStatus::NeedsSetup { has_existing_status_line: false }
        );
    }
}
