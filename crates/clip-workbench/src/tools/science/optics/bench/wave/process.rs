//! Background 4f calculation. Cache the object-to-mask propagation separately
//! for each spectral sample. A new drawing only evaluates the return arm.
use super::*;
use clip_optics::relay::polarized::Emitter;
use clip_optics::{
    field::jones::stokes,
    relay::{Front, Lens, Peak},
};
use display::{Tile, View};
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

#[derive(Clone, PartialEq)]
struct FirstKey {
    input: Input,
    grid: Grid,
    band: Option<usize>,
    samples: usize,
    photo: Option<TextureId>,
    complex: Option<FieldId>,
    amplitude: String,
    phase: String,
    object_mask: Mask,
    analyzer: f64,
    dual: bool,
    illumination: clip_optics::illumination::Source,
    model: Model,
    lens: Lens,
}

pub(super) struct Incident {
    pub front: Front,
    /// P component only when importing an arbitrary complex Jones pair.
    /// Uniform incident polarization reuses the one scalar first lens.
    pub partner: Option<Front>,
    pub light: Option<Arc<Emitter>>,
    pub transparency: Option<Arc<Data>>,
}

#[derive(Clone, Default)]
pub(super) struct Cache {
    bands: Vec<(FirstKey, Arc<Incident>)>,
    pub train: train::PrefixCache,
    pub texture: Option<Texture>,
}

#[derive(Clone)]
pub(super) struct Texture {
    source: std::sync::Weak<Incident>,
    use_partner: bool,
    pub region: Region,
    pub peaks: Vec<Peak>,
}

impl Cache {
    pub(super) fn reference_front(&self) -> Option<&Front> {
        self.bands
            .iter()
            .find(|(k, _)| k.band.is_none_or(|i| i == 1))
            .map(|(_, beam)| &beam.front)
    }

    // Keep the windowed transform independent of the second lens and all
    // mask edits. The weak identity cannot keep a discarded field alive.
    fn analyze(&mut self, beam: &Arc<Incident>, s: &Settings) {
        let Some(region) = s.patch.filter(|_| s.coherence() > 0.) else {
            self.texture = None;
            return;
        };
        let source = Arc::downgrade(beam);
        let use_partner = s.p_component && beam.partner.is_some();
        if self.texture.as_ref().is_some_and(|scan| {
            scan.region == region && scan.use_partner == use_partner && scan.source.ptr_eq(&source)
        }) {
            return;
        }
        // prepare_lit folds a single illumination ramp into the object,
        // while multi-mode fronts retain the unilluminated object.
        let light = s.illumination;
        let mut object = std::borrow::Cow::Borrowed(&beam.reference(s).object);
        if !light.extended() && light.center != [0.; 2] {
            clip_optics::illumination::Mode {
                direction: light.center.map(|v| -v * 1e-3),
                weight: 1.,
            }
            .illuminate(object.to_mut());
        }
        self.texture = Some(Texture {
            source,
            use_partner,
            region,
            peaks: region.peaks(&object),
        });
    }

    fn prepare(&mut self, line: &Band<'_>) -> Result<Arc<Incident>, String> {
        let key = line.first_key()?;
        if let Some((_, front)) = self.bands.iter().find(|(k, _)| *k == key) {
            return Ok(front.clone());
        }
        let front = Arc::new(line.launch(&key)?);
        let band = line.channel;
        self.bands
            .retain(|(k, _)| k.band != band && k.band.is_some() == band.is_some());
        self.bands.push((key, front.clone()));
        Ok(front)
    }
}

impl Settings {
    pub(super) fn transparency(
        &self,
        g: Grid,
        cancel: &AtomicBool,
    ) -> Result<Option<Field>, String> {
        if self.object_mask.is_clear() {
            return Ok(None);
        }
        self.object_mask.fixed(g, None, cancel).map(Some)
    }
}

impl Band<'_> {
    fn first_key(&self) -> Result<FirstKey, String> {
        let (s, assets) = (self.s, self.assets);
        Ok(FirstKey {
            input: s.input,
            grid: s.grid(self.nm)?,
            band: self.channel,
            samples: s.samples,
            photo: assets.source_id(s),
            complex: assets.complex.as_ref().map(|a| FieldId(Arc::downgrade(a))),
            amplitude: s.amplitude.clone(),
            phase: s.phase.clone(),
            object_mask: s.object_mask.clone(),
            analyzer: s.analyzer,
            dual: s.jones_relay() && s.input == Input::Complex,
            illumination: if s.coherence() == 0. {
                Default::default()
            } else {
                s.illumination
            },
            model: s.relay.model,
            lens: s.relay.lenses[0],
        })
    }

    fn launch(&self, key: &FirstKey) -> Result<Incident, String> {
        let s = self.s;
        let plate = s.transparency(key.grid, self.cancel)?;
        let mut beam = if s.input.independent() {
            self.emitter(plate.as_ref())?
        } else {
            self.illuminated(key, plate.as_ref())?
        };
        if self.reference() {
            beam.transparency = plate.map(|f| Arc::new(Data::Scalar(f)));
        }
        Ok(beam)
    }

    fn illuminated(&self, key: &FirstKey, plate: Option<&Field>) -> Result<Incident, String> {
        let (s, assets, cancel) = (self.s, self.assets, self.cancel);
        let prepare = |mut obj: Field| {
            if let Some(screen) = plate {
                for (value, &t) in obj.samples_mut().iter_mut().zip(screen.samples()) {
                    *value *= t;
                }
            }
            s.relay.prepare_lit(
                obj,
                key.illumination,
                s.width_mm,
                (if s.rgb { 32 } else { 96 }) * 1024 * 1024,
                cancel,
            )
        };
        let (front, partner) = if key.dual {
            let [a, b] = assets.imported(key.grid)?.components();
            (prepare(a.clone())?, Some(prepare(b.clone())?))
        } else {
            (
                prepare(source::object(s, assets, self.nm, self.channel, cancel)?)?,
                None,
            )
        };
        Ok(Incident {
            front,
            partner,
            light: None,
            transparency: None,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Plane {
    Object,
    Transparency,
    Spectrum,
    Mask,
    Filtered,
    Output,
    Psf,
    Otf,
    Intermediate,
    Second,
    Spatial,
}

pub(super) enum Data {
    Scalar(Field),
    Jones(Jones),
}

impl Data {
    pub fn field(&self) -> &Field {
        match self {
            Self::Scalar(f) => f,
            Self::Jones(v) => v.components()[0],
        }
    }
    pub fn component(&self, p: bool) -> &Field {
        match self {
            Self::Jones(v) if p => v.components()[1],
            _ => self.field(),
        }
    }
    pub fn stokes(&self, index: usize) -> [f64; 4] {
        let z = self.field().samples()[index];
        let p = match self {
            Self::Scalar(_) => C::default(),
            Self::Jones(v) => v.components()[1].samples()[index],
        };
        stokes([z, p])
    }
    pub fn encode(&self, plane: Plane) -> Result<Vec<u8>, String> {
        let p = match self {
            Self::Scalar(_) => None,
            Self::Jones(v) => Some(v.components()[1]),
        };
        archive::encode_field(self.field(), p, &format!("{plane:?}"))
    }
}

#[derive(Default, Clone)]
pub(super) struct ResultSet {
    pub planes: Vec<(Plane, Arc<Data>)>,
    pub tiles: Vec<Tile>,
    pub warnings: Vec<String>,
    pub detected: Vec<f64>,
    pub difference: Vec<f32>,
    pub reference: Arc<Vec<[f32; 3]>>,
    pub reanalyzed: bool,
    pub coherent: bool,
    pub strehl: Option<f64>,
    pub millis: u128,
    pub cache: Cache,
    pub magnification: f64,
    pub central_nm: f64,
    pub ensemble: Option<Arc<Vec<[f64; 4]>>>,
    pub emitter: Option<emitter::Incoherent>,
    pub output_light: Option<ResultImage>,
    pub experiment: Option<Demo>,
    pub arriving_arms: bool,
    pub port_fraction: Option<f64>,
    pub patterned: Option<clip_optics::relay::polarized::PolarMask>,
    pub vector: bool,
    pub jones_relay: bool,
    pub p_component: bool,
}

impl ResultSet {
    pub fn plane(&self, which: Plane) -> Option<&Arc<Data>> {
        self.planes
            .iter()
            .find(|(k, _)| *k == which)
            .map(|(_, v)| v)
    }

    pub fn tile(&self, which: View) -> Option<&Tile> {
        self.tiles.iter().find(|t| t.view == which)
    }

    pub fn scalar(&mut self, which: Plane, f: Field) {
        self.planes.push((which, Arc::new(Data::Scalar(f))));
    }

    fn store(&mut self, front: &Front, frame: clip_optics::relay::Frame) -> Result<(), String> {
        self.central_nm = front.object.grid().nm();
        let spectrum = frame.rms_spectrum.unwrap_or_else(|| front.spectrum.clone());
        let mut filtered = spectrum.clone();
        for (v, h) in filtered.samples_mut().iter_mut().zip(frame.mask.samples()) {
            *v *= h;
        }
        self.scalar(Plane::Object, front.object.clone());
        self.scalar(Plane::Spectrum, spectrum);
        self.scalar(Plane::Filtered, filtered);
        self.scalar(Plane::Mask, frame.mask);
        self.scalar(Plane::Output, frame.out);
        self.detected = frame.detected;
        self.store_response(frame.response)
    }

    pub fn store_response(
        &mut self,
        response: Option<clip_optics::pupil::Response>,
    ) -> Result<(), String> {
        if let Some(response) = response {
            self.strehl = Some(response.strehl);
            let g = response.psf.grid();
            let fg = Grid::new(g.side(), 1. / g.span_mm(), g.nm())?;
            self.scalar(Plane::Psf, response.psf);
            self.scalar(Plane::Otf, Field::from_samples(fg, response.otf)?);
        }
        Ok(())
    }
}

pub(super) fn cancelled(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Cancelled".into())
    } else {
        Ok(())
    }
}

pub(super) fn validate(s: &Settings) -> Result<(), String> {
    if !s.valid() {
        return Err("Check grid size, wave settings and mask drawing limits.".into());
    }
    if s.mode == Mode::Relay && (s.coherence() < 1. || s.illumination.extended()) {
        if s.jones_relay() {
            return Err("Jones relay needs a coherent point source at full share. Choose Point or return to scalar imaging.".into());
        }
        if s.mask.preset.adaptive() {
            return Err("Spectrum-dependent masks need a single coherent field. Choose a point source at 100% share or a fixed mask.".into());
        }
        if s.coherence() < 1. && s.relay.model != Model::Ideal {
            return Err("Independent pixels require the ideal relay. Use a 100% angular source share with a transparency for finite lenses.".into());
        }
    }
    if s.input == Input::Complex && s.rgb && (s.mode == Mode::Relay || s.object_beam) {
        return Err("A complex field carries one measured wavelength.".into());
    }
    Ok(())
}

/// One independently propagated spectral line. Complex diagnostics always
/// belong to a single line, even if two channels have the same wavelength.
pub(super) struct Band<'a> {
    pub s: &'a Settings,
    pub assets: &'a Assets,
    pub channel: Option<usize>,
    pub nm: f64,
    pub reference_nm: f64,
    pub cancel: &'a AtomicBool,
}
impl Band<'_> {
    pub fn reference(&self) -> bool {
        self.channel.is_none_or(|c| c == 1)
    }

    fn mask(&self, front: &Front) -> Result<Field, String> {
        let s = self.s;
        let reference = match (s.mask.preset, s.patch) {
            (Preset::Matched, Some(region)) => Some(
                s.relay
                    .prepare(region.window(&front.object, false), self.cancel)?
                    .spectrum,
            ),
            _ => None,
        };
        let image = plate::image_mask(s, self.assets, front.spectrum.grid(), self.cancel)?;
        s.mask.raster(
            &front.spectrum,
            reference.as_ref(),
            image.as_deref(),
            self.cancel,
        )
    }

    fn relay(
        &self,
        result: &mut ResultSet,
        colors: &mut display::ColorPlanes,
    ) -> Result<(), String> {
        let s = self.s;
        let beam = result.cache.prepare(self)?;
        let front = beam.reference(s);
        let mask = self.mask(front)?;
        if self.reference() {
            result.cache.analyze(&beam, s);
            if let Some(plate) = &beam.transparency {
                result.planes.push((Plane::Transparency, plate.clone()));
            }
        }
        if s.jones_relay() {
            return self.coherent_pair(result, colors, &beam, mask);
        }
        if let Some(light) = &beam.light {
            return self.incoherent(result, colors, front, light, mask);
        }
        let frame = s.relay.finish(front, mask, s.coherence(), self.cancel)?;
        let m = s.relay.magnification(self.nm);
        let ratio = if s.relay.model == Model::Ideal {
            s.relay.magnification(self.reference_nm) / m
        } else {
            1.
        };
        colors.add(
            self.channel,
            &front.object,
            &frame.out,
            &frame.detected,
            m,
            ratio,
        );
        result.warnings.extend(frame.warnings.iter().cloned());
        if self.reference() {
            result.magnification = m;
            result.store(front, frame)?;
        }
        Ok(())
    }
}

impl ResultSet {
    /// Accumulate independent detector readings, retaining the reference
    /// wavelength last for the inspectable intermediate planes.
    fn propagate(
        &mut self,
        s: &Settings,
        assets: &Assets,
        nm: f64,
        cancel: &AtomicBool,
    ) -> Result<display::ColorPlanes, String> {
        let mut colors = display::ColorPlanes::default();
        let channels: &[Option<usize>] = if s.rgb {
            &[Some(0), Some(2), Some(1)]
        } else {
            &[None]
        };
        for &channel in channels {
            cancelled(cancel)?;
            let band = Band {
                s,
                assets,
                channel,
                nm: channel.map_or(nm, |k| s.wavelengths[k]),
                reference_nm: s.reference_nm(nm),
                cancel,
            };
            if s.mode == Mode::Relay {
                band.relay(self, &mut colors)?;
            } else {
                band.vector(self, &mut colors)?;
            }
        }
        cancelled(cancel)?;
        Ok(colors)
    }
}

pub(super) fn render(
    ctx: &egui::Context,
    s: &Settings,
    assets: &Assets,
    nm: f64,
    cache: Cache,
    cancel: &AtomicBool,
) -> Result<ResultSet, String> {
    validate(s)?;
    let start = Instant::now();
    let mut result = ResultSet {
        cache,
        patterned: (s.mode == Mode::Relay
            && (s.jones_relay() || s.input.independent())
            && s.polarized.pupil.pattern.varies())
        .then_some(s.polarized.pupil),
        experiment: (s.mode == Mode::Experiment).then_some(s.experiment.kind),
        arriving_arms: s.mode == Mode::Train && s.train.folded.enabled && !s.train.folded.inspect,
        p_component: s.p_component,
        ..Default::default()
    };
    let mut colors = result.propagate(s, assets, nm, cancel)?;
    result.output_light = colors.stokes.finish(ctx, s, assets, nm);
    result.warnings.sort();
    result.warnings.dedup();
    result.coherent = if result.vector {
        result.ensemble.is_none()
    } else {
        s.coherence() == 1. && !s.illumination.extended()
    };
    if s.mode == Mode::Relay {
        result.reference = Arc::new(std::mem::take(&mut colors.reference));
        colors.compare(&result, s, cancel)?;
    }
    result.tiles = display::textures(ctx, &result, &colors, s, cancel)?;
    result.difference = colors.difference.into_iter().map(|d| d[1]).collect();
    result.millis = start.elapsed().as_millis();
    Ok(result)
}
