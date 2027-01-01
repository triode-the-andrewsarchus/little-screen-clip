//! Read-only I/Q capture activity, linked spectral views, and sample selection.
mod panels;
mod plot;
mod raw;
mod spectrum;
pub(super) mod strip;
mod waterfall;

use super::{
    preview_copy,
    preview_copy::Copies,
    read_job::{self, Job as ReadJob, poll as take_result},
};
use crate::file_source::{FileSource, ReadCheck};
use egui::{Context, TextureHandle, TextureOptions, Ui};
use little_clip_core::{
    BackgroundJobs,
    engineering::iq::{self, Encoding, PowerOverview, RawInterpretation, Recording, Waterfall},
    palette::AppPalette,
};
use std::{
    io::Write,
    ops::Range,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, atomic::AtomicBool},
    time::Duration,
};

const MAX_EXPORT_SAMPLES: u64 = 262_144;
const WATERFALL_ROWS: usize = 192;
const FFT_SIZES: [usize; 5] = [128, 256, 512, 1024, 4096];
static JOBS: LazyLock<BackgroundJobs> =
    LazyLock::new(|| BackgroundJobs::shared(little_clip_core::jobs::Pool::Compute, 3, 5));

struct Loaded {
    recording: Arc<Recording>,
    power: PowerOverview,
    scale: Range<f32>,
}

impl Loaded {
    fn read(recording: Recording, cancel: &AtomicBool) -> Result<Self, String> {
        let power = recording.checked(cancel, |capture| {
            capture.overview(0..capture.sample_count(), 256, cancel)
        })?;
        let scale = plot::power_scale(&power);
        Ok(Self {
            recording: Arc::new(recording),
            power,
            scale,
        })
    }
}

#[derive(Clone, PartialEq, Eq)]
struct WaterfallKey {
    span: Range<u64>,
    fft: usize,
}

struct WaterfallFrame {
    key: WaterfallKey,
    data: Waterfall,
    texture: TextureHandle,
    color_span: (f32, f32),
    has_absolute_axis: bool,
}

#[derive(Default)]
struct Displays {
    waterfall: Option<WaterfallFrame>,
    waterfall_key: Option<WaterfallKey>,
    waterfall_job: Option<ReadJob<waterfall::Image>>,
    spectrum: Option<Result<spectrum::Measurement, String>>,
    spectrum_key: Option<spectrum::Request>,
    spectrum_job: Option<ReadJob<spectrum::Measurement>>,
}

pub(super) struct Viewer {
    path: PathBuf,
    check: ReadCheck,
    raw: Option<raw::Fields>,
    raw_source: Option<Arc<FileSource>>,
    applying: Option<ReadJob<Loaded>>,
    loaded: Option<Loaded>,
    view: Range<u64>,
    peak_view_before: Option<Range<u64>>,
    selection: Option<Range<u64>>,
    cursor: Option<u64>,
    frequency: Option<f32>,
    fft: usize,
    threshold_dbfs: f32,
    show_density: bool,
    peak_hold: bool,
    error: Option<String>,
    request_after: f64,
    displays: Displays,
}

impl Viewer {
    pub fn load(path: &Path, cancel: &AtomicBool) -> Result<Self, String> {
        let loaded = Recording::open_preview(path, cancel)
            .and_then(|recording| Loaded::read(recording, cancel));
        let mut viewer = Self::new(path);
        match loaded {
            Ok(loaded) => {
                if loaded.recording.companion_source().is_none() {
                    viewer.raw = Some(raw::Fields::new(Some(
                        loaded.recording.capture().metadata().encoding,
                    )));
                    viewer.raw_source = Some(Arc::new(loaded.recording.source().clone()));
                }
                viewer.install(loaded);
            }
            Err(error) if !iq::is_sigmf_path(path) => {
                // A guessed encoding might not fit. Leave the controls available
                // so the user can correct it without closing and reopening.
                viewer = Self::load_raw(path, cancel)?;
                viewer.error = Some(error);
            }
            Err(error) => return Err(error),
        }
        Ok(viewer)
    }

    pub fn load_raw(path: &Path, cancel: &AtomicBool) -> Result<Self, String> {
        let (file, source) = ReadCheck::default().open(path, None, cancel)?;
        let mut viewer = Self::new(path);
        viewer.raw = Some(raw::Fields::new(Encoding::suggest_raw(path, &file)));
        source.check_file(&file)?;
        viewer.raw_source = Some(Arc::new(source));
        Ok(viewer)
    }

    fn new(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
            check: ReadCheck::default(),
            raw: None,
            raw_source: None,
            applying: None,
            loaded: None,
            view: 0..0,
            peak_view_before: None,
            selection: None,
            cursor: None,
            frequency: None,
            fft: 512,
            threshold_dbfs: -45.0,
            show_density: true,
            peak_hold: false,
            error: None,
            request_after: 0.0,
            displays: Displays::default(),
        }
    }

    pub fn set_check(&mut self, check: ReadCheck) {
        self.check = check.clone();
        if let Some(loaded) = &mut self.loaded
            && let Some(recording) = Arc::get_mut(&mut loaded.recording)
        {
            recording.set_read_check(check);
        }
    }

    pub fn focus_samples(&mut self, first: u64, end: u64) {
        let count = self.count();
        let range = first.min(count)..end.min(count);
        if range.is_empty() {
            return;
        }
        self.peak_view_before = None;
        self.cursor = Some(midpoint(&range));
        self.view = padded_view(&range, count);
        self.selection = Some(range);
    }

    pub fn ui(&mut self, ui: &mut Ui, close: &mut bool, palette: &AppPalette, copies: &mut Copies) {
        self.poll(ui.ctx());
        let mut shell = crate::shell::StudioShell::new(
            "I/Q recording",
            crate::icons::Icon::Waves,
            palette,
            close,
        );
        let loaded_meta = self.loaded.as_ref().map(|loaded| {
            let metadata = loaded.recording.capture().metadata();
            let datatype = metadata.encoding.name().to_owned();
            let rate = metadata.sample_rate_hz;
            let count = self.count();
            let info = match rate {
                Some(rate) => format!(
                    "{datatype} · {} · {}",
                    little_clip_core::engineering::waveforms::display_value(rate, "Sa/s"),
                    plot::sample_label(count, Some(rate))
                ),
                None => format!("{datatype} · {}", plot::sample_label(count, None)),
            };
            let selection = self.selection.as_ref().map(|selection| {
                let sel_count = selection.end - selection.start;
                (
                    sel_count,
                    format!("Selected {}", plot::sample_label(sel_count, rate)),
                )
            });
            (count, info, selection)
        });
        if let Some((_, info, selection)) = &loaded_meta {
            shell = shell.with_badge(info, None);
            shell =
                shell.with_header_readout(selection.as_ref().map_or("", |(_, label)| label), 204.0);
        }
        let mut fit_clicked = false;
        let mut copy_clicked = false;
        let mut clear_clicked = false;
        let copies_busy = copies.busy();
        shell.render_header(ui, |ui| {
            if let Some((_, _, selection)) = &loaded_meta {
                let can_copy = selection
                    .as_ref()
                    .is_some_and(|(count, _)| *count <= MAX_EXPORT_SAMPLES);
                clear_clicked = ui
                    .add_enabled(
                        selection.is_some(),
                        clip_ui::buttons::ButtonRole::Secondary.button("Clear selection", palette),
                    )
                    .clicked();
                copy_clicked = ui
                    .add_enabled(
                        can_copy && !copies_busy,
                        clip_ui::buttons::ButtonRole::Secondary.button("Copy I/Q CSV", palette),
                    )
                    .on_hover_text("Copy up to 262,144 normalized I/Q sample pairs as a CSV file")
                    .clicked();
                if ui
                    .add(clip_ui::buttons::ButtonRole::Secondary.for_ui(ui, "Fit recording"))
                    .clicked()
                {
                    fit_clicked = true;
                }
            }
        });
        if let Some((count, _, _)) = loaded_meta {
            if fit_clicked {
                self.peak_view_before = None;
                self.view = 0..count;
                self.delay(ui);
            }
            if copy_clicked {
                self.copy(ui, copies);
            }
            if clear_clicked {
                self.restore_peak_view(ui);
                self.selection = None;
            }
        }
        self.raw_controls(ui);
        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        if self.loaded.is_none() {
            if self.applying.is_some() {
                ui.ctx().request_repaint_after(Duration::from_millis(30));
            }
            return;
        }
        self.activity(ui);
        self.annotation_panel(ui);
        self.spectral_views(ui);
        self.request_displays(ui);
        if self.applying.is_some()
            || self.displays.waterfall_job.is_some()
            || self.displays.spectrum_job.is_some()
        {
            ui.ctx().request_repaint_after(Duration::from_millis(30));
        }
    }

    fn raw_controls(&mut self, ui: &mut Ui) {
        let Some(fields) = self.raw.as_mut() else {
            return;
        };
        let applying = self.applying.is_some();
        let result = if self.loaded.is_some() {
            ui.collapsing(
                "Raw interpretation · check encoding and set sample rate",
                |ui| fields.show(ui, applying),
            )
            .body_returned
            .flatten()
        } else {
            fields.show(ui, applying)
        };
        if let Some(result) = result {
            match result {
                Ok(raw) => self.start_raw(ui.ctx(), raw),
                Err(error) => self.error = Some(error),
            }
        }
    }

    fn start_raw(&mut self, ctx: &Context, raw: RawInterpretation) {
        let path = self.path.clone();
        let check = self.check.clone();
        let expected = self.raw_source.clone();
        self.error = None;
        self.applying = Some(start_job(ctx, move |cancel| {
            let recording = Recording::open_raw(&path, raw, expected.as_deref(), check, cancel)?;
            Loaded::read(recording, cancel)
        }));
    }

    fn install(&mut self, loaded: Loaded) {
        let count = loaded.power.samples.end;
        self.view = 0..count;
        self.peak_view_before = None;
        self.selection = None;
        self.peak_hold = false;
        self.frequency = None;
        self.cursor = loaded
            .power
            .bins
            .iter()
            .filter_map(|bin| Some((bin.peak_dbfs?, midpoint(&bin.samples))))
            .max_by(|(a, _), (b, _)| a.total_cmp(b))
            .map(|(_, sample)| sample);
        self.threshold_dbfs = (loaded.scale.start + 12.0).min(loaded.scale.end - 6.0);
        self.loaded = Some(loaded);
        self.displays = Displays::default();
        self.request_after = 0.0;
    }

    fn poll(&mut self, ctx: &Context) {
        if let Some(result) = take_result(&mut self.applying) {
            match result {
                Ok(state) => self.install(state),
                Err(error) => self.error = Some(error),
            }
        }
        if let Some(result) = take_result(&mut self.displays.waterfall_job) {
            match result {
                Ok(image) => self.install_waterfall(ctx, image),
                Err(error) => self.error = Some(error),
            }
        }
        if let Some(result) = take_result(&mut self.displays.spectrum_job) {
            self.displays.spectrum = Some(result);
        }
    }

    fn install_waterfall(&mut self, ctx: &Context, frame: waterfall::Image) {
        let Some(key) = self.displays.waterfall_key.clone() else {
            return;
        };
        let previous = self.displays.waterfall.take();
        let texture = if let Some(mut previous) = previous {
            previous.texture.set(frame.pixels, TextureOptions::NEAREST);
            previous.texture
        } else {
            ctx.load_texture("saved-iq-waterfall", frame.pixels, TextureOptions::NEAREST)
        };
        self.displays.waterfall = Some(WaterfallFrame {
            key,
            data: frame.data,
            texture,
            color_span: (frame.low_dbfs, frame.high_dbfs),
            has_absolute_axis: frame.has_absolute_axis,
        });
    }

    fn request_displays(&mut self, ui: &Ui) {
        if self.applying.is_some() || self.count() < 2 {
            return;
        }
        let now = ui.input(|input| input.time);
        if self.request_after > now {
            ui.ctx()
                .request_repaint_after(Duration::from_secs_f64(self.request_after - now));
            return;
        }
        if self.view.end - self.view.start < 2 {
            return;
        }
        self.request_waterfall(ui.ctx());
        self.request_spectrum(ui.ctx());
    }

    fn request_waterfall(&mut self, ctx: &Context) {
        let key = WaterfallKey {
            span: self.view.clone(),
            fft: self.fft,
        };
        if self.displays.waterfall_key.as_ref() == Some(&key) {
            return;
        }
        let Some(recording) = self.recording() else {
            return;
        };
        let read = key.clone();
        self.displays.waterfall_key = Some(key);
        self.displays.waterfall_job = Some(start_job(ctx, move |cancel| {
            recording
                .checked(cancel, |capture| {
                    let has_absolute_axis = spectrum::shared_center(capture, &read.span)
                        .is_ok_and(|center| center.is_some());
                    let data = capture.waterfall(read.span, read.fft, WATERFALL_ROWS, cancel)?;
                    Ok((data, has_absolute_axis))
                })
                .map(|(data, has_absolute_axis)| waterfall::Image::prepare(data, has_absolute_axis))
        }));
    }

    fn request_spectrum(&mut self, ctx: &Context) {
        let request = self.spectrum_request();
        if self.displays.spectrum_key.as_ref() == Some(&request) {
            return;
        }
        let Some(recording) = self.recording() else {
            return;
        };
        self.displays.spectrum_key = Some(request.clone());
        self.displays.spectrum_job = Some(start_job(ctx, move |cancel| {
            recording.checked(cancel, |capture| request.read(capture, cancel))
        }));
    }

    fn spectrum_request(&self) -> spectrum::Request {
        if self.peak_hold
            && let Some(selection) = self.spectrum_selection()
        {
            return spectrum::Request::PeakHold {
                selection: selection.clone(),
                fft: self.fft,
            };
        }
        spectrum::Request::Window(self.spectrum_range())
    }

    fn current_spectrum(&self) -> Option<Result<&spectrum::Measurement, &str>> {
        if self.displays.spectrum_job.is_some() {
            return None;
        }
        let result = self.displays.spectrum.as_ref()?;

        let key = self.displays.spectrum_key.as_ref()?;
        (key == &self.spectrum_request()).then(|| result.as_ref().map_err(String::as_str))
    }

    fn spectrum_selection(&self) -> Option<&Range<u64>> {
        self.selection
            .as_ref()
            .filter(|selection| selection.end - selection.start >= 2)
    }

    fn spectrum_range(&self) -> Range<u64> {
        let count = self.count();
        let range = self.spectrum_selection().unwrap_or(&self.view);
        let width = (range.end - range.start).min(self.fft as u64).max(2);
        let center = self
            .selection
            .as_ref()
            .map_or_else(|| self.cursor.unwrap_or_else(|| midpoint(range)), midpoint);
        let left = center
            .saturating_sub(width / 2)
            .max(range.start)
            .min(range.end.saturating_sub(width));
        left..left.saturating_add(width).min(count)
    }

    fn focus_peak(&mut self, ui: &Ui, window: &Range<u64>) {
        self.peak_view_before
            .get_or_insert_with(|| self.view.clone());
        self.view = padded_view(window, self.count());
        self.delay(ui);
        ui.ctx().request_repaint();
    }

    fn restore_peak_view(&mut self, ui: &Ui) {
        if let Some(view) = self.peak_view_before.take() {
            self.view = view;
            self.delay(ui);
            ui.ctx().request_repaint();
        }
    }

    fn copy(&self, ui: &Ui, copies: &mut Copies) {
        let (Some(recording), Some(range)) = (self.recording(), self.selection.clone()) else {
            return;
        };
        copies.start(ui.ctx(), move |cancel| export(&recording, range, cancel));
    }

    fn count(&self) -> u64 {
        self.loaded
            .as_ref()
            .map_or(0, |loaded| loaded.power.samples.end)
    }

    fn rate(&self) -> Option<f64> {
        self.loaded
            .as_ref()?
            .recording
            .capture()
            .metadata()
            .sample_rate_hz
    }

    fn recording(&self) -> Option<Arc<Recording>> {
        self.loaded
            .as_ref()
            .map(|loaded| Arc::clone(&loaded.recording))
    }

    fn delay(&mut self, ui: &Ui) {
        self.request_after = ui.input(|input| input.time) + 0.055;
    }
}

fn padded_view(window: &Range<u64>, count: u64) -> Range<u64> {
    let padding = ((window.end - window.start) / 12).max(1);
    window.start.saturating_sub(padding)..window.end.saturating_add(padding).min(count)
}

fn start_job<T: Send + 'static>(
    ctx: &Context,
    run: impl FnOnce(&AtomicBool) -> Result<T, String> + Send + 'static,
) -> ReadJob<T> {
    read_job::start(&JOBS, ctx, Duration::from_secs(12), run)
        .with_response_deadline(Duration::from_secs(15))
}

fn midpoint(range: &Range<u64>) -> u64 {
    range.start + (range.end - range.start) / 2
}

fn export(recording: &Recording, range: Range<u64>, cancel: &AtomicBool) -> Result<String, String> {
    let count = range.end - range.start;
    if count > MAX_EXPORT_SAMPLES {
        return Err("Select up to 262,144 sample pairs to copy.".into());
    }
    let samples = recording.checked(cancel, |capture| {
        capture.read_samples(range.clone(), cancel)
    })?;
    preview_copy::copy_file(recording.source().path(), "iq", "csv", |output| {
        let mut output = std::io::BufWriter::new(output);
        writeln!(output, "Sample,I,Q").map_err(|error| error.to_string())?;
        for (index, sample) in samples.iter().enumerate() {
            writeln!(
                output,
                "{},{},{}",
                range.start + index as u64,
                sample.re,
                sample.im
            )
            .map_err(|error| error.to_string())?;
        }
        output.flush().map_err(|error| error.to_string())
    })?;
    Ok(format!("Copied {count} I/Q sample pairs"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn headerless_waterfall_and_viewer_share_an_overridable_interpretation() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("signal.iq");
        let signal = (0..1024)
            .flat_map(|i| {
                let (q, i) = (i as f32 * 0.2).sin_cos();
                i.to_le_bytes().into_iter().chain(q.to_le_bytes())
            })
            .collect::<Vec<_>>();
        std::fs::write(&path, signal).unwrap();
        let cancel = false.into();
        let preview = strip::load(&path, &cancel);
        assert!(preview.detail.contains("Assumed cf32_le"));
        assert!(preview.image.is_some());
        let mut viewer = Viewer::load(&path, &cancel).unwrap();
        assert_eq!(viewer.count(), preview.iq().unwrap().samples.end);
        assert_eq!(viewer.count(), 1024);
        assert_eq!(viewer.rate(), None);
        assert!(viewer.raw.is_some());
        viewer.focus_samples(200, 350);
        assert_eq!(viewer.selection, Some(200..350));

        // An invalid sample boundary should keep the correction controls.
        let bad = folder.path().join("partial.cu8");
        std::fs::write(&bad, [120, 108, 250]).unwrap();
        let incomplete = Viewer::load(&bad, &cancel).unwrap();
        assert!(incomplete.loaded.is_none() && incomplete.raw.is_some());
        assert!(incomplete.error.unwrap().contains("partial"));
    }
}
