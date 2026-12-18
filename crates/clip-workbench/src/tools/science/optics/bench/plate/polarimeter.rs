//! A Stokes polarimeter just upstream of the sensor. Each pass reuses the
//! same deterministic rays and the same spatial interpolation. Signed responses
//! follow the complete path, never changing branch admission or ray geometry.
use super::{
    super::{
        Kind, Part,
        capture::{
            check_dimensions,
            solve::{Map, Pixel},
        },
        detector::{Parameter, Request},
        imaging, spectrum,
    },
    RGB,
};
use clip_optics::archive::{Origin, Simulation};
use image::Rgb32FImage;
use std::sync::atomic::Ordering;

pub(in super::super) struct Reading {
    pub map: Map,
    pub pitch: [f64; 2],
    pub projected: usize,
    pub broadband: bool,
}

fn spectral_lines(settings: imaging::Settings, single: Option<f64>, spd: bool) -> ([f64; 3], bool) {
    if let Some(nm) = single {
        return ([nm; 3], false);
    }
    let mut bands = settings.spectrum;
    if spd && bands.bands == 3 {
        bands.bands = 31;
    }
    if !settings.active || bands.bands == 3 {
        return (RGB, false);
    }
    let centers = std::array::from_fn(|k| {
        let samples = bands.samples(k, None, bands.bands);
        let weight = samples.iter().map(|v| v.1).sum::<f64>();
        samples.iter().map(|(nm, power)| nm * power).sum::<f64>() / weight
    });
    (centers, true)
}

/// Dark, cancelling basis terms and Monte Carlo pruning can produce a
/// vector just outside the Stokes ball. Keep its axis and flag corrections
/// larger than floating-point roundoff for the observer.
fn constrain(pixel: &mut Pixel) -> Result<usize, String> {
    let mut count = 0;
    for k in 0..3 {
        let i = pixel.i[k];
        let r = pixel.q[k].hypot(pixel.u[k]).hypot(pixel.v[k]);
        if !i.is_finite() || !r.is_finite() {
            return Err("Nonfinite detector signal. Check source and path gains.".into());
        }
        if i < -1e-9 || r > i.max(0.) * (1. + 5e-6) + 1e-9 {
            count += 1;
        }
        pixel.i[k] = i.max(0.);
        if r > pixel.i[k] {
            let factor = pixel.i[k] / r;
            pixel.q[k] *= factor;
            pixel.u[k] *= factor;
            pixel.v[k] *= factor;
        }
    }
    Ok(count)
}

impl Reading {
    fn blank(request: Request<'_, Parameter>, settings: imaging::Settings) -> Result<Self, String> {
        let scene = request.scene;
        let spd = spectrum::uses_spectral(scene);
        let auxiliary = scene
            .iter()
            .any(|p| p.kind == Kind::Source && !p.muted && !p.is_photo_source());
        if request.single.is_none() && spd && (!settings.active || auxiliary) {
            return Err("Signed CIE color matching cannot define physical RGB polarization. Choose one wavelength or use full field with photo sources alone.".into());
        }
        let object = Part::active_photo(scene).ok_or("Enable a photo emitter.")?;
        let plate = scene
            .iter()
            .find(|p| p.kind == Kind::Plate && !p.muted)
            .ok_or("Enable a plate.")?;
        let (w, h) = request.quality.dimensions(request.input.radiance().size());
        check_dimensions((w, h))?;
        let pitch = [
            2. * object.half / f64::from(h),
            2. * plate.half / f64::from(h),
        ];
        let mut pixels = Vec::new();
        let count = (w * h) as usize;
        pixels.try_reserve_exact(count).map_err(|e| e.to_string())?;
        pixels.resize(count, Pixel::default());
        let mut map = Map::new([w, h], pixels, Origin::Generated);
        if (pitch[0] - pitch[1]).abs() <= 1e-7 * pitch[0] {
            map.pitch_mm = Some(pitch[0]);
        }
        let (wavelengths_nm, broadband) = spectral_lines(settings, request.single, spd);
        let source = request
            .input
            .map
            .map(|m| m.origin)
            .or_else(|| (auxiliary || object.light.degree > 0.).then_some(Origin::Generated));
        map.simulation = Some(Simulation {
            source,
            wavelengths_nm,
            rgb: request.single.is_none(),
        });
        Ok(Self {
            map,
            pitch,
            projected: 0,
            broadband,
        })
    }

    fn store(
        &mut self,
        job: Request<'_, Parameter>,
        plane: &Rgb32FImage,
        flip: bool,
    ) -> Result<(), String> {
        let [w, h] = self.map.size;
        if plane.dimensions() != (w, h) {
            return Err("Plate geometry changed during polarimetry.".into());
        }
        for (y, row) in self.map.pixels.chunks_exact_mut(w as usize).enumerate() {
            if job.cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            let y = if flip { h - 1 - y as u32 } else { y as u32 };
            for (x, p) in row.iter_mut().enumerate() {
                let sample = plane[(x as u32, y)].0;
                match job.query {
                    Parameter::I => p.i = sample,
                    Parameter::Q => p.q = sample,
                    Parameter::U => p.u = sample,
                    Parameter::V => {
                        p.v = sample;
                        self.projected += constrain(p)?;
                    }
                }
            }
        }
        Ok(())
    }

    pub fn scan(
        mut job: Request<'_, Parameter>,
        mut settings: imaging::Settings,
        intensity: Option<&Rgb32FImage>,
        flip: bool,
        mut stage: impl FnMut(Parameter),
    ) -> Result<Self, String> {
        let mut result = Self::blank(job, settings)?;
        settings.camera.active = false;
        for axis in [Parameter::I, Parameter::Q, Parameter::U, Parameter::V] {
            if job.cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            job.query = axis;
            stage(axis);
            if axis == Parameter::I
                && let Some(total) = intensity
            {
                result.store(job, total, flip)?;
                continue;
            }
            let plane = if settings.active {
                imaging::record(job, &settings)
            } else {
                super::record(job)
            }
            .ok_or("Unable to integrate this plate. Check the source and pupils.")?;
            result.store(job, &plane.linear, flip)?;
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::super::{super::Project, Input, Quality};
    use super::*;
    use image::{Rgba, RgbaImage};

    fn sample(p: &Project, source: Option<&Map>, flip: bool) -> Result<Reading, String> {
        let image = RgbaImage::from_pixel(7, 7, Rgba([255; 4]));
        let job = Request {
            scene: &p.scene,
            input: Input {
                map: source,
                ..Input::from(&image)
            },
            single: (!p.rgb).then_some(550.),
            quality: Quality::Limit(7),
            cancel: &false.into(),
            progress: &Default::default(),
            query: Parameter::I,
        };
        Reading::scan(job, p.imaging, None, flip, |_| {})
    }

    #[test]
    fn both_ray_engines_preserve_the_sign_and_magnitude_of_an_elliptical_input() {
        let mut p = Project::default();
        p.scene[0].light.axis = -67.5;
        p.scene[0].light.degree = 0.8;
        p.scene[0].light.ellipticity = -15.;
        p.imaging.rays = 16;
        for active in [false, true] {
            p.imaging.active = active;
            let reading = sample(&p, None, false).unwrap();
            assert_eq!(reading.projected, 0);
            assert_eq!(reading.map.pitch_mm, Some(6.));
            let [i, q, u, v] = reading.map.pixels[24].state(None);
            let expected = -0.8 * (3_f64 / 8.).sqrt();
            assert!(
                i > 0.1
                    && (q / i - expected).abs() < 0.002
                    && (u / i - expected).abs() < 0.002
                    && (v / i + 0.4).abs() < 0.002,
                "{active} {i} {q} {u} {v}"
            );
            assert_eq!(reading.map.origin, Origin::Generated);
            assert_eq!(
                reading.map.simulation.unwrap().source,
                Some(Origin::Generated)
            );
        }
    }

    #[test]
    fn a_measured_linear_input_can_gain_circular_light_before_the_sensor() {
        let input = Map::new(
            [7, 7],
            (0..49)
                .map(|k| {
                    let i = [1. + (k / 7) as f32; 3];
                    Pixel {
                        i,
                        u: i,
                        ..Pixel::default()
                    }
                })
                .collect(),
            Origin::MeasuredLinear,
        );
        let mut p = Project::default();
        p.rgb = false;
        let mut wave = Part::new(Kind::Retarder, 50.);
        wave.half = 64.;
        wave.light.axis = 0.;
        wave.light.delay = 137.5;
        p.scene.insert(1, wave);
        p.imaging.rays = 12;
        p.imaging.camera.active = true;
        for active in [false, true] {
            p.imaging.active = active;
            let reading = sample(&p, Some(&input), false).unwrap();
            let flip = sample(&p, Some(&input), true).unwrap();
            let map = Map::decode(&reading.map.encode().unwrap()).unwrap();
            assert_eq!(map.size, [7; 2]);
            let sim = map.simulation.unwrap();
            assert_eq!(sim.source, Some(Origin::MeasuredLinear));
            assert_eq!(sim.wavelengths_nm, [550.; 3]);
            assert!(!sim.rgb);
            assert_eq!(map.origin, Origin::Generated);
            for k in [17, 24, 31] {
                let [i, q, u, v] = map.pixels[k].state(None);
                assert!(
                    i > 0.1 && q.hypot(u) / i < 0.003 && v / i > 0.999,
                    "{active} {i} {q} {u} {v}"
                );
                assert_eq!(map.pixels[k], flip.map.pixels[48 - k]);
            }
            assert!(map.pixels[17].i[0] > map.pixels[31].i[0]);
        }
    }

    #[test]
    fn spectral_and_geometric_limits_are_explicit_and_projection_preserves_axis() {
        let mut p = Project::default();
        p.scene[0].light.spectral = true;
        assert!(sample(&p, None, false).err().unwrap().contains("CIE"));
        p.imaging.active = true;
        p.scene[2].half *= 0.5;
        let reading = sample(&p, None, false).unwrap();
        assert_eq!(reading.map.pitch_mm, None);
        assert_eq!(reading.pitch, [6., 3.]);
        assert!(reading.broadband);
        let [r, g, b] = reading.map.simulation.unwrap().wavelengths_nm;
        assert!(r > g && g > b);
        let mut pixel = Pixel {
            i: [1., 0.5, -1.],
            q: [3., 0., 0.],
            u: [-4., 0., 0.],
            ..Pixel::default()
        };
        assert_eq!(constrain(&mut pixel).unwrap(), 2);
        assert_eq!(pixel.i, [1., 0.5, 0.]);
        assert_eq!(pixel.q, [0.6, 0., 0.]);
        assert_eq!(pixel.u, [-0.8, 0., 0.]);
    }
}
