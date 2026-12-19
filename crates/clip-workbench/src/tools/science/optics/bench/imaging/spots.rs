//! Linear extrapolation along the plate normal gives exact geometric defocus
//! until the detector encounters the last optical surface.
use super::super::super::diffraction::circular_contrast;
use super::{
    super::{Project, V, light::Stokes, plate::RGB},
    train::{Hit, Train, pupil_sample},
};
use std::f64::consts::TAU;

#[derive(Clone, Copy)]
pub(super) struct Sample {
    pub hit: Hit,
    pub channel: usize,
    pub pupil: f64,
}

#[derive(Default, Clone, Copy)]
pub(super) struct Moments {
    pub center: V,
    pub slope: V,
    pub variance: V,
    pub covariance: V,
    pub angular: V,
    pub weight: f64,
}
impl Moments {
    pub fn fit(points: impl Iterator<Item = Sample> + Clone) -> Option<Self> {
        let mut m = Self::default();
        for Sample { hit: h, .. } in points.clone() {
            m.weight += h.light.i;
            m.center += h.point * h.light.i;
            m.slope += h.slope * h.light.i;
        }
        if m.weight < 1e-10 {
            return None;
        }
        m.center /= m.weight;
        m.slope /= m.weight;
        for Sample { hit: h, .. } in points {
            let p = h.point - m.center;
            let d = h.slope - m.slope;
            let w = h.light.i / m.weight;
            m.variance += p.component_mul(&p) * w;
            m.covariance += p.component_mul(&d) * w;
            m.angular += d.component_mul(&d) * w;
        }
        Some(m)
    }
    pub fn rms(self, dz: f64) -> f64 {
        (self.variance.sum() + dz * (2. * self.covariance.sum() + dz * self.angular.sum()))
            .max(0.)
            .sqrt()
    }
    pub fn focus(self) -> f64 {
        -self.covariance.sum() / self.angular.sum().max(1e-16)
    }
    pub fn split(self) -> V {
        -self
            .covariance
            .component_div(&self.angular.map(|x| x.max(1e-16)))
    }
    pub fn fnumber(self) -> f64 {
        // For a filled disk the mean squared slope is half the marginal slope squared.
        let tan = (2. * self.angular.sum()).sqrt().max(1e-10);
        0.5 * (1. + tan * tan).sqrt() / tan
    }
}

pub(super) struct Spot {
    pub samples: Vec<Sample>,
    pub fit: Moments,
    pub throughput: f64,
    pub color_shift: f64,
    pub axial_color: f64,
    pub distortion: f64,
    pub wavelength: f64,
}
impl Spot {
    pub fn trace(t: &Train, object: V, single: Option<f64>, n: usize) -> Option<Self> {
        let mut samples = Vec::with_capacity(3 * n);
        let wavelengths = single.as_ref().map(std::slice::from_ref).unwrap_or(&RGB);
        for i in 0..n {
            let pupil = pupil_sample(i, n);
            let Some(ray) = t.launch(object, pupil, 0.) else {
                continue;
            };
            for (channel, &nm) in wavelengths.iter().enumerate() {
                let src = Stokes::emit(t.source, object.y / t.source.half, nm);
                if let Some(mut hit) = t.trace(ray, nm, src) {
                    let cosine = ray.direction.dot(&t.source.axis().push(0.));
                    hit.light.scale(
                        t.source.angular_radiance(cosine) * cosine.powi(3)
                            / (1. + hit.slope.norm_squared()).sqrt(),
                    );
                    if hit.light.i > 0. {
                        samples.push(Sample {
                            hit,
                            channel,
                            pupil: pupil.norm(),
                        });
                    }
                }
            }
        }
        let fit = Moments::fit(samples.iter().copied())?;
        let channel = |i| Moments::fit(samples.iter().copied().filter(|s| s.channel == i));
        let (color_shift, axial_color) = match (channel(0), channel(2)) {
            (Some(red), Some(blue)) => (
                (red.center - blue.center).norm(),
                red.focus() - blue.focus(),
            ),
            _ => (f64::NAN, f64::NAN),
        };
        Some(Self {
            samples,
            fit,
            throughput: fit.weight / (n * wavelengths.len()) as f64,
            color_shift,
            axial_color,
            distortion: 0.,
            wavelength: single.unwrap_or(RGB[1]),
        })
    }
    pub fn contrast(&self, f: f64) -> V {
        let mut re = V::zeros();
        let mut im = V::zeros();
        for s in &self.samples {
            let phase = (s.hit.point - self.fit.center) * (TAU * f);
            re += phase.map(f64::cos) * s.hit.light.i;
            im += phase.map(f64::sin) * s.hit.light.i;
        }
        let envelope = circular_contrast(f * self.wavelength * 1e-6 * self.fit.fnumber());
        re.zip_map(&im, |r, i| r.hypot(i)) * (envelope / self.fit.weight)
    }
    pub fn asymmetry(&self) -> V {
        let mut third = V::zeros();
        for s in &self.samples {
            third += (s.hit.point - self.fit.center).map(|v| v.powi(3)) * s.hit.light.i;
        }
        third / self.fit.weight / self.fit.variance.sum().max(1e-15)
    }
    pub fn spherical(&self) -> Option<f64> {
        let inner = Moments::fit(self.samples.iter().copied().filter(|s| s.pupil < 0.35))?;
        let outer = Moments::fit(self.samples.iter().copied().filter(|s| s.pupil > 0.78))?;
        Some(outer.focus() - inner.focus())
    }
    pub fn airy_radius_mm(&self) -> f64 {
        1.22 * self.wavelength * 1e-6 * self.fit.fnumber()
    }
    pub fn geo_radius_mm(&self) -> f64 {
        self.samples
            .iter()
            .map(|s| (s.hit.point - self.fit.center).norm())
            .fold(0., f64::max)
    }
}
pub(super) fn measure(
    p: &Project,
    end: V,
    steps: usize,
    rays: usize,
    stop: &std::sync::atomic::AtomicBool,
) -> Option<Vec<Option<Spot>>> {
    let scene = p.traced_scene();
    let t = Train::build(&scene, &p.imaging).ok()?;
    let single = (!p.rgb).then_some(p.nm);
    let mut spots = Vec::new();
    for j in 0..=steps {
        if stop.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        spots.push(Spot::trace(
            &t,
            end * (j as f64 / steps as f64),
            single,
            rays,
        ));
    }
    if let (Some(center), Some(inner)) = (&spots[0], &spots[1]) {
        let origin = center.fit.center;
        let offset = inner.fit.center - origin;
        for (i, s) in spots.iter_mut().enumerate().skip(1) {
            if let Some(s) = s {
                let expected = offset * i as f64;
                s.distortion =
                    ((s.fit.center - origin).dot(&expected) / expected.norm_squared() - 1.) * 100.;
            }
        }
    }
    Some(spots)
}
