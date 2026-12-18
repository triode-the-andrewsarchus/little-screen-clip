//! Off-axis transmission hologram. Record irradiance on a linear amplitude
//! plate, then illuminate it with the conjugate reference for a real image.
use super::*;

impl Experiment {
    pub(super) fn hologram(
        &self,
        input: &Jones,
        cancel: &AtomicBool,
    ) -> Result<Observation, String> {
        if self.model == Propagation::FarField {
            return Err(
                "Hologram recording requires Fresnel or angular spectrum propagation.".into(),
            );
        }
        let mut object = input.clone();
        object.propagate(self.focal_mm, self.model)?;
        check(cancel)?;
        let g = object.grid();
        let peak = object
            .samples()
            .map(|v| jones::stokes(v)[0])
            .fold(0., f64::max)
            .sqrt();
        if peak <= 1e-15 {
            return Err("The object wave is dark.".into());
        }
        let mut warnings = Vec::new();
        let (s, c) = self.angle_deg.to_radians().sin_cos();
        let vector = jones::vector(self.axis_deg, self.ellipticity_deg);
        let slope = (self.tilt_mrad * 0.001).sin() / g.wavelength_mm();
        if slope.abs() * g.pitch_mm() > 0.25 {
            warnings.push("The hologram carrier leaves little bandwidth for the object and its twin. Decrease pitch or carrier tilt.".into());
        }
        if let Some(warning) = g.sampling_warning(self.focal_mm, self.model) {
            warnings.push(warning);
        }
        let reference = |x: f64, y: f64| phasor((x * c + y * s) * slope);
        let record = {
            let mut samples = object.samples();
            Field::generate(g, |x, y| {
                let v = samples.next().unwrap_or_default();
                let a = reference(x, y) * peak;
                let pair = [v[0] + vector[0] * a, v[1] + vector[1] * a];
                C::from(jones::stokes(pair)[0] / (4. * peak * peak))
            })
        };
        let plate = Jones::polarized(record, 0., 0.);
        let mut detector = plate.clone();
        detector.map(|x, y, v| {
            let amplitude = v[0] * reference(x, y).conj();
            vector.map(|z| z.conj() * amplitude)
        });
        check(cancel)?;
        detector.propagate(self.distance_mm, self.model)?;
        Ok(Observation {
            intermediate: object,
            second: Some(plate),
            detector,
            ensemble: None,
            warnings,
        })
    }
}
