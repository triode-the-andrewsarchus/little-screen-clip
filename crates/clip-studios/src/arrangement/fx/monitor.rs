//! Read-only producer tap. The producer never waits for the UI or allocates
//! while collecting a block. FFTs run as bounded jobs outside both threads.
use clip_timeline::{
    Id,
    effects::MAX_SOURCES,
    equalizer::MAX_BANDS,
    mix::{Frame, Observation, Observer},
    spectral::analysis::Analyzer,
};
use egui::Context;
use little_clip_core::{
    BackgroundJobs,
    jobs::task::{AsyncSlot, Task},
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, AtomicUsize, Ordering},
    },
    time::Duration,
};

pub(super) const WINDOW: usize = 4096;
pub(super) type Focus = (Id, usize);

#[derive(Clone, Default)]
pub(in crate::arrangement) struct Feed(Arc<Shared>);

#[derive(Default)]
struct Shared {
    owner: AtomicU64,
    slot: AtomicUsize,
    capture: Mutex<Option<Capture>>,
}

impl Feed {
    fn select(&self, focus: Option<Focus>) {
        if let Ok(mut state) = self.0.capture.lock() {
            if state.as_ref().map(|c| c.focus) == focus {
                return;
            }
            self.0.slot.store(0, Ordering::Release);
            *state = focus.map(Capture::new);
            if let Some((id, i)) = focus {
                self.0.owner.store(id, Ordering::Relaxed);
                self.0.slot.store(i + 1, Ordering::Release);
            }
        }
    }
}

impl Observer for Feed {
    fn wants(&self, track: Id, slot: usize) -> bool {
        self.0.slot.load(Ordering::Acquire) == slot + 1
            && self.0.owner.load(Ordering::Relaxed) == track
    }
    fn observe(&mut self, v: Observation<'_>) {
        if let Ok(mut state) = self.0.capture.try_lock()
            && let Some(c) = state.as_mut()
            && c.focus == (v.track, v.slot)
        {
            c.push(v);
        }
    }
}

struct Capture {
    focus: Focus,
    at: usize,
    input: Vec<Frame>,
    output: Vec<Frame>,
    key: Vec<Frame>,
    snapshot: Readout,
    generation: u64,
}
#[derive(Clone, Copy)]
pub(super) struct Readout {
    pub rate: u32,
    pub peaks: [f32; 2],
    pub modulation: [f32; MAX_SOURCES],
    pub meters: [f32; MAX_BANDS],
    keyed: bool,
}
impl Default for Readout {
    fn default() -> Self {
        Self {
            rate: 0,
            peaks: [0.; 2],
            modulation: [0.; MAX_SOURCES],
            meters: [0.; MAX_BANDS],
            keyed: false,
        }
    }
}

fn store(dest: &mut [Frame], at: usize, src: &[Frame]) {
    let n = (dest.len() - at).min(src.len());
    dest[at..at + n].copy_from_slice(&src[..n]);
    dest[..src.len() - n].copy_from_slice(&src[n..]);
}

impl Capture {
    fn new(focus: Focus) -> Self {
        let samples = || vec![[0.; 2]; WINDOW];
        Self {
            focus,
            at: 0,
            input: samples(),
            output: samples(),
            key: samples(),
            snapshot: Readout::default(),
            generation: 0,
        }
    }
    fn push(&mut self, v: Observation<'_>) {
        let s = &mut self.snapshot;
        if s.rate != v.rate || s.keyed != v.key.is_some() {
            s.rate = v.rate;
            s.keyed = v.key.is_some();
            for samples in [&mut self.input, &mut self.output, &mut self.key] {
                samples.fill([0.; 2]);
            }
        }
        store(&mut self.input, self.at, v.input);
        store(&mut self.output, self.at, v.output);
        if let Some(key) = v.key {
            store(&mut self.key, self.at, key);
        }
        self.at = (self.at + v.input.len()) % WINDOW;
        for (peak, frames) in s.peaks.iter_mut().zip([v.input, v.output]) {
            *peak = frames.iter().flatten().fold(*peak, |p, f| p.max(f.abs()));
        }
        s.modulation.fill(0.);
        s.modulation[..v.modulation.len()].copy_from_slice(v.modulation);
        s.meters = v.meters;
        self.generation = self.generation.wrapping_add(1);
    }
    fn copy(&self) -> Audio {
        let ordered = |v: &[Frame]| [&v[self.at..], &v[..self.at]].concat();
        Audio {
            rate: self.snapshot.rate,
            signal: [
                ordered(&self.input),
                ordered(&self.output),
                if self.snapshot.keyed {
                    ordered(&self.key)
                } else {
                    vec![]
                },
            ],
        }
    }
}

struct Audio {
    rate: u32,
    signal: [Vec<Frame>; 3],
}

#[derive(Default, Clone)]
pub(super) struct Traces {
    pub rate: u32,
    /// Smoothed powers in pre-insert, post-insert and sidechain order.
    pub power: [Vec<f32>; 3],
}

impl Traces {
    fn update(&mut self, fft: &mut Analyzer, audio: &Audio) -> Result<(), String> {
        for (trace, signal) in self.power.iter_mut().zip(&audio.signal) {
            if signal.is_empty() {
                trace.clear();
                continue;
            }
            let raw = fft.power(signal)?;
            if trace.len() != raw.len() || audio.rate != self.rate {
                trace.clear();
                trace.extend_from_slice(raw);
            } else {
                for (dst, &x) in trace.iter_mut().zip(raw) {
                    let coeff = if x > *dst { 0.73 } else { 0.26 };
                    *dst += coeff * (x - *dst);
                }
            }
        }
        self.rate = audio.rate;
        Ok(())
    }
}

type Analysis = Result<(Analyzer, Traces), String>;

#[derive(Default)]
pub(super) struct AnalyzerView {
    focus: Option<Focus>,
    pub levels: Readout,
    pub live: Traces,
    pub frozen: bool,
    generation: u64,
    fft: Option<Analyzer>,
    job: Option<AsyncSlot<Focus, Analysis>>,
    last: f64,
}

impl AnalyzerView {
    pub fn update(&mut self, ctx: &Context, feed: &Feed, focus: Option<Focus>, plot: bool) {
        if self.focus != focus {
            feed.select(focus);
            *self = Self {
                focus,
                ..Default::default()
            };
        }
        let Some(focus) = focus else {
            return;
        };
        if let Some((_, Ok(Ok((analyzer, traces))))) = AsyncSlot::take_ready(&mut self.job) {
            self.fft = Some(analyzer);
            if !self.frozen {
                self.live = traces;
            }
        }
        let now = ctx.input(|i| i.time);
        if let Some(audio) = self.sample(feed, now, plot) {
            self.last = now;
            let fft = self.fft.take();
            let mut traces = self.live.clone();
            let task = Task::start(
                BackgroundJobs::global(),
                Duration::from_secs(2),
                move |_| {
                    let mut analyzer = match fft {
                        Some(a) => a,
                        None => Analyzer::new(WINDOW)?,
                    };
                    traces.update(&mut analyzer, &audio)?;
                    Ok((analyzer, traces))
                },
            );
            self.job = Some(AsyncSlot::new(focus, task));
        }
        if self.job.is_some() {
            ctx.request_repaint_after(Duration::from_millis(20));
        }
    }
    fn sample(&mut self, feed: &Feed, now: f64, plot: bool) -> Option<Audio> {
        let mut state = feed.0.capture.try_lock().ok()?;
        let c = state.as_mut()?;
        let prior = self.levels.peaks;
        self.levels = c.snapshot;
        for (dst, old) in self.levels.peaks.iter_mut().zip(prior) {
            *dst = dst.max(old * 0.87);
        }
        c.snapshot.peaks = [0.; 2];
        if !plot
            || self.frozen
            || self.job.is_some()
            || now - self.last < 0.035
            || c.generation == self.generation
        {
            return None;
        }
        self.generation = c.generation;
        Some(c.copy())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tap_follows_selected_slot_wraps_without_waiting_and_rejects_stale_work() {
        let mut feed = Feed::default();
        feed.select(Some((23, 1)));
        let mut writer = feed.clone();
        assert!(feed.wants(23, 1));
        assert!(!feed.wants(23, 0));
        let samples = vec![[0.5, -0.5]; 500];
        let observation = || Observation {
            track: 23,
            slot: 1,
            rate: 48000,
            input: &samples,
            output: &samples,
            key: None,
            modulation: &[0.2],
            meters: [0.; MAX_BANDS],
        };
        {
            let guard = feed.0.capture.lock().unwrap();
            writer.observe(observation());
            assert_eq!(guard.as_ref().unwrap().generation, 0);
        }
        for _ in 0..10 {
            writer.observe(observation());
        }
        let view = feed.0.capture.lock().unwrap().as_ref().unwrap().copy();
        assert_eq!(view.signal[0], vec![[0.5, -0.5]; WINDOW]);
        let mut traces = Traces::default();
        traces
            .update(&mut Analyzer::new(WINDOW).unwrap(), &view)
            .unwrap();
        assert!((traces.power[0][0] - 0.25).abs() < 0.001);
        assert!(traces.power[2].is_empty());
        feed.select(Some((0, 0)));
        feed.observe(observation());
        assert_eq!(
            feed.0.capture.lock().unwrap().as_ref().unwrap().generation,
            0
        );
        feed.select(None);
        assert!(!feed.wants(0, 0));
    }
}
