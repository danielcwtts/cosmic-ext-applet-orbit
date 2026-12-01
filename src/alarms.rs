// SPDX-License-Identifier: GPL-3.0-only

//! Named timers' and alarms' words, and when an alarm rings next.

use std::time::Duration;

use jiff::{Timestamp, Zoned, civil};

/// An alarm at a time of day. It rings by the wall clock, so a suspend or
/// a restart doesn't shift it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Alarm {
    pub id: u32,
    pub hour: i8,
    pub minute: i8,
    #[serde(default)]
    pub name: String,
    /// Again the next day once it rang.
    #[serde(default)]
    pub daily: bool,
    /// When it rings, in Unix seconds.
    pub at: i64,
}

impl Alarm {
    pub fn time(&self) -> civil::Time {
        civil::time(self.hour, self.minute, 0, 0)
    }
}

/// A rung alarm this late (Orbit wasn't running) is let go unsaid.
const STALE: i64 = 12 * 3600;

/// The word that's a number (or `f` reads) first, else the last: it, and
/// the other words as a name.
fn split<T>(input: &str, f: impl Fn(&str) -> Option<T>) -> Option<(T, String)> {
    let words: Vec<&str> = input.split_whitespace().collect();
    let last = words.len().checked_sub(1)?;
    let (i, value) = [0, last].into_iter().find_map(|i| Some((i, f(words[i])?)))?;
    let name = words.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, w)| *w).collect::<Vec<_>>().join(" ");
    Some((value, name))
}

/// "10 pasta", "pasta 10", "1:30 tea" (minutes:seconds): a timer's length
/// (a day at most) and name.
pub fn timer(input: &str) -> Option<(Duration, String)> {
    split(input, |word| {
        let secs = match word.split_once(':') {
            Some((m, s)) if s.len() == 2 => m.parse::<u64>().ok()? * 60 + s.parse::<u64>().ok().filter(|s| *s < 60)?,
            Some(_) => return None,
            None => word.parse::<u64>().ok()? * 60,
        };
        (1..=24 * 3600).contains(&secs).then(|| Duration::from_secs(secs))
    })
}

/// "07:30", "7:30 wake up": an alarm's time of day and name.
pub fn alarm(input: &str) -> Option<(civil::Time, String)> {
    split(input, |word| {
        let (h, m) = word.split_once(':').filter(|(h, m)| h.len() <= 2 && m.len() == 2)?;
        let (h, m) = (h.parse::<i8>().ok()?, m.parse::<i8>().ok()?);
        ((0..24).contains(&h) && (0..60).contains(&m)).then(|| civil::time(h, m, 0, 0))
    })
}

/// When the clock next shows `time`: today if still ahead, else tomorrow.
/// A time a clock change skips rings just after it.
pub fn next(time: civil::Time, now: &Zoned) -> Timestamp {
    let at = |date: civil::Date| date.to_datetime(time).to_zoned(now.time_zone().clone()).map(|z| z.timestamp()).ok();
    match at(now.date()) {
        Some(today) if today > now.timestamp() => today,
        _ => now.date().tomorrow().ok().and_then(at).unwrap_or_else(|| now.timestamp() + jiff::SignedDuration::from_hours(24)),
    }
}

/// The alarms whose time came, to tell (not those long missed). A daily
/// one is set for the next day, the others taken out.
pub fn ring(alarms: &mut Vec<Alarm>, now: &Zoned) -> Vec<Alarm> {
    let secs = now.timestamp().as_second();
    let mut told = Vec::new();
    alarms.retain_mut(|a| {
        if a.at > secs {
            return true;
        }
        if secs - a.at < STALE {
            told.push(a.clone());
        }
        if a.daily {
            a.at = next(a.time(), now).as_second();
        }
        a.daily
    });
    told
}

/// "pasta" → "Pasta", for a notification's title.
pub fn title(name: &str) -> String {
    let mut chars = name.chars();
    chars.next().map_or(String::new(), |c| c.to_uppercase().chain(chars).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn timers_read() {
        let m = |n: u64| Duration::from_secs(n * 60);
        assert_eq!(timer("10 pasta"), Some((m(10), "pasta".into())));
        assert_eq!(timer("pasta 10"), Some((m(10), "pasta".into())));
        assert_eq!(timer(" 25 "), Some((m(25), String::new())));
        assert_eq!(timer("1:30 tea"), Some((Duration::from_secs(90), "tea".into())));
        assert_eq!(timer("soft boiled eggs 7"), Some((m(7), "soft boiled eggs".into())));
        assert_eq!(timer("pasta"), None);
        assert_eq!(timer("0"), None);
        assert_eq!(timer("1:3 x"), None);
        assert_eq!(timer(""), None);
        assert_eq!(title("pasta al dente"), "Pasta al dente");
    }

    #[test]
    fn alarms_read() {
        assert_eq!(alarm("07:30"), Some((civil::time(7, 30, 0, 0), String::new())));
        assert_eq!(alarm("7:30 wake up"), Some((civil::time(7, 30, 0, 0), "wake up".into())));
        assert_eq!(alarm("wake up 23:05"), Some((civil::time(23, 5, 0, 0), "wake up".into())));
        assert_eq!(alarm("24:00"), None);
        assert_eq!(alarm("7"), None);
    }

    #[test]
    fn next_ring() {
        let zone = |s: &str| s.parse::<Zoned>().unwrap();
        let now = zone("2026-03-07T08:00[America/New_York]");
        // Still ahead today.
        assert_eq!(next(civil::time(9, 0, 0, 0), &now), zone("2026-03-07T09:00[America/New_York]").timestamp());
        // Past: tomorrow, at the same clock time across the clocks going
        // forward (23 hours on).
        assert_eq!(next(civil::time(7, 0, 0, 0), &now), "2026-03-08T11:00Z".parse::<Timestamp>().unwrap());
        // 02:30 doesn't exist that night: just after the jump.
        let late = zone("2026-03-07T23:00[America/New_York]");
        assert_eq!(next(civil::time(2, 30, 0, 0), &late), "2026-03-08T07:30Z".parse::<Timestamp>().unwrap());
    }

    #[test]
    fn rings_once_or_daily() {
        let now = "2026-12-01T07:30:01[Europe/Budapest]".parse::<Zoned>().unwrap();
        let at = now.timestamp().as_second() - 1;
        let alarm = |id, daily, at| Alarm { id, hour: 7, minute: 30, name: String::new(), daily, at };
        let mut alarms = vec![alarm(1, false, at), alarm(2, true, at), alarm(3, false, at + 60), alarm(4, false, at - 2 * STALE)];
        let told: Vec<u32> = ring(&mut alarms, &now).iter().map(|a| a.id).collect();
        assert_eq!(told, [1, 2]);
        assert_eq!(alarms.iter().map(|a| a.id).collect::<Vec<_>>(), [2, 3]);
        assert_eq!(alarms[0].at, at + 24 * 3600);
    }
}
