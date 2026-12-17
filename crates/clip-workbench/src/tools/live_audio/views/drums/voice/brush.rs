//! Aggregate wire contacts. The fan samples the same modal field as the
//! stick. Only the unresolved tip friction has a separate noise component.
use super::*;

#[derive(Clone, Default)]
pub(super) struct Brush {
    tap: f32,
    concentration: f32,
    tick: usize,
    target: f32,
    remaining: usize,
    load: f32,
    low: f32,
    high: f32,
    pub sound: f32,
}

impl Brush {
    pub fn tap(&mut self, speed: f32, pitch: f32) {
        // Less of a broad contact cluster reaches a low, slow head
        // during the first few milliseconds.
        self.concentration = (pitch / 185.).clamp(0.35, 1.);
        self.tap = speed;
    }
    pub fn active(&self) -> bool {
        self.tap > 0. || self.remaining > 0 || self.load > 0.
    }
    fn load(&mut self) -> f32 {
        // A missed pointer-up must not leave an indefinitely playing scrape.
        if self.remaining > 0 {
            self.remaining -= 1;
        } else {
            self.target = 0.;
        }
        self.load += 0.004 * (self.target - self.load);
        if self.target == 0. && self.load < 0.0001 {
            self.load = 0.;
        }
        self.load
    }
    fn cluster(&mut self) -> f32 {
        if self.tap == 0. {
            return 0.;
        }
        // The middle wires arrive first. Spread contacts over about
        // 18 ms, with most of their energy in the first 5–15 ms.
        self.tick += 1;
        let phase = self.tick as f32 / (RATE * 0.018);
        if phase >= 1. {
            self.tap = 0.;
        }
        self.tap * 4. * phase * (1. - phase)
    }
}
impl Voice {
    pub fn brushing(&self) -> bool {
        self.brush.active()
    }
    pub fn sweep(&mut self, p: Piece, r: f32, angle: f32, pressure: f32, speed: f32) {
        let Some(span) = p.brush_span() else { return };
        if !self.brushing() || self.age > 384000 {
            self.begin(r, angle, pressure);
        }
        self.ring = 1.;
        self.strike = [r, angle, pressure];
        self.place_brush(span);
        self.brush.remaining = (RATE * 0.042) as usize;
        self.brush.target = pressure * speed.clamp(0., 2.).sqrt();
    }
    pub(super) fn place_brush(&mut self, span: f32) {
        self.stick = Stick::default();
        self.patch = span;
        let [r, angle, _] = self.strike;
        let x = r * angle.cos();
        let y = r * angle.sin();
        // Sample five patches across the metal fan. Overhanging wires
        // don't load the membrane. Reproject only on a new gesture point.
        let spots = [-1., -0.5, 0., 0.5, 1.].map(|u| {
            let x = x + span * u;
            (x.hypot(y), y.atan2(x))
        });
        for (k, m) in self.modes[..self.count].iter_mut().enumerate() {
            m.tip = [0.; 2];
            for (radius, theta) in spots {
                if radius > 1. {
                    continue;
                }
                let shape = surface::basis(self.id, k, radius, theta);
                let weight = if metal(self.id) {
                    m.weight
                } else {
                    m.participation
                };
                for (tip, component) in m.tip.iter_mut().zip(shape) {
                    *tip += component * weight / spots.len() as f32;
                }
            }
        }
        if metal(self.id) {
            self.glide = 0.;
        }
    }
    pub(super) fn stroke_brush(&mut self, p: Piece) {
        let noise = self.rand();
        let brush = &mut self.brush;
        let tap = brush.cluster();
        let sweep = brush.load();
        let plate = metal(self.id);
        let roughness = if plate {
            0.7 + p.plate.grooves
        } else if p.heads[0] == 1 {
            1.
        } else {
            0.62
        };
        // Wire friction depends on normal pressure and traverse speed.
        // Thin steel tips on a plate retain more of the high band.
        brush.low += (if plate { 0.88 } else { 0.40 }) * (noise - brush.low);
        brush.high += 0.075 * (brush.low - brush.high);
        let scratch = brush.low - brush.high;
        let tap_noise = if plate { 0.3 } else { 0.16 };
        brush.sound = (tap * tap_noise + sweep * 0.18 * roughness) * scratch;
        let speed: f32 = self.modes[..self.count]
            .iter()
            .map(|m| dot(m.tip, m.y))
            .sum();
        // A brief load plus irregular tip collisions, resisted by an
        // already moving head. Sustained dragging damps the touched patch.
        let onset = (brush.tick as f32 - RATE * 0.005) / (RATE * 0.0013);
        let first = if plate {
            0.
        } else {
            9.0 * brush.concentration / (1. + onset.powi(4))
        };
        let drive = tap * (first + 1. + 2.5 * noise) + sweep * (0.22 + 0.16 * roughness * scratch);
        self.force = (drive - (tap + sweep) * speed * 0.18).clamp(0., 14.);
        for m in &mut self.modes[..self.count] {
            let impulse = self.force / RATE * m.inverse_mass;
            for (v, t) in m.y.iter_mut().zip(m.tip) {
                *v += impulse * t;
            }
        }
        if plate {
            self.rasp = (self.rasp + 0.00044 * tap + 0.000012 * sweep).min(1.65);
        }
        if !brush.active() {
            brush.sound = 0.;
            self.patch = 0.;
        }
    }
}
