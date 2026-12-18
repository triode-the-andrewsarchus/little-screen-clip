//! Sample the single, directly transmitted pupil of a sequential instrument.
//! The primary geometric tracer supplies the surface shapes, stops, media,
//! wavelength-dependent attenuation and polarization-dependent throughput.
use super::*;
use clip_optics::hybrid::{Model, Pupil, Ray as PupilRay};
use std::sync::atomic::{AtomicBool, Ordering};

pub(in super::super) struct Sampler<'a> {
    train: &'a Train<'a>,
    pub model: Model,
    pub coating: bool,
    pub mixed: bool,
}

impl<'a> Sampler<'a> {
    pub fn new(train: &'a Train<'a>) -> Result<Self, String> {
        let mut refracted = train.source.angle != 0.;
        let mut coating = false;
        let mut thin = false;
        let mut power = false;
        for s in &train.surfaces {
            let p = s.part;
            match p.kind {
                Stop | Blocker | SlitMask | Filter | Plate => {}
                Thin => {
                    thin = true;
                    power = true;
                }
                Thick | Slab if p.finish.roughness == 0. => {
                    refracted = true;
                    power |= p.kind == Thick;
                    coating |= p.film.coated();
                }
                _ => {
                    return Err(format!(
                        "Hybrid analysis needs one smooth scalar path. Component {} · {} is unsupported. Use geometric spots or the Jones bench.",
                        s.number + 1,
                        p.name()
                    ));
                }
            }
            refracted |= p.angle != 0.;
        }
        if !power {
            return Err("Add a focusing lens to analyze a camera pupil.".into());
        }
        Ok(Self {
            train,
            model: if refracted {
                Model::Refracted
            } else {
                Model::Paraxial
            },
            coating,
            mixed: thin && refracted,
        })
    }

    /// A bounded Cartesian quadrature on the entrance disk. All boundaries
    /// and vignetting are tested against the physical stops along each path.
    pub fn sample(
        &self,
        object: V,
        nm: f64,
        side: usize,
        cancel: &AtomicBool,
    ) -> Result<Pupil, String> {
        self.field_point(object, nm, side, cancel)?
            .ok_or_else(|| "No light reached this point on the detector.".to_owned())
    }

    /// A dark field knot and a failed pupil reconstruction have different
    /// meanings. Only a fully blocked knot can be treated as zero power.
    pub fn field_point(
        &self,
        object: V,
        nm: f64,
        side: usize,
        cancel: &AtomicBool,
    ) -> Result<Option<Pupil>, String> {
        if !side.is_power_of_two() || !(32..=1024).contains(&side) {
            return Err("Use 32–1024 power-of-two pupil samples.".into());
        }
        let radius = (side / 4 - 1) as i32;
        let mut rows = vec![Vec::new(); (2 * radius + 1) as usize];
        let step = 1. / radius as f64;
        // Equal-weight quadrature on the complete entrance disk. Count
        // before clipping so a clear pupil transmits exactly unit power
        // while masked and vignetted rays retain their physical losses.
        let limit = |y: i32| ((radius * radius - y * y) as f64).sqrt() as i32;
        let samples: i32 = (-radius..=radius).map(|y| 2 * limit(y) + 1).sum();
        let weight = 1. / f64::from(samples);
        clip_optics::try_tiles(rows.iter_mut().enumerate(), |(j, row)| {
            if cancel.load(Ordering::Relaxed) {
                return Err::<(), String>("Cancelled".into());
            }
            let y = j as i32 - radius;
            let n = limit(y);
            for x in -n..=n {
                let uv = V::new(x as f64 * step, y as f64 * step);
                if let Some(mut ray) = self.trace(object, uv, nm) {
                    ray.power *= weight;
                    row.push(ray);
                }
            }
            Ok(())
        })?;
        let rays: Vec<_> = rows
            .into_iter()
            .flatten()
            .filter(|r| r.power > 0.)
            .collect();
        if rays.is_empty() {
            return Ok(None);
        }
        Pupil::new(side, nm, self.model, rays).map(Some)
    }

    pub fn trace(&self, object: V, uv: V, nm: f64) -> Option<PupilRay> {
        let t = self.train;
        let mut ray = t.launch(object, uv, 0.)?;
        let cosine = ray.direction.dot(&t.source.axis().push(0.));
        let mut light = Stokes {
            i: t.source.angular_radiance(cosine),
            q: 0.,
            u: 0.,
            v: 0.,
        };
        let mut path = 0.;
        for (index, surface) in t.surfaces.iter().enumerate() {
            let start = ray.point;
            let (point, normal) = surface.intersect(&mut ray)?;
            if !t.admits(index, point) {
                return None;
            }
            let delta = ray.point - start;
            path += surface.segment(self.model, nm, delta, normal.dot(&ray.direction))?;
            let p = surface.part;
            if p.kind == Plate {
                let hit = surface.landing(ray.direction, point, light)?;
                return Some(hit.pupil_ray(self.model, uv, path, cosine));
            }
            if p.kind == Thin {
                let f = p.signed_focal();
                path -= 0.5 * (point.y * point.y + point.z * point.z) / f;
                if self.model == Model::Refracted {
                    surface.phase_plate(&mut ray, &mut light, point, f)?;
                    continue;
                }
            }
            surface.interact(
                &mut ray,
                &mut light,
                nm,
                (false, false),
                (point, normal, delta.norm()),
                None,
            )?;
        }
        None
    }
}

impl Hit {
    /// Angle weighting belongs to the refracted pupil. The paraxial
    /// model uses the projected entrance area throughout.
    fn pupil_ray(self, model: Model, uv: V, path_mm: f64, cosine: f64) -> PupilRay {
        let factor = match model {
            Model::Paraxial => 1.,
            Model::Refracted => cosine.max(0.).powi(3) / (1. + self.slope.norm_squared()).sqrt(),
        };
        PupilRay {
            pupil: uv.into(),
            point: self.point.into(),
            slope: self.slope.into(),
            path_mm,
            power: self.light.i * factor,
        }
    }
}

impl Surface<'_> {
    /// Optical path to the incoming face. Use the same approximation
    /// for every free-space segment as for the power of the thin lenses.
    fn segment(&self, model: Model, nm: f64, delta: Vec3, cos: f64) -> Option<f64> {
        if model == Model::Paraxial {
            return (delta.x > 0.)
                .then(|| delta.x + 0.5 * (delta.y * delta.y + delta.z * delta.z) / delta.x);
        }
        let distance = delta.norm();
        if !matches!(self.part.kind, Thick | Slab) {
            return Some(distance);
        }
        let (a, b) = self.media(nm);
        let path = a * distance;
        if !self.part.film.coated() || (a != 1. && b != 1.) {
            return Some(path);
        }
        // A scalar pupil uses the mean transmitted phase relative to the
        // on-axis stack, while ray throughput retains both S and P.
        let stack = self.part.film;
        let t = stack.amplitudes([a, b], cos.abs().min(1.), nm).t;
        let normal = stack.amplitudes([a, b], 1., nm).t;
        let relative = t[0] * normal[0].conj() + t[1] * normal[1].conj();
        (relative.norm_sqr() > 1e-24).then(|| path + relative.arg() * nm * 1e-6 / TAU)
    }

    /// For mixed real and ideal optics the quadratic phase screen changes
    /// transverse direction cosines. The ordinary thin bench changes slopes.
    fn phase_plate(&self, ray: &mut Ray, light: &mut Stokes, point: Vec3, f: f64) -> Option<()> {
        let d = self.local(ray.direction);
        let (y, z) = (d.y - point.y / f, d.z - point.z / f);
        let x2 = 1. - y * y - z * z;
        if x2 <= 0. {
            return None;
        }
        let out = self.vector(Vec3::new(x2.sqrt(), y, z));
        *light = light.redirect(ray.direction, out);
        ray.direction = out;
        Some(())
    }
}

#[cfg(test)]
mod tests;
