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
    flex: f32,
    grit: f32,
    filter: Pair,
    pub normal: f32,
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
        self.tap > 0. || self.flex > 0. || self.remaining > 0 || self.load > 0.
    }
    fn load(&mut self, plate: bool) -> f32 {
        // A missed pointer-up must not leave an indefinitely playing scrape.
        if self.remaining > 0 {
            self.remaining -= 1;
        } else {
            self.target = 0.;
        }
        // Bristles relax over about 13 ms against a head. Bound the
        // residual after the final gesture packet as well as its peak.
        let (rate, floor) = if plate {
            (0.004, 0.0001)
        } else {
            (0.00165, 0.003)
        };
        self.load += rate * (self.target - self.load);
        if self.target == 0. && self.load < floor {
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
    fn head_contact(&mut self, tap: f32, sweep: f32, roughness: f32, noise: f32) -> f32 {
        // A loaded fan keeps vibrating after the last wire lands.
        // About 17 ms per e-fold on the close-mic tap envelope.
        self.flex = tap.max(0.99875 * self.flex);
        if self.flex < 0.0001 && tap == 0. {
            self.flex = 0.;
        }
        // Slow fluctuations of the same surface affect both the local
        // force and the friction heard above the moving fan.
        self.grit += 0.002 * (noise - self.grit);
        let drag = sweep * roughness * (1. + 5. * self.grit).clamp(0.5, 1.5);
        let tap_noise = (self.low - self.high) * self.flex * 0.17;
        let scrape = (noise - self.high) * drag * 0.028;
        // Broad bristle response fitted to 4–8 kHz sweep energy.
        // Second-order low pass, 7.1 kHz, Q 1.18 at 48 kHz.
        let input = (tap_noise + scrape) * 0.14993322;
        self.sound = input + self.filter[0];
        self.filter[0] = 2. * input + 0.8933456 * self.sound + self.filter[1];
        self.filter[1] = input - 0.4930785 * self.sound;

        // Only the coherent compression of a tap drives the short
        // structural modes. Individual wire impacts move the membrane.
        let onset = (self.tick as f32 - RATE * 0.005) / (RATE * 0.0013);
        let first = 9. * self.concentration / (1. + onset.powi(4));
        self.normal = tap * (first + 1.) * 1.95;
        let drag_load = 0.05 + 0.42 * noise * roughness + 0.3 * self.grit;
        tap * (first + 1. + 2.5 * noise) * 1.35 + sweep * drag_load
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
        let plate = metal(self.id);
        let sweep = brush.load(plate);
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
        let drive = if plate {
            let scratch = brush.low - brush.high;
            brush.sound = (tap * 0.3 + sweep * 0.18 * roughness) * scratch;
            tap * (1. + 2.5 * noise) + sweep * (0.22 + 0.16 * roughness * scratch)
        } else {
            brush.head_contact(tap, sweep, roughness, noise)
        };
        let speed: f32 = self.modes[..self.count]
            .iter()
            .map(|m| dot(m.tip, m.y))
            .sum();
        // A brief load plus irregular tip collisions, resisted by an
        // already moving head. Sustained dragging damps the touched patch.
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
            brush.filter = [0.; 2];
            self.patch = 0.;
        }
    }
}
