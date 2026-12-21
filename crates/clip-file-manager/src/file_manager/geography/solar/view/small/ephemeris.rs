use crate::file_manager::geography_downloader::{asset_workers, read_url};
use chrono::{DateTime, Utc};
use clip_geography::solar::small_bodies::{DIRECTORY, Population, SmallBody};
use little_clip_core::{
    geography::{basemap::storage::AssetDirectory, trajectory::Trajectory},
    jobs::task::Task,
};
use std::{
    io::{Seek, Write},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

#[derive(Default)]
pub(super) struct Cache {
    job: Option<Task<Result<Trajectory, String>>>,
    trajectory: Option<Trajectory>,
    error: Option<String>,
    target: Option<usize>,
}

impl Cache {
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        root: &Path,
        index: usize,
        target: &SmallBody,
        time: DateTime<Utc>,
    ) {
        if self.target != Some(index) {
            *self = Self {
                target: Some(index),
                ..Default::default()
            };
        }
        if let Some(result) = self.job.as_ref().and_then(Task::poll) {
            self.job = None;
            match result {
                Ok(Ok(trajectory)) => self.trajectory = Some(trajectory),
                Ok(Err(error)) => self.error = Some(error),
                Err(error) => self.error = Some(format!("{error:?}")),
            }
        }
        if let Some(error) = &self.error {
            ui.label(error);
        }
        if self.job.is_some() {
            ui.spinner();
            ui.ctx().request_repaint_after(Duration::from_millis(60));
        } else if self.available(index, time).is_none()
            && !root.as_os_str().is_empty()
            && ui.button("Use Horizons around this date").clicked()
        {
            let root = root.to_owned();
            let designation = target.designation.clone();
            let comet = target.population == Population::Comet;
            self.error = None;
            self.job = Some(Task::start(
                asset_workers(),
                Duration::from_secs(55),
                move |cancel| load(&root, &designation, comet, time, cancel),
            ));
        }
    }

    pub fn available(&self, index: usize, time: DateTime<Utc>) -> Option<&Trajectory> {
        let trajectory = self
            .trajectory
            .as_ref()
            .filter(|_| self.target == Some(index))?;
        let [start, stop] = trajectory.range();
        (start..=stop).contains(&time).then_some(trajectory)
    }
}

fn load(
    root: &Path,
    id: &str,
    comet: bool,
    time: DateTime<Utc>,
    cancel: &AtomicBool,
) -> Result<Trajectory, String> {
    validate_designation(id)?;
    let target: String = id.bytes().map(|byte| format!("{byte:02x}")).collect();
    let day = time.timestamp().div_euclid(86_400).div_euclid(30) * 30;
    let filename = format!("{target}-{day}.json");
    let directory = root.join(DIRECTORY).join("ephemerides");
    if let Ok(Some(cache)) = Trajectory::read_if_identified(&directory.join(&filename), cancel) {
        return Ok(cache);
    }
    let url = orbit_url(id, comet, day)?;
    let data = read_url(url.as_str(), &[], 512_000, cancel)?;
    let directory = AssetDirectory::create(&directory).map_err(|error| error.to_string())?;
    let mut stage = directory.stage().map_err(|error| error.to_string())?;
    stage.write_all(&data).map_err(|error| error.to_string())?;
    stage.rewind().map_err(|error| error.to_string())?;
    let trajectory = Trajectory::read_open_file(Path::new(&filename), stage.as_file_mut(), cancel)?
        .ok_or("Horizons returned no vectors for this object and date")?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Horizons request cancelled".into());
    }
    directory
        .install(stage, filename.as_ref())
        .map_err(|error| error.to_string())?;
    Ok(trajectory)
}

fn validate_designation(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 32
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"/ -+".contains(&c))
    {
        return Err("Unsupported Horizons designation".into());
    }
    Ok(())
}

fn orbit_url(id: &str, comet: bool, day: i64) -> Result<url::Url, String> {
    let start = DateTime::from_timestamp(day * 86_400, 0).ok_or("Date outside Horizons range")?;
    let stop =
        DateTime::from_timestamp((day + 31) * 86_400, 0).ok_or("Date outside Horizons range")?;
    let command = if comet {
        let cutoff = 2_440_587.5 + (day + 31) as f64;
        format!("'DES={id};CAP < {cutoff};'")
    } else {
        format!("'DES={id};'")
    };
    let mut url = url::Url::parse("https://ssd.jpl.nasa.gov/api/horizons.api")
        .map_err(|error| error.to_string())?;
    url.query_pairs_mut().extend_pairs([
        ("format", "json"),
        ("COMMAND", &command),
        ("CENTER", "500@10"),
        ("MAKE_EPHEM", "YES"),
        ("EPHEM_TYPE", "VECTORS"),
        ("VEC_TABLE", "2"),
        ("CSV_FORMAT", "YES"),
        ("REF_PLANE", "ECLIPTIC"),
        ("OUT_UNITS", "AU-D"),
        ("START_TIME", &start.format("%F").to_string()),
        ("STOP_TIME", &stop.format("%F").to_string()),
        ("STEP_SIZE", "6 h"),
    ]);
    Ok(url)
}
