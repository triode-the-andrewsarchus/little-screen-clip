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
        polarized::{Axis, Emitter, PolarMask, Stokes},
    },
};

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Setup {
    pub jones: bool,
    pub launch: Axis,
    pub pupil: PolarMask,
    pub analyze: bool,
    pub detector: Axis,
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
        self.pupil.valid() && self.detector.valid() && self.launch.valid()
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
        let (fg, power) = light.spectrum(s.relay.lenses[0].focal(nm))?;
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
            partner: None,
            transparency: None,
        })
    }
}

/// Retain the four uniform mean Stokes components and reconstruct a
/// requested pupil sample without allocating a full extra Stokes plane.
#[derive(Clone)]
pub(super) struct Incoherent {
    pub source: Arc<Emitter>,
    pub fourier: Stokes,
    pub pupil: PolarMask,
}

impl Band<'_> {
    pub fn incoherent(
        &self,
        r: &mut ResultSet,
        colors: &mut display::ColorPlanes,
        front: &Front,
        light: &Arc<Emitter>,
        mask: Field,
    ) -> Result<(), String> {
        let relay = self.s.relay;
        let setup = self.s.polarized;
        r.warnings.extend(setup.pupil.pattern.warning(mask.grid()));
        let image = relay.image(light, &mask, setup.pupil, self.cancel)?;
        let g = image.response.psf.grid();
        let m = relay.magnification(self.nm);
        let ratio = relay.magnification(self.reference_nm) / m;
        let signal = setup.readings(&image.detector);
        let out = magnitude(g, signal.iter().copied())?;
        colors.add(self.channel, &front.object, &out, &signal, m, ratio);
        colors.stokes.add(self.channel, &image.detector, g, ratio);
        if self.reference() {
            r.magnification = m;
            r.central_nm = self.nm;
            let (_, fourier) = light.spectrum(relay.lenses[0].focal(self.nm))?;
            r.emitter = Some(Incoherent {
                source: light.clone(),
                fourier,
                pupil: setup.pupil,
            });
            r.ensemble = Some(Arc::new(image.detector));
            r.detected = signal;
            r.scalar(Plane::Object, front.object.clone());
            r.scalar(Plane::Spectrum, front.spectrum.clone());
            r.scalar(
                Plane::Filtered,
                magnitude(mask.grid(), image.masked.into_iter())?,
            );
            r.scalar(Plane::Mask, mask);
            r.scalar(Plane::Output, out);
            r.store_response(Some(image.response))?;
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
