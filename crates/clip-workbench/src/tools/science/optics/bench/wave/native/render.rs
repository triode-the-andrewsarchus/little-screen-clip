//! A settled relay snapshot renders spectral samples sequentially. The
//! global transforms retain the native spatial frequencies of the input.
mod cycles;
use super::super::super::capture::{self, solve::Pixel};
use super::super::super::tiles::Layer;
use super::*;
use clip_optics::{
    archive::Origin,
    field::accelerator,
    relay::{
        photograph::{Exposure, Layout},
        polarized::Axis,
    },
};
use image::{Rgb32FImage, Rgba};
use std::sync::atomic::AtomicBool;

#[derive(Clone, Copy)]
pub(super) enum Photo<'a> {
    Rgb(&'a RgbaImage),
    Shot(&'a capture::Shot, bool),
    Map(&'a LightMap),
}

impl<'a> Photo<'a> {
    pub fn get(s: &Settings, assets: &'a Assets) -> Result<Self, String> {
        if s.mode != Mode::Relay || !(s.input.map() || s.input.photo()) {
            return Err("Choose a photograph in the 4f processor.".into());
        }
        if s.input.map() {
            assets
                .map
                .as_ref()
                .map(|v| Self::Map(&v.1))
                .ok_or("Apply a Stokes photo first.".into())
        } else if s.precision.active() {
            assets
                .exposure
                .as_ref()
                .map(|shot| Self::Shot(shot, s.precision.linear()))
                .ok_or("Open the original photo for this session.".into())
        } else {
            assets
                .photo
                .as_ref()
                .map(|v| Self::Rgb(&v.1))
                .ok_or("Load an input photograph first.".into())
        }
    }
    fn size(self) -> [u32; 2] {
        match self {
            Self::Rgb(img) => [img.width(), img.height()],
            Self::Map(map) => map.size,
            Self::Shot(shot, _) => shot.size,
        }
    }
    fn rgb(self, i: usize) -> [f32; 3] {
        match self {
            Self::Rgb(img) => {
                let w = img.width() as usize;
                source::linear(img[((i % w) as u32, (i / w) as u32)].0)
            }
            Self::Map(map) => map.pixels[i].i,
            Self::Shot(shot, linear) => {
                let w = shot.size[0] as usize;
                shot.native.pixel((i % w) as u32, (i / w) as u32, linear)
            }
        }
    }
    fn state(self, i: usize, band: Option<usize>) -> [f64; 4] {
        match self {
            Self::Map(map) => map.pixels[i].state(band),
            _ => [source::channel(self.rgb(i), band), 0., 0., 0.],
        }
    }
    fn original(self, upright: bool) -> RgbaImage {
        let [w, h] = self.size();
        RgbaImage::from_fn(w, h, |x, y| {
            let k = (y * w + x) as usize;
            let i = if upright { k } else { (w * h) as usize - 1 - k };
            let [r, g, b] = self.rgb(i).map(egui::ecolor::gamma_u8_from_linear_f32);
            Rgba([r, g, b, 255])
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Plan {
    pub layout: Layout,
    pub size: [u32; 2],
    pub pitch_mm: f64,
    pub mib: usize,
    pub upright: bool,
    pub polarized: bool,
    pub cuda: bool,
    pub exposures: usize,
}

/// Peak live field planes and bytes of detector storage per original
/// pixel, excluding conversion of optional imported plates.
fn mode_storage(s: &Settings, polarized: bool) -> (usize, usize) {
    let planes = if polarized
        && !s.phase_sampling()
        && s.coherence() < 1.
        && s.polarized.pupil.pattern.varies()
    {
        8
    } else if polarized {
        4
    } else if s.coherence() < 1. || s.mask.preset == Preset::Matched && s.patch.is_some() {
        2
    } else {
        1
    };
    let per_pixel = if s.jones_relay() {
        128
    } else if polarized {
        96
    } else {
        40
    };
    // During phase cycling retain the Stokes sum, current and second
    // moments and RGB error plane. Angular modes can coexist with the sum.
    let per_pixel = per_pixel + if s.phase_sampling() { 64 } else { 0 };
    (planes, per_pixel)
}

fn working_memory(
    s: &Settings,
    assets: &Assets,
    layout: Layout,
    polarized: bool,
    cuda: bool,
) -> Result<usize, String> {
    let (planes, per_pixel) = mode_storage(s, polarized);
    // Include image-mask conversion scratch, result crop, paint strips,
    // source comparison, column scratch and the optional CUDA staging
    // plane. CPU fallback may briefly overlap host transfer storage.
    let extra = match (s.image_mask, s.image_plate) {
        (ImageMask::Off, _) => 0,
        (_, Some(_)) => 16,
        (_, None) => 32,
    };
    let planes = planes + usize::from(cuda) + usize::from(!s.object_mask.is_clear());
    let bytes =
        (layout.side() * layout.side()) * (planes * 16 + extra) + layout.pixels() * per_pixel;
    // Resizing the imported mask also holds a linear copy of its
    // source resolution, independent of the output window.
    let mask_source = assets
        .mask
        .as_ref()
        .filter(|_| extra == 32)
        .map_or(0, |(_, m)| m.len() * 3);
    let mib = (bytes + mask_source).div_ceil(1 << 20) + 64;
    if mib > 3072 {
        let hint = if cuda {
            "Disable cuFFT, reduce padding or crop the original."
        } else {
            "Reduce padding or crop the original."
        };
        return Err(format!(
            "This render needs about {mib} MiB, over the 3072 MiB working limit. {hint}"
        ));
    }
    Ok(mib)
}

impl Plan {
    pub fn new(p: &Project, assets: &Assets, options: Options) -> Result<Self, String> {
        let s = &p.wave;
        process::validate(s)?;
        let size = Photo::get(s, assets)?.size();
        capture::check_dimensions(size.into())?;
        let layout = Layout::new(size, options.padding)?;
        let polarized =
            s.jones_relay() || s.input.independent() && (options.retain || !s.scalar_emitter());
        let nm = s.reference_nm(p.nm);
        let grid = layout.grid(s.width_mm, nm)?;
        let pitch_mm = if s.relay.model == Model::Ideal {
            grid.pitch_mm() * s.relay.magnification(nm).abs()
        } else {
            grid.pitch_mm()
        };
        let cuda = options.cuda && accelerator::COMPILED;
        let mib = working_memory(s, assets, layout, polarized, cuda)?;
        let mixture = s.illumination.mixture(s.coherence())?;
        let exposures = if s.phase_sampling() {
            mixture.directions.len() + s.probes.exposures()
        } else {
            mixture.exposures()
        };
        Ok(Self {
            size,
            layout,
            pitch_mm,
            mib,
            upright: options.upright,
            cuda,
            polarized,
            exposures,
        })
    }
}

pub(super) struct Print {
    pub rgb: Arc<Rgb32FImage>,
    pub before: Layer,
    pub after: Layer,
    pub map: Option<Arc<LightMap>>,
    pub warnings: Vec<String>,
    pub error: Option<Arc<Rgb32FImage>>,
    pub noise: Vec<(f64, f64)>,
    pub millis: u128,
    pub accelerator: Option<accelerator::Report>,
}

fn store(dst: &mut [f32; 3], band: Option<usize>, value: f32) {
    if let Some(k) = band {
        dst[k] = value;
    } else {
        dst.fill(value);
    }
}

/// Read the same linear source at native pixel centers for a directional
/// mode and its spatially independent counterpart. A common phase never
/// changes the local Stokes state of an independent emitter.
struct Object<'a> {
    image: Photo<'a>,
    channel: Option<usize>,
    layout: Layout,
    kind: Input,
    screen: Option<Field>,
    analyzer: clip_optics::relay::polarized::Basis,
    launch: [f64; 4],
}

impl Object<'_> {
    fn transmission(&self, i: usize) -> C {
        self.screen
            .as_ref()
            .map_or(C::from(1.), |f| f.samples()[self.layout.object_index(i)])
    }
    fn field(&self, i: usize) -> C {
        let t = if self.kind == Input::AnalyzerSlide {
            self.analyzer.analyze(self.image.state(i, self.channel))
        } else {
            source::channel(self.image.rgb(i), self.channel)
        };
        source::interpret(self.kind, t.max(0.)) * self.transmission(i)
    }

    fn state(&self, i: usize) -> [f64; 4] {
        if self.kind == Input::StokesEmitter {
            let power = self.transmission(i).norm_sqr();
            self.image.state(i, self.channel).map(|v| v * power)
        } else {
            let intensity = self.field(i).norm_sqr();
            self.launch.map(|v| v * intensity)
        }
    }
}

struct Detector {
    rgb: Vec<[f32; 3]>,
    pixels: Vec<Pixel>,
    sigma: Vec<[f32; 3]>,
    noise: Vec<(f64, f64)>,
    warnings: Vec<String>,
}

impl Detector {
    fn record(&mut self, setup: emitter::Setup, band: Option<usize>, states: Vec<[f32; 4]>) {
        let analyzer = setup.detector.basis();
        for ((p, rgb), state) in self.pixels.iter_mut().zip(&mut self.rgb).zip(states) {
            let value = if setup.analyze {
                analyzer.analyze(state.map(f64::from)) as f32
            } else {
                state[0]
            };
            store(rgb, band, value);
            for (dst, value) in [&mut p.i, &mut p.q, &mut p.u, &mut p.v]
                .into_iter()
                .zip(state)
            {
                store(dst, band, value);
            }
        }
    }
    fn scalar(&mut self, s: &Settings, band: Option<usize>, signal: impl IntoIterator<Item = f32>) {
        let gain = if s.input == Input::Emitter && s.polarized.analyze {
            0.5
        } else {
            1.
        };
        for (dst, value) in self.rgb.iter_mut().zip(signal) {
            store(dst, band, gain * value);
        }
    }
    fn band(
        &mut self,
        beam: &Exposure<'_>,
        source: Photo<'_>,
        s: &Settings,
        band: Option<usize>,
        progress: &Progress,
    ) -> Result<(), String> {
        let input = Object {
            image: source,
            channel: band,
            layout: beam.layout,
            kind: s.input,
            analyzer: Axis {
                angle_deg: s.analyzer,
                ellipticity_deg: 0.,
            }
            .basis(),
            screen: s.transparency(beam.grid, beam.cancel)?,
            launch: if s.jones_relay() {
                s.launch().state()
            } else {
                [1., 0., 0., 0.]
            },
        };
        let field = |i| input.field(i);
        if s.phase_sampling() {
            let plan = cycles::ExposurePlan {
                beam,
                s,
                progress,
                band,
            };
            return plan.render(self, |i| input.state(i), field);
        }
        if s.jones_relay() {
            let setup = s.polarized;
            let output = beam.jones_modes(
                s.illumination,
                s.launch(),
                setup.pupil,
                s.patch,
                field,
                || progress.advance(),
            )?;
            self.warnings.extend(output.warnings);
            self.record(setup, band, output.states);
        } else if !self.pixels.is_empty() {
            self.warnings
                .extend(s.polarized.pupil.pattern.warning(beam.pupil()?));
            let states = beam.stokes(s.polarized.pupil, |i| input.state(i))?;
            self.record(s.polarized, band, states);
            progress.advance();
        } else {
            let signal = beam.illuminated(s.illumination, s.coherence(), s.patch, field, || {
                progress.advance()
            })?;
            self.warnings.extend(signal.warnings);
            self.scalar(s, band, signal.values);
        }
        Ok(())
    }
}

impl Plan {
    fn propagate(
        &self,
        source: Photo<'_>,
        s: &Settings,
        nm: f64,
        assets: &Assets,
        progress: &Progress,
        cancel: &AtomicBool,
    ) -> Result<Detector, String> {
        let length = self.layout.pixels();
        let mut detector = Detector {
            rgb: vec![[0.; 3]; length],
            pixels: if self.polarized {
                vec![Pixel::default(); length]
            } else {
                vec![]
            },
            sigma: if s.phase_sampling() {
                vec![[0.; 3]; length]
            } else {
                vec![]
            },
            noise: Vec::new(),
            warnings: vec![],
        };
        let channels: &[Option<usize>] = if s.rgb {
            &[Some(0), Some(1), Some(2)]
        } else {
            &[None]
        };
        progress.begin("Propagating source modes", channels.len() * self.exposures);
        for &channel in channels {
            process::cancelled(cancel)?;
            let nm = channel.map_or(nm, |i| s.wavelengths[i]);
            let mut beam = Exposure {
                layout: self.layout,
                grid: self.layout.grid(s.width_mm, nm)?,
                relay: &s.relay,
                mask: &s.mask,
                image_mask: None,
                reference_nm: s.reference_nm(nm),
                upright: self.upright,
                cancel,
            };
            let image = plate::image_mask(s, assets, beam.pupil()?, cancel)?;
            beam.image_mask = image.as_deref();
            detector.band(&beam, source, s, channel, progress)?;
        }
        Ok(detector)
    }
}

pub(super) fn render(
    ctx: &egui::Context,
    plan: Plan,
    s: &Settings,
    nm: f64,
    assets: &Assets,
    progress: &Progress,
    cancel: &AtomicBool,
) -> Result<Print, String> {
    let start = std::time::Instant::now();
    let source = Photo::get(s, assets)?;
    process::cancelled(cancel)?;
    let propagate = || plan.propagate(source, s, nm, assets, progress, cancel);
    let (mut detector, accelerator) = if plan.cuda {
        progress.begin("Preparing cuFFT", 1);
        let (result, report) = accelerator::batch(plan.layout.side(), propagate);
        (result?, Some(report))
    } else {
        (propagate()?, None)
    };
    process::cancelled(cancel)?;
    progress.begin("Preparing original pixels", 2);
    let output = display::expose(&detector.rgb, plan.size, s.normalize, s.exposure);
    let after = Layer::new(ctx, output);
    progress.advance();
    process::cancelled(cancel)?;
    let before = Layer::new(ctx, source.original(plan.upright));
    progress.advance();
    let [w, h] = plan.size;
    let rgb = Rgb32FImage::from_raw(w, h, detector.rgb.into_flattened())
        .ok_or("Invalid detector crop.")?;
    let map = (!detector.pixels.is_empty()).then(|| {
        let mut map = LightMap::new(plan.size, detector.pixels, Origin::Generated);
        map.pitch_mm = Some(plan.pitch_mm);
        map.simulation = Some(emitter::simulation(s, assets, nm));
        Arc::new(map)
    });
    detector.warnings.sort();
    detector.warnings.dedup();
    Ok(Print {
        rgb: Arc::new(rgb),
        accelerator,
        map,
        before,
        after,
        warnings: detector.warnings,
        noise: detector.noise,
        error: Rgb32FImage::from_raw(w, h, detector.sigma.into_flattened()).map(Arc::new),
        millis: start.elapsed().as_millis(),
    })
}
