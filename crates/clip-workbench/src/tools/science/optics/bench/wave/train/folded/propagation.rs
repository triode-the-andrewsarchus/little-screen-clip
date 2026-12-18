use super::*;

/// Project the round clear aperture of a tilted reflector onto a plane
/// normal to the beam. Only boundary pixels need area quadrature.
fn projected_stop(wave: &mut Jones, y0: f64, r: f64, cos: f64) {
    let pitch = wave.grid().pitch_mm();
    let edge = pitch * 0.5 * (1. + cos.recip().powi(2)).sqrt();
    wave.map(|x, y, v| {
        let y = y - y0;
        let d = x.hypot(y / cos) - r;
        if d <= -edge {
            return v;
        }
        if d >= edge {
            return [C::default(); 2];
        }
        let mut hits = 0;
        for j in 0..8 {
            let b = (y + (j as f64 - 3.5) * pitch / 8.) / cos;
            for i in 0..8 {
                let a = x + (i as f64 - 3.5) * pitch / 8.;
                hits += usize::from(a * a + b * b <= r * r);
            }
        }
        v.map(|z| z * (hits as f64 / 64.))
    })
}

impl Step {
    fn port_power(self, p: &Part, nm: f64) -> f64 {
        if matches!(p.kind, Splitter | Dichroic) {
            let t = p.split_transmission(nm);
            if self.reflect { 1. - t } else { t }
        } else {
            // A PBS can deliver all power to either port. Ignore losses
            // in other passive optics when bounding an untraced route.
            1.
        }
    }

    fn splitter(self, p: &Part, wave: &mut Jones) {
        if p.kind == PolarSplit {
            let axis = if p.finish.project_splitter {
                p.projected_axis(self.ray.d.push(0.), p.light.axis)
            } else {
                p.light.axis
            };
            wave.analyzer(axis + if self.reflect { 90. } else { 0. }, 0.);
        }
        let gain = self.port_power(p, wave.grid().nm()).sqrt();
        if self.reflect {
            // Symmetric lossless two-port, r/t in quadrature. The sign
            // on P accounts for the outgoing incidence frame.
            let r = C::i() * gain;
            wave.fold([r, -r]);
        } else if gain != 1. {
            wave.map(|_, _, v| v.map(|z| z * gain));
        }
    }

    pub(super) fn cross(
        self,
        p: &Part,
        wave: &mut Jones,
        notes: &mut Vec<String>,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let dy = (p.pos - self.ray.p).dot(&self.across());
        let cos = self.ray.d.dot(&p.axis());
        if matches!(p.kind, Flat | Splitter | Dichroic | PolarSplit) {
            projected_stop(wave, dy, p.half, cos.abs());
            if p.kind == Flat {
                wave.fold(p.finish.mirror(wave.grid().nm(), cos.abs()));
            } else {
                self.splitter(p, wave);
            }
        } else {
            element::apply_at(wave, p, dy, cos, notes, cancel)?;
        }
        Ok(())
    }
}

struct Pass<'a> {
    setup: &'a Setup,
    cache: Option<&'a mut cache::Band>,
    scene: &'a [Part],
    notes: Vec<String>,
    selection: Option<(Jones, Jones)>,
    cancel: &'a AtomicBool,
}

impl Pass<'_> {
    fn visit(
        &mut self,
        step: Step,
        wave: &mut Jones,
        detector: Option<Projection>,
        inspect: bool,
    ) -> Result<(), String> {
        let p = &self.scene[step.id];
        let before = inspect.then(|| wave.clone());
        if let Some(projection) = detector {
            projection.register(wave)?;
            element::plate(wave, 0., p.half);
        } else {
            step.cross(p, wave, &mut self.notes, self.cancel)?;
        }
        if let Some(before) = before {
            self.selection = Some((before, wave.clone()));
        }
        Ok(())
    }

    fn follow(
        &mut self,
        route: &Route,
        first: bool,
        input: &Jones,
    ) -> Result<(Projection, Jones), String> {
        let messages = self.notes.len();
        let projection = route.projection(self.scene);
        let last = route.0.len() - 1;
        let selected = self.setup.station.clamp(1, route.0.len()) - 1;
        let inspect = first && self.setup.folded.inspect;
        let limit = if inspect { selected } else { last };
        let start = self
            .cache
            .as_mut()
            .and_then(|b| b.resume(route, limit, &mut self.notes));
        let cached = start.is_some();
        let (skip, mut wave) = start.unwrap_or_else(|| (0, input.clone()));
        for (i, &step) in route.0.iter().enumerate().skip(skip) {
            cancelled(self.cancel)?;
            if !cached || i != skip {
                travel(&mut wave, step.distance, self.setup.model, &mut self.notes)?;
                if let Some(cache) = &mut self.cache {
                    cache.save(route, i, &wave, &self.notes[messages..]);
                }
            }
            self.visit(
                step,
                &mut wave,
                (i == last).then_some(projection),
                inspect && i == selected,
            )?;
        }
        if !wave.power().is_finite() {
            return Err(
                "An invalid wave reached the plate. Check material and phase settings.".into(),
            );
        }
        Ok((projection, wave))
    }
}

impl Plan {
    fn notes(&self, scene: &[Part], nm: f64) -> Vec<String> {
        let mut notes = self.warnings.clone();
        if !self.stopped.is_empty() {
            let fraction: f64 = self
                .stopped
                .iter()
                .map(|route| {
                    route
                        .0
                        .iter()
                        .map(|step| step.port_power(&scene[step.id], nm))
                        .product::<f64>()
                })
                .sum();
            notes.push(format!("Visit limit reached on {} path(s) at {nm:.1} nm. Remaining isolated power ≤ {:.2e}% of input. Interference can amplify the error. Compare more passes.",self.stopped.len(),100.*fraction));
        }
        notes
    }

    pub fn pass(
        &self,
        s: &Setup,
        scene: &[Part],
        input: &Jones,
        cancel: &AtomicBool,
        cache: &mut Cache,
    ) -> Result<Observation, String> {
        let bytes = self.routes.len() * input.grid().size() * 2 * size_of::<C>();
        if bytes > 256 * 1024 * 1024 {
            return Err(
                "Folded arms exceed 256 MiB. Reduce grid size, padding or branching.".into(),
            );
        }
        let mut pass = Pass {
            setup: s,
            cache: cache.band(scene, input, s.model, &self.routes),
            scene,
            notes: self.notes(scene, input.grid().nm()),
            selection: None,
            cancel,
        };
        let selected = s.folded.arm.min(self.routes.len() - 1);
        let mut arrivals = self
            .routes
            .iter()
            .enumerate()
            .map(|(i, r)| pass.follow(r, i == selected, input))
            .collect::<Result<Vec<_>, _>>()?;
        arrivals.rotate_left(selected);
        let mut obs = s.folded.coherence.detect(arrivals, cancel)?;
        if let Some((before, after)) = pass.selection {
            obs.intermediate = after;
            obs.second = Some(before);
        }
        obs.warnings.extend(pass.notes);
        Ok(obs)
    }
}
