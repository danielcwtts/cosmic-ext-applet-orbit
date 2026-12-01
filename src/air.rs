// SPDX-License-Identifier: GPL-3.0-only

//! Air quality and pollen at the weather's place, from Open-Meteo's
//! air-quality API. Pollen is Europe's only: null elsewhere, and hidden.

use jiff::civil;
use serde_json::Value;

use crate::{i18n::T, weather::Place};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub enum Level {
    None,
    Low,
    Moderate,
    High,
    VeryHigh,
}

impl Level {
    pub fn word(self) -> &'static str {
        match self {
            Level::None => "",
            Level::Low => T.pollen_low,
            Level::Moderate => T.pollen_moderate,
            Level::High => T.pollen_high,
            Level::VeryHigh => T.pollen_very_high,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pollen {
    Alder,
    Birch,
    Grass,
    Mugwort,
    Olive,
    Ragweed,
}

impl Pollen {
    const ALL: [Pollen; 6] = [Pollen::Alder, Pollen::Birch, Pollen::Grass, Pollen::Mugwort, Pollen::Olive, Pollen::Ragweed];

    fn key(self) -> &'static str {
        match self {
            Pollen::Alder => "alder_pollen",
            Pollen::Birch => "birch_pollen",
            Pollen::Grass => "grass_pollen",
            Pollen::Mugwort => "mugwort_pollen",
            Pollen::Olive => "olive_pollen",
            Pollen::Ragweed => "ragweed_pollen",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Pollen::Alder => T.pollen_alder,
            Pollen::Birch => T.pollen_birch,
            Pollen::Grass => T.pollen_grass,
            Pollen::Mugwort => T.pollen_mugwort,
            Pollen::Olive => T.pollen_olive,
            Pollen::Ragweed => T.pollen_ragweed,
        }
    }

    /// In grains/m³, the US National Allergy Bureau's bands: where low,
    /// moderate, high and very high start. Trees (alder, birch, olive)
    /// 1/15/90/1500, grass 1/5/20/200, weeds (mugwort, ragweed) 1/10/50/500.
    pub fn level(self, grains: f64) -> Level {
        let bands = match self {
            Pollen::Alder | Pollen::Birch | Pollen::Olive => [1.0, 15.0, 90.0, 1500.0],
            Pollen::Grass => [1.0, 5.0, 20.0, 200.0],
            Pollen::Mugwort | Pollen::Ragweed => [1.0, 10.0, 50.0, 500.0],
        };
        [Level::None, Level::Low, Level::Moderate, Level::High, Level::VeryHigh][bands.iter().filter(|&&b| grains >= b).count()]
    }
}

/// The European AQI's band, 0 (good) to 5 (extremely poor): 0-20, 20-40,
/// 40-60, 60-80, 80-100, over 100; a bound belongs to the band below.
pub fn band(aqi: f64) -> usize {
    [20.0, 40.0, 60.0, 80.0, 100.0].iter().filter(|&&b| aqi > b).count()
}

pub fn band_word(band: usize) -> &'static str {
    [T.aqi_good, T.aqi_fair, T.aqi_moderate, T.aqi_poor, T.aqi_very_poor, T.aqi_extremely_poor][band.min(5)]
}

/// The EEA's colors for the bands.
pub fn band_color(band: usize) -> [u8; 3] {
    [[0x50, 0xf0, 0xe6], [0x50, 0xcc, 0xaa], [0xf0, 0xe6, 0x41], [0xff, 0x50, 0x50], [0x96, 0x00, 0x32], [0x7d, 0x21, 0x81]][band.min(5)]
}

#[derive(Debug, Clone, PartialEq)]
pub struct Air {
    /// The place's day.
    pub date: civil::Date,
    /// The European AQI now.
    pub aqi: Option<f64>,
    /// Today's highest of each type reported, in grains/m³.
    pub pollen: Vec<(Pollen, f64)>,
}

impl Air {
    /// The types in the air today, with their level.
    pub fn present(&self) -> impl Iterator<Item = (Pollen, Level)> + '_ {
        self.pollen.iter().map(|&(p, grains)| (p, p.level(grains))).filter(|(_, level)| *level > Level::None)
    }
}

pub async fn read(place: &Place) -> Option<Air> {
    let pollen = Pollen::ALL.map(Pollen::key).join(",");
    let data = crate::weather::fetch(&format!(
        "https://air-quality-api.open-meteo.com/v1/air-quality?latitude={}&longitude={}\
         &current=european_aqi,{pollen}&hourly={pollen}&forecast_days=1&timezone=auto",
        place.latitude, place.longitude,
    ))
    .await?;
    parse(&data)
}

fn parse(data: &Value) -> Option<Air> {
    let now = &data["current"];
    let date = now["time"].as_str()?.parse::<civil::DateTime>().ok()?.date();
    let pollen = Pollen::ALL
        .into_iter()
        .filter_map(|p| {
            let hourly = data["hourly"][p.key()].as_array().into_iter().flatten();
            let highest = hourly.chain([&now[p.key()]]).filter_map(Value::as_f64).reduce(f64::max)?;
            Some((p, highest))
        })
        .collect();
    let air = Air { date, aqi: now["european_aqi"].as_f64(), pollen };
    (air.aqi.is_some() || !air.pollen.is_empty()).then_some(air)
}

/// Pollen at or over `threshold` not yet told today, as notifications'
/// summary and body. `alerted`: the types told, and on which day.
pub fn alerts(air: &Air, threshold: Level, alerted: &mut Vec<(Pollen, civil::Date)>) -> Vec<(String, String)> {
    alerted.retain(|(_, day)| *day == air.date);
    let mut new = Vec::new();
    for (p, level) in air.present().filter(|(_, level)| *level >= threshold) {
        if !alerted.iter().any(|(told, _)| *told == p) {
            alerted.push((p, air.date));
            new.push((T.pollen_today.to_string(), format!("{}: {}", p.name(), level.word())));
        }
    }
    new
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aqi_bands() {
        assert_eq!([0.0, 20.0, 20.5, 40.0, 59.0, 80.0, 100.0, 101.0, 300.0].map(band), [0, 0, 1, 1, 2, 3, 4, 5, 5]);
    }

    #[test]
    fn pollen_levels() {
        assert_eq!(Pollen::Birch.level(0.4), Level::None);
        assert_eq!(Pollen::Birch.level(14.0), Level::Low);
        assert_eq!(Pollen::Birch.level(90.0), Level::High);
        assert_eq!(Pollen::Grass.level(5.0), Level::Moderate);
        assert_eq!(Pollen::Grass.level(250.0), Level::VeryHigh);
        assert_eq!(Pollen::Ragweed.level(49.0), Level::Moderate);
    }

    #[test]
    fn reads_today_and_alerts_once_a_day() {
        let data: Value = serde_json::from_str(
            r#"{"current":{"time":"2026-04-10T14:00","european_aqi":28,"birch_pollen":40.0,"grass_pollen":0.0,"ragweed_pollen":null},
               "hourly":{"birch_pollen":[10.0,120.0,null],"grass_pollen":[0.0,0.0],"ragweed_pollen":[null,null]}}"#,
        )
        .unwrap();
        let air = parse(&data).unwrap();
        assert_eq!(air.aqi, Some(28.0));
        // Ragweed null all day: not there; grass none: not shown.
        assert_eq!(air.pollen, [(Pollen::Birch, 120.0), (Pollen::Grass, 0.0)]);
        assert_eq!(air.present().collect::<Vec<_>>(), [(Pollen::Birch, Level::High)]);
        let mut alerted = Vec::new();
        assert_eq!(alerts(&air, Level::Moderate, &mut alerted).len(), 1);
        assert!(alerts(&air, Level::Moderate, &mut alerted).is_empty());
        let tomorrow = Air { date: civil::date(2026, 4, 11), ..air.clone() };
        assert_eq!(alerts(&tomorrow, Level::Moderate, &mut alerted).len(), 1);
        assert!(alerts(&air, Level::VeryHigh, &mut Vec::new()).is_empty());
    }
}
