//! Install coefficients on the same vibrating surface. Positions, momenta,
//! live contacts, strain, pressure in flight and noise phase stay on the
//! renderer. Solved plates with different eigenvectors use Release instead.
use super::*;

impl Resonator {
    pub(super) fn retune(&mut self, prepared: &Self) {
        self.params = prepared.params;
        self.phase = prepared.phase;
    }
}

impl Voice {
    pub(in super::super) fn retune(&mut self, prepared: &mut Self, p: Piece) {
        debug_assert_eq!(self.id, prepared.id);
        debug_assert_eq!(self.count, prepared.count);
        self.install_modes(prepared);
        // Keep momentum in the pad, but follow the new hardness.
        if let (Some(tip), Some(next)) = (&mut self.soft_impact, &prepared.soft_impact) {
            tip.fraction = next.fraction;
        }
        for (pad, next) in self.pads.iter_mut().zip(prepared.pads.iter()) {
            pad.retune(next);
        }
        if let (Some(body), Some(next)) = (&mut self.body, &prepared.body) {
            body.retune(next);
        }
        if let (Some(bed), Some(next)) = (&mut self.bed, &prepared.bed) {
            bed.retune(next, p);
        }
        if metal(self.id) {
            self.grip.scale = prepared.grip.scale;
            self.wash.retune(&prepared.wash);
            if self.id == HAT {
                std::mem::swap(&mut self.aperture, &mut prepared.aperture);
                self.rim_contact.retune(&prepared.rim_contact);
                self.hands.pivot.retune(&prepared.hands.pivot);
                // The clutch responds to the stick independently of pedal travel.
                for (hoop, next) in self.hoop.iter_mut().zip(&prepared.hoop) {
                    hoop.retune(next);
                }
            }
        }
        self.focus(p);
    }

    fn install_modes(&mut self, prepared: &Self) {
        self.dipole = prepared.dipole;
        self.dipole_load = prepared.dipole_load;
        self.emission = prepared.emission;
        self.listener = prepared.listener;
        let b = &prepared.bank;
        self.bank.mic.clone_from(&b.mic);
        self.bank.under.clone_from(&b.under);
        self.bank.observer.clone_from(&b.observer);
        self.bank.inverse_mass = b.inverse_mass;
        self.bank.radiation = b.radiation;
        self.bank.absorption = b.absorption;
        self.bank.phase = b.phase;
        let plate = metal(self.id);
        for (k, &next) in prepared.modes[..self.count].iter().enumerate() {
            if next.hz == 0. {
                self.reset_mode(k);
            } else {
                self.modes[k] = next;
                if self.glide != 0. {
                    self.bank.phase.set(k, next.retuned(self.glide, plate));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use metalwork::{Design, Template};
    use surface::construction::Request;

    fn compare(slot: usize, mut p: Piece, plate: Option<Arc<Solution>>) {
        let id = kind(slot);
        if !metal(id) {
            p.gels[0] = Gel {
                xy: [0.47, 0.26],
                grams: 3.,
            };
        }
        let mut live = Voice::built(slot, p, plate.clone());
        live.hit(p, 0.43, 0.84, 0.71);
        if id == HAT {
            live.pedal(0.9, p.open, 0.6);
        }
        for frames in [4, 1141, 130] {
            for _ in 0..frames {
                live.frame(p, 0.);
            }
            let mut reference = live.clone();
            p.damping = (p.damping + 0.04).min(0.87);
            p.close += 1.;
            if !metal(id) {
                p.offsets[0][2] += 36;
                p.edge[0] *= 1.03;
                p.depth *= 1.01;
            }
            if id == KICK {
                p.port = if p.port > 0. { 0. } else { 4. };
            } else if id == SNARE {
                p.wire_tension *= 0.86;
                p.released = frames == 1141;
            }
            reference.configure(p);
            let mut prepared = Voice::built(slot, p, plate.clone());
            live.retune(&mut prepared, p);
            assert_eq!(live.field(), reference.field(), "{}", NAMES[slot]);
            for frame in 0..550 {
                if frame == 253 {
                    live.hit(p, 0.62, 0.71, 1.67);
                    reference.hit(p, 0.62, 0.71, 1.67);
                }
                assert_eq!(
                    live.frame(p, 0.),
                    reference.frame(p, 0.),
                    "{} after {frames} frames, offset {frame}",
                    NAMES[slot]
                );
                assert_eq!(live.local, reference.local, "{}", NAMES[slot]);
            }
        }
    }

    #[test]
    fn prepared_retuning_preserves_ringing_surfaces_and_live_contacts_sample_for_sample() {
        for (slot, p) in Kit::default().pieces.into_iter().enumerate() {
            compare(slot, p, None);
        }
    }

    #[test]
    fn prepared_retuning_preserves_solved_plate_wash_and_pedal_contact() {
        for id in [HAT, CRASH] {
            let p = Kit::default().pieces[id];
            let mut d = Design::from_piece(p);
            *d.face_mut(id == HAT) = Template::Vintage.face();
            let s = Request::new(id, p, d).solve(&|| false).unwrap();
            compare(id, s.voicing(p), Some(Arc::new(s)));
        }
    }
}
