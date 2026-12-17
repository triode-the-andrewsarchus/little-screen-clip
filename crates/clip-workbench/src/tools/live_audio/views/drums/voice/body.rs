//! Short, inharmonic resonances audible even with the snare wires off.
//! These are effective radiating modes of the assembled drum. A close
//! recording can't distinguish an individual hoop, head or shell path.
use super::*;

#[derive(Default, Clone)]
pub(super) struct Body {
    modes: [Mode; 9],
    coupling: f32,
    peak: f32,
    active: u32,
    pub(super) outside: f32,
}

impl Body {
    pub(super) fn configure(&mut self, id: usize, p: Piece) {
        let material = [1., 1.026, 0.963, 1.038, 1.014, 0.985][p.material];
        let diameter = 14. / p.size;
        // The lower band tracks diameter more strongly than the cluster
        // around 2 kHz. Vary that cluster with depth and local head pitch.
        let lower = match id {
            SNARE => 840. * diameter,
            KICK => 1040. * (22. / p.size),
            _ => (16200. / p.size).min(1410.),
        };
        let structure = material * diameter.powf(0.12) * (8. / p.depth).powf(0.045);
        let head = (p.head_pitch(0) / 230.).powf(0.11);
        let (gain, time) = match id {
            SNARE => (0.00066, 0.51),
            KICK => (0.000114, 0.333),
            _ => (0.000116, 0.45 * (12. / p.size).powf(0.8)),
        };
        let reference = if id == KICK { 0.40 } else { 0.19 };
        let loading = (1. + 2. * reference) / (1. + 2. * p.damping);
        let time = time * loading * [1., 0.98, 0.80, 1.06, 1.][p.heads[0]];
        let brightness = if id == KICK { 0.65 } else { 0.34 };
        let bands = [
            (lower * material, 1.1, 2.2),
            (1230. * head, 1., -1.91),
            (1630. * structure.sqrt(), 1.04, 0.93),
            (1780. * material, 0.92, -0.85),
            (2040. * structure.sqrt(), 0.96, 0.98),
            (2460. * head, 0.99, -0.93),
            (2730. * material, 0.87, 0.88),
            (3490. * structure, 0.85, -brightness),
            (4360. * material, 0.75, brightness),
        ];
        for (mode, (hz, sustain, level)) in self.modes.iter_mut().zip(bands) {
            // Resolve each group as a pair instead of one whistling tone.
            mode.asymmetry = [0., 0.026 + (16. + p.depth * 1.25) / hz];
            mode.configure(hz, time * sustain, gain * level);
        }
    }

    pub(super) fn place(&mut self, id: usize, radius: f32) {
        // Near the bearing edge the tip can see a large reaction force
        // despite moving very little film. Use the overlap of the first
        // axisymmetric mode for the head path, plus a weaker hoop path.
        let (_, overlap) = surface::radial(id, 0, radius);
        self.coupling = (0.10 + 1.18 * overlap.powi(2)).min(1.);
    }

    pub(super) fn rest(&mut self) {
        self.active = 0;
        self.peak = 0.;
        for mode in &mut self.modes {
            mode.x = [0.; 2];
            mode.y = [0.; 2];
        }
    }

    pub(super) fn sample(&mut self, force: f32, loss: f32) -> f32 {
        // The compression peak drives a short impulse. A second contact
        // adds to the running bank, including each bounce of a press roll.
        if self.peak > force {
            for mode in &mut self.modes {
                mode.y[0] += mode.weight * self.peak.min(300.) * self.coupling;
            }
            self.active = RATE as u32 * 2;
            // Ignore force fluctuations until the tip actually lifts.
            self.peak = -1.;
        }
        if force == 0. || self.peak >= 0. {
            self.peak = force;
        }
        self.outside = 0.;
        if self.active == 0 {
            return 0.;
        }
        self.active -= 1;
        let mut sum = 0.;
        for mode in &mut self.modes {
            mode.step(loss);
            sum += mode.x[0];
            // The other axis of each pair radiates through the far head.
            self.outside += mode.x[1];
        }
        if self.active == 0 {
            self.rest();
        }
        sum
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upper_modes_keep_ringing_between_impacts_and_stop_at_rest() {
        let mut body = Body::default();
        body.configure(KICK, Kit::default().pieces[KICK]);
        body.place(KICK, 0.1);
        assert_eq!(body.sample(60., 1.), 0.);
        body.sample(55., 1.);
        let mut free = body.clone();
        for f in [52., 57., 53., 0.] {
            assert_eq!(body.sample(f, 1.), free.sample(0., 1.));
        }
        body.sample(60., 1.);
        free.sample(0., 1.);
        let mut new_hit = Body::default();
        new_hit.configure(KICK, Kit::default().pieces[KICK]);
        new_hit.place(KICK, 0.1);
        new_hit.sample(60., 1.);
        for _ in 0..256 {
            let expected = free.sample(0., 1.) + new_hit.sample(0., 1.);
            assert!((body.sample(0., 1.) - expected).abs() < 1e-5);
        }
        body.rest();
        assert_eq!(body.sample(0., 1.), 0.);
    }

    fn upper_energy(id: usize, piece: Piece, radius: f32, velocity: f32, start: usize) -> f32 {
        let mut voice = Voice::new(id, piece);
        voice.hit(piece, radius, velocity, 0.);
        for _ in 0..start {
            voice.frame(piece, 0.);
        }
        let mut body = voice.body.unwrap();
        (0..2400).map(|_| body.sample(0., 1.).powi(2)).sum()
    }

    #[test]
    fn unwired_drums_retain_short_bright_modes_that_respond_to_damping() {
        for id in 0..HAT {
            let mut piece = Kit::default().pieces[id];
            piece.wires = 0;
            let [open, damped] = [0.12, 0.82].map(|damping| {
                piece.damping = damping;
                upper_energy(id, piece, 0.27, 0.73, 4800)
            });
            assert!(open > 1e-7 && open > damped * 3., "{id}: {open} {damped}");
        }
    }

    #[test]
    fn larger_edge_forces_do_not_overdrive_the_upper_resonances() {
        let piece = Kit::default().pieces[SNARE];
        let [center, outer] = [0.3, 0.7].map(|r| upper_energy(SNARE, piece, r, 1., 1440));
        assert!(
            outer > center * 0.025 && outer < center,
            "{outer} / {center}"
        );
    }
}
