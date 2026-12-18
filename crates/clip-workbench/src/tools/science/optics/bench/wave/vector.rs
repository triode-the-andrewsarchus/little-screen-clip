//! Vector observations keep the complex wave and the measured ensemble apart.
//! No single Jones phase is assigned to a partially coherent detector.
use super::{
    display::{Tile, View, mono, rgb},
    process::{Data, Plane, ResultSet, cancelled},
    *,
};
use clip_optics::{experiment::Observation, field::jones::stokes};
use egui::{Color32, ecolor::Hsva};
use image::Rgba;
use std::{sync::atomic::AtomicBool, time::Instant};

impl Settings {
    fn illumination(&self, a: &Assets, nm: f64, band: Option<usize>) -> Result<Jones, String> {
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
        if self.input == Input::Emitter || self.coherent < 1. {
            return Err("Select a coherent input interpretation for a Jones experiment, or turn off Use input as illumination.".into());
        }
        if self.input == Input::Complex {
            let field = a.complex.as_ref().ok_or("Open a complex field first.")?;
            if field.grid() != g {
                return Err("Restore the imported field sampling to continue.".into());
            }
            return Ok((**field).clone());
        }
        let field = source::object(self, a, nm, band)?;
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
    fn jones(&mut self, plane: Plane, field: Jones) {
        self.planes.push((plane, Arc::new(Data::Jones(field))));
    }

    pub fn observed(&self, plane: Plane, i: usize) -> [f64; 4] {
        if plane == Plane::Output
            && let Some(sample) = self.ensemble.as_ref().and_then(|v| v.get(i))
        {
            return *sample;
        }
        self.plane(plane)
            .filter(|v| i < v.field().grid().size())
            .map_or([0.; 4], |v| v.stokes(i))
    }

    pub fn title(&self, view: View) -> &'static str {
        match (self.experiment, view) {
            (None, View::Intermediate) => "After part",
            (None, View::IntermediatePhase) => "After · phase",
            (None, View::Second) => "Before part",
            (None, View::SecondPhase) => "Before · phase",
            (Some(kind), View::Intermediate) if kind.arms() => "Arm A",
            (Some(kind), View::IntermediatePhase) if kind.arms() => "Arm A · phase",
            (Some(kind), View::Second) if kind.arms() => "Arm B",
            (Some(kind), View::SecondPhase) if kind.arms() => "Arm B · phase",
            (Some(Demo::Hologram), View::Second) => "Recorded plate · t²",
            (Some(Demo::Hologram), View::Intermediate) => "Recording field",
            (Some(Demo::Etalon), View::Intermediate) => "First pass",
            (Some(kind), View::Intermediate) if kind.aperture() => "After screen",
            (_, View::Output) if self.vector => "Detector",
            _ => view.name(),
        }
    }

    fn store_vector(&mut self, input: Jones, obs: Observation) -> Result<(), String> {
        self.vector = true;
        self.central_nm = input.grid().nm();
        self.ensemble = obs.ensemble;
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

fn polarization([i, q, u, v]: [f64; 4], circular: bool, scale: f64) -> Rgba<u8> {
    if i <= 1e-18 {
        return Rgba([12, 14, 18, 255]);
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

fn pixels(r: &ResultSet, data: &Data, view: View, s: &Settings) -> RgbaImage {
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
        let v = if matches!(view, View::DetectorLog | View::Spatial) {
            (v * log).ln_1p() / log.ln_1p()
        } else {
            v.sqrt()
        };
        let c = (v * 255.).round() as u8;
        Rgba([c, c, c, 255])
    })
}

fn build_tiles(
    ctx: &egui::Context,
    r: &ResultSet,
    s: &Settings,
    rgb_data: &[[f32; 3]],
    cancel: &AtomicBool,
) -> Result<Vec<Tile>, String> {
    use View::*;
    let mut tiles = Vec::new();
    for view in [
        Input,
        Intermediate,
        Output,
        IntermediatePhase,
        Spatial,
        DetectorLog,
        InputPhase,
        Second,
        SecondPhase,
        SpatialPhase,
        OutputPhase,
        Polarization,
        Circular,
    ] {
        cancelled(cancel)?;
        if view == OutputPhase && r.ensemble.is_some() {
            continue;
        }
        let Some(data) = r.plane(view.plane()) else {
            continue;
        };
        let g = data.field().grid();
        let image = if view == Output {
            rgb(rgb_data, g, s.normalize, s.exposure)
        } else {
            pixels(r, data, view, s)
        };
        tiles.push(Tile::new(ctx, view, g, image));
    }
    Ok(tiles)
}

pub(super) fn render(
    ctx: &egui::Context,
    s: &Settings,
    assets: &Assets,
    nm: f64,
    cache: process::Cache,
    cancel: &AtomicBool,
) -> Result<ResultSet, String> {
    let start = Instant::now();
    let mut r = ResultSet {
        experiment: (s.mode == Mode::Experiment).then_some(s.experiment.kind),
        cache,
        p_component: s.p_component,
        ..Default::default()
    };
    let reference_nm = if s.rgb { 550. } else { nm };
    let bands = if s.rgb {
        vec![(650., Some(0)), (450., Some(2)), (550., Some(1))]
    } else {
        vec![(nm, None)]
    };
    let mut colors = vec![[0f32; 3]; s.grid(reference_nm)?.size()];
    for (nm, band) in bands {
        cancelled(cancel)?;
        let mut input = s.illumination(assets, nm, band)?;
        let obs = if s.mode == Mode::Train {
            r.cache.1.run(s, &assets.scene, &mut input, cancel)?
        } else {
            s.experiment.run(&input, cancel)?
        };
        cancelled(cancel)?;
        r.warnings.extend(obs.warnings.iter().cloned());
        let detected = if let Some(v) = &obs.ensemble {
            v.iter().map(|v| v[0]).collect::<Vec<_>>()
        } else {
            obs.detector.samples().map(|v| stokes(v)[0]).collect()
        };
        let g = obs.detector.grid();
        let ratio = if g.pitch_mm() == input.grid().pitch_mm() {
            1.
        } else {
            reference_nm / nm
        };
        for (i, rgb) in colors.iter_mut().enumerate() {
            let value = display::resample(&detected, g, i, ratio) as f32;
            if let Some(c) = band {
                rgb[c] = value;
            } else {
                *rgb = [value; 3];
            }
        }
        if nm == reference_nm {
            r.detected = detected;
            r.store_vector(input, obs)?;
        }
    }
    r.warnings.sort();
    r.warnings.dedup();
    r.tiles = build_tiles(ctx, &r, s, &colors, cancel)?;
    r.millis = start.elapsed().as_millis();
    Ok(r)
}
