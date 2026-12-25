//! Frequency-domain pickup and control network. SI units inside the solver.
use super::*;
use num_complex::Complex32 as C;

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct Coil {
    pub active: bool,
    pub turns: u32,
    pub resistance: f32,
    pub inductance: f32,
    pub capacitance: f32,
    pub height: f32,
    pub pull: f32,
    pub boost: f32,
}

impl Default for Coil {
    fn default() -> Self {
        Self {
            active: false,
            turns: 8000,
            resistance: 6.,
            inductance: 2.4,
            capacitance: 100.,
            height: 2.5,
            pull: 1.,
            boost: 0.,
        }
    }
}

impl Coil {
    pub fn typical(kind: usize) -> Self {
        let (turns, resistance, inductance) = match kind {
            2 => (10000, 8.4, 6.),
            3 => (10000, 8., 4.5),
            4 => (10000, 10.5, 5.5),
            5 => (6200, 4.4, 1.9),
            6 => (8500, 8.1, 3.7),
            _ => return Self::default(),
        };
        Self {
            turns,
            resistance,
            inductance,
            ..Self::default()
        }
    }

    pub fn valid(&self) -> bool {
        (500..=30000).contains(&self.turns)
            && (0.1..=40.).contains(&self.resistance)
            && (0.01..=25.).contains(&self.inductance)
            && (5.0..=1000.).contains(&self.capacitance)
            && (0.5..=12.).contains(&self.height)
            && (0.0..=10.).contains(&self.pull)
            && (-12.0..=24.).contains(&self.boost)
    }

    // Approximate falloff with a finite pole radius. Pull is the local
    // force gradient (N/m) at a 2.5 mm gap, not a field strength in tesla.
    fn coupling(&self) -> f32 {
        (5. / (self.height + 2.5)).powi(2) * self.pull.sqrt()
    }

    // Norton current and admittance presented to the selector.
    fn output(&self, jw: C, sample: f32, bass: bool) -> (C, C) {
        let source = sample * self.coupling() * self.turns as f32 / 8000.;
        let series = (self.resistance * 1000. + jw * self.inductance).inv();
        let admittance = series + jw * (self.capacitance * 1e-12);
        let current = source * series;
        if self.active {
            // Effective preamp input loading broadens the coil resonance.
            // The AC coupling corner is lower on bass to pass the low B.
            // The buffered output still drives the harness through 1 kΩ.
            let input = admittance + 1. / 135_000. + jw * 270e-12;
            let corner = if bass { 12. } else { 80. };
            let coupling = jw / (jw + std::f32::consts::TAU * corner);
            let voltage = current / input * coupling * 10f32.powf(self.boost / 20.);
            (voltage * 0.001, C::new(0.001, 0.))
        } else {
            (current, admittance)
        }
    }
}

#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub(super) struct Harness {
    pub volume_k: f32,
    pub tone_k: f32,
    pub cap_nf: f32,
    pub cable_pf: f32,
    pub input_k: f32,
}
impl Default for Harness {
    fn default() -> Self {
        Self {
            volume_k: 500.,
            tone_k: 500.,
            cap_nf: 22.,
            cable_pf: 470.,
            input_k: 1000.,
        }
    }
}
impl Harness {
    pub fn valid(&self) -> bool {
        [self.volume_k, self.tone_k]
            .into_iter()
            .all(|r| (10.0..=2000.).contains(&r))
            && (1.0..=220.).contains(&self.cap_nf)
            && (0.0..=3000.).contains(&self.cable_pf)
            && (10.0..=10000.).contains(&self.input_k)
    }
}

impl Rig {
    pub(super) fn load_mode(&self, string: StringModel, n: usize, mode: &mut Mode) {
        let k = PI * n as f32 / string.mm;
        let installed = [&self.neck, &self.middle, &self.bridge];
        let active = self.switch.active(self.middle.kind != 0);
        let mut samples = [0.; 3];
        let mut gradient = 0.;
        for (i, p) in installed.iter().enumerate().filter(|(_, p)| p.kind != 0) {
            let d = p.at(string.site, self.spacing(string.site.layout));
            let (sample, weight) = p.response(k, string.mm, d);
            samples[i] = sample * p.gain;
            gradient += weight * p.coil.coupling().powi(2);
        }
        // First-order local magnetic softening of each pinned mode.
        // Unselected magnets still pull. Limit extreme slack-string estimates.
        let stiffness = string.tension * (PI * n as f32).powi(2) / (0.002 * string.mm);
        mode.hz *= (1. - (gradient / stiffness).min(0.04)).sqrt();
        if self.reverse {
            samples[0] *= -1.;
        }
        let jw = C::new(0., 2. * PI * mode.hz);
        let h = &self.harness;
        let wiper = (self.volume * h.volume_k * 1000.).max(0.001);
        let bottom = (1. / wiper + 0.001 / h.input_k + jw * (h.cable_pf * 1e-12)).inv();
        let volume = (1. - self.volume) * h.volume_k * 1000. + bottom;
        let tone = self.tone * h.tone_k * 1000. + (jw * (h.cap_nf * 1e-9)).inv();
        let mut y = volume.inv() + tone.inv();
        let mut current = C::default();
        for (i, p) in installed.iter().enumerate() {
            if active[i] && p.kind != 0 {
                let (src, load) = p.coil.output(jw, samples[i], string.site.layout.bass);
                current += src;
                y += load;
            }
        }
        let response = current / y * (bottom / volume);
        mode.level *= if self.volume == 0. {
            0.
        } else {
            response.norm()
        };
        mode.phase = response.arg();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffered_bridge_has_a_broad_response_and_keeps_bass_fundamentals() {
        // Relative to a passive hot bridge into the same cable and DI,
        // referenced to the mean level at 125, 250 and 500 Hz. See the
        // Kiiras comparison in docs/workbench-instruments-dev.md.
        let output = |hz, active, bass| {
            let coil = Coil {
                active,
                resistance: 14.6,
                inductance: 7.5,
                ..Coil::default()
            };
            let jw = C::new(0., std::f32::consts::TAU * hz);
            let (current, load) = coil.output(jw, 1., bass);
            (current / (load + 1e-6 + jw * 470e-12)).norm()
        };
        let contrast = |hz| 20. * (output(hz, true, false) / output(hz, false, false)).log10();
        let reference = (contrast(125.) + contrast(250.) + contrast(500.)) / 3.;
        let hz = [
            125., 250., 500., 1000., 1500., 2000., 2500., 3000., 3500., 4000., 5000., 6000., 8000.,
            10000.,
        ];
        let emg = [
            -2.69, 0.29, 2.40, 1.29, -1.33, -5.42, -6.36, -3.49, -1.99, -0.84, 1.43, 4.42, 8.06,
            7.18,
        ];
        let fluence = [
            -3.47, -0.69, 4.15, 0.64, -1.30, -4.78, -6.05, -2.63, -2.76, -1.16, 1.39, 4.38, 4.57,
            4.80,
        ];
        for target in [emg, fluence] {
            let mean_error = hz
                .iter()
                .zip(target)
                .map(|(&f, db)| (contrast(f) - reference - db).abs())
                .sum::<f32>()
                / hz.len() as f32;
            assert!(mean_error < 2.5, "{mean_error} dB");
        }
        assert!(output(31., true, true) > 0.9 * output(125., true, true));
    }

    #[test]
    fn cable_loading_and_preamp_isolation_change_response() {
        let neck = Neck::new(Layout {
            bass: false,
            count: 6,
        });
        let s = StringModel::new(&neck, Position { wire: 4, fret: 0 }, 440.);
        let mut rig = Rig {
            switch: Switch::Bridge,
            volume: 1.,
            ..Default::default()
        };
        let change = |rig: &mut Rig| {
            rig.harness.cable_pf = 10.;
            let a = rig.partials(s).nth(16).unwrap().level;
            rig.harness.cable_pf = 2000.;
            let b = rig.partials(s).nth(16).unwrap().level;
            (a / b).abs()
        };
        assert!(change(&mut rig) > 2.);
        rig.bridge.coil.active = true;
        assert!((change(&mut rig) - 1.).abs() < 0.02);
        let before = rig.partials(s).next().unwrap().hz;
        rig.neck.coil.height = 1.;
        assert!(rig.partials(s).next().unwrap().hz < before);
    }
}
