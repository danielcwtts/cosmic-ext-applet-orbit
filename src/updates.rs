// SPDX-License-Identifier: GPL-3.0-only

//! Updates waiting: system packages, as apt's lists know them (refreshed by
//! the system's own updater), and Flatpaks.

use crate::host;

/// In English (apt's "upgradable from" is translated), and at most two
/// minutes: a hanging one is ended, not left to pile up hourly.
async fn lines(program: &str, args: &[&str]) -> Vec<String> {
    let args = [&["LC_ALL=C", program], args].concat();
    host::output("env", &args, 120).await.map(|out| out.lines().map(str::to_string).collect()).unwrap_or_default()
}

/// How many updates wait, packages and Flatpaks together.
pub async fn count() -> usize {
    let (apt, flatpak) = tokio::join!(
        lines("apt", &["list", "--upgradable"]),
        lines("flatpak", &["remote-ls", "--updates", "--columns=application"]),
    );
    let packages = apt.iter().filter(|l| l.contains("upgradable from")).count();
    let mut apps: Vec<_> = flatpak.into_iter().filter(|l| !l.trim().is_empty()).collect();
    // The same app in the user's and the system's installation.
    apps.sort();
    apps.dedup();
    packages + apps.len()
}
