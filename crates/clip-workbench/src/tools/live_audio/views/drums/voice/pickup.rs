//! The moving surface emits the same signal regardless of who is listening.
//! Project each capsule onto the modal basis on the control side. Only
//! multiply by live radiation gains on installation (including the CC4 ramp).
use super::*;

pub(in super::super) struct Projection {
    listener: placement::Footprint,
    front: Field,
    back: Field,
}

impl Projection {
    pub(in super::super) fn prepare(
        slot: usize,
        build: Option<Build>,
        spots: [placement::Footprint; 2],
        solved: Option<&Solution>,
    ) -> Self {
        let id = kind(slot);
        let field = |mic: placement::Footprint| {
            if let Some(b) = build {
                let focus = 0.54 / (1. + mic.height);
                let mut field = [[0.; 2]; PARTS];
                for (k, q) in field.iter_mut().take(b.count()).enumerate() {
                    let shape = b.shape(k, mic.radius.min(1.), mic.azimuth);
                    *q = std::array::from_fn(|i| (1. - focus) * [1., 0.42][i] + focus * shape[i]);
                }
                return field;
            }
            if let Some(s) = solved {
                return s.pickup(mic);
            }
            let mut field = [[0.; 2]; PARTS];
            let count = match id {
                TIMP => 20,
                _ if metal(id) => PARTS,
                _ => HEAD_PARTS,
            };
            for (k, pair) in field[..count].iter_mut().enumerate() {
                *pair = surface::pickup(id, k, mic);
            }
            field
        };
        Self {
            listener: spots[0],
            front: field(spots[0]),
            back: field(spots[1]),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct Emission {
    pub front: f32,
    pub back: f32,
    pub ring: f32,
}

impl Voice {
    pub(in super::super) fn aim(&mut self, p: Piece, projection: &Projection) {
        for k in 0..self.count {
            let a = projection.front[k];
            let b = projection.back[k];
            let e = self.emission[k];
            if let Some(gap) = self.aperture.as_mut() {
                gap.pickup(k, a, b);
                let gain = self.bank.radiation[k];
                self.bank.mic.set(k, a.map(|x| x * gain));
                self.bank.under.set(k, b.map(|x| x * gain));
            } else {
                self.bank.mic.set(k, a.map(|x| x * e.front));
                self.bank.under.set(k, b.map(|x| x * e.back));
                // Include the unresolvable concentric rings even over a node.
                if e.ring != 0. {
                    self.bank.mic.first[k] += e.ring * projection.front[0][0];
                    self.bank.under.first[k] +=
                        e.ring * projection.back[0][0] * self.modes[k].underside;
                }
            }
        }
        self.listener = projection.listener;
        self.focus(p);
    }

    pub(super) fn focus(&mut self, p: Piece) {
        if self.id == KICK
            && let Some(body) = &mut self.body
        {
            body.beater_focus = surface::beater_pickup(p, self.listener, self.strike);
        }
        if self.id == RIDE {
            self.wash.bow_focus = surface::bow_pickup(self.listener, self.strike);
        }
    }
}
