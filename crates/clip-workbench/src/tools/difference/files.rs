use super::{Difference, Page, Views, dsp::Result, editor};
use hound::{SampleFormat, WavReader, WavSpec, WavWriter};
use little_clip_core::{
    file_source::{FileSource, create_file_in, read_file_snapshot, read_file_snapshot_with_source},
    kernel_interface::create_content_directory,
};
use std::{
    io::Cursor,
    path::{Path, PathBuf},
};

#[derive(Default)]
pub struct Project {
    path: String,
    source: Option<(PathBuf, FileSource)>,
    message: String,
}
fn destination(path: &str) -> Result<PathBuf> {
    let path = Path::new(path.trim());
    if !path.is_absolute() || path.file_name().is_none() {
        return Err("Enter an absolute file path.".into());
    }
    Ok(path.to_owned())
}
fn new_file(path: &Path, data: &[u8]) -> Result<FileSource> {
    let dir = create_content_directory(path.parent().ok_or("Missing folder")?)
        .map_err(|e| e.to_string())?;
    FileSource::capture_file(&create_file_in(path, data, &dir)?)
}
impl Difference {
    pub fn project_files(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.project_file.path)
                    .desired_width(425.)
                    .hint_text("/path/to/project.json"),
            );
            if ui.button("Open file").clicked() {
                self.project_file.message = self.open_project().err().unwrap_or_default();
            }
            if ui
                .button("Save file")
                .on_hover_text("Save this JSON. Only the opened file can be replaced.")
                .clicked()
            {
                self.project_file.message =
                    self.save_project().err().unwrap_or_else(|| "Saved".into());
            }
            ui.label(&self.project_file.message);
        });
    }
    fn open_project(&mut self) -> Result<()> {
        let path = destination(&self.project_file.path)?;
        let (bytes, source) =
            read_file_snapshot_with_source(&path, 524288).map_err(|e| e.to_string())?;
        let json = String::from_utf8(bytes).map_err(|e| e.to_string())?;
        let state = editor::import(&json)?;
        self.install_project(state, &json);
        self.project_file.source = Some((path, source));
        self.json = json;
        self.json_edited = false;
        self.import_error = None;
        self.page = Page::Equations;
        Ok(())
    }
    pub(super) fn install_project(
        &mut self,
        state: difference_equation_calc::document::DocumentState,
        json: &str,
    ) {
        self.doc.state = state;
        self.views = Views::default();
        self.lab = Default::default();
        self.fit();
        if let Ok(v) = serde_json::from_str::<serde_json::Value>(json) {
            self.rate = v["sample_rate"]
                .as_u64()
                .filter(|v| (8000..=384000).contains(v))
                .unwrap_or(48000) as u32;
            self.timed = v["timed_axes"].as_bool().unwrap_or(false);
        }
    }
    fn save_project(&mut self) -> Result<()> {
        editor::import(&self.json)?;
        let path = destination(&self.project_file.path)?;
        let bytes = self.json.as_bytes();
        if bytes.len() > 524288 {
            return Err("Project exceeds 512 KiB".into());
        }
        let source = match &self.project_file.source {
            Some((old, file)) if old == &path => file.write(&path, bytes)?,
            _ => new_file(&path, bytes)?,
        };
        self.project_file.source = Some((path, source));
        Ok(())
    }
}

pub fn wav_read(path: &str) -> Result<(u32, Vec<f64>)> {
    let bytes = read_file_snapshot(&destination(path)?, 16 * 1024 * 1024)?;
    let mut r = WavReader::new(Cursor::new(bytes)).map_err(|e| e.to_string())?;
    let spec = r.spec();
    if !(1..=32).contains(&spec.channels)
        || !(8000..=384000).contains(&spec.sample_rate)
        || !(1..=32).contains(&spec.bits_per_sample)
    {
        return Err("Use a WAV at 8–384 kHz with 1–32 channels.".into());
    }
    let channels = spec.channels as usize;
    let max = 262144 * channels;
    if r.duration() > 262144 {
        return Err("Choose a WAV with at most 262,144 frames.".into());
    }
    let samples = match spec.sample_format {
        SampleFormat::Float => r
            .samples::<f32>()
            .take(max)
            .map(|v| v.map(f64::from))
            .collect::<hound::Result<Vec<_>>>(),
        SampleFormat::Int => r
            .samples::<i32>()
            .take(max)
            .map(|v| v.map(|n| n as f64 / 2f64.powi(spec.bits_per_sample as i32 - 1)))
            .collect(),
    }
    .map_err(|e| e.to_string())?;
    if samples.len() < channels * 2 || !samples.iter().all(|v| v.is_finite()) {
        return Err("WAV needs at least two finite frames.".into());
    }
    Ok((
        spec.sample_rate,
        samples
            .chunks_exact(channels)
            .map(|c| c.iter().sum::<f64>() / channels as f64)
            .collect(),
    ))
}
pub fn wav_write(path: &str, rate: u32, data: &[f64]) -> Result<()> {
    let mut bytes = Cursor::new(Vec::new());
    let spec = WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: SampleFormat::Float,
    };
    let mut w = WavWriter::new(&mut bytes, spec).map_err(|e| e.to_string())?;
    for &v in data {
        if !(v as f32).is_finite() {
            return Err("Output exceeds float WAV range".into());
        }
        w.write_sample(v as f32).map_err(|e| e.to_string())?;
    }
    w.finalize().map_err(|e| e.to_string())?;
    new_file(&destination(path)?, bytes.get_ref())?;
    Ok(())
}
#[test]
fn float_wav_roundtrip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("signal.wav");
    let s = path.to_str().unwrap();
    let data = [0., -0.5, 1., 0.25];
    wav_write(s, 48000, &data).unwrap();
    assert_eq!(wav_read(s).unwrap(), (48000, data.to_vec()));
    assert!(wav_write(s, 48000, &data).is_err());
}

#[test]
fn saved_project_preserves_rate_and_rejects_external_edits() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("demo.json");
    let mut d = Difference {
        rate: 44100,
        timed: true,
        ..Default::default()
    };
    d.project_file.path = path.to_str().unwrap().into();
    d.refresh_project();
    d.save_project().unwrap();
    d.rate = 8000;
    d.open_project().unwrap();
    assert_eq!(d.rate, 44100);
    assert!(d.timed);
    std::fs::write(&path, "external change").unwrap();
    assert!(d.save_project().is_err());
}
