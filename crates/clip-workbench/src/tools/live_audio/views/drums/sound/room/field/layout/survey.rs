//! Geometry and air losses persist across mix changes. Only the producer
//! owns this cache. A layout shares immutable propagation coefficients
//! but always gets its own filter state, pressure coordinates and cursors.
use super::*;
use acoustics::modes::Spectrum;
use placement::Capsule;

pub(super) struct Probe {
    pub capsule: Capsule,
    pub bass: bass::Observer,
    // Keep the directional response and propagation loss separate. The
    // product with the fader stays in the same order as the direct path.
    paths: [(Return, f32); LINES],
}

impl Probe {
    fn new(mic: Capsule, shape: &Shape) -> Self {
        let paths = shape.ends.map(|origin| {
            let ray = Ray::direct(origin, mic.position);
            let samples = travel(ray.distance);
            let tap = Return {
                delay: samples as usize,
                fraction: samples.fract(),
                level: ray.response(mic),
            };
            (tap, attenuation(ray.distance, shape.decay.seconds[1]))
        });
        Self {
            capsule: mic,
            paths,
            bass: bass::Observer::new(&shape.spectrum.modes, mic),
        }
    }

    pub(super) fn taps(&self, gain: f32) -> [Return; LINES] {
        self.paths.map(|(tap, loss)| Return {
            level: gain * tap.level * loss,
            ..tap
        })
    }
}

struct Shape {
    decay: Decay,
    ends: [Point; LINES],
    spectrum: Spectrum,
    network: Network,
}

pub struct Survey {
    shape: Shape,
    sources: Arc<Vec<Source>>,
    chamber: Option<bass::Chamber>,
    probes: Vec<[Probe; 2]>,
}

impl Survey {
    pub fn new(k: &Kit, g: &Geometry) -> Option<Self> {
        let decay = k.space.decay();
        if decay.seconds == [0.; 3] {
            return None;
        }
        let ends = SCATTER.map(|p| Point::from(p).component_mul(&g.bounds.size));
        let mut spectrum = if k.space.treatment.modes {
            k.space.spectrum()
        } else {
            Spectrum::default()
        };
        // Preserve ringing modes across frequency crossings without any
        // sorting in the callback.
        spectrum.modes.sort_by_key(|m| m.order);
        let chamber = (!spectrum.modes.is_empty()).then(|| bass::Chamber::new(g, k, &spectrum));
        let sources = (0..N)
            .filter(|&i| k.has(i))
            .map(|i| Source::new(i, k, g, &ends, &decay))
            .collect();
        let shape = Shape {
            decay,
            ends,
            spectrum,
            network: Network::new(g, &decay),
        };
        let probes = Self::capsules(g)
            .map(|pair| pair.map(|mic| Probe::new(mic, &shape)))
            .collect();
        Some(Self {
            shape,
            chamber,
            sources: Arc::new(sources),
            probes,
        })
    }

    fn capsules(g: &Geometry) -> impl Iterator<Item = [Capsule; 2]> + '_ {
        g.close.iter().copied().chain([g.overhead, g.room])
    }

    pub fn place(&mut self, k: &Kit, g: &Geometry, moved: u32) {
        let shape = &self.shape;
        if moved != 0 {
            let sources = Arc::make_mut(&mut self.sources);
            sources.retain(|s| moved & (1 << s.id) == 0);
            for i in (0..N).filter(|&i| k.has(i) && moved & (1 << i) != 0) {
                sources.push(Source::new(i, k, g, &shape.ends, &shape.decay));
            }
            sources.sort_unstable_by_key(|s| s.id);
            if let Some(chamber) = &mut self.chamber {
                chamber.place(g, k, &shape.spectrum, moved);
            }
        }
        for (row, pair) in self.probes.iter_mut().zip(Self::capsules(g)) {
            for (probe, mic) in row.iter_mut().zip(pair) {
                if probe.capsule != mic {
                    *probe = Probe::new(mic, shape);
                }
            }
        }
    }

    pub(super) fn probe(&self, bus: usize, side: usize) -> &Probe {
        &self.probes[bus][side]
    }

    pub(super) fn modes(&self) -> usize {
        self.shape.spectrum.modes.len()
    }

    pub fn listen(&self, k: &Kit, solo: usize) -> Layout {
        let mixes = Array {
            survey: self,
            k,
            solo,
        }
        .mixes();
        Layout {
            chamber: self.chamber.clone(),
            network: self.shape.network,
            sources: self.sources.clone(),
            shared_drive: false,
            mixes,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listener_edit_reuses_all_emitters_and_a_moved_drum_keeps_old_snapshots_valid() {
        let mut k = Kit::default();
        k.space.treatment.modes = true;
        let mut g = Geometry::new(&k);
        let mut survey = Survey::new(&k, &g).unwrap();
        let before = survey.listen(&k, 0);
        k.pieces[SNARE].move_top(87.);
        k.pieces[SNARE].level = 0.74;
        k.space.spacing *= 0.5;
        g = Geometry::new(&k);
        survey.place(&k, &g, 0);
        let mut after = survey.listen(&k, 0);
        after.inherit(&before);
        assert!(after.shared_drive);
        k.channels[KICK].room = 0.71;
        let mut send = survey.listen(&k, 0);
        send.inherit(&after);
        assert!(!send.shared_drive);
        assert!(Arc::ptr_eq(&before.sources, &send.sources));
        assert_eq!(survey.probe(SNARE, 0).capsule, g.close[SNARE][0]);
        assert_eq!(survey.probe(ROOM, 1).capsule, g.room[1]);

        k.placement.stands[SNARE].height = Some(0.68);
        k.present &= !(1 << RIDE);
        g = Geometry::new(&k);
        survey.place(&k, &g, (1 << SNARE) | (1 << RIDE));
        let moved = survey.listen(&k, 0);
        assert!(!Arc::ptr_eq(&before.sources, &moved.sources));
        assert!(before.sources.iter().any(|s| s.id == RIDE));
        assert!(moved.sources.iter().all(|s| s.id != RIDE));

        // The cached and fresh plans must emit exactly the same samples,
        // including the modal oscillator phase and the changed spill gains.
        let mut live = Field::new();
        let mut fresh = Field::new();
        let mut actual = moved;
        let mut expected = Layout::new(&k, &g, 0);
        let mut mics = std::array::from_fn(|_| Mics::new());
        let mut energy = 0.;
        for n in 0..7500 {
            for id in [KICK, SNARE] {
                let h = &mut mics[id].history;
                h.pos = n + 1;
                h.quiet = n;
                h.air.emit(n, f32::from(n == 0), 0.);
            }
            let mut a = Levels::default();
            let mut b = Levels::default();
            live.process(&mics, &mut a, &mut actual, None);
            fresh.process(&mics, &mut b, &mut expected, None);
            assert_eq!(a, b, "frame {n}");
            energy += a[ROOM][0].abs();
        }
        assert!(energy > 0.);
    }
}
