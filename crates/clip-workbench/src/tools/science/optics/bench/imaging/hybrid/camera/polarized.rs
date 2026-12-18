//! Polarimetric photographs on the same area-integrating detector as the
//! scalar comparison. Apply the analyzer only after the detector sum.
use super::{render::PicturePlane, survey::Survey, *};
use crate::tools::science::optics::bench::{
    capture::solve::{Map, Pixel},
    light::{self, Stokes},
};
use clip_optics::archive::{Origin, Simulation};
use std::borrow::Cow;

/// Match a normalized point probe to the local source state. The image
/// uses pixel-area integration while the probe samples just one location.
pub(in super::super) fn probe_light(
    source: &Part,
    at: V,
    photo: Option<&Photo>,
) -> light::Settings {
    let mut l = source.light;
    let row = at.y / source.half;
    l.axis = (l.axis + l.gradient * row + 90.).rem_euclid(180.) - 90.;
    l.gradient = 0.;
    if l.highlights {
        let u = 0.5 + at.x / (2. * source.half * photo.map_or(1.5, Photo::aspect));
        let v = 0.5 + 0.5 * row;
        let rgb = if let Some(photo) = photo {
            let input = photo.radiance();
            let [w, h] = input.size();
            let sample = |q: f64, n: u32| ((q * f64::from(n)) as u32).min(n - 1);
            input.rgb(sample(u, w), sample(v, h), source.negative)
        } else {
            [render::chart_value(u, v, source.negative); 3]
        };
        l.degree *= f64::from(sampling::highlight_weight(rgb));
        l.highlights = false;
    }
    l
}

pub(super) struct Object<'a> {
    pub size: [u32; 2],
    pixels: Cow<'a, [Pixel]>,
    origin: Option<Origin>,
}

/// Preserve correlations of intensity, axis and degree inside an output
/// pixel, especially for an emissive negative or brightness weighting.
fn emission(
    photo: sampling::Radiance<'_>,
    size: [u32; 2],
    l: light::Settings,
    negative: bool,
    cancel: &AtomicBool,
) -> Result<Vec<Pixel>, String> {
    let input = photo.size();
    let rows: Vec<_> = (0..input[1])
        .map(|y| {
            let h = (2. * f64::from(y) + 1.) / f64::from(input[1]) - 1.;
            let s = Stokes::emission(l, h, 1.);
            [s.q, s.u, s.v]
        })
        .collect();
    let [w, h] = size.map(|n| n as usize);
    let mut pixels = vec![Pixel::default(); w * h];
    clip_optics::try_tiles(pixels.chunks_exact_mut(w).enumerate(), |(y, row)| {
        check(cancel)?;
        for (x, dst) in row.iter_mut().enumerate() {
            let mut sum = [[0_f64; 3]; 4];
            sampling::footprint([x as u32, y as u32], input, size, |u, v, weight| {
                let rgb = photo.rgb(u, v, negative);
                let polarized = if l.highlights {
                    sampling::highlight(rgb)
                } else {
                    rgb
                };
                for (i, &value) in sum[0].iter_mut().zip(&rgb) {
                    *i += weight * f64::from(value);
                }
                for (values, factor) in sum[1..].iter_mut().zip(rows[v as usize]) {
                    for (value, c) in values.iter_mut().zip(polarized) {
                        *value += weight * factor * f64::from(c);
                    }
                }
            });
            [dst.i, dst.q, dst.u, dst.v] = sum.map(|v| v.map(|a| a as f32));
        }
        Ok::<_, String>(())
    })?;
    Ok(pixels)
}

impl<'a> Object<'a> {
    pub fn new(
        key: &SensorKey,
        source: Option<&'a Photo>,
        survey: &Survey,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let light = Part::active_photo(&survey.key.scene)
            .ok_or("Enable a photo source.")?
            .light;
        let edge = key.source_edge().min(2048);
        let chart;
        let (photo, negative) = if key.photo.is_some() {
            let source = key.radiance(source)?;
            let size = Quality::Limit(edge).dimensions(source.size()).into();
            if let sampling::Radiance::Measured(map) = source {
                let pixels = map
                    .camera_samples(size, survey.negative, cancel)
                    .ok_or("Cancelled")?;
                return Ok(Self {
                    pixels,
                    size,
                    origin: Some(map.origin),
                });
            }
            (source, survey.negative)
        } else {
            chart = render::chart(edge, survey.negative, cancel)?;
            (sampling::Radiance::Preview(&chart), false)
        };
        let size = Quality::Limit(edge).dimensions(photo.size()).into();
        let pixels = emission(photo, size, light, negative, cancel)?.into();
        let origin = (light.degree > 0.).then_some(Origin::Generated);
        Ok(Self {
            size,
            pixels,
            origin,
        })
    }

    /// The camera traces each spectral line independently. Preserve signed
    /// components and source gain even above the preview white point.
    fn band(
        &self,
        channel: Option<usize>,
        gain: f64,
        cancel: &AtomicBool,
    ) -> Result<Vec<[f32; 4]>, String> {
        let mut values = Vec::with_capacity(self.pixels.len());
        for chunk in self.pixels.chunks(16384) {
            check(cancel)?;
            values.extend(
                chunk
                    .iter()
                    .map(|p| p.state(channel).map(|a| (a * gain) as f32)),
            );
        }
        Ok(values)
    }

    pub fn expose(
        &self,
        ctx: &Context,
        survey: &Survey,
        d: Detector,
        progress: &Progress,
        cancel: &AtomicBool,
    ) -> Result<Vec<PicturePlane>, String> {
        let [w, h] = d.size;
        let rgb = survey.bands.len() == 3;
        let signal = Simulation {
            source: self.origin,
            wavelengths_nm: std::array::from_fn(|c| survey.band(c).nm),
            rgb,
        };
        let mut planes: [Vec<Pixel>; 3] = std::array::from_fn(|_| vec![Pixel::default(); w * h]);
        let mut flux: [Vec<Flux>; 3] = Default::default();
        progress.begin(
            "Forming polarized images",
            planes.len() * survey.bands.len(),
        );
        for (k, b) in survey.bands.iter().enumerate() {
            let band = rgb.then_some(k);
            let values = self.band(band, b.source_gain, cancel)?;
            let input = Source {
                size: self.size.map(|n| n as usize),
                span_mm: survey.object,
                irradiance: &values,
            };
            for ((atlas, dest), record) in b.models.iter().zip(&mut planes).zip(&mut flux) {
                check(cancel)?;
                let image = atlas.expose_stokes(input, d, cancel)?;
                record.push(image.flux);
                record_band(dest, w, &image.samples, band, survey.plate_gain as f32);
                progress.advance();
            }
        }
        progress.begin("Preparing Stokes plates", planes.len());
        let mut views = Vec::with_capacity(planes.len());
        for (pixels, flux) in planes.into_iter().zip(flux) {
            check(cancel)?;
            let size = d.size.map(|n| n as u32);
            let mut map = Map::new(size, pixels, Origin::Generated);
            map.pitch_mm = Some(d.pitch_mm);
            map.simulation = Some(signal);
            let rgb = read(&map, None, cancel)?;
            let plate = ResultImage::from_map(ctx, map, None);
            views.push(PicturePlane {
                rgb,
                signal: Signal::Stokes(plate),
                flux,
            });
            progress.advance();
        }
        Ok(views)
    }
}

/// As with the geometric polarimeter, a rear view flips the column index,
/// leaving polarization coordinates in the physical detector frame.
fn record_band(
    dest: &mut [Pixel],
    w: usize,
    samples: &[[f32; 4]],
    channel: Option<usize>,
    gain: f32,
) {
    for (row, values) in dest.chunks_exact_mut(w).zip(samples.chunks_exact(w)) {
        for (pixel, light) in row.iter_mut().zip(values.iter().rev()) {
            for (plane, v) in [&mut pixel.i, &mut pixel.q, &mut pixel.u, &mut pixel.v]
                .into_iter()
                .zip(light)
            {
                if let Some(k) = channel {
                    plane[k] = *v * gain;
                } else {
                    *plane = [*v * gain; 3];
                }
            }
        }
    }
}

pub fn read(
    map: &Map,
    analyzer: Option<Axis>,
    cancel: &AtomicBool,
) -> Result<Arc<Rgb32FImage>, String> {
    let [w, h] = map.size;
    let mut img = Rgb32FImage::new(w, h);
    let basis = analyzer.map(Axis::basis);
    for (row, src) in img.rows_mut().zip(map.pixels.chunks_exact(w as usize)) {
        check(cancel)?;
        for (out, p) in row.zip(src) {
            out.0 = match basis {
                Some(b) => std::array::from_fn(|c| b.analyze(p.state(Some(c))) as f32),
                None => p.i,
            };
            if !out.0.iter().all(|v| v.is_finite()) {
                return Err("The detector signal exceeds the finite intensity range.".into());
            }
        }
    }
    Ok(Arc::new(img))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgb;

    #[test]
    fn polarization_is_integrated_with_native_radiance_before_reduction() {
        let image = Rgb32FImage::from_fn(2, 2, |x, _| Rgb([x as f32; 3]));
        let mut settings = light::Settings {
            degree: 1.,
            highlights: true,
            ..Default::default()
        };
        let run = |l| {
            emission(
                sampling::Radiance::Preview(&image),
                [1, 1],
                l,
                false,
                &false.into(),
            )
            .unwrap()[0]
                .state(None)
        };
        assert_eq!(run(settings), [0.5, 0.5, 0., 0.]);
        // Opposite linear states in the top and bottom half cancel.
        settings.gradient = 90.;
        let [i, q, u, v] = run(settings);
        assert_eq!(i, 0.5);
        assert!(q.hypot(u).hypot(v) < 1e-7);
    }
}
