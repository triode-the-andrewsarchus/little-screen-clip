//! Optional measured Gaia BP/RP spectra. Requests are tied to the current star.
use crate::file_manager::geography_downloader::{asset_workers, gaia::read_tap_table, read_url};
use clip_geography::sky::{catalog::Star, gaia};
use egui::{self, Color32, Stroke};
use little_clip_core::{geography::basemap::storage::AssetDirectory, jobs::task::Task};
use serde::Deserialize;
use std::{path::Path, sync::atomic::AtomicBool, time::Duration};

#[derive(Default)]
pub(super) struct Inspector {
    job: Option<Task<Result<Option<Vec<Sample>>, String>>>,
    result: Option<Result<Option<Vec<Sample>>, String>>,
}

#[derive(Deserialize)]
struct Sample {
    source_id: u64,
    wavelength: f32,
    flux: f64,
}

impl Inspector {
    pub fn show(&mut self, ui: &mut egui::Ui, star: &Star, root: &Path) {
        if let Some(result) = self.job.as_ref().and_then(Task::poll) {
            self.job = None;
            self.result = Some(result.unwrap_or_else(|error| Err(format!("{error:?}"))));
        }
        match &self.result {
            Some(Ok(Some(samples))) => plot(ui, samples),
            Some(Ok(None)) => {
                ui.small("No sampled Gaia DR3 BP/RP spectrum found.");
            }
            Some(Err(error)) => {
                ui.label(error);
            }
            None => {}
        }
        if self.job.is_some() {
            ui.spinner();
            ui.ctx().request_repaint_after(Duration::from_millis(90));
        } else if (star.hip.is_some() || star.gaia_id.is_some())
            && !root.as_os_str().is_empty()
            && !matches!(self.result, Some(Ok(_)))
            && ui.button("Load Gaia BP/RP spectrum").clicked()
        {
            let root = root.to_owned();
            let star = star.clone();
            self.job = Some(Task::start(
                asset_workers(),
                Duration::from_secs(110),
                move |cancel| get_spectrum(&root, &star, cancel),
            ));
        }
    }
}

fn get_spectrum(
    root: &Path,
    star: &Star,
    cancel: &AtomicBool,
) -> Result<Option<Vec<Sample>>, String> {
    let id = match (star.gaia_id, star.hip) {
        (Some(id), _) => id,
        (None, Some(hip)) => {
            let query = format!(
                "SELECT TOP 2 g.source_id FROM gaiadr3.hipparcos2_best_neighbour AS h JOIN gaiadr3.gaia_source AS g ON h.source_id=g.source_id WHERE h.original_ext_source_id={hip} AND g.has_xp_sampled='true'"
            );
            let response = read_tap_table(&query, 4096, cancel)?;
            let mut csv = csv::Reader::from_reader(response.as_slice());
            if !csv
                .headers()
                .map_err(|error| error.to_string())?
                .iter()
                .eq(["source_id"])
            {
                return Err("Unexpected Gaia cross-match response".into());
            }
            let ids: Vec<(u64,)> = csv
                .deserialize()
                .collect::<Result<_, _>>()
                .map_err(|error| error.to_string())?;
            let [(id,)] = ids.as_slice() else {
                return Ok(None);
            };
            *id
        }
        _ => return Ok(None),
    };
    const MAX_BYTES: usize = 128 * 1024;
    let directory = root.join(gaia::DIRECTORY).join("spectra");
    let filename = format!("{id}.csv");
    if let Ok(bytes) =
        little_clip_core::file_source::read_file_snapshot(&directory.join(&filename), MAX_BYTES)
        && let Ok(samples) = parse(&bytes, id)
    {
        return Ok(Some(samples));
    }
    let mut url = url::Url::parse("https://gea.esac.esa.int/data-server/data")
        .map_err(|error| error.to_string())?;
    let source = format!("Gaia DR3 {id}");
    url.query_pairs_mut().extend_pairs([
        ("RELEASE", "Gaia DR3"),
        ("ID", &source),
        ("RETRIEVAL_TYPE", "XP_SAMPLED"),
        ("DATA_STRUCTURE", "DATAMODEL_STANDARD"),
        ("FORMAT", "csv"),
    ]);
    let bytes = read_url(url.as_str(), &[], MAX_BYTES, cancel)?;
    let samples = parse(&bytes, id)?;
    if !cancel.load(std::sync::atomic::Ordering::Relaxed) {
        let directory = AssetDirectory::create(&directory).map_err(|error| error.to_string())?;
        directory
            .write(filename.as_ref(), &bytes)
            .map_err(|error| error.to_string())?;
    }
    Ok(Some(samples))
}

fn parse(bytes: &[u8], id: u64) -> Result<Vec<Sample>, String> {
    let mut csv = csv::Reader::from_reader(bytes);
    let spectra: Vec<Sample> = csv
        .deserialize()
        .collect::<Result<_, _>>()
        .map_err(|error| error.to_string())?;
    if !(2..=1000).contains(&spectra.len())
        || spectra.iter().any(|sample| {
            sample.source_id != id
                || !sample.flux.is_finite()
                || !(300.0..=1200.0).contains(&sample.wavelength)
        })
        || spectra
            .windows(2)
            .any(|pair| pair[0].wavelength >= pair[1].wavelength)
    {
        return Err("Invalid Gaia BP/RP sample grid".into());
    }
    Ok(spectra)
}

fn plot(ui: &mut egui::Ui, samples: &[Sample]) {
    ui.small("Gaia DR3 measured BP/RP · relative flux");
    let (rect, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().clamp(120., 240.), 94.0),
        egui::Sense::hover(),
    );
    let Some(first) = samples.first() else { return };
    let Some(last) = samples.last() else { return };
    let peak = samples
        .iter()
        .map(|sample| sample.flux)
        .fold(f64::MIN, f64::max)
        .max(1e-30);
    let floor = samples.iter().map(|sample| sample.flux).fold(0.0, f64::min);
    let points = samples
        .iter()
        .map(|sample| {
            let t = (sample.wavelength - first.wavelength) / (last.wavelength - first.wavelength);
            let y = ((sample.flux - floor) / (peak - floor)) as f32;
            egui::pos2(
                rect.left() + t * rect.width(),
                rect.bottom() - y * rect.height(),
            )
        })
        .collect();
    ui.painter().line_segment(
        [rect.left_bottom(), rect.right_bottom()],
        Stroke::new(0.75, Color32::GRAY),
    );
    ui.painter().add(egui::Shape::line(
        points,
        Stroke::new(1.25, Color32::from_rgb(134, 192, 247)),
    ));
    ui.small(format!("{:.0}–{:.0} nm", first.wavelength, last.wavelength));
}
