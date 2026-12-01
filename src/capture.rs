// SPDX-License-Identifier: GPL-3.0-only

//! Recording the screen with gpu-screen-recorder, and picking a color off it.

use std::{collections::HashMap, time::Duration};

use futures::StreamExt;
use zbus::zvariant::{OwnedValue, Value};

const FLATPAK: &str = "com.dec05eba.gpu_screen_recorder";

/// Whether gpu-screen-recorder is there: on the host, or as its Flatpak.
pub async fn recorder() -> bool {
    let script = format!("command -v gpu-screen-recorder || flatpak info {FLATPAK} >/dev/null 2>&1");
    crate::host::output("sh", &["-c", &script], 5).await.is_ok()
}

/// Into the videos folder, as $1, its path told first. Exec'd, so signals
/// reach the recorder. The portal asks which screen.
const RECORD: &str = r#"dir=$(xdg-user-dir VIDEOS 2>/dev/null); [ -n "$dir" ] || dir="$HOME/Videos"
mkdir -p "$dir" || exit 1
file="$dir/$1"
printf '%s\n' "$file"
if command -v gpu-screen-recorder >/dev/null; then set -- gpu-screen-recorder
else set -- flatpak run --command=gpu-screen-recorder com.dec05eba.gpu_screen_recorder; fi
exec "$@" -w portal -f 60 -a default_output -v no -o "$file""#;

/// Records to `name` in the videos folder until `stop` is sent (or
/// dropped). Its path once saved; what went wrong if it ended by itself
/// (the portal's dialog cancelled, an error).
pub async fn record(name: String, stop: tokio::sync::oneshot::Receiver<()>) -> Result<String, String> {
    let mut command = crate::host::command("sh");
    command
        .args(["-c", RECORD, "sh", &name])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        // Its own group, so SIGINT reaches whatever flatpak puts between.
        .process_group(0);
    // Ended with Orbit, however it ends, and with SIGINT, not a kill: the
    // recorder still finishes the file. No kill_on_drop: SIGKILL would
    // leave a file no player opens.
    // SAFETY: prctl is async-signal-safe, all a pre_exec may call.
    unsafe {
        command.pre_exec(|| {
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGINT);
            Ok(())
        });
    }
    let child = command.spawn().map_err(|e| e.to_string())?;
    let pid = child.id();
    // Reads its errors meanwhile, so a full pipe never stalls it.
    let output = child.wait_with_output();
    tokio::pin!(output);
    tokio::select! {
        out = &mut output => return Err(failure(out)),
        _ = stop => {}
    }
    if let Some(pid) = pid {
        // SAFETY: a plain kill(2) of the group we made.
        unsafe { libc::kill(-(pid as i32), libc::SIGINT) };
    }
    match output.await {
        Ok(out) if out.status.success() => Ok(String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or(&name).to_string()),
        out => Err(failure(out)),
    }
}

/// The recorder's last word on why it ended.
fn failure(out: std::io::Result<std::process::Output>) -> String {
    match out {
        Ok(out) => {
            let err = String::from_utf8_lossy(&out.stderr);
            err.lines().rev().find(|l| !l.trim().is_empty()).map_or(out.status.to_string(), |l| l.trim().to_string())
        }
        Err(err) => err.to_string(),
    }
}

/// A color picked off the screen, "#rrggbb"; None if the user cancelled.
/// The desktop portal's picker first, else hyprpicker.
pub async fn pick_color() -> Result<Option<String>, String> {
    match portal_color().await {
        Ok(color) => Ok(color.map(hex)),
        Err(portal) => {
            tracing::warn!("color picker portal: {portal}");
            match crate::host::output("hyprpicker", &["-f", "hex"], 120).await {
                Ok(out) => Ok(parse_hex(&out)),
                // Not there either: the portal's error says more.
                Err(_) => Err(portal),
            }
        }
    }
}

async fn portal_color() -> Result<Option<(f64, f64, f64)>, String> {
    let fail = |e: zbus::Error| e.to_string();
    let conn = crate::bus::session().await.map_err(fail)?;
    static ASKED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let token = format!("orbit{}", ASKED.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
    let sender = conn.unique_name().ok_or("no bus name")?.trim_start_matches(':').replace('.', "_");
    // The answer comes on a request object named by our token: listened
    // for before asking, so it can't come first.
    let path = format!("/org/freedesktop/portal/desktop/request/{sender}/{token}");
    let rule = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.portal.Request")
        .and_then(|r| r.member("Response"))
        .and_then(|r| r.path(path.as_str()))
        .map_err(fail)?
        .build();
    let mut responses = zbus::MessageStream::for_match_rule(rule, &conn, Some(1)).await.map_err(fail)?;
    let options = HashMap::from([("handle_token", Value::from(token.as_str()))]);
    conn.call_method(
        Some("org.freedesktop.portal.Desktop"),
        "/org/freedesktop/portal/desktop",
        Some("org.freedesktop.portal.Screenshot"),
        "PickColor",
        &("", options),
    )
    .await
    .map_err(fail)?;
    let message = match tokio::time::timeout(Duration::from_secs(120), responses.next()).await {
        Ok(Some(Ok(message))) => message,
        _ => return Ok(None),
    };
    let (code, results): (u32, HashMap<String, OwnedValue>) = message.body().deserialize().map_err(fail)?;
    match code {
        0 => results
            .get("color")
            .and_then(|c| <(f64, f64, f64)>::try_from(c.clone()).ok())
            .map(Some)
            .ok_or_else(|| "no color".into()),
        1 => Ok(None),
        _ => Err("the portal couldn't pick".into()),
    }
}

/// The portal's 0..1 channels as "#rrggbb".
fn hex((r, g, b): (f64, f64, f64)) -> String {
    let c = |v: f64| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", c(r), c(g), c(b))
}

/// hyprpicker's "#RRGGBB"; nothing when it was cancelled.
fn parse_hex(out: &str) -> Option<String> {
    let out = out.trim();
    let digits = out.strip_prefix('#')?;
    (digits.len() == 6 && digits.chars().all(|c| c.is_ascii_hexdigit())).then(|| out.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors() {
        assert_eq!(hex((1.0, 0.0, 0.5)), "#ff0080");
        assert_eq!(hex((1.2, -0.1, 0.2)), "#ff0033");
        assert_eq!(parse_hex("#A1B2C3\n").as_deref(), Some("#a1b2c3"));
        assert_eq!(parse_hex(""), None);
        assert_eq!(parse_hex("#12345"), None);
    }
}
