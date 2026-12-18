//! Gradient-index materials share the ordinary surface scattering code.
//! Only propagation between contacts needs the eikonal integrator.
use super::{Kind, Part, V, controls::reset_field};
use clip_optics::gradient::Medium;
pub(super) use clip_optics::gradient::Profile as GrinProfile;

pub(super) fn resolution() -> usize {
    64
}

impl Part {
    pub fn gradient(&self, nm: f64) -> Result<Medium, String> {
        Medium::new(
            &self.grin_profile,
            [self.thick * 0.5, self.half],
            self.ior(nm).max(1.001),
            self.grin_delta,
            nm,
        )
    }

    pub fn interface_media(&self, point: V, inside: bool, nm: f64) -> Option<[f64; 2]> {
        let n = if self.kind == Kind::Grin {
            let r = point - self.pos;
            self.gradient(nm)
                .ok()?
                .at(r.dot(&self.axis()), r.dot(&self.tangent()))?
        } else {
            self.ior(nm)
        };
        Some(if inside { [n, 1.] } else { [1., n] })
    }

    pub fn profile_label(&self) -> &'static str {
        match self.grin_profile {
            GrinProfile::ParabolicY => "Parabolic GRIN lens",
            GrinProfile::LinearY => "Linear gradient / mirage",
            GrinProfile::Radial => "Radial GRIN (Luneburg-like)",
            GrinProfile::Formula(_) => "Custom index distribution",
        }
    }

    pub fn gradient_controls(&mut self, ui: &mut egui::Ui, nm: f64) {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.grin_profile, GrinProfile::ParabolicY, "Parabolic");
            ui.selectable_value(
                &mut self.grin_profile,
                GrinProfile::LinearY,
                "Linear mirage",
            );
            ui.selectable_value(&mut self.grin_profile, GrinProfile::Radial, "Radial");
            let custom = matches!(self.grin_profile, GrinProfile::Formula(_));
            if ui.selectable_label(custom, "Formula").clicked() && !custom {
                self.grin_profile = GrinProfile::Formula(format!("-((y/{})^2)", self.half));
            }
        });
        if let GrinProfile::Formula(s) = &mut self.grin_profile {
            let name = ui.label("n = base glass + Δn ×");
            ui.text_edit_singleline(s).labelled_by(name.id);
            ui.weak("Local x (axial) and y in mm, nm for wavelength. Use a smooth index from 1.001 to 5. Invalid ray samples stop.");
            if let Err(err) = self.check_gradient(nm) {
                ui.colored_label(ui.visuals().warn_fg_color, err);
            }
        }
        reset_field(
            ui,
            "Index gradient Δn",
            &mut self.grin_delta,
            super::trace::default_grin_delta(),
            -0.5..=0.5,
            "",
            0.001,
        );
        ui.add(
            egui::Slider::new(&mut self.grin_steps, 16..=512)
                .logarithmic(true)
                .text("Steps / short side"),
        );
        ui.weak("Rays bend toward higher index. Check convergence by doubling the step count. Each launch shares 8192 integration steps.");
    }

    pub fn check_gradient(&self, nm: f64) -> Result<(), String> {
        let m = self.gradient(nm)?;
        for j in -8..=8 {
            for i in -8..=8 {
                let x = self.thick * i as f64 / 16.;
                let y = self.half * j as f64 / 8.;
                if m.at(x, y).is_none() {
                    return Err(format!("Invalid n at x={x:.3}, y={y:.3} mm."));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Kind, Part, trace};
    use super::*;

    #[test]
    fn long_slab_exits_before_returning_control_to_free_space() {
        let mut p = Part::new(Kind::Grin, 120.);
        p.thick = 200.;
        p.half = 10.;
        p.grin_delta = 0.;
        let src = Part::new(Kind::Source, 0.);
        let mut escaped = None;
        let mut path = trace::Path::launch(&src, src.launch(0.), 0., 550.);
        path.mode = super::super::branch::Mode::Direct;
        trace::propagate(
            &[p],
            path,
            550.,
            |_, _, _| {},
            |end, p| {
                if matches!(end, trace::End::Escaped) {
                    escaped = Some(p.ray);
                }
            },
        );
        let ray = escaped.unwrap();
        assert!((ray.p.x - 220.).abs() < 1e-8 && ray.d.x > 0.999);
    }
    #[test]
    fn curved_detector_replay_retains_entry_and_exit_tangents() {
        use super::super::{branch::Mode, detector::Leg};
        let mut p = Part::new(Kind::Grin, 60.);
        p.half = 29.;
        p.thick = 45.;
        p.grin_steps = 24;
        p.grin_profile = GrinProfile::ParabolicY;
        p.grin_delta = 0.2;
        let mut src = Part::new(Kind::Source, 0.);
        src.pos.y = 14.;
        let mut path = trace::Path::launch(&src, src.launch(0.), 0., 550.);
        path.mode = Mode::Direct;
        let mut legs = Vec::<Leg>::new();
        let scene = [p];
        trace::walk(
            &scene,
            path,
            550.,
            |s| legs.push(Leg::from_segment(s, &scene, 550.)),
            |_, _| {},
        );
        let mut hits = legs
            .windows(2)
            .filter_map(|w| Some((w[0].interface.as_ref()?, &w[1])));
        let (entrance, first) = hits.next().unwrap();
        assert_eq!(entrance.recorded_reflection(first), Some(false));
        assert!((first.direction - (first.end - first.start).normalize()).norm() > 1e-5);
        let (exit, last) = hits.next().unwrap();
        assert_eq!(exit.recorded_reflection(last), Some(false));
        let boundary = exit.event.boundary;
        assert!((boundary.cosine - exit.incident.direction.x).abs() < 1e-12);
        assert!((exit.incident.direction.y * boundary.media[0] - last.direction.y).abs() < 1e-12);
        assert!(hits.next().is_none());
    }
    #[test]
    fn parabolic_grin_focuses_and_linear_mirage_bends_toward_high_index() {
        let mut source = Part::new(Kind::Source, 0.);
        source.emission = super::super::Emission::SingleRay;
        source.pos.y = 14.;

        let mut grin = Part::new(Kind::Grin, 60.);
        grin.half = 29.;
        grin.thick = 45.;
        grin.grin_profile = GrinProfile::ParabolicY;
        grin.grin_delta = 0.2;

        let out = trace(std::slice::from_ref(&grin), source.launch(0.), 550.).unwrap();
        assert!(
            out.d.y < -0.05,
            "parabolic GRIN should bend +y ray downward: {:?}",
            out.d
        );

        grin.grin_profile = GrinProfile::LinearY;
        grin.grin_delta = 0.25;
        let mirage = trace(std::slice::from_ref(&grin), source.launch(0.), 550.).unwrap();
        assert!(
            mirage.d.y > 0.05,
            "linear +delta GRIN should bend ray toward +y: {:?}",
            mirage.d
        );
    }
}
