// SPDX-License-Identifier: GPL-3.0-only

//! Small moments that answer back: the battery plugged in, a value copied,
//! the volume turned all the way up, the About page's moon. How long each
//! lasts and how it moves; the windows draw them.

use std::f32::consts::{PI, TAU};
use std::time::{Duration, Instant};

/// The panel's battery, plugged in: its bolt flashes.
pub const ZAP: Duration = Duration::from_millis(800);
/// A copy button shows its check mark this long.
pub const COPIED: Duration = Duration::from_millis(1200);
/// The speaker's bump at full volume.
pub const BUMP: Duration = Duration::from_millis(400);
/// The moon's trip around the planet.
pub const ORBIT: Duration = Duration::from_secs(4);

fn progress(elapsed: Duration, length: Duration) -> Option<f32> {
    (elapsed < length).then(|| elapsed.as_secs_f32() / length.as_secs_f32())
}

/// The battery just plugged in: how far its fill has swept up (0 to 1) and
/// how bright the bolt over it is. None: it's over.
pub fn zap(elapsed: Duration) -> Option<(f32, f32)> {
    progress(elapsed, ZAP).map(|p| {
        let sweep = (p / 0.7).min(1.0);
        // Two flashes, the second fainter.
        (1.0 - (1.0 - sweep).powi(2), (p * TAU).sin().abs() * (1.0 - p).sqrt())
    })
}

/// The copy button's icon: a check mark for a moment after `text` was copied.
pub fn copy_icon(copied: Option<&(String, Instant)>, text: &str) -> &'static str {
    match copied {
        Some((what, at)) if what == text && at.elapsed() < COPIED => "object-select-symbolic",
        _ => "edit-copy-symbolic",
    }
}

/// The volume just came to 100% (as the percent beside it reads), not
/// already there.
pub fn reached_full(old: f32, new: f32) -> bool {
    (old * 100.0).round() < 100.0 && (new * 100.0).round() >= 100.0
}

/// The speaker's size at full volume: up to some 1.15, a little under, back
/// to 1, like a spring.
pub fn bump(elapsed: Duration) -> f32 {
    progress(elapsed, BUMP).map_or(1.0, |p| 1.0 + 0.23 * (1.0 - p).powi(2) * (p * 2.5 * PI).sin())
}

/// Clicks counted: five within three seconds and it answers.
#[derive(Debug, Default)]
pub struct Taps(Vec<Instant>);

impl Taps {
    pub fn tap(&mut self, now: Instant) -> bool {
        self.0.retain(|at| now.duration_since(*at) < Duration::from_secs(3));
        self.0.push(now);
        let done = self.0.len() >= 5;
        if done {
            self.0.clear();
        }
        done
    }
}

const ICON: &str = include_str!("../data/icons/scalable/apps/io.github.danielhanzs.CosmicExtAppletOrbit.svg");
const MOON: &str = r##"<circle cx="112" cy="74" r="7" fill="#fbbf24"/>"##;
const RING_BACK: &str = r#"opacity="0.5"/>"#;

/// Orbit's icon with its moon gone round the ring, twice, slow to start and
/// to stop: behind the planet on the far side, in front on the near, and
/// back where it sits. None once it's home.
pub fn orbit(elapsed: Duration) -> Option<String> {
    let p = progress(elapsed, ORBIT)?;
    // Where the icon draws it: on the ring, an ellipse 58 by 18 around the middle.
    let home = (10.0_f32 / 18.0).atan2(48.0 / 58.0);
    let angle = home + 2.0 * TAU * p * p * (3.0 - 2.0 * p);
    let (sin, cos) = angle.sin_cos();
    // Nearer, bigger.
    let moon = format!(r##"<circle cx="{:.2}" cy="{:.2}" r="{:.2}" fill="#fbbf24"/>"##, 64.0 + 58.0 * cos, 64.0 + 18.0 * sin, 6.0 + 1.8 * sin);
    Some(if sin < 0.0 {
        ICON.replacen(MOON, "", 1).replacen(RING_BACK, &format!("{RING_BACK}{moon}"), 1)
    } else {
        ICON.replacen(MOON, &moon, 1)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_only_when_crossing() {
        assert!(reached_full(0.95, 1.0));
        assert!(reached_full(0.99, 1.0));
        assert!(!reached_full(1.0, 1.0));
        assert!(!reached_full(0.5, 0.9));
        assert!(!reached_full(1.0, 0.95));
    }

    #[test]
    fn five_taps_in_three_seconds() {
        let start = Instant::now();
        let at = |ms: u64| start + Duration::from_millis(ms);
        let mut taps = Taps::default();
        // Too slow: the first has gone stale by the fifth.
        assert!(!(0..5).map(|i| taps.tap(at(i * 800))).any(|done| done));
        let mut taps = Taps::default();
        assert!(!(0..4).any(|i| taps.tap(at(i * 500))));
        assert!(taps.tap(at(2500)));
        // Counted from scratch after.
        assert!(!taps.tap(at(2600)));
    }

    #[test]
    fn moon_moves_and_comes_home() {
        assert!(ICON.contains(MOON) && ICON.contains(RING_BACK));
        assert!(orbit(Duration::ZERO).is_some_and(|svg| svg.matches("<circle").count() == 2));
        assert!(orbit(ORBIT).is_none());
        assert!((bump(Duration::ZERO) - 1.0).abs() < 1e-6 && bump(BUMP) == 1.0);
    }
}
