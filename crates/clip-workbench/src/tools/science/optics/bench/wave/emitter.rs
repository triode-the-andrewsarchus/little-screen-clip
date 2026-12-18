//! Linear RGB Stokes exchange between polarimetry, 4f and wave detectors.
//! No implicit conversion from a Stokes exposure to a coherent Jones field.
use super::{
    super::capture::solve::Pixel,
    process::{Band, Incident, Plane, ResultSet},
    *,
};
use clip_optics::{
    archive::{Origin, Simulation},
    relay::{
        Front,
        polarized::{Axis, Emitter, Launch, Modes, PolarMask, Stokes},
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Setup {
    pub degree: f64,
    pub jones: bool,
    pub launch: Axis,
    pub pupil: PolarMask,
    pub analyze: bool,
    pub detector: Axis,
}

impl Default for Setup {
    fn default() -> Self {
        Self {
            degree: 1.,
            jones: false,
            launch: Axis::default(),
            pupil: PolarMask::default(),
            analyze: false,
            detector: Axis::default(),
        }
    }
}

impl Settings {
    pub fn launch(&self) -> Launch {
        Launch {
            axis: self.polarized.launch,
            degree: if self.input == Input::Complex {
                1.
            } else {
                self.polarized.degree
            },
            share: self.coherence(),
        }
    }
    pub fn averaged(&self) -> bool {
        self.coherence() < 1.
            || self.illumination.extended()
            || self.jones_relay() && self.launch().degree < 1.
    }
}

impl Incident {
    pub fn modes(&self, s: &Settings) -> Modes<'_> {
        Modes {
            primary: &self.front,
            partner: self.partner.as_ref(),
            launch: s.launch(),
        }
    }
}

impl Setup {
    pub fn readings(self, states: &[Stokes]) -> Vec<f64> {
        let axis = self.detector.basis();
        states
            .iter()
            .map(|&v| if self.analyze { axis.analyze(v) } else { v[0] })
            .collect()
    }

    pub fn valid(self) -> bool {
        (0.0..=1.).contains(&self.degree)
            && self.pupil.valid()
            && self.detector.valid()
            && self.launch.valid()
    }
}

fn mapped(
    s: &Settings,
    assets: &Assets,
    g: Grid,
    band: Option<usize>,
) -> Result<Vec<Stokes>, String> {
    let (_,map)=assets.map.as_ref().ok_or("Choose a Stokes source. Apply a capture, an imported map or a design from Photo light first.")?;
    let (w, h) = source::fitted(map.size, s.samples);
    let (left, top) = (g.side() / 2 - w as usize / 2, g.side() / 2 - h as usize / 2);
    let mut states = vec![[0.; 4]; g.size()];
    let pixels = map.reduced(w, h);
    for (y, row) in pixels.chunks_exact(w as usize).enumerate() {
        let start = (top + y) * g.side() + left;
        for (out, p) in states[start..].iter_mut().zip(row) {
            *out = p.state(band);
        }
    }
    Ok(states)
}

pub(super) fn magnitude(g: Grid, light: impl Iterator<Item = f64>) -> Result<Field, String> {
    Field::from_samples(g, light.map(|v| C::from(v.max(0.).sqrt())).collect())
}

/// An explicit new illumination, with power transmission set by the
/// measured analyzer intensity. This discards the incident polarization.
pub(super) fn slide(
    s: &Settings,
    assets: &Assets,
    g: Grid,
    band: Option<usize>,
) -> Result<Field, String> {
    let a = Axis {
        angle_deg: s.analyzer,
        ellipticity_deg: 0.,
    }
    .basis();
    magnitude(
        g,
        mapped(s, assets, g, band)?
            .into_iter()
            .map(|v| a.analyze(v)),
    )
}

impl Band<'_> {
    pub fn emitter(&self, plate: Option<&Field>) -> Result<Incident, String> {
        let (s, assets, nm, band, cancel) =
            (self.s, self.assets, self.nm, self.channel, self.cancel);
        let g = s.grid(nm)?;
        let mut states = if s.input == Input::StokesEmitter {
            mapped(s, assets, g, band)?
        } else {
            let image = source::object(s, assets, nm, band, cancel)?;
            image
                .samples()
                .iter()
                .map(|z| [z.norm_sqr(), 0., 0., 0.])
                .collect()
        };
        if let Some(plate) = plate {
            for (state, t) in states.iter_mut().zip(plate.samples()) {
                *state = state.map(|v| v * t.norm_sqr());
            }
        }
        let light = Emitter::new(g, states)?;
        // A finite relay has no uniform pupil state. Only the grid is
        // needed to rasterize a fixed mask before the sampled propagation.
        let (fg, power) = if s.phase_sampling() {
            (g, [0.; 4])
        } else {
            light.spectrum(s.relay.lenses[0].focal(nm))?
        };
        // These are RMS display magnitudes. Neither gets a phase view or a
        // complex export. The optical calculation works on the Stokes samples.
        let object = magnitude(g, light.states().iter().map(|p| p[0]))?;
        let spectrum = Field::generate(fg, |_, _| C::from(power[0].sqrt()));
        Ok(Incident {
            front: Front {
                object,
                spectrum,
                angular: None,
                warnings: vec![],
            },
            light: Some(Arc::new(light)),
            probes: None,
            partner: None,
            transparency: None,
        })
    }
}

/// The mean Stokes vector is uniform in the pupil for mutually
/// independent pixels. Angular ensembles have one state per sample.
#[derive(Clone)]
enum Spectrum {
    Uniform(Stokes),
    Sampled(Arc<Vec<Stokes>>),
}

#[derive(Clone)]
pub(super) struct Incoherent {
    pub source: Arc<Emitter>,
    fourier: Spectrum,
    pub pupil: PolarMask,
}

impl Incoherent {
    pub fn before(&self, i: usize) -> Stokes {
        match &self.fourier {
            Spectrum::Uniform(v) => *v,
            Spectrum::Sampled(samples) => samples[i],
        }
    }

    fn powers(&self, mask: &Field) -> impl Iterator<Item = f64> + '_ {
        let g = mask.grid();
        (0..g.size()).map(move |i| self.before(i)[0])
    }
}

struct Measurement {
    light: Incoherent,
    output: Grid,
    detector: Vec<Stokes>,
    masked: Option<Vec<f64>>,
    response: Option<clip_optics::pupil::Response>,
}

impl Band<'_> {
    fn sampled(
        &self,
        r: &mut ResultSet,
        beam: &Incident,
        mask: &Field,
    ) -> Result<Measurement, String> {
        let s = self.s;
        let probes = beam.probes.as_ref().ok_or("No sampled emitter.")?;
        let image = s
            .ensemble(mask, None, self.cancel)
            .mixed(probes, beam.modes(s))?;
        if self.reference() {
            r.uncertainty = Some(ensemble::Uncertainty::new(&image, s.probes));
        }
        r.warnings.extend(image.warnings);
        Ok(Measurement {
            light: Incoherent {
                source: probes.source().clone(),
                fourier: Spectrum::Sampled(Arc::new(image.spectrum)),
                pupil: s.ensemble_pupil().unwrap_or_default(),
            },
            output: mask.grid(),
            detector: image.detector,
            masked: None,
            response: None,
        })
    }

    fn average(
        &self,
        r: &mut ResultSet,
        beam: &Incident,
        mask: &Field,
    ) -> Result<Measurement, String> {
        let relay = self.s.relay;
        let pupil = self.s.polarized.pupil;
        if self.s.phase_sampling() {
            return self.sampled(r, beam, mask);
        }
        if let Some(source) = &beam.light {
            r.warnings.extend(pupil.pattern.warning(mask.grid()));
            let image = relay.image(source, mask, pupil, self.cancel)?;
            let (_, mean) = source.spectrum(relay.lenses[0].focal(self.nm))?;
            Ok(Measurement {
                light: Incoherent {
                    source: source.clone(),
                    fourier: Spectrum::Uniform(mean),
                    pupil,
                },
                output: image.response.psf.grid(),
                detector: image.detector,
                masked: Some(image.masked),
                response: Some(image.response),
            })
        } else {
            let image = relay.average_jones(beam.modes(self.s), mask, pupil, self.cancel)?;
            r.warnings.extend(image.warnings);
            Ok(Measurement {
                light: Incoherent {
                    source: Arc::new(image.object),
                    fourier: Spectrum::Sampled(Arc::new(image.spectrum)),
                    pupil,
                },
                output: image.output,
                detector: image.detector,
                masked: None,
                response: image.response,
            })
        }
    }

    pub fn incoherent(
        &self,
        r: &mut ResultSet,
        colors: &mut display::ColorPlanes,
        beam: &Incident,
        mask: Field,
    ) -> Result<(), String> {
        let image = self.average(r, beam, &mask)?;
        let signal = self.s.relay_readings(&image.detector);
        let out = magnitude(image.output, signal.iter().copied())?;
        let object = magnitude(
            image.light.source.grid(),
            image.light.source.states().iter().map(|s| s[0]),
        )?;
        let (m, ratio) = self.scales();
        colors.add(self.channel, &object, &out, &signal, m, ratio);
        if self.s.input.independent() || self.s.jones_relay() {
            colors
                .stokes
                .add(self.channel, &image.detector, image.output, ratio);
        }
        if self.reference() {
            r.jones_relay = self.s.jones_relay();
            r.magnification = m;
            r.central_nm = self.nm;
            r.detected = signal;
            r.scalar(Plane::Object, object);
            r.scalar(
                Plane::Spectrum,
                magnitude(mask.grid(), image.light.powers(&mask))?,
            );
            let after = if let Some(v) = image.masked {
                magnitude(mask.grid(), v.into_iter())?
            } else {
                let g = mask.grid();
                magnitude(
                    g,
                    mask.samples().iter().enumerate().map(|(i, &z)| {
                        image
                            .light
                            .pupil
                            .transmit(image.light.before(i), z, g.nm(), g.xy(i))[0]
                    }),
                )?
            };
            r.scalar(Plane::Filtered, after);
            r.scalar(Plane::Mask, mask);
            r.scalar(Plane::Output, out);
            r.ensemble = Some(Arc::new(image.detector));
            r.emitter = Some(image.light);
            r.store_response(image.response)?;
        }
        Ok(())
    }
}

/// Collect all wavelength samples on a single physical photodetector.
/// The exported light is upstream of the virtual viewing analyzer.
#[derive(Default)]
pub(super) struct Detector {
    reference: Option<Grid>,
    pixels: Vec<Pixel>,
}

impl Detector {
    pub fn add(&mut self, channel: Option<usize>, states: &[Stokes], g: Grid, ratio: f64) {
        if channel.is_none_or(|k| k == 1) {
            self.reference = Some(g);
        }
        self.pixels.resize(g.size(), Pixel::default());
        for (i, p) in self.pixels.iter_mut().enumerate() {
            let v = if (ratio - 1.).abs() < 1e-12 {
                states[i]
            } else {
                std::array::from_fn(|c| g.interpolate(i, ratio, |k| states[k][c]))
            };
            for (dst, value) in [&mut p.i, &mut p.q, &mut p.u, &mut p.v].into_iter().zip(v) {
                if let Some(k) = channel {
                    dst[k] = value as f32;
                } else {
                    dst.fill(value as f32);
                }
            }
        }
    }

    pub fn finish(
        &mut self,
        ctx: &egui::Context,
        s: &Settings,
        assets: &Assets,
        nm: f64,
    ) -> Option<ResultImage> {
        let grid = self.reference?;
        let mut map = LightMap::new(
            [grid.side() as u32; 2],
            std::mem::take(&mut self.pixels),
            Origin::Generated,
        );
        map.pitch_mm = Some(grid.pitch_mm());
        map.simulation = Some(simulation(s, assets, nm));
        Some(ResultImage::from_map(ctx, map, None))
    }
}

pub(super) fn simulation(s: &Settings, assets: &Assets, nm: f64) -> Simulation {
    let source = if s.mode != Mode::Relay && !s.object_beam {
        Some(Origin::Generated)
    } else if s.input.map() {
        assets.map.as_ref().map(|v| v.1.origin)
    } else if s.input.photo() {
        None
    } else {
        Some(Origin::Generated)
    };
    Simulation {
        source,
        rgb: s.rgb,
        wavelengths_nm: if s.rgb { s.wavelengths } else { [nm; 3] },
    }
}
