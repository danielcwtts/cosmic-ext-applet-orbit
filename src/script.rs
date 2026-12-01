// SPDX-License-Identifier: GPL-3.0-only

//! The user's script cards: a command's output drawn as a card, as waybar's
//! custom modules or Argos do. JSON (see `Output`) or plain text, a row a line.

use std::time::Instant;

/// What a script printed. Every field may be left out.
#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Output {
    pub title: Option<String>,
    /// A symbolic icon's name.
    pub icon: Option<String>,
    pub text: Option<String>,
    pub lines: Vec<Line>,
    /// 0 to 1: a bar.
    pub progress: Option<f32>,
    pub actions: Vec<Action>,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Line {
    pub icon: Option<String>,
    pub text: String,
    pub detail: Option<String>,
    /// Run when the row is clicked.
    pub command: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Deserialize)]
#[serde(default)]
pub struct Action {
    pub label: String,
    pub icon: Option<String>,
    pub command: String,
}

/// A card's latest output, and whether a run is under way.
#[derive(Debug, Default)]
pub struct State {
    pub out: Option<Result<Output, String>>,
    /// When the last run started.
    pub at: Option<Instant>,
    pub busy: bool,
}

const ROWS: usize = 12;

/// JSON when it reads as such; otherwise each line of text a row. Long
/// text is cut: the card stays a card.
pub fn parse(stdout: &str) -> Output {
    let mut out = serde_json::from_str::<Output>(stdout.trim()).unwrap_or_else(|_| Output {
        lines: stdout
            .lines()
            .map(str::trim_end)
            .filter(|l| !l.trim().is_empty())
            .map(|l| Line { text: l.to_string(), ..Line::default() })
            .collect(),
        ..Output::default()
    });
    let cap = |s: &mut String, n: usize| {
        if let Some((at, _)) = s.char_indices().nth(n) {
            s.truncate(at);
            s.push('…');
        }
    };
    for s in [&mut out.title, &mut out.icon].into_iter().flatten() {
        cap(s, 60);
    }
    if let Some(text) = &mut out.text {
        cap(text, 400);
    }
    out.lines.truncate(ROWS);
    for line in &mut out.lines {
        cap(&mut line.text, 120);
        if let Some(detail) = &mut line.detail {
            cap(detail, 120);
        }
    }
    out.actions.truncate(6);
    out.actions.retain(|a| !a.command.trim().is_empty());
    for a in &mut out.actions {
        cap(&mut a.label, 30);
    }
    out.progress = out.progress.filter(|p| p.is_finite()).map(|p| p.clamp(0.0, 1.0));
    out
}

/// Runs the card's command through `sh -c` on the host, five seconds at
/// most: its output, or its error output's first line.
pub async fn run(command: String) -> Result<Output, String> {
    match crate::host::output("sh", &["-c", &command], 5).await {
        Ok(stdout) => Ok(parse(&stdout)),
        Err(err) => Err(err.lines().next().unwrap_or_default().to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_full() {
        let out = parse(
            r#"{"title":"Disk","icon":"drive-harddisk-symbolic","text":"42 GB free","progress":0.7,
                "lines":[{"icon":"folder-symbolic","text":"/home","detail":"120 GB","command":"xdg-open ~"}],
                "actions":[{"label":"Clean","icon":"user-trash-symbolic","command":"rm -rf ~/.cache/thumbnails"}]}"#,
        );
        assert_eq!(out.title.as_deref(), Some("Disk"));
        assert_eq!(out.progress, Some(0.7));
        assert_eq!(out.lines[0].command.as_deref(), Some("xdg-open ~"));
        assert_eq!(out.actions[0].label, "Clean");
    }

    #[test]
    fn json_partial() {
        let out = parse(r#"{"text":"hi","progress":3,"lines":[{"detail":"no text"}],"actions":[{"label":"no command"}]}"#);
        assert_eq!(out.text.as_deref(), Some("hi"));
        assert_eq!(out.title, None);
        assert_eq!(out.progress, Some(1.0));
        assert_eq!(out.lines.len(), 1);
        assert!(out.actions.is_empty());
    }

    #[test]
    fn plain_text() {
        let text: String = (1..=20).map(|i| format!("line {i}\n")).collect();
        let out = parse(&format!("\n{text}"));
        assert_eq!(out.lines.len(), ROWS);
        assert_eq!(out.lines[0].text, "line 1");
        assert_eq!(out.title, None);
        // A bare JSON value isn't a card: shown as text.
        assert_eq!(parse("42").lines[0].text, "42");
    }

    #[test]
    fn garbage() {
        let long = "x".repeat(500);
        let out = parse(&format!("{{\"title\": oops\n{long}\n\u{1b}[31m"));
        assert_eq!(out.lines.len(), 3);
        assert_eq!(out.lines[1].text.chars().count(), 121);
        assert_eq!(parse(""), Output::default());
    }
}
