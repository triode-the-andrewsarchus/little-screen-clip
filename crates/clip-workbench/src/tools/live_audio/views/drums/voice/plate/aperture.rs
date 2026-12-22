//! Performance-rate coefficients for an already mounted pair. The gap
//! changes the mechanical losses and the size of the radiating dipole.
//! It does not change the eigenvectors or either capsule's projection.
use super::*;

#[derive(Clone, Copy, Default)]
pub(super) struct HatMode {
    sustain: f32,
    mid: f32,
    air_loss: f32,
    efficiency: f32,
}

impl HatMode {
    pub(super) fn new(mode: PlateMode, air_loss: f32, efficiency: f32) -> Self {
        Self {
            sustain: mode.t60,
            mid: 1. / (1. + ((mode.hz - 3100.) / 1190.).powi(4)),
            air_loss,
            efficiency,
        }
    }

    fn loss(&self, decay: f32, gap: f32, solved: bool) -> f32 {
        // A free plate leaves a quiet middle register after the hiss.
        // Solved modes already include individual radiation losses.
        // The analytical bank needs a stronger contrast between bands.
        let (middle, outer) = if solved { (1.24, 0.67) } else { (2.20, 1.28) };
        let t60 = decay * self.sustain * (1. + middle * self.mid * gap.powi(5))
            / (1. + outer * (1. - self.mid) * gap * gap);
        self.air_loss * Mode::loss(t60)
    }
}

#[derive(Clone)]
pub(in super::super) struct Aperture {
    pub(super) modes: [HatMode; PARTS],
    mic: Field,
    back: Field,
    target: [f32; PARTS],
    remaining: u8,
}

impl Aperture {
    pub(in super::super) fn new() -> Self {
        Self {
            modes: [HatMode::default(); PARTS],
            mic: [[0.; 2]; PARTS],
            back: [[0.; 2]; PARTS],
            target: [0.; PARTS],
            remaining: 0,
        }
    }

    pub(in super::super) fn pickup(&mut self, k: usize, mic: Pair, back: Pair) {
        self.mic[k] = mic;
        self.back[k] = back;
    }

    pub(super) fn tune(
        &mut self,
        modes: &mut [Mode; PARTS],
        bank: &mut Motion,
        p: Piece,
        solved: bool,
        glide: f32,
        ramp: bool,
    ) {
        let decay = p.decay(HAT);
        for (k, m) in modes.iter_mut().enumerate() {
            let h = self.modes[k];
            m.loss = h.loss(decay, p.open, solved);
            bank.phase.set(k, m.retuned(glide, true));
            let gain = if solved {
                solved::projection(HAT, p, m.hz) * h.efficiency
            } else {
                1.
            };
            self.target[k] = gain * radiation(HAT, p, m.hz, solved);
        }
        self.remaining = if ramp { 48 } else { 0 };
        if !ramp {
            bank.radiation = self.target;
        }
    }

    pub(in super::super) fn settle(&mut self, bank: &mut Motion) {
        self.remaining = self.remaining.min(1);
        self.advance(bank);
    }

    // Rim impulses and damping start on the event sample. Dezipper the
    // radiation of already moving plates over 1 ms. If a second controller
    // event arrives mid-ramp, start from the actual instantaneous gains.
    pub(in super::super) fn advance(&mut self, bank: &mut Motion) {
        if self.remaining == 0 {
            return;
        }
        let step = 1. / self.remaining as f32;
        self.remaining -= 1;
        for (i, (&to, gain)) in self.target.iter().zip(&mut bank.radiation).enumerate() {
            *gain = if self.remaining == 0 {
                to
            } else {
                *gain + (to - *gain) * step
            };
            bank.mic.set(i, self.mic[i].map(|v| v * *gain));
            bank.under.set(i, self.back[i].map(|v| v * *gain));
        }
    }
}

impl Voice {
    pub(in super::super::super) fn aperture(&mut self, p: Piece) {
        if let Some(gap) = &mut self.aperture {
            self.wash.configure(HAT, p);
            if let Some(s) = &self.construction {
                self.wash.on_blank(HAT, p, s);
            }
            gap.tune(
                &mut self.modes,
                &mut self.bank,
                p,
                self.construction.is_some(),
                self.glide,
                true,
            );
            if self.moving == 0 {
                gap.settle(&mut self.bank);
            }
        }
    }
}
