//! Inspect a temporary Fourier window while retaining the actual pupil.
//! The optical worker computes mutual intensity once per aperture. Phase and
//! attenuation edits only recolor cached per-pixel quadratic coefficients.
mod controls;
mod render;
#[cfg(test)]
mod tests;
use super::{
    display::{Tile, View},
    process::{Data, Plane, ResultSet},
    *,
};
use clip_optics::relay::contribution::{Contribution, Selection};
use little_clip_core::jobs::task::AsyncSlot;
use std::{
    sync::{Weak, atomic::AtomicBool},
    time::Duration,
};

#[derive(Clone, Copy, PartialEq, Default)]
pub(super) enum Shape {
    #[default]
    Disk,
    Pair,
    Annulus,
    Rectangle,
}

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Window {
    pub shape: Shape,
    pub center: [f64; 2],
    pub origin: [f64; 2],
    pub radius: f64,
    pub width: f64,
    feather: f64,
}

impl Default for Window {
    fn default() -> Self {
        Self {
            shape: Shape::Disk,
            center: [0.; 2],
            origin: [0.; 2],
            radius: 0.055,
            width: 0.06,
            feather: 0.,
        }
    }
}

impl Window {
    fn mask(self, block: bool) -> Mask {
        use Preset::*;
        let preset = match (self.shape, block) {
            (Shape::Disk, false) => LowPass,
            (Shape::Disk, true) => HighPass,
            (Shape::Pair, false) => Isolate,
            (Shape::Pair, true) => Notch,
            (Shape::Annulus, false) => BandPass,
            (Shape::Annulus, true) => BandStop,
            (Shape::Rectangle, _) => Clear,
        };
        let mut mask = Mask {
            preset,
            center_mm: self.center,
            pair_origin_mm: self.origin,
            radius_mm: self.radius,
            width_mm: self.width,
            feather_mm: self.feather,
            ..Default::default()
        };
        if self.shape == Shape::Rectangle {
            mask.transmission = f64::from(block);
            mask.strokes.push(Stroke {
                shape: clip_optics::mask::paint::Shape::Rectangle,
                points: self.corners().to_vec(),
                amplitude: f64::from(!block),
                conjugate: false,
                feather_mm: self.feather,
                ..Default::default()
            });
        }
        mask
    }

    pub fn corners(self) -> [[f64; 2]; 2] {
        [-1., 1.].map(|s| {
            [
                self.center[0] + s * self.radius,
                self.center[1] + s * self.width * 0.5,
            ]
        })
    }

    pub fn drag(&mut self, start: [f64; 2], end: [f64; 2], pitch: f64) {
        let [a, b] = [start, end].map(|p| p.map(|v| v.clamp(-9e4, 9e4)));
        let dx = (a[0] - b[0]).abs();
        let dy = (a[1] - b[1]).abs();
        self.center = a;
        if dx.hypot(dy) < pitch * 0.25 {
            return;
        }
        if self.shape == Shape::Rectangle {
            self.center = std::array::from_fn(|i| 0.5 * (a[i] + b[i]));
            self.radius = (0.5 * dx).max(0.5 * pitch).clamp(1e-7, 1e4);
            self.width = dy.max(pitch).clamp(1e-7, 1e4);
        } else {
            self.radius = dx.hypot(dy).clamp(1e-7, 1e4);
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
struct Mix {
    gain: f64,
    phase: f64,
    exposure: f32,
}
impl Default for Mix {
    fn default() -> Self {
        Self {
            gain: 1.,
            phase: 0.,
            exposure: 0.,
        }
    }
}
impl Mix {
    fn weight(self) -> C {
        C::from_polar(self.gain, self.phase.to_radians())
    }
}

#[derive(Clone)]
struct Request {
    source: Weak<ResultSet>,
    window: Window,
    mix: Mix,
}

struct Reading {
    request: Request,
    samples: Arc<[Contribution]>,
    warnings: Vec<String>,
    tiles: Vec<Tile>,
}

#[derive(Default)]
pub(super) struct Session {
    pub window: Window,
    mix: Mix,
    pending: Option<AsyncSlot<Request, Result<Reading, String>>>,
    reading: Option<Reading>,
    error: Option<(Request, String)>,
    pub probe: Option<[f64; 2]>,
    pub current: bool,
    spatial: bool,
}

impl Request {
    fn same_selection(&self, b: &Self) -> bool {
        self.source.ptr_eq(&b.source) && self.window == b.window
    }
    fn matches(&self, b: &Self) -> bool {
        self.same_selection(b) && self.mix == b.mix
    }
}

impl Session {
    pub fn suspend(&mut self) {
        self.pending = None;
        self.reading = None;
        self.error = None;
        self.current = false;
    }

    pub fn tile(&self, view: View) -> Option<&Tile> {
        self.reading.as_ref()?.tiles.iter().find(|t| t.view == view)
    }

    fn publish(&mut self, key: &Request) {
        let Some((done, result)) = AsyncSlot::take_ready(&mut self.pending) else {
            return;
        };
        if !done.source.ptr_eq(&key.source) {
            return;
        }
        match result.map_err(|e| e.to_string()).and_then(|r| r) {
            Ok(r) => {
                self.reading = Some(r);
                self.error = None;
            }
            Err(e) if done.matches(key) => {
                self.error = Some((done, e));
            }
            _ => {}
        }
    }

    pub fn tick(&mut self, ctx: &egui::Context, frame: &Arc<ResultSet>, s: &Settings) {
        let key = Request {
            source: Arc::downgrade(frame),
            window: self.window,
            mix: self.mix,
        };
        self.publish(&key);
        self.current = self
            .reading
            .as_ref()
            .is_some_and(|r| r.request.matches(&key));
        if self.error.as_ref().is_some_and(|(k, _)| k.matches(&key)) || self.current {
            self.pending = None;
            return;
        }
        self.error = None;
        ctx.request_repaint_after(Duration::from_millis(20));
        if let Some(job) = &self.pending {
            if job.key.same_selection(&key)
                || (frame.detected.len() <= 256 * 256 && job.key.source.ptr_eq(&key.source))
            {
                return;
            }
            self.pending = None;
        }
        let cached = self
            .reading
            .as_ref()
            .filter(|r| r.request.same_selection(&key))
            .map(|r| (r.samples.clone(), r.warnings.clone()));
        let frame = frame.clone();
        let settings = s.clone();
        self.pending = Some(super::super::data::preview(
            ctx,
            key,
            move |ctx, key, cancel| key.render(ctx, &frame, &settings, cached, cancel),
        ));
    }
}

impl Lab {
    pub(super) fn open_frequencies(&mut self) {
        self.panel = Pane::Explore;
        self.display.layout = display::Layout::Compare;
        self.display.focus = View::Filtered;
    }

    pub(super) fn explore_pair(&mut self, pair: [[f64; 2]; 2], radius: f64) {
        self.frequency.window = Window {
            shape: Shape::Pair,
            center: pair[0],
            origin: std::array::from_fn(|k| (pair[0][k] + pair[1][k]) * 0.5),
            radius,
            ..Default::default()
        };
        self.frequency.mix = Default::default();
        self.open_frequencies();
    }
}
