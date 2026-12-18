//! Vector observations keep the complex wave and the measured ensemble apart.
//! No single Jones phase is assigned to a partially coherent detector.
use super::{
    display::{View, mono},
    process::{Data, Plane, ResultSet, cancelled},
    *,
};
use clip_optics::{experiment::Observation, field::jones::stokes};
use egui::{Color32, ecolor::Hsva};
use image::Rgba;

impl Settings {
    fn illumination(
        &self,
        a: &Assets,
        nm: f64,
        band: Option<usize>,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<Jones, String> {
        let e = &self.experiment;
        let g = self.grid(nm)?;
        if !self.object_beam && self.mode == Mode::Train {
            let field = Field::generate(g, |x, y| {
                let half = self.width_mm * 0.5;
                if (-half..half).contains(&x) && (-half..half).contains(&y) {
                    C::from(1.)
                } else {
                    C::default()
                }
            });
            return Ok(Jones::polarized(field, e.axis_deg, e.ellipticity_deg));
        }
        if !self.object_beam {
            return Ok(e.illumination(g, self.width_mm));
        }
        if self.input.independent() || self.coherent < 1. {
            return Err("Select a coherent input interpretation for a Jones experiment, or turn off Use input as illumination.".into());
        }
        if self.input == Input::Complex {
            return Ok(a.imported(g)?.clone());
        }
        let field = source::object(self, a, nm, band, cancel)?;
        Ok(Jones::polarized(field, e.axis_deg, e.ellipticity_deg))
    }
}

fn frequency(plane: &Jones) -> Result<Jones, String> {
    let g = plane.grid();
    let fg = Grid::new(g.side(), 1. / g.span_mm(), g.nm())?;
    let [s, p] = plane.components();
    let fft = |v: &Field| -> Result<Field, String> {
        let mut f = Field::from_samples(fg, v.samples().to_vec())?;
        f.fft(false);
        Ok(f)
    };
    Jones::new(fft(s)?, fft(p)?)
}

impl ResultSet {
    pub fn jones(&mut self, plane: Plane, field: Jones) {
        self.planes.push((plane, Arc::new(Data::Jones(field))));
    }

    pub fn observed(&self, plane: Plane, i: usize) -> [f64; 4] {
        if let Some(light) = &self.emitter {
            if i >= light.source.grid().size() {
                return [0.; 4];
            }
            match plane {
                Plane::Object => return light.source.states()[i],
                Plane::Spectrum => return light.before(i),
                Plane::Filtered => {
                    let mask = self.plane(Plane::Mask).unwrap().field();
                    return light.pupil.transmit(
                        light.before(i),
                        mask.samples()[i],
                        mask.grid().nm(),
                        mask.grid().xy(i),
                    );
                }
                _ => {}
            }
        }
        if plane == Plane::Output
            && let Some(sample) = self.ensemble.as_ref().and_then(|v| v.get(i))
        {
            return *sample;
        }
        self.plane(plane)
            .filter(|v| i < v.field().grid().size())
            .map_or([0.; 4], |v| v.stokes(i))
    }

    pub fn axis_drawing(&self) -> bool {
        self.patterned.is_some_and(|v| {
            v.pattern.orientation == clip_optics::relay::polarized::Orientation::Drawing
        })
    }

    pub fn title(&self, view: View) -> &'static str {
        let arms = self.arriving_arms || self.experiment.is_some_and(Demo::arms);
        match (self.experiment, view) {
            (_, View::Spectrum) if !self.coherent => "Fourier · RMS amplitude",
            (_, View::Psf) if self.emitter.is_some() || self.jones_relay => {
                "Unpolarized PSF · log I"
            }
            (_, View::MaskPhase) if self.axis_drawing() => "Axis offset × 2",
            (_, View::Mask) if self.emitter.is_some() || self.jones_relay => {
                "First axis · amplitude"
            }
            (_, View::Intermediate) if arms => "Arm A",
            (_, View::IntermediatePhase) if arms => "Arm A · phase",
            (_, View::Second) if arms => "Arm B",
            (_, View::SecondPhase) if arms => "Arm B · phase",
            (None, View::Intermediate) => "After part",
            (None, View::IntermediatePhase) => "After · phase",
            (None, View::Second) => "Before part",
            (None, View::SecondPhase) => "Before · phase",
            (Some(Demo::Hologram), View::Second) => "Recorded plate · t²",
            (Some(Demo::Hologram), View::Intermediate) => "Recording field",
            (Some(Demo::Etalon), View::Intermediate) => "First pass",
            (Some(Demo::Etalon), View::IntermediatePhase) => "First pass · phase",
            (Some(Demo::Etalon), View::Second) => "Prompt reflection",
            (Some(Demo::Etalon), View::SecondPhase) => "Reflection · phase",
            (Some(kind), View::Intermediate) if kind.aperture() => "After screen",
            (_, View::Output) if self.vector => "Detector",
            _ => view.name(),
        }
    }

    fn store_vector(&mut self, input: Jones, obs: Observation) -> Result<(), String> {
        self.vector = true;
        self.central_nm = input.grid().nm();
        self.ensemble = obs.ensemble.map(Arc::new);
        self.jones(Plane::Object, input);
        self.jones(Plane::Spatial, frequency(&obs.intermediate)?);
        self.jones(Plane::Intermediate, obs.intermediate);
        if let Some(v) = obs.second {
            self.jones(Plane::Second, v);
        }
        self.jones(Plane::Output, obs.detector);
        Ok(())
    }
}

pub(super) fn polarization([i, q, u, v]: [f64; 4], circular: bool, scale: f64) -> Rgba<u8> {
    if i <= 1e-18 {
        return Rgba([0, 0, 0, 255]);
    }
    let brightness = (i / scale).clamp(0., 1.).sqrt() as f32;
    let (hue, saturation) = if circular {
        (if v < 0. { 0.58 } else { 0.04 }, v.abs() / i)
    } else {
        (
            (u.atan2(q) / std::f64::consts::TAU).rem_euclid(1.),
            q.hypot(u) / i,
        )
    };
    Rgba(
        Color32::from(Hsva::new(
            hue as f32,
            saturation.min(1.) as f32,
            brightness,
            1.,
        ))
        .to_array(),
    )
}

pub(super) fn pixels(r: &ResultSet, data: &Data, view: View, s: &Settings) -> RgbaImage {
    let field = data.component(r.p_component);
    if view.phase() {
        return mono(field, view, s.log_span);
    }
    let side = field.grid().side() as u32;
    let plane = view.plane();
    let sample = |i| {
        if plane == Plane::Output {
            r.observed(plane, i)
        } else {
            data.stokes(i)
        }
    };
    let scale = (0..field.grid().size())
        .map(|i| sample(i)[0])
        .fold(1e-20, f64::max);
    let log = 10f64.powf(s.log_span);
    RgbaImage::from_fn(side, side, |x, y| {
        let stokes = sample((y * side + x) as usize);
        if matches!(view, View::Polarization | View::Circular) {
            return polarization(stokes, view == View::Circular, scale);
        }
        let v = (stokes[0] / scale).clamp(0., 1.);
        let v = if matches!(
            view,
            View::DetectorLog | View::Spatial | View::Log | View::Filtered
        ) {
            (v * log).ln_1p() / log.ln_1p()
        } else if view == View::Intensity {
            v
        } else {
            v.sqrt()
        };
        let c = (v * 255.).round() as u8;
        Rgba([c, c, c, 255])
    })
}

impl process::Band<'_> {
    pub fn vector(
        &self,
        r: &mut ResultSet,
        colors: &mut display::ColorPlanes,
    ) -> Result<(), String> {
        let s = self.s;
        let mut input = s.illumination(self.assets, self.nm, self.channel, self.cancel)?;
        let obs = if s.mode == Mode::Train {
            r.cache
                .train
                .run(s, &self.assets.scene, &mut input, self.cancel)?
        } else {
            s.experiment.run(&input, self.cancel)?
        };
        cancelled(self.cancel)?;
        r.warnings.extend(obs.warnings.iter().cloned());
        let coherent;
        let states = if let Some(v) = &obs.ensemble {
            v
        } else {
            coherent = obs.detector.samples().map(stokes).collect::<Vec<_>>();
            &coherent
        };
        let detected = states.iter().map(|v| v[0]).collect::<Vec<_>>();
        let g = obs.detector.grid();
        let ratio = if g.pitch_mm() == input.grid().pitch_mm() {
            1.
        } else {
            self.reference_nm / self.nm
        };
        colors.detector(self.channel, &detected, g, ratio);
        colors.stokes.add(self.channel, states, g, ratio);
        if self.reference() {
            if s.mode == Mode::Train && s.train.folded.enabled {
                let incident = input.power();
                if incident > 0. {
                    r.port_fraction =
                        Some(detected.iter().sum::<f64>() * g.pitch_mm().powi(2) / incident);
                }
            }
            r.detected = detected;
            r.store_vector(input, obs)?;
        }
        Ok(())
    }
}
