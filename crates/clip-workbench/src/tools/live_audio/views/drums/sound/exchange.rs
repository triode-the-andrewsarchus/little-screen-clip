//! Structural edits arrive as already-built banks. A detached old plate
//! releases into the same acoustic paths without receiving the next blow.
//! The paired return queue hands unused allocations back to the editor.
use super::*;

const RELEASE: u16 = 2304; // 48 ms at the engine sample rate
pub(super) const QUEUE: usize = 128;

pub(super) struct Banks {
    pub(super) scene: Option<Box<scene::Edit>>,
    pub(super) voices: [Option<Box<Voice>>; N],
    pub(super) retunes: u32,
    pub(super) projections: [Option<Box<Projection>>; N],
    opening: f32,
}

impl Banks {
    pub(super) fn prepare(kit: &Kit, before: &Plates, after: &Plates, g: &Geometry) -> Self {
        let voices = std::array::from_fn(|id| {
            if !metal(id) || before.serial(id) == after.serial(id) {
                return None;
            }
            Some(Box::new(Voice::placed(
                id,
                kit.pieces[id],
                after.get(id).cloned(),
                g.footprints[id],
            )))
        });
        Self {
            scene: None,
            retunes: 0,
            projections: Default::default(),
            voices,
            opening: kit.pieces[HAT].open,
        }
    }
}

#[derive(Default)]
pub(super) struct Release {
    detached: Option<(Box<Voice>, Piece)>,
    remaining: u16,
    // Extremely fast recall can overtake a release. Keep only the most
    // recent replacement, then use this slot to park the spent bank.
    incoming: Option<Box<Voice>>,
    // The active surface keeps its own contact and radiation properties
    // until a queued bank takes over. Performance controls remain live.
    waiting: Option<Piece>,
}

impl Release {
    fn begin(
        &mut self,
        active: &mut Box<Voice>,
        mut next: Box<Voice>,
        piece: Piece,
    ) -> Option<Box<Voice>> {
        next.serial = active.serial;
        let previous = std::mem::replace(active, next);
        if !previous.ringing() {
            return Some(previous);
        }
        self.remaining = RELEASE;
        self.detached.replace((previous, piece)).map(|(v, _)| v)
    }

    fn offer(
        &mut self,
        active: &mut Box<Voice>,
        next: Box<Voice>,
        piece: Piece,
    ) -> Option<Box<Voice>> {
        if self.waiting.is_some() || (self.remaining > 0 && active.ringing()) {
            self.waiting.get_or_insert(piece);
            return self.incoming.replace(next);
        }
        self.begin(active, next, piece)
    }

    pub(super) fn playing(&self, requested: Piece) -> Piece {
        if let Some(previous) = self.waiting {
            Piece {
                open: requested.open,
                ..previous
            }
        } else {
            requested
        }
    }

    pub(super) fn active(&self) -> bool {
        self.remaining > 0
    }

    pub(super) fn cancel(&mut self, current: &mut Box<Voice>, piece: Piece) {
        self.remaining = 0;
        self.finish(current, piece, 0);
    }

    pub(super) fn target<'a>(&'a mut self, current: &'a mut Voice) -> &'a mut Voice {
        if self.waiting.is_some() {
            self.incoming.as_deref_mut().expect("queued release bank")
        } else {
            current
        }
    }

    pub(super) fn render(&mut self, current: &mut Voice, audio: &mut [f32; 2]) {
        let Some((old, p)) = &mut self.detached else {
            return;
        };
        // Smoothstep has zero slope at both ends. Only freely decaying
        // sound leaves the old bank; its pressure is summed *before*
        // propagation and is never used as an extra incident field.
        let t = f32::from(self.remaining) / f32::from(RELEASE);
        let gain = t * t * (3. - 2. * t);
        let tail = old.frame(*p, 0.);
        for i in 0..2 {
            audio[i] += gain * tail[i];
            current.local[i] += gain * old.local[i];
        }
        current.under_detail += gain * old.under_detail;
        current.bow_onset += gain * old.bow_onset;
        self.remaining -= 1;
    }

    pub(super) fn finish(&mut self, current: &mut Box<Voice>, piece: Piece, grip: u8) {
        if self.remaining == 0 && self.waiting.is_some() {
            let old = self.playing(piece);
            self.waiting = None;
            if let Some(mut next) = self.incoming.take() {
                next.grip.set(grip);
                next.aperture(piece);
                self.incoming = self.begin(current, next, old);
            }
        }
    }
}

impl Engine {
    #[cfg(test)]
    // Offline callers may construct their replacements immediately.
    // Live controls prepare them before publishing the command instead.
    pub(super) fn install(&mut self, plates: Plates) {
        let kit = self.state.kit;
        let mut before = Plates::default();
        for (id, voice) in self.voices.iter().enumerate() {
            if let Some(s) = &voice.construction {
                before.set(id, Some(s.clone()));
            }
        }
        if before == plates {
            return;
        }
        let g = Geometry::new(&kit);
        let mut banks = Banks::prepare(&kit, &before, &plates, &g);
        self.transfer_fade.retire(&mut self.transfer);
        self.transfer = sympathy::Network::new(&kit, &g, &plates, None).render(kit.coupling);
        self.mount(&mut banks, &kit);
        self.mounted = 0;
    }

    pub(super) fn mount(&mut self, banks: &mut Banks, kit: &Kit) {
        if let Some(scene) = &mut banks.scene {
            scene.install(self);
        }
        for (id, slot) in banks.voices.iter_mut().enumerate() {
            if let Some(projection) = &banks.projections[id] {
                self.release[id]
                    .target(&mut self.voices[id])
                    .aim(kit.pieces[id], projection);
            }
            let Some(mut ready) = slot.take() else {
                continue;
            };
            let p = self.state.kit.pieces[id];
            ready.grip.set(self.state.play.grips[id]);
            if id == HAT && banks.opening != p.open {
                ready.aperture(Piece {
                    open: p.open,
                    ..kit.pieces[id]
                });
            }
            if banks.retunes & (1 << id) != 0 {
                self.release[id]
                    .target(&mut self.voices[id])
                    .retune(&mut ready, kit.pieces[id]);
                *slot = Some(ready);
            } else {
                *slot = self.release[id].offer(&mut self.voices[id], ready, p);
            }
            self.mounted |= 1 << id;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::surface::construction::Request;
    use super::*;
    use metalwork::Design;

    fn blank(p: Piece) -> Plates {
        let mut plates = Plates::default();
        let s = Request::new(CRASH, p, Design::from_piece(p))
            .solve(&|| false)
            .unwrap();
        plates.set(CRASH, Some(Arc::new(s)));
        plates
    }

    #[test]
    fn solving_a_ringing_plate_preserves_the_first_sample_and_delayed_pressure() {
        let mut state = Setup::default();
        state.kit.coupling = 0.;
        let mut a = Engine::new(state, Default::default());
        let mut reference = Engine::new(state, Default::default());
        for e in [&mut a, &mut reference] {
            e.strike(CRASH, 0.91, 0.89);
            for _ in 0..3167 {
                e.frame();
            }
        }
        let blank = blank(state.kit.pieces[CRASH]);
        a.install(blank.clone());
        assert_eq!(
            a.mics[CRASH].history.line,
            reference.mics[CRASH].history.line
        );
        assert_eq!(a.frame(), reference.frame());
        assert_eq!(a.mics[CRASH].pair, reference.mics[CRASH].pair);
        let mut retained = 0.;
        let mut natural = 0.;
        for n in 1..RELEASE {
            if n == 119 {
                a.install(blank.clone());
            }
            a.frame();
            reference.frame();
            let value = a.mics[CRASH].raw;
            let free = reference.mics[CRASH].raw;
            retained += value * value;
            natural += free * free;
            let t = 1. - f32::from(n) / f32::from(RELEASE);
            assert!(
                (value - free * t * t * (3. - 2. * t)).abs() < 2e-6,
                "frame {n}"
            );
        }
        assert!(retained > 1e-5 && retained < natural);
        assert!(!a.release[CRASH].active());
        a.frame();
        assert_eq!(a.mics[CRASH].raw, 0.);
    }

    #[test]
    fn rapid_recall_coalesces_solves_and_keeps_strikes_on_the_live_bank() {
        let state = Setup::default();
        let mut e = Engine::new(state, Default::default());
        let solution = blank(state.kit.pieces[CRASH]);
        e.strike(CRASH, 0.83, 0.65);
        for _ in 0..200 {
            e.frame();
        }
        e.install(solution.clone());
        let serial = e.voices[CRASH].serial;
        e.strike(CRASH, 0.73, 0.79);
        assert_ne!(e.voices[CRASH].serial, serial);
        assert_eq!(e.release[CRASH].detached.as_ref().unwrap().0.serial, serial);
        for _ in 0..20 {
            e.frame();
        }
        for _ in 0..5 {
            let mut banks = Banks::prepare(
                &state.kit,
                &solution,
                &Plates::default(),
                &Geometry::new(&state.kit),
            );
            e.mount(&mut banks, &state.kit);
            e.apply(state, true);
            e.frame();
        }
        assert!(e.release[CRASH].waiting.is_some());
        for _ in 0..2 * RELEASE {
            assert!(e.frame().iter().all(|x| x.is_finite()));
        }
        assert!(e.voices[CRASH].construction.is_none());
        assert!(!e.release[CRASH].active());
        assert!(e.release[CRASH].waiting.is_none());
    }
}
