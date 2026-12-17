//! Radiation and unresolved-wave budget on a solved blank. The response
//! curves below are broadband recording fits. A nodal line stays a null:
//! never invent a resonance or a nonzero point displacement here.
use super::*;
use surface::construction::Family;

fn bands(hz: f32, lo: f32, hi: f32, [a, b, c]: [f32; 3]) -> f32 {
    let low = 1. / (1. + (hz / lo).powi(6));
    let high = 1. / (1. + (hi / hz.max(1.)).powi(6));
    b + (a - b) * low + (c - b) * high
}

// The paired plates radiate together at long wavelengths. A sparse
// retained bank needs more relative weight there than at coincidence.
// For a heavy ride, soften the persistent middle register instead.
fn projection(id: usize, p: Piece, hz: f32) -> f32 {
    let f = hz * p.size / 18.;
    match id {
        HAT => bands(f, 895., 2100., [2.35 + p.open, 1.65, 1.65]),
        RIDE => bands(f, 690., 2550., [0.96, 0.46, 1.48]),
        SPLASH => bands(f, 490., 1430., [1.63, 0.61, 1.04]),
        CHINA => bands(f, 760., 2400., [1.5, 1.52, 1.08]),
        _ => bands(f, 820., 2300., [1.18, 0.68, 1.12]),
    }
}

pub(super) fn configure(
    bank: &mut Motion,
    m: &mut Mode,
    k: usize,
    id: usize,
    p: Piece,
    s: &Solution,
) {
    let f = s.families[k];
    let t = (f.hz / 19_000.).clamp(0., 1.).sqrt();
    let mode = response(id, p, f.hz, t, 0., 0.);
    bank.inverse_mass[k] = 1. / f.mass.max(0.003);
    bank.observer.set(k, f.pressure());
    m.asymmetry = [f.split, 0.];
    m.configure(mode.hz, mode.t60, mode.level);
    m.hz = mode.hz.clamp(1., 19_000.);
    if f.hz < 1. || f.frequencies().into_iter().any(|hz| hz > 19500.) {
        m.weight = 0.;
    }
    let finish = &s.skin(id == HAT && k % 2 == 1).finish;
    let opening = finish.vents.min(1.);
    let efficiency = if f.order == 0 {
        f.efficiency[0]
    } else {
        0.5 * (f.efficiency[0] + f.efficiency[1])
    };
    // An efficient radiator also loses more energy. Air impedance
    // divided by areal mass gives about 45 / h(mm) per second. Add only
    // a fraction of the excess over the broad fitted decay.
    let air = 0.10 * 45. * efficiency / p.thickness;
    let edge = if id == HAT {
        0.
    } else {
        0.74 * opening + 1.6 * finish.fine
    };
    m.loss *= (-(air + edge) / RATE).exp();
    let mut drilled = p;
    drilled.holes = 1;
    let gain = radiation(id, p, m.hz) * (1. - opening) + radiation(id, drilled, m.hz) * opening;
    bank.radiation[k] = gain * projection(id, p, m.hz) * (1. + 0.48 * efficiency.sqrt());
}

/// Diameter and contact radius change which region of the plate the
/// stick loads. Redirect the fitted edge pulse to the actual flexural
/// modes instead of adding two fixed-frequency oscillators on top.
pub(super) fn drive(id: usize, p: Piece, r: f32, f: Family, opening: f32) -> f32 {
    if id == RIDE {
        let edge = ((r - 0.70) / 0.22).clamp(0., 1.);
        let bell = 1. - (r / p.plate.bell.max(0.001)).min(1.);
        let flex = 1. / (1. + ((f.hz / ride_flex_hz(p) - 1.) / 0.30).powi(4));
        (1. + 3.65 * flex * edge) * (1. + 2.3 * bell * cup_response(f.hz, p))
    } else if id == CRASH {
        // A broad shoulder stroke drives the low pulse on the solid
        // outer bow. An opening vents this pulse before the wash.
        let shoulder = (1. - ((r - 0.82) / 0.115).powi(2)).max(0.);
        1. + 2.8 * shoulder * (1. - opening) * crash_flex(f.hz, p)
    } else {
        1.
    }
}

impl Wash {
    pub(super) fn on_blank(&mut self, id: usize, p: Piece, s: &Solution) {
        let top = &s.top.finish;
        let mix = top.vents.min(1.);
        self.solved_ride = id == RIDE;
        self.fine = top.fine;
        self.drilled = mix;
        self.output = 0.077_f32.powf(top.fine);
        if id != HAT {
            let growth = if id == RIDE { 0. } else { top.vents };
            self.transfer *= 1. + 0.37 * growth;
            self.fast_loss = self.fast_loss.powf(1. + 0.62 * growth);
        }
        let mut drilled = p;
        drilled.holes = 1;
        if mix > 0. && matches!(id, CRASH | CHINA | SPLASH) {
            let solid = self.bands;
            self.configure_bands(id, drilled);
            for (band, old) in self.bands.iter_mut().zip(solid) {
                let m = &mut band.params;
                m.hz = old.params.hz + (m.hz - old.params.hz) * mix;
                m.loss = old.params.loss + (m.loss - old.params.loss) * mix;
                m.weight = old.params.weight + (m.weight - old.params.weight) * mix;
            }
        }
        for (k, band) in self.bands.iter_mut().enumerate() {
            let finish = &s.skin(id == HAT && k % 2 == 1).finish;
            let m = &mut band.params;
            m.hz = (m.hz * finish.speed.powi(2)).min(18500.);
            m.weight *= finish.unresolved(m.hz);
            band.phase = m.rotation(1.);
        }
        if let Some(scatter) = &mut self.scatter {
            // The reflected paths travel at the inferred group speed.
            // Match equivalent dispersion to the existing path solver.
            let mut stock = p;
            stock.thickness *= top.speed.powi(2);
            scatter.configure(stock, &self.bands);
            // Openings interrupt the long reflected paths. Less energy
            // from the slow band returns to replenish the high band.
            scatter.reflection = (-1.9 * top.vents).exp();
        }
    }
}
