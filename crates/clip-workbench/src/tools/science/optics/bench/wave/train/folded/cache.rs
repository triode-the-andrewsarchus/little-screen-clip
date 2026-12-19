//! Remember the incident field before a surface, independent of its
//! reflectivity or the choice of exit port. A changed mirror invalidates
//! only records that actually depend on its action or the distance to it.
use super::*;
use std::collections::VecDeque;

#[derive(Default, Clone)]
pub(in super::super) struct Cache(Vec<Band>);

#[derive(Clone)]
pub(super) struct Band {
    input: Arc<Jones>,
    model: Propagation,
    scene: Arc<[Part]>,
    visits: VecDeque<Arc<Visit>>,
    capacity: usize,
}

struct Visit {
    through: Vec<Step>,
    distance: f64,
    field: Jones,
    warnings: Vec<String>,
}

impl Visit {
    fn reaches(&self, route: &Route, limit: usize) -> bool {
        let i = self.through.len();
        i <= limit && self.distance == route.0[i].distance && self.through == route.0[..i]
    }
}

impl Cache {
    /// Keep up to three wavelength bands, each with a 32 MiB field budget
    /// including its input. Larger grids bypass the cache entirely.
    pub(super) fn band(
        &mut self,
        scene: &[Part],
        input: &Jones,
        model: Propagation,
        routes: &[Route],
    ) -> Option<&mut Band> {
        let g = input.grid();
        let count = 32 * 1024 * 1024 / (g.size() * size_of::<[C; 2]>());
        if count < 2 {
            return None;
        }
        if let Some(index) = self.0.iter().position(|b| b.input.grid().nm() == g.nm()) {
            let mut band = self.0.remove(index);
            if band.model == model
                && band.input.grid() == g
                && band.input.samples().eq(input.samples())
            {
                band.visits.retain(|v| {
                    v.through
                        .iter()
                        .all(|s| scene.get(s.id) == band.scene.get(s.id))
                        && routes.iter().any(|r| v.reaches(r, r.0.len() - 1))
                });
                band.scene = scene.into();
                self.0.push(band);
                return self.0.last_mut();
            }
        }
        if self.0.len() >= 3 {
            self.0.remove(0);
        }
        self.0.push(Band {
            input: Arc::new(input.clone()),
            model,
            scene: scene.into(),
            visits: VecDeque::new(),
            capacity: (count - 1).min(24),
        });
        self.0.last_mut()
    }
}

impl Band {
    /// Resume as close as possible to the detector, while visiting the
    /// user's chosen intermediate surface even when later planes are cached.
    pub fn resume(
        &mut self,
        route: &Route,
        limit: usize,
        notes: &mut Vec<String>,
    ) -> Option<(usize, Jones)> {
        let (index, _) = self
            .visits
            .iter()
            .enumerate()
            .filter(|(_, v)| v.reaches(route, limit))
            .max_by_key(|(_, v)| v.through.len())?;
        let visit = self.visits.remove(index)?;
        notes.extend_from_slice(&visit.warnings);
        let result = (visit.through.len(), visit.field.clone());
        self.visits.push_back(visit);
        Some(result)
    }

    pub fn save(&mut self, route: &Route, i: usize, field: &Jones, notes: &[String]) {
        self.visits
            .retain(|v| v.through.len() != i || !v.reaches(route, i));
        if self.visits.len() >= self.capacity {
            self.visits.pop_front();
        }
        self.visits.push_back(Arc::new(Visit {
            through: route.0[..i].to_vec(),
            distance: route.0[i].distance,
            field: field.clone(),
            warnings: notes.to_vec(),
        }));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(p: &Project, cache: &mut PrefixCache) -> Observation {
        let grid = Grid::new(64, 0.025, p.nm).unwrap();
        let field = Field::generate(grid, |x, y| C::new((4. * x - y).cos(), (3. * y).sin()));
        let mut wave = Jones::polarized(field, 0., 0.);
        cache
            .run(&p.wave, &p.scene, &mut wave, &false.into())
            .unwrap()
    }

    fn verify(p: &Project, cache: &mut PrefixCache) {
        let actual = run(p, cache);
        let expected = run(p, &mut PrefixCache::default());
        assert_eq!(expected.warnings, actual.warnings);
        assert!(actual.detector.samples().eq(expected.detector.samples()));
        assert!(
            actual
                .intermediate
                .samples()
                .eq(expected.intermediate.samples())
        );
        assert!(
            actual
                .second
                .unwrap()
                .samples()
                .eq(expected.second.unwrap().samples())
        );
        assert_eq!(expected.ensemble, actual.ensemble);
    }

    #[test]
    fn a_moving_mirror_reuses_only_unaffected_flights_and_matches_a_cold_run() {
        let mut p = Project::default();
        Example::Michelson.install(&mut p);
        let mut cache = PrefixCache::default();
        verify(&p, &mut cache);
        let before = cache.folded.0[0].visits.clone();
        // A common first flight, followed by three distinct legs per arm.
        assert_eq!(before.len(), 7);
        p.scene[2].pos.x += 0.000123;
        verify(&p, &mut cache);
        let shared = cache.folded.0[0]
            .visits
            .iter()
            .filter(|v| before.iter().any(|old| Arc::ptr_eq(v, old)))
            .count();
        assert_eq!(shared, 4);
        p.scene[1].light.split = 0.37;
        verify(&p, &mut cache);
        p.scene[0].light.axis = 25.;
        verify(&p, &mut cache);
        p.wave.train.folded.receiver = Some(0);
        verify(&p, &mut cache);
        p.wave.train.folded.inspect = true;
        p.wave.train.folded.coherence.length_um = 0.212;
        verify(&p, &mut cache);
        p.wave.train.model = Propagation::Angular;
        verify(&p, &mut cache);
        for i in 1..=4 {
            p.nm = 510. + i as f64;
            verify(&p, &mut cache);
        }
        assert_eq!(cache.folded.0.len(), 3);
    }
}
