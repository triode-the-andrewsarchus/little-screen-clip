//! A field study specifies unit input light independently of the chosen
//! photograph. Pinned states remain fixed across all candidate layouts.
use super::{Ui, reset_drag};
use clip_optics::field::jones::{Axis, Stokes};

#[derive(Clone, Copy, Default, PartialEq)]
pub(in super::super) struct Polarization {
    pub degree: f64,
    pub source: Axis,
    pub analyzer: Option<Axis>,
    pub minimum: f64,
}

impl Polarization {
    pub fn detected([i, q, u, v]: Stokes, axis: Axis) -> Self {
        let linear = q.hypot(u);
        let degree = (linear.hypot(v) / i).clamp(0., 1.);
        let source = Axis {
            angle_deg: 0.5 * u.atan2(q).to_degrees(),
            ellipticity_deg: 0.5 * v.atan2(linear).to_degrees(),
        };
        Self {
            degree,
            source,
            analyzer: Some(axis),
            minimum: 0.,
        }
    }

    pub fn incident(self) -> Stokes {
        self.source.basis().restore([1., self.degree, 0., 0.])
    }

    pub fn describe(self) -> String {
        let mut s = if self.degree == 0. {
            "Unpolarized".to_owned()
        } else {
            format!(
                "DoP {:.1}% · {:+.1}°, {:+.1}°",
                self.degree * 100.,
                self.source.angle_deg,
                self.source.ellipticity_deg
            )
        };
        if let Some(a) = self.analyzer {
            s += &format!(" → {:+.1}°, {:+.1}°", a.angle_deg, a.ellipticity_deg);
        } else {
            s += " → total";
        }
        s
    }

    pub(super) fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            reset_drag(ui, "DoP", &mut self.degree, 0., |v| {
                v.range(0.0..=1.).speed(0.01)
            });
            let mut analyze = self.analyzer.is_some();
            if ui.checkbox(&mut analyze, "Analyzer").changed() {
                self.analyzer = analyze.then(Axis::default);
            }
        });
        if self.degree > 0. {
            ui.push_id("launch", |ui| angles(ui, "Source", &mut self.source));
        }
        if let Some(a) = self.analyzer.as_mut() {
            ui.push_id("analysis", |ui| angles(ui, "Analyzer", a));
        }
        ui.horizontal_wrapped(|ui|{
            reset_drag(ui,"Min. transmission",&mut self.minimum,0.,|v|v.range(0.0..=1.).speed(0.001).max_decimals(5))
                .on_hover_text("Minimum fraction of launch power after the analyzer. Lower transmission rejects a trial. Zero still requires a measurable signal.");
        });
    }
}

fn angles(ui: &mut Ui, label: &str, a: &mut Axis) {
    ui.horizontal_wrapped(|ui| {
        reset_drag(ui, label, &mut a.angle_deg, 0., |v| {
            v.range(-90.0..=90.).speed(0.5).suffix("°")
        })
        .on_hover_text("Polarization axis measured from S toward P.");
        reset_drag(ui, "Ellipse", &mut a.ellipticity_deg, 0., |v| {
            v.range(-45.0..=45.).speed(0.5).suffix("°")
        })
        .on_hover_text("Signed ellipticity angle. ±45° selects circular polarization.");
    });
}
