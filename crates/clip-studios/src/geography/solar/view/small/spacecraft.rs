//! Rosetta's measured J2000 ecliptic states relative to 67P, in kilometers.
use chrono::{DateTime, Utc};
use serde::Deserialize;
use std::path::Path;

#[derive(Deserialize)]
struct Sample {
    unix_seconds: i64,
    x_km: f64,
    y_km: f64,
    z_km: f64,
    vx_km_day: f64,
    vy_km_day: f64,
    vz_km_day: f64,
}

impl Sample {
    fn position(&self) -> [f64; 3] {
        [self.x_km, self.y_km, self.z_km]
    }

    fn velocity(&self) -> [f64; 3] {
        [self.vx_km_day, self.vy_km_day, self.vz_km_day]
    }
}

pub(super) struct PathSamples(Vec<Sample>);

impl PathSamples {
    pub fn load(path: &Path) -> Result<Self, String> {
        let bytes = little_clip_core::file_source::read_file_snapshot(path, 1_000_000)?;
        let rows: Vec<Sample> = csv::ReaderBuilder::new()
            .trim(csv::Trim::All)
            .from_reader(bytes.as_slice())
            .deserialize()
            .collect::<Result<_, _>>()
            .map_err(|error| error.to_string())?;
        if rows.len() < 2
            || rows
                .windows(2)
                .any(|rows| rows[0].unix_seconds >= rows[1].unix_seconds)
            || rows.iter().any(|sample| {
                sample
                    .position()
                    .into_iter()
                    .chain(sample.velocity())
                    .any(|value| !value.is_finite() || value.abs() > 100_000.0)
            })
        {
            return Err("Invalid comet-centered Rosetta vectors".into());
        }
        Ok(Self(rows))
    }

    pub fn at(&self, time: DateTime<Utc>) -> Option<[f64; 3]> {
        let stamp = time.timestamp();
        match self
            .0
            .binary_search_by_key(&stamp, |sample| sample.unix_seconds)
        {
            Ok(index) => Some(self.0[index].position()),
            Err(index) => {
                let earlier = self.0.get(index.checked_sub(1)?)?;
                let later = self.0.get(index)?;
                let interval = (later.unix_seconds - earlier.unix_seconds) as f64;
                let t = (stamp - earlier.unix_seconds) as f64 / interval;
                let u = 1.0 - t;
                let days = interval / 86_400.0;
                Some(std::array::from_fn(|i| {
                    u * u * (1.0 + 2.0 * t) * earlier.position()[i]
                        + t * t * (3.0 - 2.0 * t) * later.position()[i]
                        + days * t * u * (u * earlier.velocity()[i] - t * later.velocity()[i])
                }))
            }
        }
    }
}
