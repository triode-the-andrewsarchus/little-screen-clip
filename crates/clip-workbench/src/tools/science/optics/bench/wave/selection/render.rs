use super::*;
use clip_optics::relay::contribution::Ensemble;
use egui::ecolor::gamma_u8_from_linear_f32;
use image::Rgba;

type Measurements = (Arc<[Contribution]>, Vec<String>);

impl ResultSet {
    fn plane_data(&self, plane: Plane) -> Result<&Data, String> {
        self.plane(plane)
            .map(Arc::as_ref)
            .ok_or_else(|| format!("Missing {plane:?} for the frequency probe."))
    }

    fn project_window(
        &self,
        probe: &mut Selection<'_>,
        analyzer: Option<clip_optics::relay::polarized::Axis>,
    ) -> Result<Vec<Contribution>, String> {
        match (
            self.plane_data(Plane::Filtered)?,
            self.plane_data(Plane::Output)?,
        ) {
            (Data::Scalar(f), Data::Scalar(t)) => probe.coherent(f, t),
            (Data::Jones(f), Data::Jones(t)) => probe.jones(f, t, analyzer),
            _ => Err("The pupil and detector must use the same field model.".into()),
        }
    }

    fn measure_average(
        &self,
        probe: &mut Selection<'_>,
        s: &Settings,
        mask: &Field,
        cancel: &AtomicBool,
    ) -> Result<Vec<Contribution>, String> {
        let beam = self
            .cache
            .reference_beam()
            .ok_or("No incident modes are available.")?;
        if s.phase_sampling() {
            let source = self.emitter.as_ref().ok_or("No sampled emitter.")?;
            return probe.measure(&self.detected, |gate| {
                let image = s
                    .ensemble(mask, Some(gate), cancel)
                    .mixed(&source.source, beam.modes(s))?;
                Ok(s.relay_readings(&image.detector))
            });
        }
        let (source, pupil) = if self.jones_relay {
            (Ensemble::Angular(beam.modes(s)), s.polarized.pupil)
        } else if let Some(emitter) = &self.emitter {
            (Ensemble::Points(&emitter.source), emitter.pupil)
        } else {
            return probe.mixed(&beam.front, mask, s.coherence(), &self.detected);
        };
        let analyzer = s.polarized.analyze.then_some(s.polarized.detector);
        probe.polarized(source, mask, pupil, analyzer, &self.detected)
    }

    pub(super) fn measure_window(
        &self,
        s: &Settings,
        window: Window,
        cancel: &AtomicBool,
    ) -> Result<Measurements, String> {
        let mask = self.plane_data(Plane::Mask)?.field();
        let gate = window.mask(false).fixed(mask.grid(), None, cancel)?;
        let mut probe = Selection::new(&s.relay, &gate, cancel)?;
        let analyzer = s.polarized.analyze.then_some(s.polarized.detector);
        let samples = if self.coherent {
            self.project_window(&mut probe, analyzer)?
        } else {
            self.measure_average(&mut probe, s, mask, cancel)?
        };
        Ok((samples.into(), probe.warnings))
    }
}

impl Request {
    pub(super) fn render(
        self,
        ctx: &egui::Context,
        frame: &ResultSet,
        s: &Settings,
        cached: Option<Measurements>,
        cancel: &AtomicBool,
    ) -> Result<Reading, String> {
        let (samples, warnings) = match cached {
            Some(data) => data,
            None => frame.measure_window(s, self.window, cancel)?,
        };
        let grid = frame.plane_data(Plane::Output)?.field().grid();
        let mut tiles = Vec::new();
        // One fixed display gain across images and the whole phase sweep.
        // Normalizing each image independently would hide the energy balance.
        let max = samples
            .iter()
            .map(|p| p.selected + p.remainder + 2. * p.mutual.norm())
            .fold(1e-30, f64::max);
        let scale = self.mix.exposure.exp2() as f64 / max;
        let weight = self.mix.weight();
        let n = grid.side();
        for view in [
            View::Selected,
            View::Remainder,
            View::Interference,
            View::Recombined,
        ] {
            process::cancelled(cancel)?;
            let mut image = RgbaImage::new(n as u32, n as u32);
            for (row, source) in image.rows_mut().zip(samples.chunks_exact(n)) {
                process::cancelled(cancel)?;
                for (pixel, &p) in row.zip(source) {
                    *pixel = display_sample(p, view, weight, scale);
                }
            }
            tiles.push(Tile::new(ctx, view, grid, image));
        }
        Ok(Reading {
            request: self,
            samples,
            warnings,
            tiles,
        })
    }
}

fn display_sample(p: Contribution, view: View, weight: C, scale: f64) -> Rgba<u8> {
    let v = match view {
        View::Selected => p.selected,
        View::Remainder => p.remainder,
        View::Interference => p.interference(weight),
        _ => p.intensity(weight),
    };
    let signal = v * scale;
    let signed = view == View::Interference;
    let x = gamma_u8_from_linear_f32(signal.abs().min(1.) as f32);
    let [r, g, b] = if !signed {
        [x; 3]
    } else if signal < 0. {
        [x, x / 2, x / 8]
    } else {
        [x / 8, x, x]
    };
    Rgba([r, g, b, 255])
}
