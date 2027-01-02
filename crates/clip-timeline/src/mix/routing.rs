//! Compile the routing graph into per-destination delays. The longest path
//! into a bus determines where all of its other inputs have to arrive.
use super::{Frame, Processor};
use crate::{Id, PanLaw, Project, Track};
use std::collections::HashMap;

pub(super) struct Route {
    pub to: usize,
    pub pre: bool,
    gain: f32,
    delay: Delay,
}

#[derive(Default)]
pub(super) struct Delay {
    queue: Vec<Frame>,
    cursor: usize,
}

impl Delay {
    pub fn allocate(frames: usize, remaining: &mut usize) -> Result<Self, String> {
        *remaining = remaining
            .checked_sub(frames)
            .ok_or("Delay compensation exceeds 64 MB")?;
        Ok(Self {
            queue: vec![[0.; 2]; frames],
            cursor: 0,
        })
    }
    pub fn next(&mut self, mut sample: Frame) -> Frame {
        if !self.queue.is_empty() {
            std::mem::swap(&mut sample, &mut self.queue[self.cursor]);
            self.cursor = (self.cursor + 1) % self.queue.len();
        }
        sample
    }
}
impl Route {
    pub fn sum(&mut self, src: &[Frame], dst: &mut [Frame]) {
        for (frame, total) in src.iter().zip(dst) {
            let sample = self.delay.next(*frame);
            total[0] += sample[0] * self.gain;
            total[1] += sample[1] * self.gain;
        }
    }
}

pub(super) struct Graph {
    pub order: Vec<usize>,
    pub delay: Vec<usize>,
    pub routes: Vec<Vec<Route>>,
    pub master: usize,
    pub active: Vec<bool>,
}

impl Graph {
    pub fn build(p: &Project, racks: &HashMap<Id, Box<dyn Processor>>) -> Result<Self, String> {
        let order = p.render_order()?;
        let master = p.tracks.len();
        let indices: HashMap<_, _> = p
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| (t.id, i))
            .collect();
        let mut delay = vec![0; master + 1];
        let mut inputs = vec![0; master + 1];
        for &i in &order {
            let t = &p.tracks[i];
            let own = racks.get(&t.id).map_or(0, |r| r.latency());
            if own > 4_000_000 {
                return Err("The effect chain reports excessive delay".into());
            }
            delay[i] = inputs[i] + own;
            for bus in t
                .destinations()
                .map(|id| indices[&id])
                .chain(t.output.is_none().then_some(master))
            {
                inputs[bus] = inputs[bus].max(delay[i]);
            }
        }
        let mut remaining = 8_000_000usize;
        let mut routes = Vec::new();
        for (i, t) in p.tracks.iter().enumerate() {
            let mut route = |to: usize, pre, gain| {
                let frames = inputs[to] - delay[i];
                Ok::<_, String>(Route {
                    to,
                    pre,
                    gain,
                    delay: Delay::allocate(frames, &mut remaining)?,
                })
            };
            let mut edges = vec![route(
                t.output.map_or(master, |id| indices[&id]),
                false,
                1.,
            )?];
            for send in &t.sends {
                edges.push(route(indices[&send.bus], send.pre_fader, send.gain)?);
            }
            routes.push(edges);
        }
        let active = audible(p, &indices, &order);
        Ok(Self {
            order,
            routes,
            delay,
            master: inputs[master],
            active,
        })
    }
}

fn audible(p: &Project, indices: &HashMap<Id, usize>, order: &[usize]) -> Vec<bool> {
    let mut active: Vec<_> = p.tracks.iter().map(|t| t.solo).collect();
    if active.iter().any(|&v| v) {
        // Solo on a bus includes its inputs. Solo on a source includes its
        // downstream buses but never their unrelated inputs.
        for &i in order.iter().rev() {
            active[i] |= p.tracks[i].destinations().any(|id| active[indices[&id]]);
        }
        for &i in order {
            if active[i] {
                for id in p.tracks[i].destinations() {
                    active[indices[&id]] = true;
                }
            }
        }
    } else {
        active.fill(true);
    }
    for (on, t) in active.iter_mut().zip(&p.tracks) {
        *on &= !t.mute;
    }
    active
}

pub fn pan(track: &Track, mono: bool) -> Frame {
    if mono && track.pan_law == PanLaw::EqualPower {
        let theta = (track.pan + 1.) * std::f32::consts::FRAC_PI_4;
        [theta.cos().max(0.), theta.sin()]
    } else {
        [1. - track.pan.max(0.), 1. + track.pan.min(0.)]
    }
}

/// Simple three-way monitor EQ. Unity is a bit-exact bypass.
pub(super) struct Tone {
    coeff: [f32; 2],
    gains: [f32; 3],
    state: [Frame; 2],
}
impl Tone {
    pub fn new(rate: f64, db: [f32; 3]) -> Self {
        let coeff = [220., 3400.].map(|hz| 1. - (-std::f64::consts::TAU * hz / rate).exp() as f32);
        Self {
            coeff,
            gains: db.map(|value| 10f32.powf(value / 20.)),
            state: [[0.; 2]; 2],
        }
    }
    pub fn process(&mut self, frames: &mut [Frame]) {
        let [lo, mid, hi] = self.gains;
        if self.gains == [1.; 3] {
            return;
        }
        for frame in frames {
            for (c, v) in frame.iter_mut().enumerate() {
                for (state, a) in self.state.iter_mut().zip(self.coeff) {
                    state[c] += a * (*v - state[c]);
                }
                *v = self.state[0][c] * (lo - mid) + self.state[1][c] * (mid - hi) + *v * hi;
            }
        }
    }
}
