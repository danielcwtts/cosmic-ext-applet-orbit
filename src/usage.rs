// SPDX-License-Identifier: GPL-3.0-only

//! The AI coding assistants' usage limits, as CodexBar shows them: Claude
//! Code's, Codex's and Antigravity's session and weekly windows.
//!
//! - Claude Code's are asked of Anthropic, as its own usage page does, with
//!   the sign-in it saved (`~/.claude/.credentials.json`). Nothing else
//!   would be current: the VS Code extension and the desktop app keep them
//!   to themselves. The token is never renewed here (that would sign
//!   Claude Code out), only read, and goes from the file to curl on the
//!   host without passing through Orbit or any command line.
//! - Offline, or with the token run out, the newer of two copies on this
//!   computer stands in: the status line's (below) and Claude Code's cache
//!   (`cachedUsageUtilization` in `~/.claude.json`), saved now and then.
//! - Codex writes its limits into its session logs as it works.
//! - Claude Code's and Antigravity's CLI (`agy`) hand them to their status
//!   line command; one line in their settings keeps a copy for Orbit (see
//!   the README): `tee ~/.claude/orbit-status.json | <the status line as it
//!   was>`. Only their terminal interfaces run a status line, though.

use std::process::Stdio;

use jiff::Timestamp;
use serde_json::Value;
use tokio::io::AsyncWriteExt;

/// An assistant whose limits come through its status line command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Claude,
    Antigravity,
}

impl Tool {
    /// Its settings folder, from the home folder.
    fn dir(self) -> &'static str {
        match self {
            Tool::Claude => ".claude",
            Tool::Antigravity => ".gemini/antigravity-cli",
        }
    }

    /// The status line command that keeps Orbit's copy.
    pub fn command(self) -> &'static str {
        match self {
            Tool::Claude => "umask 077; tee ~/.claude/orbit-status.json >/dev/null",
            Tool::Antigravity => "umask 077; tee ~/.gemini/antigravity-cli/orbit-status.json >/dev/null",
        }
    }

    /// What to add to its settings by hand.
    pub fn snippet(self) -> String {
        format!("\"statusLine\": {{\n  \"type\": \"command\",\n  \"command\": \"{}\"\n}}", self.command())
    }

    fn settings_path(self) -> String {
        format!("~/{}/settings.json", self.dir())
    }

    async fn read(self) -> Option<Provider> {
        match self {
            Tool::Claude => claude().await,
            Tool::Antigravity => antigravity().await,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub claude: LineStatus,
    pub antigravity: LineStatus,
    pub codex: CodexStatus,
}

/// Where an assistant read through its status line stands.
#[derive(Debug, Clone, PartialEq)]
pub enum LineStatus {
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
    /// A few hours' allowance for one model (Antigravity's for Claude).
    ModelSession(String),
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
    let (claude, codex, antigravity) = tokio::join!(claude(), codex(), antigravity());
    claude.into_iter().chain(codex).chain(antigravity).filter(|p| !p.limits.is_empty()).collect()
}

/// Inspects Claude Code, Antigravity and Codex state on the host.
pub async fn probe() -> Status {
    let (claude, antigravity, codex) = tokio::join!(probe_line(Tool::Claude), probe_line(Tool::Antigravity), probe_codex());
    Status { claude, antigravity, codex }
}

async fn probe_line(tool: Tool) -> LineStatus {
    if let Some(p) = tool.read().await
        && !p.limits.is_empty()
    {
        return LineStatus::Active(p);
    }
    let script = r#"if [ -f "$HOME/$1/settings.json" ]; then printf 'FILE\n'; cat "$HOME/$1/settings.json"; elif [ -d "$HOME/$1" ]; then printf 'DIR\n'; fi"#;
    match home(script, tool.dir()).await {
        Some(out) if out.starts_with("FILE\n") => settings_state(&out["FILE\n".len()..]),
        Some(out) if out.starts_with("DIR") => LineStatus::NeedsSetup { has_existing_status_line: false },
        _ => LineStatus::NotFound,
    }
}

fn settings_state(raw: &str) -> LineStatus {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return LineStatus::NeedsSetup { has_existing_status_line: false };
    };
    match val["statusLine"]["command"].as_str() {
        Some(cmd) if cmd.contains("orbit-status.json") => LineStatus::Configured,
        Some(cmd) if !cmd.trim().is_empty() => LineStatus::NeedsSetup { has_existing_status_line: true },
        _ => LineStatus::NeedsSetup { has_existing_status_line: false },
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

/// Safely adds or wraps Orbit's status line copy command in the tool's
/// `settings.json`.
pub async fn setup(tool: Tool) -> Result<(), String> {
    // Told apart: no file yet, and a file that couldn't be read (no right to,
    // or too slow), which must never be taken for none and written over.
    let unread = || format!("{} could not be read; add the snippet manually.", tool.settings_path());
    let read = r#"f="$HOME/$1/settings.json"; if [ -e "$f" ]; then printf 'FILE\n'; cat "$f"; else printf 'NONE\n'; fi"#;
    let out = home(read, tool.dir()).await.ok_or_else(unread)?;
    let existing = match out.split_once('\n') {
        Some(("FILE", rest)) => Some(rest),
        Some(("NONE", _)) | None if out.trim() == "NONE" => None,
        _ => return Err(unread()),
    };
    let patched = patch_settings(tool, existing)?;
    write_settings(tool, &patched).await
}

fn patch_settings(tool: Tool, existing: Option<&str>) -> Result<String, String> {
    let path = tool.settings_path();
    let mut root = match existing.map(str::trim).filter(|s| !s.is_empty()) {
        None => serde_json::json!({}),
        Some(s) => serde_json::from_str::<Value>(s).map_err(|err| format!("{path} is not valid JSON ({err}); add the snippet manually."))?,
    };
    let obj = root.as_object_mut().ok_or_else(|| format!("{path} is not a JSON object; add the snippet manually."))?;
    match obj.get_mut("statusLine") {
        None | Some(Value::Null) => {
            obj.insert(
                "statusLine".into(),
                serde_json::json!({ "type": "command", "command": tool.command() }),
            );
        }
        Some(Value::Object(sl)) => {
            if let Some(kind) = sl.get("type").and_then(Value::as_str)
                && kind != "command"
            {
                return Err(format!("Unsupported statusLine type \"{kind}\" in {path}; add the snippet manually."));
            }
            let cmd = sl.get("command").and_then(Value::as_str).unwrap_or("").trim().to_string();
            if !cmd.contains("orbit-status.json") {
                let tee = tool.command().trim_end_matches(" >/dev/null");
                let next_cmd = if cmd.is_empty() {
                    tool.command().to_string()
                } else if !cmd.contains([';', '&', '|', '\n']) {
                    format!("{tee} | {cmd}")
                } else {
                    format!("{tee} | ( {cmd} )")
                };
                sl.insert("type".into(), Value::String("command".into()));
                sl.insert("command".into(), Value::String(next_cmd));
            }
        }
        Some(_) => {
            return Err(format!("Unexpected statusLine format in {path}; add the snippet manually."));
        }
    }
    let mut out = serde_json::to_string_pretty(&root).map_err(|err| err.to_string())?;
    out.push('\n');
    Ok(out)
}

async fn write_settings(tool: Tool, content: &str) -> Result<(), String> {
    let path = tool.settings_path();
    // Into the file a link points to (dotfiles), not over the link; next to
    // it first, then moved in whole.
    let script = r#"mkdir -p "$HOME/$1" && f=$(readlink -f "$HOME/$1/settings.json") && tmp=$(mktemp "$f.orbit.XXXXXX") && { cat > "$tmp" && chmod 600 "$tmp" && mv -f "$tmp" "$f" || { rm -f "$tmp"; exit 1; }; }"#;
    let mut child = crate::host::command("sh")
        .args(["-c", script, "sh", tool.dir()])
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
            Err(if err.is_empty() { format!("Failed to write {path}") } else { err })
        }
        Ok(Err(err)) => Err(format!("sh: {err}")),
        Err(_) => Err(format!("Timed out writing {path}")),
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

/// Claude Code's usage page's request, with its saved sign-in; nothing
/// without one. The token goes to curl on its standard input.
const CLAUDE_USAGE: &str = r#"f="$HOME/.claude/.credentials.json"
[ -f "$f" ] || exit 0
token=$(sed -n 's/.*"accessToken"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' "$f" | head -n 1)
[ -n "$token" ] || exit 0
printf 'Authorization: Bearer %s\n' "$token" | curl -sf --proto =https --max-time 10 --max-filesize 1000000 \
    -H @- -H 'anthropic-beta: oauth-2025-04-20' https://api.anthropic.com/api/oauth/usage"#;

/// Anthropic's answer; or else the newer of the status line's copy and
/// Claude Code's own cache.
async fn claude() -> Option<Provider> {
    let (server, line, cache) = tokio::join!(
        crate::host::output("sh", &["-c", CLAUDE_USAGE], 15),
        // Its time (Unix seconds), then the copy.
        home(r#"f="$HOME/.claude/orbit-status.json"; test -f "$f" && { stat -c %Y "$f" 2>/dev/null || echo 0; } && head -c 65536 "$f""#, ""),
        home(r#"test -f "$HOME/.claude.json" && head -c 16777216 "$HOME/.claude.json""#, ""),
    );
    let line = line.and_then(|out| {
        let (at, json) = out.split_once('\n')?;
        Some((at.trim().parse::<i64>().ok()?, serde_json::from_str::<Value>(json).ok()?))
    });
    let cache = cache.and_then(|raw| serde_json::from_str::<Value>(&raw).ok()).map(|mut v| v["cachedUsageUtilization"].take());
    // The same as the cache's "utilization".
    let server = server.ok().and_then(|out| serde_json::from_str::<Value>(&out).ok()).map(|v| claude_limits(&v));
    match server {
        Some(limits) if !limits.is_empty() => Some(Provider { name: "Claude", limits }),
        _ => claude_newest(line, cache),
    }
}

/// From the status line's copy (with its time in Unix seconds) and the
/// cache: {"fetchedAtMs", "utilization": (as the status line's
/// `rate_limits`)}, whichever was written last.
fn claude_newest(line: Option<(i64, Value)>, cache: Option<Value>) -> Option<Provider> {
    let line = line.map(|(at, v)| (at.saturating_mul(1000), claude_limits(&v["rate_limits"])));
    let cache = cache.map(|c| (c["fetchedAtMs"].as_i64().unwrap_or(0), claude_limits(&c["utilization"])));
    let (_, limits) = [line, cache].into_iter().flatten().filter(|(_, l)| !l.is_empty()).max_by_key(|(at, _)| *at)?;
    Some(Provider { name: "Claude", limits })
}

/// The status line's `rate_limits`: {"five_hour", "seven_day", (a model's
/// own week) "seven_day_opus"…: {"used_percentage", "resets_at" (Unix
/// seconds)}}; a window is left out until used. The cache has the same
/// keys, with "utilization" and "resets_at" as RFC 3339, and more that
/// aren't models ("seven_day_oauth_apps").
fn claude_limits(limits: &Value) -> Vec<Limit> {
    let mut found: Vec<Limit> = limits
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(key, w)| {
            let window = match key.as_str() {
                "five_hour" => Window::Session,
                "seven_day" => Window::Weekly,
                other => match other.strip_prefix("seven_day_")? {
                    model @ ("opus" | "sonnet" | "haiku" | "fable") => Window::Model(title(model)),
                    _ => return None,
                },
            };
            let resets = match &w["resets_at"] {
                Value::String(at) => at.parse::<Timestamp>().ok(),
                at => at.as_i64().and_then(|s| Timestamp::from_second(s).ok()),
            };
            let percent = w["used_percentage"].as_f64().or_else(|| w["utilization"].as_f64())?;
            Some(limit(window, percent, resets))
        })
        .collect();
    found.sort_by_key(|l| match l.window {
        Window::Session => 0,
        Window::Weekly => 1,
        Window::Model(_) | Window::ModelSession(_) => 2,
    });
    found
}

// ---------------------------------------------------------------- Antigravity

async fn antigravity() -> Option<Provider> {
    let status = home(r#"test -f "$HOME/$1" && head -c 65536 "$HOME/$1""#, ".gemini/antigravity-cli/orbit-status.json").await?;
    let status: Value = serde_json::from_str(&status).ok()?;
    Some(Provider { name: "Antigravity", limits: antigravity_limits(&status["quota"]) })
}

/// The status line's `quota`: {"gemini-5h", "gemini-weekly", and for the
/// Claude models it also runs "3p-5h", "3p-weekly": {"remaining_fraction"
/// (0..1), "reset_time" (RFC 3339; the epoch until used)}}.
fn antigravity_limits(quota: &Value) -> Vec<Limit> {
    [
        ("gemini-5h", Window::Session),
        ("gemini-weekly", Window::Weekly),
        ("3p-5h", Window::ModelSession("Claude".into())),
        ("3p-weekly", Window::Model("Claude".into())),
    ]
    .into_iter()
    .filter_map(|(key, window)| {
        let w = &quota[key];
        let left = w["remaining_fraction"].as_f64()?;
        let resets = w["reset_time"].as_str().and_then(|t| t.parse::<Timestamp>().ok()).filter(|t| t.as_second() > 0);
        // The Claude models' windows only once used.
        if key.starts_with("3p") && resets.is_none() && left >= 1.0 {
            return None;
        }
        Some(limit(window, (1.0 - left) * 100.0, resets))
    })
    .collect()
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
    fn patches_settings() {
        let patch_claude_settings = |existing| patch_settings(Tool::Claude, existing);
        let fresh: Value = serde_json::from_str(&patch_claude_settings(None).unwrap()).unwrap();
        assert_eq!(fresh["statusLine"]["type"], "command");
        assert_eq!(fresh["statusLine"]["command"], Tool::Claude.command());

        let without: Value = serde_json::from_str(&patch_claude_settings(Some(r#"{"theme":"dark"}"#)).unwrap()).unwrap();
        assert_eq!(without["theme"], "dark");
        assert_eq!(without["statusLine"]["command"], Tool::Claude.command());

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

        let agy: Value = serde_json::from_str(
            &patch_settings(Tool::Antigravity, Some(r#"{"model":"x","statusLine":{"type":"command","command":"my-status"}}"#)).unwrap(),
        )
        .unwrap();
        assert_eq!(agy["model"], "x");
        assert_eq!(agy["statusLine"]["command"], "umask 077; tee ~/.gemini/antigravity-cli/orbit-status.json | my-status");
        assert!(Tool::Antigravity.snippet().contains(Tool::Antigravity.command()));
    }

    #[test]
    fn reads_claude_cache() {
        let cache: Value = serde_json::from_str(
            r#"{"fetchedAtMs":2000000,"utilization":{
                "five_hour":{"utilization":58,"resets_at":"2099-01-01T00:00:00.243275+00:00"},
                "seven_day":{"utilization":32,"resets_at":"2099-01-03T22:00:00+00:00"},
                "seven_day_opus":null,"seven_day_oauth_apps":{"utilization":5,"resets_at":null},"extra_usage":{"utilization":null}}}"#,
        )
        .unwrap();
        let from_cache = claude_newest(None, Some(cache.clone())).unwrap();
        assert_eq!(from_cache.limits.iter().map(|l| (l.window.clone(), l.percent)).collect::<Vec<_>>(), [(Window::Session, 58.0), (Window::Weekly, 32.0)]);
        assert_eq!(from_cache.limits[0].resets, Some("2099-01-01T00:00:00.243275Z".parse().unwrap()));

        let line: Value = serde_json::from_str(r#"{"rate_limits":{"five_hour":{"used_percentage":10,"resets_at":4102444800}}}"#).unwrap();
        // The status line's copy, written after the cache: it wins.
        assert_eq!(claude_newest(Some((2001, line.clone())), Some(cache.clone())).unwrap().limits[0].percent, 10.0);
        // Written before: the cache wins.
        assert_eq!(claude_newest(Some((1999, line)), Some(cache)).unwrap().limits[0].percent, 58.0);
        assert!(claude_newest(None, Some(Value::Null)).is_none());
    }

    #[test]
    fn reads_antigravity() {
        let status: Value = serde_json::from_str(
            r#"{"quota":{
                "3p-5h":{"remaining_fraction":1,"reset_time":"1970-01-01T00:00:00Z","reset_in_seconds":0},
                "3p-weekly":{"remaining_fraction":0.75,"reset_time":"2099-01-03T07:02:11Z","reset_in_seconds":100},
                "gemini-5h":{"remaining_fraction":0.8977943,"reset_time":"2099-01-01T07:28:29Z","reset_in_seconds":4641},
                "gemini-weekly":{"remaining_fraction":0.05,"reset_time":"2099-01-03T07:02:11Z","reset_in_seconds":175863}}}"#,
        )
        .unwrap();
        let limits = antigravity_limits(&status["quota"]);
        assert_eq!(
            limits.iter().map(|l| l.window.clone()).collect::<Vec<_>>(),
            [Window::Session, Window::Weekly, Window::Model("Claude".into())]
        );
        assert_eq!(limits[0].percent.round(), 10.0);
        assert!(limits[1].severe && !limits[0].severe);
        assert_eq!(limits[2].percent, 25.0);
        assert!(antigravity_limits(&Value::Null).is_empty());
    }

    #[test]
    fn classifies_settings_state() {
        assert_eq!(
            settings_state(r#"{"statusLine":{"type":"command","command":"umask 077; tee ~/.claude/orbit-status.json >/dev/null"}}"#),
            LineStatus::Configured
        );
        assert_eq!(
            settings_state(r#"{"statusLine":{"type":"command","command":"my-status"}}"#),
            LineStatus::NeedsSetup { has_existing_status_line: true }
        );
        assert_eq!(
            settings_state(r#"{"theme":"dark"}"#),
            LineStatus::NeedsSetup { has_existing_status_line: false }
        );
        assert_eq!(
            settings_state("{bad json"),
            LineStatus::NeedsSetup { has_existing_status_line: false }
        );
    }
}
