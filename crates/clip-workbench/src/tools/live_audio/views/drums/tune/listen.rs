//! Keep the graph open between lug taps. Peak tracking and FFT work run
//! on the capture consumer. Only pitch estimates cross to the display.
use super::*;
use std::sync::mpsc::{Receiver, sync_channel};

type Reading = Result<f32, String>;

pub(super) struct Session {
    task: Task<Result<(), String>>,
    events: Receiver<Reading>,
    pub rate: u32,
    pub continuous: bool,
}

impl Session {
    pub fn start(port: String, rate: u32, target: f32, continuous: bool, tom: bool) -> Self {
        let (tx, events) = sync_channel(4);
        let task = Task::start_unbounded(BackgroundJobs::global(), move |cancel| {
            let mut gate = Gate::new(rate, target, tom);
            let mut elapsed = 0_u64;
            let mut heard = false;
            capture::run(&port, None, rate, cancel, |[v, _]| {
                elapsed += 1;
                if let Some(reading) = gate.sample(v) {
                    heard = true;
                    if tx.try_send(reading).is_err() || !continuous {
                        return false;
                    }
                }
                continuous || elapsed < 8 * u64::from(rate)
            })?;
            if !heard {
                return Err("No tap detected. Check the input and try again.".into());
            }
            Ok(())
        });
        Self {
            task,
            events,
            rate,
            continuous,
        }
    }

    pub fn poll(&self) -> (Option<Reading>, bool) {
        match self.task.poll() {
            None => (self.events.try_recv().ok(), false),
            Some(Ok(Ok(()))) => (self.events.try_recv().ok(), true),
            Some(Ok(Err(message))) => (Some(Err(message)), true),
            Some(Err(e)) => (Some(Err(e.to_string())), true),
        }
    }
}

struct Gate {
    rate: u32,
    target: f32,
    tail: usize,
    block: usize,
    peak: f32,
    background: f32,
    since: usize,
    recording: bool,
    clipped_samples: usize,
    data: Vec<f32>,
}

impl Gate {
    fn new(rate: u32, target: f32, tom: bool) -> Self {
        // A hard tom strike can start well above the settled note.
        // For whole toms only, also sample from 300 to 550 ms.
        let tail = if tom { rate as usize * 23 / 80 } else { 0 };
        Self {
            rate,
            target,
            tail,
            block: 0,
            peak: 0.,
            background: 0.,
            since: 0,
            recording: false,
            clipped_samples: 0,
            data: Vec::with_capacity(tail + rate as usize / 4),
        }
    }

    fn sample(&mut self, x: f32) -> Option<Reading> {
        let rate = self.rate as usize;
        self.since = self.since.saturating_add(1);
        self.peak = self.peak.max(x.abs());
        self.block += 1;
        let attack = self.peak > (self.background * 2.2).max(0.006);
        if self.block == rate / 200 {
            // 5 ms blocks, about 70 ms peak memory. A decaying strike
            // raises the next trigger threshold until the head settles.
            self.background = (self.background * 0.93).max(self.peak);
            self.block = 0;
            self.peak = 0.;
        }
        if !self.recording {
            if self.since >= rate / 5 && attack {
                self.recording = true;
                self.since = 0;
                self.clipped_samples = usize::from(x.abs() > 0.996);
                self.data.clear();
            }
            return None;
        }
        // Saturation during stick contact matters even though we omit it from the FFT.
        self.clipped_samples += usize::from(x.abs() > 0.996);
        if self.since >= rate / 80 {
            self.data.push(x);
        }
        if self.data.len() < self.tail + rate / 4 {
            return None;
        }
        self.recording = false;
        self.since = 0;
        Some(if self.clipped_samples >= 5 {
            Err("Input clipped. Lower the mic gain.".into())
        } else {
            self.reading()
        })
    }
    fn reading(&self) -> Reading {
        let early = &self.data[..self.rate as usize / 4];
        let late = &self.data[self.tail..];
        // Keep the early reading if less than 5% of the power remains,
        // a second hit dominates, or the later spectrum is unclear.
        if self.tail != 0 {
            let power = |data: &[f32]| data.iter().map(|x| x * x).sum::<f32>();
            let start = power(early);
            if (start * 0.05..=start).contains(&power(late))
                && let Ok(hz) = measure(late, self.rate, self.target)
            {
                return Ok(hz);
            }
        }
        measure(early, self.rate, self.target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn collapsed_tuning_panel_releases_continuous_capture() {
        let mut drums = Drums::default();
        drums.select(SNARE);
        drums.page = 1;
        drums.tuner.job = Some(Session {
            task: Task::start_unbounded(BackgroundJobs::global(), |_| Ok(())),
            events: sync_channel(1).1,
            rate: 48000,
            continuous: true,
        });
        let ctx = egui::Context::default();
        clip_ui::test_support::run_ui(&ctx, Default::default(), |ui| {
            let id = ui.make_persistent_id(("tune-balance", SNARE));
            ui.data_mut(|data| data.insert_temp(id, false));
            drums.inspector(ui, &Setup::default(), 440.);
            assert!(drums.tuner.job.is_none());
            assert!(drums.tuner.current.is_none(), "hidden panel must not poll");
        });
    }

    #[test]
    fn a_whole_tom_reports_the_settled_note_unless_it_fades() {
        let sample = |tom, tail| {
            let mut gate = Gate::new(48000, 75., tom);
            (0..48000)
                .find_map(|n| {
                    let t = n as f32 / 48000. - 0.25;
                    let (amp, hz) = if t < 0. {
                        (0., 82.)
                    } else if t < 0.28 {
                        (0.2, 82.)
                    } else {
                        (tail, 75.)
                    };
                    gate.sample(amp * (std::f32::consts::TAU * hz * t).sin())
                })
                .unwrap()
                .unwrap()
        };
        assert!((sample(true, 0.08) - 75.).abs() < 0.1);
        assert!((sample(true, 0.04) - 82.).abs() < 0.1);
        assert!((sample(false, 0.08) - 82.).abs() < 0.1);
    }

    #[test]
    fn decaying_hits_rearm_once_and_clipping_does_not_block_the_next_lug() {
        for rate in [44100, 48000, 96000] {
            let mut gate = Gate::new(rate, 220., false);
            let mut readings = Vec::new();
            for i in 0..rate * 4 {
                let time = i as f32 / rate as f32;
                let (n, t) = ((time - 0.4).floor(), (time - 0.4).fract());
                let hz = if n < 1. { 210. } else { 221. };
                let gain = if n < 0. {
                    0.
                } else if n == 1. && t < 0.005 {
                    3.
                } else if n == 3. {
                    0.
                } else {
                    0.06
                };
                let sample = (gain * (-6. * t).exp() * (t * std::f32::consts::TAU * hz).sin())
                    .clamp(-1., 1.);
                if let Some(v) = gate.sample(sample) {
                    readings.push(v);
                }
            }
            assert_eq!(readings.len(), 3, "{rate} Hz {readings:?}");
            assert!((readings[0].as_ref().unwrap() - 210.).abs() < 0.3);
            assert!(readings[1].is_err());
            assert!((readings[2].as_ref().unwrap() - 221.).abs() < 0.3);
        }
    }
}
