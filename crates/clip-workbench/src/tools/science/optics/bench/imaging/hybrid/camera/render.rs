//! Render identical source irradiance through three sets of local PSFs.
//! The sensor uses physical coordinates. Mirror x only for the final
//! rear-view images, as in the full-field geometric camera.
use super::{survey::Survey, *};
use image::{Rgb, Rgba};
use std::time::Instant;

pub(super) struct PicturePlane {
    pub rgb: Arc<Rgb32FImage>,
    pub shot: Arc<Shot>,
    pub flux: Vec<Flux>,
}

pub(super) struct Film {
    pub key: SensorKey,
    pub survey: Arc<Survey>,
    pub detector: Detector,
    pub input: [u32; 2],
    pub views: Vec<PicturePlane>,
}

pub(super) struct Frame {
    pub film: Arc<Film>,
    pub layers: Vec<Layer>,
    pub millis: u128,
    pub reused: bool,
}

impl SensorKey {
    fn detector(&self, plate: [f64; 2]) -> Result<Detector, String> {
        let pitch = self
            .crop_pitch
            .unwrap_or_else(|| plate[0].max(plate[1]) / self.edge as f64);
        let size = plate.map(|v| {
            let w = v / pitch;
            (if self.crop_pitch.is_some() {
                w.floor()
            } else {
                w.round()
            })
            .clamp(1., self.edge as f64) as usize
        });
        if size.contains(&1) {
            return Err("The detector needs at least two pixels on each axis. Choose a smaller pitch or increase the long edge.".into());
        }
        if size[0] * size[1] * self.sub * self.sub > 16_777_216 {
            return Err("Choose a smaller output or fewer subpixels. The integration grid is limited to 16 megapixels.".into());
        }
        let center_mm = std::array::from_fn(|k| {
            let range = ((plate[k] - size[k] as f64 * pitch) * 0.5).max(0.);
            self.center[k].clamp(-range, range)
        });
        Ok(Detector {
            size,
            center_mm,
            pitch_mm: pitch,
            fill: self.fill,
            subsamples: self.sub,
        })
    }
}

/// A repeated spoke target and two cross-axis chirps expose field
/// differences without requiring a captured photograph.
fn chart(edge: u32, negative: bool, cancel: &AtomicBool) -> Result<Rgb32FImage, String> {
    let w = edge.max(720);
    let h = (f64::from(w) / 1.5).round() as u32;
    let mut img = Rgb32FImage::new(w, h);
    for (y, row) in img.rows_mut().enumerate() {
        check(cancel)?;
        let v = ((y as f64 + 0.5) / f64::from(h) * 3.).fract() - 0.5;
        for (x, pixel) in row.enumerate() {
            let u = (((x as f64 + 0.5) / f64::from(w) * 3.).fract() - 0.5) * 1.5;
            let r = u.hypot(v);
            let value = if r < 0.39 {
                0.52 + 0.45 * (36. * v.atan2(u)).cos()
            } else if u.abs() < 0.45 {
                0.5 + 0.46 * (350. * u * u).cos()
            } else {
                0.5 + 0.46 * (350. * v * v).cos()
            };
            *pixel = Rgb([if negative { 1. - value } else { value } as f32; 3]);
        }
    }
    Ok(img)
}

fn prepare(
    key: &SensorKey,
    photo: Option<Photo>,
    negative: bool,
    cancel: &AtomicBool,
) -> Result<Rgb32FImage, String> {
    let edge = if key.crop_pitch.is_some() {
        4096
    } else {
        (key.edge * key.sub).clamp(720, 4096) as u32
    };
    if key.photo.is_none() {
        return chart(edge.min(2048), negative, cancel);
    }
    let photo = photo.ok_or("Load a photograph or choose the field target.")?;
    if key.photo != Some(photo.id) {
        return Err("The source photograph changed.".into());
    }
    let size = Quality::Limit(edge).dimensions(&photo.raster);
    sampling::average(
        photo.raster.dimensions().into(),
        size.into(),
        cancel,
        |x, y| photo.rgb(x, y, negative),
    )
}

struct Illumination {
    size: [usize; 2],
    inputs: Vec<Vec<f32>>,
}
impl Illumination {
    fn new(img: Rgb32FImage, survey: &Survey) -> Self {
        let size = [img.width() as usize, img.height() as usize];
        let rgb = survey.bands.len() == 3;
        let inputs = survey
            .bands
            .iter()
            .enumerate()
            .map(|(k, b)| {
                img.pixels()
                    .map(|p| (sampling::channel(p.0, rgb.then_some(k)) * b.source_gain) as f32)
                    .collect()
            })
            .collect();
        Self { size, inputs }
    }
    fn expose(
        &self,
        detector: Detector,
        survey: &Survey,
        index: usize,
        cancel: &AtomicBool,
        progress: &Progress,
    ) -> Result<(Rgb32FImage, Vec<Flux>), String> {
        let [w, h] = detector.size;
        let mut image = Rgb32FImage::new(w as u32, h as u32);
        let mut flux = Vec::new();
        for (k, (band, values)) in survey.bands.iter().zip(&self.inputs).enumerate() {
            let source = Source {
                size: self.size,
                span_mm: survey.object,
                irradiance: values,
            };
            let reading = band.models[index].expose(source, detector, cancel)?;
            flux.push(reading.flux);
            for (row, signal) in image.rows_mut().zip(reading.samples.chunks_exact(w)) {
                check(cancel)?;
                for (out, &value) in row.zip(signal.iter().rev()) {
                    let v = value * survey.plate_gain as f32;
                    if self.inputs.len() == 1 {
                        out.0 = [v; 3];
                    } else {
                        out.0[k] = v;
                    }
                }
            }
            progress.advance();
        }
        Ok((image, flux))
    }
}

impl Film {
    fn expose(
        ctx: &Context,
        key: SensorKey,
        survey: Arc<Survey>,
        photo: Option<Photo>,
        progress: &Progress,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let detector = key.detector(survey.plate)?;
        progress.begin("Integrating linear source pixels", 1);
        let image = prepare(&key, photo, survey.negative, cancel)?;
        let input = image.dimensions().into();
        let source = Illumination::new(image, &survey);
        let mut views = Vec::new();
        progress.begin("Projecting the plate", 3 * survey.bands.len());
        for (i, name) in VIEWS.iter().enumerate() {
            let (rgb, flux) = source.expose(detector, &survey, i, cancel, progress)?;
            let rgb = Arc::new(rgb);
            let shot =
                Shot::from_detector(ctx, format!("Hybrid camera · {name}"), rgb.clone(), cancel)?;
            views.push(PicturePlane { rgb, shot, flux });
        }
        Ok(Self {
            key,
            survey,
            detector,
            input,
            views,
        })
    }

    pub fn picture(&self, i: usize) -> Picture {
        let d = self.detector;
        Picture {
            shot: self.views[i].shot.clone(),
            span_mm: d.pitch_mm * d.size[0].max(d.size[1]) as f64,
            lines: self.survey.key.lines.clone(),
        }
    }
}

fn display(
    ctx: &Context,
    img: &Rgb32FImage,
    ev: f32,
    cancel: &AtomicBool,
) -> Result<Layer, String> {
    let scale = ev.exp2();
    let mut output = RgbaImage::new(img.width(), img.height());
    for (source, target) in img.rows().zip(output.rows_mut()) {
        check(cancel)?;
        for (pixel, dest) in source.zip(target) {
            let [r, g, b] = pixel
                .0
                .map(|v| egui::ecolor::gamma_u8_from_linear_f32(v * scale));
            *dest = Rgba([r, g, b, 255]);
        }
    }
    Ok(Layer::new(ctx, output))
}

impl Frame {
    pub fn new(
        ctx: &Context,
        request: Request,
        photo: Option<Photo>,
        cached: Option<Arc<Film>>,
        progress: &Progress,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let start = Instant::now();
        let key = request.sensor;
        let prior = cached.filter(|film| film.survey.key == key.optics);
        let reused = prior.is_some();
        let film = match prior {
            Some(film) if film.key == key => film,
            other => {
                let survey = match other {
                    Some(film) => film.survey.clone(),
                    None => Arc::new(Survey::new(key.optics.clone(), progress, cancel)?),
                };
                Arc::new(Film::expose(ctx, key, survey, photo, progress, cancel)?)
            }
        };
        progress.begin("Preparing comparison", 3);
        let mut layers = Vec::new();
        for plane in &film.views {
            layers.push(display(ctx, &plane.rgb, request.exposure, cancel)?);
            progress.advance();
        }
        Ok(Self {
            film,
            layers,
            millis: start.elapsed().as_millis(),
            reused,
        })
    }
}
