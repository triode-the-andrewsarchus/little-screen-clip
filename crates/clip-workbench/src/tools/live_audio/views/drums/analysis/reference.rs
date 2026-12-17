//! Measure one isolated recording in the same timebase as a modeled strike.
//! Keep playback gain separate from the calibrated digital levels on the plots.
use super::*;
use crate::{BackgroundJobs, tools::file_input::choose_file};
use little_clip_core::{audio::open_audio_input, jobs::task::Task};
use rodio::{Source, buffer::SamplesBuffer, source::UniformSourceIterator};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};

#[derive(Clone)]
pub(super) struct Recording {
    pub(super) label: String,
    source: Arc<Capture>,
    channel: usize,
    audio: SamplesBuffer,
}

struct Capture {
    label: String,
    channels: Vec<Vec<f32>>,
    peaks: Vec<f32>,
    offset: usize,
}

#[derive(Default)]
pub(super) struct Reference {
    job: Option<Task<Result<Option<Hit>, String>>>,
    pub(super) player: Option<(bool, rodio::Player)>,
    path: String,
    error: Option<String>,
    pub(super) hovering: bool,
}

const MS: usize = RATE as usize / 1000;

fn read(path: &Path, cancel: &AtomicBool) -> Result<Hit, String> {
    let input = open_audio_input(path, cancel)?;
    let source = clip_studios::audio_preview::decode_audio_source(input.stream)
        .map_err(|err| format!("Cannot decode drum recording. {err}"))?;
    let channels = source.channels();
    let count = usize::from(channels.get());
    if count > 32 {
        return Err("Choose a recording with at most 32 channels.".into());
    }
    let rate = (RATE as u32).try_into().unwrap();
    let mut data = vec![Vec::new(); count];
    let stream = UniformSourceIterator::new(source, channels, rate);
    for (index, sample) in stream.take(10_000 * MS * count).enumerate() {
        if index.is_multiple_of(4096) && cancel.load(Relaxed) {
            return Err("Cancelled".into());
        }
        if !sample.is_finite() || sample.abs() > 32. {
            return Err("Invalid audio sample in the recording.".into());
        }
        data[index % count].push(sample);
    }
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    measure(data, name.into_owned())
}

fn measure(channels: Vec<Vec<f32>>, label: String) -> Result<Hit, String> {
    // A common start time preserves mic delays. Never sum opposite-facing
    // mics to detect an attack as their transients can cancel.
    let power = |b: &[f32]| b.iter().map(|x| x * x).sum::<f32>();
    let mut levels = Vec::<f32>::new();
    let mut peaks = Vec::new();
    for mic in &channels {
        levels.resize(levels.len().max(mic.len().div_ceil(MS)), 0.);
        for (level, b) in levels.iter_mut().zip(mic.chunks(MS)) {
            *level = level.max(power(b));
        }
        peaks.push(mic.iter().map(|x| x.abs()).fold(0., f32::max));
    }
    let strongest = levels.iter().copied().fold(0., f32::max);
    if strongest < 1e-9 {
        return Err("No audible hit in the first 10 seconds.".into());
    }
    let start = levels
        .iter()
        .position(|&v| v >= strongest * 0.01)
        .unwrap_or(0);
    let from = start.saturating_sub(5);
    let offset = (from
        + levels[from..start]
            .iter()
            .take_while(|&&v| v < strongest * 0.0001)
            .count())
        * MS;
    let best = peaks
        .iter()
        .enumerate()
        .max_by(|a, b| a.1.total_cmp(b.1))
        .map_or(0, |(i, _)| i);
    Ok(Arc::new(Capture {
        label,
        channels,
        peaks,
        offset,
    })
    .analyze(best))
}

impl Capture {
    fn analyze(self: &Arc<Self>, channel: usize) -> Hit {
        let mic = &self.channels[channel];
        let samples = &mic[self.offset.min(mic.len())..];
        let mut hit = Hit::default();
        let mut envelope = sound::Envelope::default();
        for (i, &value) in samples.iter().enumerate() {
            if let Some(Trace::Level { block, rms, .. }) = envelope.push(0, 0, i as u32 + 1, value)
            {
                hit.tail.append(block, rms);
            }
        }
        hit.wave.extend(samples.iter().take(HIT_SAMPLES));
        hit.wave.resize(HIT_SAMPLES, 0.);
        hit.measure(&mut meter::Plan::new(meter::Transform {
            size: HIT_SAMPLES,
            window: SpectrumWindow::Hann,
        }));
        let playback = audition(samples, self.peaks[channel]);
        hit.recording = Some(Recording {
            label: self.label.clone(),
            channel,
            source: self.clone(),
            audio: playback,
        });
        hit
    }
}

pub(super) fn audition(samples: &[f32], peak: f32) -> SamplesBuffer {
    let gain = 0.25 / peak.max(1e-4);
    let playback: Vec<_> = samples.iter().map(|x| x * gain).collect();
    SamplesBuffer::new(
        1.try_into().unwrap(),
        (RATE as u32).try_into().unwrap(),
        playback,
    )
}

impl Reference {
    pub(super) fn stop(&mut self) {
        self.job = None;
        self.player = None;
        self.hovering = false;
    }

    pub(super) fn load(&mut self, path: Option<PathBuf>) {
        self.error = None;
        self.job = Some(Task::start_unbounded(
            BackgroundJobs::global(),
            move |cancel| {
                let file = match path {
                    Some(path) => Some(path),
                    None => choose_file(
                        &[
                            "--title=Open a single drum hit",
                            "--file-filter=Audio | *.wav *.WAV *.flac *.mp3 *.ogg *.aif *.aiff",
                            "--file-filter=All files | *",
                        ],
                        cancel,
                    )?,
                };
                file.as_deref().map(|p| read(p, cancel)).transpose()
            },
        ));
    }

    pub(super) fn poll(&mut self, ui: &mut Ui) -> Option<Hit> {
        if let Some(err) = &self.error {
            let clear = ui
                .horizontal_wrapped(|ui| {
                    ui.colored_label(ui.visuals().error_fg_color, err);
                    ui.button("Dismiss").clicked()
                })
                .inner;
            let open = ui
                .horizontal(|ui| {
                    let field = ui.add(
                        egui::TextEdit::singleline(&mut self.path)
                            .desired_width(360.)
                            .hint_text("Drop a single hit or enter its path"),
                    );
                    ui.button("Open").clicked()
                        || (field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                })
                .inner;
            if clear {
                self.error = None;
            } else if open && !self.path.is_empty() {
                self.load(Some(PathBuf::from(&self.path)));
            }
        }
        let job = self.job.as_ref()?;
        let Some(result) = job.poll() else {
            ui.ctx().request_repaint_after(Duration::from_millis(32));
            return None;
        };
        self.job = None;
        match result.map_err(|e| e.to_string()).and_then(|v| v) {
            Ok(hit) => hit,
            Err(err) => {
                self.error = Some(err);
                ui.ctx().request_repaint();
                None
            }
        }
    }

    pub(super) fn open_button(&mut self, ui: &mut Ui) {
        if self.job.is_some() {
            if ui.button("Cancel import").clicked() {
                self.job = None;
            }
        } else if ui.button("Open hit…").on_hover_text("Compare one recorded strike · first 10 seconds · starts on the channel with the highest peak. You can also drop a file here.").clicked() {
            self.load(None);
        }
    }

    pub(super) fn channel(&mut self, ui: &mut Ui, recording: &Recording) {
        let source = &recording.source;
        let mut index = recording.channel;
        if source.channels.len() > 1 {
            egui::ComboBox::from_id_salt("recorded-mic")
                .width(76.)
                .selected_text(format!("Ch {}", index + 1))
                .show_ui(ui, |ui| {
                    for (i, &v) in source.peaks.iter().enumerate() {
                        ui.selectable_value(
                            &mut index,
                            i,
                            format!("Ch {}  ·  {:.1} dBFS", i + 1, db(v)),
                        );
                    }
                });
        }
        if index != recording.channel {
            self.player = None;
            let data = source.clone();
            self.job = Some(Task::start_unbounded(BackgroundJobs::global(), move |_| {
                Ok(Some(data.analyze(index)))
            }));
            ui.ctx().request_repaint();
        }
    }

    pub(super) fn listen(&mut self, ui: &mut Ui, hit: &Hit, pin: bool) {
        let playing = self
            .player
            .as_ref()
            .is_some_and(|(side, p)| *side == pin && !p.empty());
        let label = match (pin, playing) {
            (true, false) => "Hear pin",
            (true, true) => "Stop pin",
            (false, false) => "Hear hit",
            (false, true) => "Stop hit",
        };
        if playing {
            ui.ctx().request_repaint_after(Duration::from_millis(80));
        }
        let duration = hit.recording.as_ref().map_or_else(
            || (hit.wave.len() + hit.sustain.len()) as f32 / RATE,
            |r| r.audio.total_duration().map_or(0., |d| d.as_secs_f32()),
        );
        let response = ui.add_enabled(playing || duration > 0., egui::Button::new(label));
        if response.on_hover_text(format!("Replay {duration:.2} s captured so far. Playback peaks near −12 dBFS. Measurements keep the original level.")).clicked() {
            self.player = None;
            if !playing {
                if let Some(player) = clip_studios::new_shared_audio_player() {
                    player.append(hit.playback());
                    self.player = Some((pin, player));
                } else {
                    self.error = Some("No desktop audio output".into());
                }
            }
            ui.ctx().request_repaint();
        }
    }
}

impl Hit {
    fn playback(&self) -> SamplesBuffer {
        if let Some(r) = &self.recording {
            return r.audio.clone();
        }
        let mut audio = Vec::with_capacity(self.wave.len() + self.sustain.len());
        audio.extend_from_slice(&self.wave);
        audio.extend_from_slice(&self.sustain);
        // The user may audition while the tail is still being captured.
        // Soften just the cut and leave the measured samples untouched.
        for (i, v) in audio.iter_mut().rev().take(5 * MS).enumerate() {
            *v *= i as f32 / (5 * MS) as f32;
        }
        let peak = audio.iter().map(|v| v.abs()).fold(0., f32::max);
        audition(&audio, peak)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn playback_matches_peaks_across_the_full_strike_without_mutating_the_plot() {
        let hit = Hit {
            wave: vec![0.5; 1024],
            sustain: vec![-1.; 5000],
            ..Default::default()
        };
        let samples: Vec<_> = hit.playback().collect();
        assert_eq!(samples.len(), 6024);
        assert_eq!(samples[0], 0.125);
        assert_eq!(samples[1024], -0.25);
        assert_eq!(samples[6023], 0.);
        assert_eq!(hit.sustain[4999], -1.);
        assert_eq!(hit.wave[0], 0.5);
    }

    #[test]
    fn common_onset_preserves_mic_delay_polarity_and_unscaled_peaks() {
        let mut first = vec![0.; 300 * MS];
        let mut second = first.clone();
        first[30 * MS] = -0.6;
        second[32 * MS] = 0.9;
        let hit = measure(vec![first, second], "pair".into()).unwrap();
        let record = hit.recording.unwrap();
        assert_eq!(record.channel, 1);
        assert_eq!(record.source.offset, 30 * MS);
        assert_eq!(hit.wave[2 * MS], 0.9);
        assert_eq!(record.source.analyze(0).wave[0], -0.6);
        assert!(hit.contact.is_empty());
        assert!(record.audio.into_iter().all(|v| v.abs() < 0.351));
    }

    #[test]
    fn empty_and_silent_files_do_not_create_a_pin() {
        for channel in [vec![], vec![0.; MS * 400]] {
            assert!(measure(vec![channel], "silence".into()).is_err());
        }
    }

    #[test]
    fn matching_recovers_low_partials_without_changing_measured_levels() {
        let signal = (0..HIT_SAMPLES)
            .map(|i| {
                let phase = std::f32::consts::TAU * 64. * i as f32 / HIT_SAMPLES as f32;
                0.4 * phase.sin() + 0.0001 * (phase * 20.).sin()
            })
            .collect::<Vec<_>>();
        let quiet = signal.iter().map(|x| x / 1024.).collect();
        let full = measure(vec![signal, quiet], "gain".into()).unwrap();
        let low = full.recording.as_ref().unwrap().source.analyze(1);
        let gain = db(1024.);
        assert!((full.peak.unwrap().1 - low.peak.unwrap().1 - gain).abs() < 0.01);
        assert!(low.bins.iter().any(|&x| (-145.0..-135.).contains(&x)));
        for (a, b) in full.bins.iter().zip(&low.bins) {
            assert!((a - b - gain).abs() < 0.01);
        }
    }

    #[test]
    fn mono_wav_is_resampled_before_spectrum_and_decay_analysis() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("hit.wav");
        let mut writer = hound::WavWriter::create(
            &path,
            hound::WavSpec {
                channels: 1,
                sample_rate: 44_100,
                bits_per_sample: 16,
                sample_format: hound::SampleFormat::Int,
            },
        )
        .unwrap();
        for i in 0..22_050 {
            let v = (std::f32::consts::TAU * i as f32 * 240. / 44100.).sin();
            writer
                .write_sample(if (4410..13230).contains(&i) {
                    (v * 16000.) as i16
                } else {
                    0
                })
                .unwrap();
        }
        writer.finalize().unwrap();
        let hit = read(&path, &AtomicBool::new(false)).unwrap();
        assert!((hit.peak.unwrap().0 - 240.).abs() < 0.3);
        assert_eq!(hit.label(), "hit.wav");
        assert!(hit.recording.unwrap().source.offset.abs_diff(4800) <= MS);
        assert!(hit.tail.summary().contains("190 ms"));
        assert!(read(&path, &AtomicBool::new(true)).is_err());
    }
}
