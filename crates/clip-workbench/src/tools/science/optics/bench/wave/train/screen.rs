//! An optional local thin-element model at the selected plane. Every
//! material expression is compiled once per preview, outside pixel loops.
use super::*;
use clip_optics::{field::phasor, formula::parse_field};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(in super::super) struct Setup {
    pub enabled: bool,
    amplitude: String,
    thickness: String,
    index: String,
    extinction: String,
    phase: String,
    retardance: String,
    axis: String,
}
impl Default for Setup {
    fn default() -> Self {
        Self {
            enabled: false,
            amplitude: "1".into(),
            thickness: "0".into(),
            index: "1.5".into(),
            extinction: "0".into(),
            phase: "0".into(),
            retardance: "0".into(),
            axis: "0".into(),
        }
    }
}

fn valid_sample(values: [f64; 7]) -> bool {
    let [a, d, n, k, _, _, _] = values;
    values.iter().all(|v| v.is_finite()) && (0.0..=1.).contains(&a) && d >= 0. && n > 0. && k >= 0.
}

impl Setup {
    fn terms(&self) -> [&str; 7] {
        [
            &self.amplitude,
            &self.thickness,
            &self.index,
            &self.extinction,
            &self.phase,
            &self.retardance,
            &self.axis,
        ]
    }
    pub fn valid(&self) -> bool {
        self.terms().iter().all(|s| s.len() <= 4096)
    }

    pub fn apply(
        &self,
        field: &mut Jones,
        cancel: &AtomicBool,
        notes: &mut Vec<String>,
    ) -> Result<(), String> {
        let expr = self
            .terms()
            .into_iter()
            .map(parse_field)
            .collect::<Result<Vec<_>, _>>()?;
        let g = field.grid();
        let nm = g.nm();
        let mut next = 0;
        let mut row = vec![[0.; 2]; g.side()];
        let mut alias = false;
        field.try_map(|x,y,v|{
            let j=next%g.side();
            if j==0{cancelled(cancel)?;}
            let values=std::array::from_fn(|k|expr[k].at(x,y,nm));
            let [a,d,n,k,phase,delay,axis]=values;
            if !valid_sample(values){
                return Err(format!(
                    "Invalid screen at ({x:.5},{y:.5}) mm. Use amplitude 0–1, nonnegative thickness and extinction, and positive index."
                ));
            }
            let cycles=(n-1.)*d/g.wavelength_mm()+phase/std::f64::consts::TAU;
            let pair=[cycles,cycles+delay/nm];
            if !pair.iter().all(|u|u.abs()<1e12){
                return Err(format!("Phase at ({x:.5},{y:.5}) mm exceeds numerical precision."));
            }
            let jump=|prior:[f64;2]|(0..2).any(|k|(prior[k]-pair[k]).abs()>0.5);
            alias|=j>0&&jump(row[j-1])||next>=g.side()&&jump(row[j]);
            row[j]=pair;
            next+=1;
            let h=phasor(cycles)*(a*(-std::f64::consts::TAU*k*d/g.wavelength_mm()).exp());
            Ok(jones::element(v,axis,[h,h*phasor(delay/nm)]))
        })?;
        if alias {
            notes.push("Screen phase or retardance exceeds half a cycle per sample at some locations. Check wrapped discontinuities or refine sampling.".into());
        }
        Ok(())
    }

    pub fn controls(&mut self, ui: &mut Ui) {
        ui.checkbox(&mut self.enabled, "Add thin screen at selected plane");
        if !self.enabled {
            return;
        }
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Lens").clicked() {
                *self = Self {
                    enabled: true,
                    amplitude: "clamp((1 - r) * 100, 0, 1)".into(),
                    thickness: "max(0, 0.02 - r^2 / 100)".into(),
                    ..Default::default()
                };
            }
            if ui.small_button("GRIN").clicked() {
                *self = Self {
                    enabled: true,
                    index: "1.52 - 0.03 * min(1, r^2)".into(),
                    thickness: "0.05".into(),
                    ..Default::default()
                };
            }
            if ui.small_button("Stress").clicked() {
                *self = Self {
                    enabled: true,
                    axis: "theta * 180 / pi".into(),
                    retardance: "1100 * r^2".into(),
                    ..Default::default()
                };
            }
            if ui.small_button("Reset").clicked() {
                *self = Self {
                    enabled: true,
                    ..Default::default()
                };
            }
        });
        for (label, term) in [
            ("Amplitude · 0–1", &mut self.amplitude),
            ("Thickness · mm", &mut self.thickness),
            ("Real index n", &mut self.index),
            ("Extinction κ", &mut self.extinction),
            ("Extra phase · rad", &mut self.phase),
            ("Retardance · nm", &mut self.retardance),
            ("Axis · °", &mut self.axis),
        ] {
            let title = ui.label(label);
            ui.text_edit_singleline(term).labelled_by(title.id);
        }
        ui.weak("x, y, r in mm, theta in radians and nm for wavelength. The screen replaces air with n + iκ along each axial chord. No extra reflected wave is generated.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn absorption_and_retardance_follow_analytic_optical_depth() {
        let mut screen = Setup {
            enabled: true,
            amplitude: "0.9".into(),
            thickness: "0.01".into(),
            index: "1.55".into(),
            extinction: "0.001".into(),
            retardance: "nm/4".into(),
            axis: "45".into(),
            ..Default::default()
        };
        let g = Grid::new(16, 0.02, 550.).unwrap();
        let mut field = Jones::polarized(Field::generate(g, |_, _| C::from(1.)), 0., 0.);
        screen
            .apply(&mut field, &false.into(), &mut Vec::new())
            .unwrap();
        let expected =
            0.81 * (-2. * std::f64::consts::TAU * 0.001 * 0.01 / g.wavelength_mm()).exp();
        for v in field.samples() {
            let [i, q, u, v] = jones::stokes(v);
            assert!(
                (i - expected).abs() < 1e-12
                    && q.abs() < 1e-12
                    && u.abs() < 1e-12
                    && (v + i).abs() < 1e-12
            );
        }
        screen.index = "sqrt(-1)".into();
        assert!(
            screen
                .apply(&mut field, &false.into(), &mut Vec::new())
                .is_err()
        );
    }

    #[test]
    fn retardance_alone_can_exceed_the_phase_sampling_budget() {
        let screen = Setup {
            enabled: true,
            retardance: "nm * 28 * y".into(),
            ..Default::default()
        };
        let g = Grid::new(16, 0.02, 550.).unwrap();
        let mut field = Jones::polarized(Field::generate(g, |_, _| C::from(1.)), 45., 0.);
        let mut notes = Vec::new();
        screen.apply(&mut field, &false.into(), &mut notes).unwrap();
        assert_eq!(notes.len(), 1);
        assert!(screen.apply(&mut field, &true.into(), &mut notes).is_err());
    }
}
