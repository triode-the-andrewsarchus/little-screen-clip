mod pitch;
use super::engine::{Frame, Stages};
use ebur128::{EbuR128, Mode};
mod transform;
use little_clip_core::engineering::analysis::MAX_ANALYSIS_SAMPLES;
use std::collections::VecDeque;
pub(super) use transform::Plan;
pub use transform::{Analysis, Transform};
pub fn db(x: f32) -> f32 {
    20. * x.abs().max(1e-6).log10()
}
#[derive(Clone, Default)]
pub struct Meter {
    pub stages: Stages,
    pub peak: [f32; 2],
    pub rms: [f32; 2],
    pub trim: [f32; 2],
    pub true_peak: [f32; 2],
    pub mid: f32,
    pub side: f32,
    pub correlation: f32,
    pub loudness: [f32; 4],
    pub pitch: Option<(f32, f32)>,
    /// Distance from the end of this batch to the pitch window center.
    pub pitch_age: f32,
    pub phase: Vec<[f32; 2]>,
    pub analysis: Analysis,
    pub waterfall: Vec<f32>,
    pub bins: Vec<f32>,
    pub hold: Vec<f32>,
    pub seconds: f32,
}
pub struct Analyzer {
    stages: Stages,
    ebu: EbuR128,
    rate: u32,
    history: VecDeque<[f32; 2]>,
    trim: [f32; 2],
    tuner: pitch::Detector,
    batch: Vec<f32>,
    live: Plan,
    waterfall: Plan,
    hold: Vec<f32>,
    count: u64,
}
impl Analyzer {
    pub fn new(rate: u32) -> Result<Self, String> {
        let analysis = Analysis::default();
        Ok(Self {
            stages: Default::default(),
            ebu: EbuR128::new(
                2,
                rate,
                Mode::I | Mode::S | Mode::LRA | Mode::TRUE_PEAK | Mode::HISTOGRAM,
            )
            .map_err(|e| e.to_string())?,
            rate,
            history: VecDeque::with_capacity(MAX_ANALYSIS_SAMPLES),
            trim: [1.; 2],
            tuner: pitch::Detector::new(rate),
            batch: Vec::with_capacity(rate as usize / 12 + 2),
            live: Plan::new(analysis.live),
            waterfall: Plan::new(analysis.waterfall),
            hold: vec![-120.; analysis.live.size / 2],
            count: 0,
        })
    }
    pub fn configure(&mut self, analysis: Analysis) {
        if self.live.settings != analysis.live {
            self.live = Plan::new(analysis.live);
            self.hold = vec![-120.; analysis.live.size / 2];
        }
        if self.waterfall.settings != analysis.waterfall {
            self.waterfall = Plan::new(analysis.waterfall);
        }
    }
    pub fn reset(&mut self) {
        self.ebu.reset();
        self.stages = Default::default();
        self.count = 0;
        self.hold.fill(-120.);
        self.history.clear();
        self.trim = [1.; 2];
        self.tuner.reset();
        self.batch.clear();
    }
    pub fn push(&mut self, frame: Frame) {
        if self.history.len() == MAX_ANALYSIS_SAMPLES {
            self.history.pop_front();
        }
        self.stages.peaks(frame.stages);
        self.history.push_back(frame.audio);
        self.trim = frame.trim;
        self.tuner.push(frame.dry);
        self.batch.extend(frame.audio);
        self.count += 1;
    }
    pub fn ready(&self) -> bool {
        self.batch.len() >= self.rate as usize / 12
    }
    pub fn read(&mut self) -> Result<Meter, String> {
        self.ebu
            .add_frames_f32(&self.batch)
            .map_err(|e| e.to_string())?;
        let mut meter = Meter {
            stages: std::mem::take(&mut self.stages),
            seconds: self.count as f32 / self.rate as f32,
            ..Default::default()
        };
        let mut cross = 0.;
        for pair in self.batch.as_chunks::<2>().0 {
            for (i, x) in pair.iter().enumerate() {
                meter.peak[i] = meter.peak[i].max(x.abs());
                meter.rms[i] += x * x;
            }
            cross += pair[0] * pair[1];
        }
        let count = (self.batch.len() / 2) as f32;
        let [a, b] = meter.rms;
        meter.correlation = (cross / (a * b).sqrt().max(1e-12)).clamp(-1., 1.);
        meter.mid = ((a + b + 2. * cross).max(0.) / (4. * count)).sqrt();
        meter.side = ((a + b - 2. * cross).max(0.) / (4. * count)).sqrt();
        meter.rms = meter.rms.map(|v| (v / count).sqrt());
        meter.trim = self.trim;
        self.batch.clear();
        meter.true_peak =
            std::array::from_fn(|ch| self.ebu.true_peak(ch as u32).unwrap_or_default() as f32);
        meter.loudness = [
            self.ebu.loudness_momentary(),
            self.ebu.loudness_shortterm(),
            self.ebu.loudness_global(),
            self.ebu.loudness_range(),
        ]
        .map(|v| v.unwrap_or(f64::NEG_INFINITY) as f32);
        meter.phase = self
            .history
            .iter()
            .rev()
            .take(1024)
            .rev()
            .copied()
            .collect();
        if let Some(pitch) = self.tuner.estimate() {
            meter.pitch = Some((pitch.hz, pitch.confidence));
            meter.pitch_age = pitch.age;
        }
        meter.analysis = Analysis {
            live: self.live.settings,
            waterfall: self.waterfall.settings,
        };
        meter.bins = self.live.measure(&self.history, count as usize);
        meter.waterfall = if self.live.settings == self.waterfall.settings {
            meter.bins.clone()
        } else {
            self.waterfall.measure(&self.history, count as usize)
        };
        if !meter.bins.is_empty() {
            for (p, x) in self.hold.iter_mut().zip(&meter.bins) {
                *p = p.max(*x);
            }
            meter.hold.clone_from(&self.hold);
        }
        Ok(meter)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use little_clip_core::engineering::analysis::SpectrumWindow;
    use std::f32::consts::TAU;
    #[test]
    fn independent_windows_preserve_level_and_only_reset_affected_peaks() {
        let mut a = Analyzer::new(48000).unwrap();
        let mut settings = Analysis::default();
        for i in 0..16384 {
            let x = (TAU * i as f32 / 32.).sin() * 0.5;
            a.push(Frame {
                audio: [x, -x],
                ..Default::default()
            });
        }
        let m = a.read().unwrap();
        assert_eq!((m.bins.len(), m.waterfall.len()), (2048, 8192));
        assert!((m.bins[128] - m.waterfall[512]).abs() < 0.01);
        settings.waterfall = Transform {
            size: 1024,
            window: SpectrumWindow::BlackmanHarris,
        };
        a.configure(settings);
        assert!((a.hold[128] + 6.0206).abs() < 0.01);
        settings.live = Transform {
            size: 8192,
            window: SpectrumWindow::Rectangular,
        };
        a.configure(settings);
        assert!(a.hold.iter().all(|x| *x == -120.));
        a.push(Frame::default());
        let m = a.read().unwrap();
        assert!((m.bins[256] + 6.0206).abs() < 0.01);
        assert!((m.waterfall[32] + 6.0206).abs() < 0.01);
    }
    #[test]
    fn calibrated_peak_survives_antiphase_and_tuner_reads_dry() {
        let mut a = Analyzer::new(48000).unwrap();
        let n = Analysis::default().live.size;
        for i in 0..n {
            let x = (TAU * 128. * i as f32 / n as f32).sin() * 0.5;
            a.push(Frame {
                audio: [x, -x],
                dry: (TAU * 220. * i as f32 / 48000.).sin(),
                ..Default::default()
            });
        }
        let m = a.read().unwrap();
        assert!(
            m.phase[1][0] > m.phase[0][0],
            "Waveform must run from oldest to newest"
        );
        assert!((m.bins[128] + 6.0206).abs() < 0.02);
        assert!(m.correlation < -0.99 && m.mid < 0.001);
        assert!((m.pitch.unwrap().0 - 220.).abs() < 1.);
    }

    #[test]
    fn stage_peaks_preserve_short_transients_for_one_report() {
        let mut a = Analyzer::new(48000).unwrap();
        a.push(Frame {
            stages: Stages {
                mic: [-0.9, 0.3],
                amp_out: [0.2, -0.7],
                send: -0.35,
                ..Default::default()
            },
            ..Default::default()
        });
        for _ in 0..2400 {
            a.push(Frame::default());
        }
        let peaks = a.read().unwrap().stages;
        assert_eq!(peaks.mic, [0.9, 0.3]);
        assert_eq!(peaks.amp_out, [0.2, 0.7]);
        assert_eq!(peaks.send, 0.35);
        for _ in 0..2400 {
            a.push(Frame::default());
        }
        assert_eq!(a.read().unwrap().stages.mic, [0.; 2]);
    }
}
