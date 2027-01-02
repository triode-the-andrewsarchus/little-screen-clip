//! A small velocity-sensitive sample rack plus a reference tone for an
//! unassigned instrument. Drum mapping is independent of the notes on the roll.
mod live;
pub use live::Monitor;
mod phase;
use super::{BLOCK, Frame, Window, sampler::Sampler};
use crate::{Bank, Clock, Layer, Note, Sequence, Tuning, pitch::Bends};
use std::f64::consts::TAU;

struct Voice {
    start: i64,
    stop: i64,
    note: usize,
    layer: Option<usize>,
    position: Option<f64>,
}

pub(super) struct Voices {
    pending: Vec<Voice>,
    active: Vec<Voice>,
    bends: Bends,
}

impl Voices {
    pub fn new(s: &Sequence, clock: &Clock, rate: f64, monitor: bool) -> Result<Self, String> {
        let mut pending = Vec::<Voice>::new();
        let releases = crate::performance::sustain::ends(s);
        let mut indices: Vec<_> = (0..s.notes.len()).collect();
        indices.sort_by(|&a, &b| s.notes[a].beat.total_cmp(&s.notes[b].beat));
        let mut groups: [Vec<usize>; 33] = std::array::from_fn(|_| vec![]);
        for i in indices {
            let note = &s.notes[i];
            if note.velocity == 0. {
                continue;
            }
            let start = (clock.seconds(note.beat) * rate).round() as i64;
            let end = (clock.seconds(releases[i]) * rate).round() as i64;
            if s.layers.is_empty() && monitor {
                pending.push(Voice {
                    start,
                    stop: end,
                    note: i,
                    layer: None,
                    position: None,
                });
            }
            for (j, l) in s.layers.iter().enumerate().filter(|(_, l)| l.matches(note)) {
                if l.choke > 0 {
                    let group = &mut groups[l.choke as usize];
                    group.retain(|&k| {
                        if pending[k].start < start {
                            pending[k].stop = pending[k].stop.min(start);
                            false
                        } else {
                            true
                        }
                    });
                    group.push(pending.len());
                }
                let stop = if l.one_shot { i64::MAX } else { end };
                pending.push(Voice {
                    start,
                    stop,
                    note: i,
                    layer: Some(j),
                    position: None,
                });
            }
            if pending.len() > 400_000 {
                return Err("Too many stacked sample voices".into());
            }
        }
        pending.reverse();
        Ok(Self {
            pending,
            active: Vec::new(),
            bends: Bends::with_releases(s, &releases),
        })
    }
    pub fn add(
        &mut self,
        s: &Sequence,
        clock: &Clock,
        media: &Bank,
        sampler: &mut Sampler,
        w: Window,
        out: &mut [Frame],
    ) -> Result<(), String> {
        let next = w.at + w.n as i64;
        while self.pending.last().is_some_and(|v| v.start < next) {
            let voice = self.pending.pop().unwrap();
            if voice.stop > w.at {
                self.active.push(voice);
            }
        }
        let context = Context {
            seq: s,
            clock,
            bends: &self.bends,
            w,
        };
        let mut sounding = 0;
        for voice in &mut self.active {
            if voice.add(&context, media, sampler, out)? {
                sounding += 1;
                if sounding > 512 {
                    return Err("This block exceeds 512 simultaneous voices".into());
                }
            }
        }
        self.active.retain(|v| v.stop > next);
        Ok(())
    }
}

struct Context<'a> {
    seq: &'a Sequence,
    clock: &'a Clock,
    bends: &'a Bends,
    w: Window,
}
impl Context<'_> {
    fn step(&self, n: &Note, beat: f64, layer: Option<&Layer>, rate: f64) -> f64 {
        let pitch = self.bends.pitch(self.seq, n, beat);
        pitch_step(&self.seq.tuning, pitch, layer, rate, self.w.rate)
    }
}

impl Voice {
    fn add(
        &mut self,
        ctx: &Context<'_>,
        media: &Bank,
        sampler: &mut Sampler,
        out: &mut [Frame],
    ) -> Result<bool, String> {
        let w = ctx.w;
        let (a, b) = w.overlap(self.start, self.stop);
        if a >= b {
            return Ok(false);
        }
        let note = &ctx.seq.notes[self.note];
        let layer = self.layer.map(|i| &ctx.seq.layers[i]);
        let source = layer.and_then(|l| media.get(&l.source));
        let rate = source.map_or(w.rate, |s| s.rate as f64);
        let mut pos = if let Some(phase) = self.position {
            phase
        } else {
            self.position_at(ctx, w.at + a as i64, rate)?
        };
        let mut phase = [0.; BLOCK];
        let mut values = [[0.; 2]; BLOCK];
        let mut levels = [0.; BLOCK];
        let mut speed = 0f64;
        let release = ctx.bends.release(note).next_down();
        for i in a..b {
            let frame = w.at + i as i64;
            let beat = ctx.clock.beat(frame as f64 / w.rate);
            let step = ctx.step(note, beat, layer, rate);
            if !(1e-9..=1024.).contains(&step) {
                return Err("Note pitch is outside the playable range".into());
            }
            speed = speed.max(step);
            phase[i] = pos;
            pos += step;
            let sustained = note.sustained_at(beat.min(release));
            if layer.is_none() {
                values[i] = [reference(
                    phase[i],
                    step,
                    frame - self.start,
                    self.stop - frame,
                    w.rate,
                    sustained
                        .and_then(|v| v.timbre)
                        .unwrap_or_else(|| note.timbre.at(note.phase(beat), 0.)),
                ); 2];
            }
            let pressure = sustained
                .and_then(|v| v.pressure)
                .unwrap_or_else(|| note.pressure.at(note.phase(beat), 1.));
            levels[i] = voice_level(note.velocity, pressure);
        }
        self.position = Some(pos);
        if let Some(audio) = source {
            if phase[a] >= audio.frames() as f64 {
                self.stop = w.at;
                return Ok(false);
            }
            sampler.sample(audio, &phase[a..b], speed, &mut values[a..b])?;
            if pos >= audio.frames() as f64 {
                self.stop = w.at + b as i64;
            }
        }
        let pan = layer_pan(layer);
        for i in a..b {
            out[i][0] += values[i][0] * levels[i] * pan[0];
            out[i][1] += values[i][1] * levels[i] * pan[1];
        }
        Ok(true)
    }
}

fn pitch_step(
    tuning: &Tuning,
    pitch: f64,
    layer: Option<&Layer>,
    source_rate: f64,
    output_rate: f64,
) -> f64 {
    if let Some(l) = layer {
        let root = tuning.pitch(l.root);
        (source_rate / output_rate) * 2f64.powf(((pitch - root) + l.cents as f64 / 100.) / 12.)
    } else {
        (440. / output_rate) * 2f64.powf((pitch - 69.) / 12.)
    }
}

fn layer_pan(layer: Option<&Layer>) -> Frame {
    layer.map_or([1.; 2], |l| {
        [l.gain * (1. - l.pan.max(0.)), l.gain * (1. + l.pan.min(0.))]
    })
}

fn voice_level(velocity: f32, pressure: f32) -> f32 {
    velocity * (0.72 + 0.28 * pressure)
}

fn reference(phase: f64, step: f64, elapsed: i64, remaining: i64, rate: f64, timbre: f32) -> f32 {
    if step >= 0.5 {
        return 0.;
    }
    let edge = (elapsed.min(remaining) as f64 / (rate * 0.003)).min(1.) as f32;
    let angle = TAU * phase.fract();
    let bright = if step < 0.24 {
        timbre * (2. * angle).sin() as f32 * 0.35
    } else {
        0.
    };
    0.16 * edge * (angle.sin() as f32 + bright)
}
