//! Forward wave propagation through a compatible geometric project.
//! Unsupported parts are reported before allocating a detector field.
mod controls;
mod element;
mod folded;
pub(super) use folded::{Example, Tuner};
mod screen;
use super::super::{Emission, Kind::*, Part};
use super::{process::cancelled, *};
use clip_optics::{
    experiment::Observation,
    field::{Propagation, jones},
};
use std::sync::atomic::AtomicBool;

#[derive(Clone, PartialEq, Debug, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Setup {
    pub model: Propagation,
    pub station: usize,
    pub use_polarization: bool,
    pub screen: screen::Setup,
    pub folded: folded::Options,
}
impl Default for Setup {
    fn default() -> Self {
        Self {
            model: Propagation::Fresnel,
            station: 1,
            use_polarization: false,
            screen: Default::default(),
            folded: Default::default(),
        }
    }
}

impl Setup {
    pub fn valid(&self) -> bool {
        self.station <= super::super::MAX_PARTS
            && self.model != Propagation::FarField
            && self.screen.valid()
            && self.folded.valid()
    }
}

// Most elements are thin screens at the vertex. A crystal propagates all
// the way from its entrance face to its exit face.
fn faces(p: &Part) -> [f64; 2] {
    let half = if p.crystal.is_some() {
        p.thick * 0.5
    } else {
        0.
    };
    [p.pos.x - half, p.pos.x + half]
}

pub(super) fn order(scene: &[Part]) -> Result<Vec<usize>, String> {
    let mut sorted = scene
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.muted)
        .map(|(i, _)| i)
        .collect::<Vec<_>>();
    sorted.sort_by(|&a, &b| scene[a].pos.x.total_cmp(&scene[b].pos.x));
    if sorted.len() < 2
        || scene[sorted[0]].kind != Source
        || sorted.last().is_none_or(|&i| scene[i].kind != Plate)
    {
        return Err(
            "Start with one source on the left and end with a receiving plate on the right.".into(),
        );
    }
    for (n, &i) in sorted.iter().enumerate() {
        let p = &scene[i];
        if p.angle.abs() > 1e-7 || p.refractive() && p.crystal.is_none() && p.finish.roughness > 0.
        {
            return Err(format!(
                "Part {} · {} needs an untilted, smooth surface for forward wave propagation.",
                i + 1,
                p.name()
            ));
        }
        let supported = match p.kind {
            Source => n == 0 && !matches!(p.emission, Emission::Point | Emission::SingleRay),
            Plate => n + 1 == sorted.len(),
            Thin | Thick | Slab | Grin | Stop | Blocker | SlitMask | Probe | Polarizer
            | Rotator | Retarder | Filter => true,
            _ => false,
        };
        if !supported {
            return Err(format!(
                "Part {} · {} cannot be represented by this forward wave train. Use a collimated or photo source, straight lenses, apertures and Jones elements. Mute unsupported parts or use geometric tracing.",
                i + 1,
                p.name()
            ));
        }
        if n > 0 && faces(p)[0] <= faces(&scene[sorted[n - 1]])[1] {
            return Err(
                "Separate overlapping wave planes along the bench, including crystal faces.".into(),
            );
        }
    }
    Ok(sorted)
}

/// Cache the field immediately before the selected part. A mask edit, a
/// focus sweep or a change to a later component can start at this plane.
#[derive(Clone, Default)]
pub(super) struct PrefixCache {
    straight: Vec<Arc<Checkpoint>>,
    folded: folded::Cache,
}

struct Checkpoint {
    prefix: Vec<Part>,
    distance: f64,
    method: Propagation,
    input: Jones,
    field: Jones,
    warnings: Vec<String>,
}

impl Checkpoint {
    fn matches(&self, setup: &Setup, parts: &[&Part], input: &Jones) -> bool {
        let Some((station, before)) = parts.split_last() else {
            return false;
        };
        self.method == setup.model
            && self.distance == faces(station)[0]
            && input.grid() == self.input.grid()
            && self.prefix.iter().eq(before.iter().copied())
            && self.input.samples().eq(input.samples())
    }
}

fn travel(
    field: &mut Jones,
    z: f64,
    model: Propagation,
    notes: &mut Vec<String>,
) -> Result<(), String> {
    let g = field.grid();
    if let Some(w) = g.sampling_warning(z, model) {
        notes.push(w);
    }
    field.propagate(z, model)?;
    if field.components().iter().any(|f| f.edge_fraction() > 0.02) {
        notes.push(
            "Energy reaches a wave-window boundary. Check for wraparound using more padding."
                .into(),
        );
    }
    Ok(())
}

impl PrefixCache {
    fn before(
        &mut self,
        s: &Setup,
        parts: &[&Part],
        input: &Jones,
        cancel: &AtomicBool,
    ) -> Result<(Jones, Vec<String>), String> {
        if let Some(c) = self.straight.iter().find(|c| c.matches(s, parts, input)) {
            return Ok((c.field.clone(), c.warnings.clone()));
        }
        let mut wave = input.clone();
        let mut notes = Vec::new();
        let y = parts[0].pos.y;
        for (i, pair) in parts.windows(2).enumerate() {
            cancelled(cancel)?;
            if i > 0 {
                element::apply(&mut wave, pair[0], y, &mut notes, cancel)?;
            }
            travel(
                &mut wave,
                faces(pair[1])[0] - faces(pair[0])[1],
                s.model,
                &mut notes,
            )?;
        }
        let g = input.grid();
        if g.side() <= 512 {
            let count = parts.len() - 1;
            self.straight.retain(|c| c.input.grid().nm() != g.nm());
            if self.straight.len() >= 3 {
                self.straight.remove(0);
            }
            self.straight.push(Arc::new(Checkpoint {
                prefix: parts[..count].iter().map(|p| (*p).clone()).collect(),
                distance: faces(parts[count])[0],
                method: s.model,
                input: input.clone(),
                field: wave.clone(),
                warnings: notes.clone(),
            }));
        }
        Ok((wave, notes))
    }

    fn pass(
        &mut self,
        s: &Setup,
        parts: &[&Part],
        input: &Jones,
        cancel: &AtomicBool,
    ) -> Result<Observation, String> {
        let y = parts[0].pos.y;
        let index = s.station.clamp(1, parts.len() - 1);
        let (before, mut warnings) = self.before(s, &parts[..=index], input, cancel)?;
        let mut field = before.clone();
        element::apply(&mut field, parts[index], y, &mut warnings, cancel)?;
        if s.screen.enabled {
            s.screen.apply(&mut field, cancel, &mut warnings)?;
        }
        let intermediate = field.clone();
        for pair in parts[index..].windows(2) {
            cancelled(cancel)?;
            travel(
                &mut field,
                faces(pair[1])[0] - faces(pair[0])[1],
                s.model,
                &mut warnings,
            )?;
            element::apply(&mut field, pair[1], y, &mut warnings, cancel)?;
        }
        if !field.power().is_finite() {
            return Err(
                "The detector contains an invalid field. Check your optical profile.".into(),
            );
        }
        Ok(Observation {
            intermediate,
            second: Some(before),
            detector: field,
            ensemble: None,
            warnings,
        })
    }

    pub fn run(
        &mut self,
        s: &Settings,
        scene: &[Part],
        input: &mut Jones,
        cancel: &AtomicBool,
    ) -> Result<Observation, String> {
        let (src, parts, plan) = if s.train.folded.enabled {
            let plan = folded::Plan::prepare(scene, &s.train)?;
            let source = &scene[plan.source];
            input.map(|_, y, v| {
                if y.abs() <= source.half {
                    v
                } else {
                    [C::default(); 2]
                }
            });
            (source, Vec::new(), Some(plan))
        } else {
            let indices = order(scene)?;
            (
                &scene[indices[0]],
                indices.into_iter().map(|i| &scene[i]).collect(),
                None,
            )
        };
        let pass = |cache: &mut Self, beam: &Jones| match &plan {
            Some(folded) => folded.pass(&s.train, scene, beam, cancel, &mut cache.folded),
            None => cache.pass(&s.train, &parts, beam, cancel),
        };
        let g = input.grid();
        let power = (src.light.power * src.transmission(g.nm())).sqrt();
        if !s.train.use_polarization {
            input.map(|_, _, v| v.map(|z| z * power));
            return pass(self, input);
        }
        if s.input == Input::Complex && s.object_beam {
            return Err("An imported Jones field already specifies both polarization components. Disable source polarization.".into());
        }
        let light = src.light;
        let beam = jones::vector(s.experiment.axis_deg, s.experiment.ellipticity_deg);
        let mode = |y: f64, v: [C; 2], sign: f64| {
            let scalar = (v[0] * beam[0].conj() + v[1] * beam[1].conj()) * power;
            let angle =
                light.axis + light.gradient * y / src.half + if sign < 0. { 90. } else { 0. };
            jones::vector(angle, sign * light.ellipticity).map(|z| z * scalar)
        };
        let mut other = (light.degree < 1.).then(|| input.clone());
        input.map(|_, y, v| mode(y, v, 1.));
        let mut a = pass(self, input)?;
        if let Some(ref mut ortho) = other {
            ortho.map(|_, y, v| mode(y, v, -1.));
            let b = pass(&mut Self::default(), ortho)?;
            let weight = (1. + light.degree) * 0.5;
            let mixture = a
                .measurements()
                .zip(b.measurements())
                .map(|(a, b)| std::array::from_fn(|i| weight * a[i] + (1. - weight) * b[i]))
                .collect();
            a.ensemble = Some(mixture);
            a.warnings.extend(b.warnings);
        }
        Ok(a)
    }
}
#[cfg(test)]
mod tests;
