//! Compile the routing graph into per-destination delays. The longest path
//! into a bus determines where all of its other inputs have to arrive.
use super::{
    BLOCK, Frame, Row,
    strip::{Build, Render, Strip},
};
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
    pub inputs: Vec<usize>,
    pub routes: Vec<Vec<Route>>,
    pub strips: Vec<Strip>,
    pub active: Vec<bool>,
    taps: Vec<Vec<usize>>,
    keys: Vec<Key>,
}

#[derive(Default)]
struct Key {
    pad: Delay,
    sync: Delay,
    pcm: Vec<Frame>,
}

impl Key {
    fn align(&mut self, main: usize, key: usize, remaining: &mut usize) -> Result<(), String> {
        self.pad = Delay::allocate(key.saturating_sub(main), remaining)?;
        self.sync = Delay::allocate(main.saturating_sub(key), remaining)?;
        self.pcm = vec![[0.; 2]; BLOCK];
        Ok(())
    }

    fn prepare(&mut self, frames: &mut [Frame]) -> Option<&mut [Frame]> {
        if self.pcm.is_empty() {
            return None;
        }
        for (main, key) in frames.iter_mut().zip(&mut self.pcm) {
            *main = self.pad.next(*main);
            *key = self.sync.next(*key);
        }
        Some(&mut self.pcm[..frames.len()])
    }
}

fn indices(p: &Project) -> HashMap<Id, usize> {
    p.tracks
        .iter()
        .enumerate()
        .map(|(i, t)| (t.id, i))
        .collect()
}

impl Graph {
    pub fn input_path(p: &Project) -> Result<(Vec<usize>, Vec<bool>), String> {
        let order = p.render_order()?;
        let active = audible(p, &indices(p), &order);
        Ok((order, active))
    }

    pub fn build(p: &Project, rows: &[Row], build: &mut Build<'_>) -> Result<Self, String> {
        let order = p.render_order()?;
        let master = rows.len();
        let indices = indices(p);
        let mut strips = vec![];
        for (t, row) in p.tracks.iter().zip(rows) {
            strips.push(Strip::new(&t.effects, t.id, row.channels, build)?);
        }
        strips.push(Strip::new(&p.master_effects, 0, 2, build)?);
        let mut graph = Self {
            active: audible(p, &indices, &order),
            order,
            strips,
            inputs: vec![0; master + 1],
            delay: vec![0; master + 1],
            taps: vec![vec![]; master],
            keys: (0..=master).map(|_| Key::default()).collect(),
            routes: vec![],
        };
        graph.schedule(p, &indices, rows, &mut build.history)?;
        graph.connect(p, &indices, &mut build.history)?;
        Ok(graph)
    }

    fn schedule(
        &mut self,
        p: &Project,
        indices: &HashMap<Id, usize>,
        rows: &[Row],
        remaining: &mut usize,
    ) -> Result<(), String> {
        let master = rows.len();
        for &i in self.order.iter().chain([&master]) {
            let track = p.tracks.get(i);
            let rack = track.map_or(&p.master_effects, |t| &t.effects);
            let mut due = self.inputs[i] + rows.get(i).map_or(0, Row::latency);
            if let Some(id) = rack.key {
                let from = indices[&id];
                self.taps[from].push(i);
                self.keys[i].align(due, self.delay[from], remaining)?;
                due = due.max(self.delay[from]);
            }
            self.delay[i] = due + self.strips[i].latency;
            if self.delay[i] > 4_000_000 {
                return Err("The audio path reports excessive delay".into());
            }
            if let Some(t) = track {
                for bus in t
                    .destinations()
                    .map(|id| indices[&id])
                    .chain(t.output.is_none().then_some(master))
                {
                    self.inputs[bus] = self.inputs[bus].max(self.delay[i]);
                }
            }
        }
        Ok(())
    }

    fn connect(
        &mut self,
        p: &Project,
        indices: &HashMap<Id, usize>,
        remaining: &mut usize,
    ) -> Result<(), String> {
        for (i, t) in p.tracks.iter().enumerate() {
            let mut route = |to: usize, pre, gain| {
                let frames = self.inputs[to] - self.delay[i];
                Ok::<_, String>(Route {
                    to,
                    pre,
                    gain,
                    delay: Delay::allocate(frames, remaining)?,
                })
            };
            let mut edges = vec![route(
                t.output.map_or(p.tracks.len(), |id| indices[&id]),
                false,
                1.,
            )?];
            for send in &t.sends {
                edges.push(route(indices[&send.bus], send.pre_fader, send.gain)?);
            }
            self.routes.push(edges);
        }
        Ok(())
    }

    pub fn needed(&self, i: usize) -> bool {
        self.active[i] || !self.taps[i].is_empty()
    }

    pub fn process(
        &mut self,
        i: usize,
        rack: &crate::effects::Rack,
        at: i64,
        frames: &mut [Frame],
        render: &mut Render<'_>,
    ) -> Result<(), String> {
        let strip = &mut self.strips[i];
        let key = self.keys[i].prepare(frames);
        let start = at - (self.delay[i] - strip.latency) as i64;
        strip.process(rack, start, frames, key, render)
    }

    pub fn distribute(&mut self, i: usize, frames: &[Frame]) {
        for &to in &self.taps[i] {
            self.keys[to].pcm[..frames.len()].copy_from_slice(frames);
        }
    }

    pub fn latency(&self) -> usize {
        self.delay[self.order.len()]
    }

    pub fn tail(&self) -> i64 {
        let mut tails = vec![0; self.strips.len()];
        for &i in self.order.iter().rev().filter(|&&i| self.active[i]) {
            tails[i] = self.strips[i].tail
                + self.routes[i]
                    .iter()
                    .map(|r| tails[r.to])
                    .max()
                    .unwrap_or(0);
        }
        (tails.into_iter().max().unwrap_or(0) + self.strips[self.order.len()].tail) as i64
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
