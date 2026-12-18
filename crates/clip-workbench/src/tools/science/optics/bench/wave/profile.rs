//! Quantitative cross sections use linear field samples. A ruler keeps
//! physical endpoints while the interactive preview changes resolution.
use super::{
    super::imaging::plots::{AQUA, Chart, GOLD},
    display::{View, nearest},
    process::{Data, Plane, ResultSet},
    *,
};
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy, Default, PartialEq)]
enum Axis {
    #[default]
    Row,
    Column,
    Ruler,
}

#[derive(Default)]
pub(super) struct Controls {
    axis: Axis,
    line: Option<(Plane, [[f64; 2]; 2])>,
    unwrap: bool,
    opd: bool,
    cycles: usize,
}

struct Cut {
    grid: Grid,
    indices: Vec<usize>,
    range: [f64; 2],
}

impl Controls {
    pub fn drag(&mut self, view: View, g: Grid, a: [f64; 2], b: [f64; 2]) {
        if self.axis == Axis::Ruler {
            self.line = Some((view.plane(), [a, b].map(|p| g.xy(nearest(g, p)))));
        }
    }

    pub fn ends(&self, view: View, g: Grid) -> Option<[[f64; 2]; 2]> {
        let (plane, ends) = self.line?;
        if self.axis != Axis::Ruler
            || view.plane() != plane
            || ends.iter().flatten().any(|v| v.abs() > g.span_mm() * 0.5)
        {
            return None;
        }
        Some(ends.map(|p| g.xy(nearest(g, p))))
    }

    fn cut(&self, view: View, g: Grid, index: usize) -> Option<Cut> {
        let n = g.side();
        let (first, stride) = match self.axis {
            Axis::Ruler => return Cut::between(g, self.ends(view, g)?),
            Axis::Column => (index % n, n),
            Axis::Row => (index / n * n, 1),
        };
        let span = g.span_mm() * 0.5;
        Some(Cut {
            grid: g,
            indices: (0..n).map(|i| first + i * stride).collect(),
            range: [-span, span - g.pitch_mm()],
        })
    }

    fn ruler(&mut self, ui: &mut Ui, cut: &Cut, unit: &str, values: &[f64], intensity: bool) {
        let distance = cut.range[1];
        ui.label(format!(
            "A → B · {distance:.5} {unit} · {} samples",
            cut.indices.len()
        ))
        .on_hover_text(
            "Nearest grid points along the segment. The horizontal axis measures distance from A.",
        );
        if !intensity {
            return;
        }
        if let Some(contrast) = visibility(values) {
            ui.label(format!("Sampled contrast {:.2}%",contrast*100.))
                .on_hover_text("(Maximum − minimum) / (maximum + minimum) along this line, including any change in the envelope.");
        }
        if unit == "mm" {
            ui.collapsing("Measure fringe spacing", |ui| {
                ui.weak("Drag from peak to peak and count the complete periods between A and B.");
                self.cycles = self.cycles.max(1);
                ui.horizontal_wrapped(|ui| {
                    let label = ui.label("Periods counted");
                    ui.add(egui::DragValue::new(&mut self.cycles).range(1..=4096))
                        .labelled_by(label.id);
                });
                let period = distance / self.cycles as f64;
                ui.label(format!(
                    "Spacing {:.3} µm · {:.2} lp/mm",
                    1000. * period,
                    1. / period
                ));
                if self.cycles * 2 >= cut.indices.len() - 1 {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "Two samples or fewer per period. Increase the grid density.",
                    );
                }
            });
        }
    }

    fn phase(
        &mut self,
        ui: &mut Ui,
        cut: &Cut,
        field: &Field,
        optical: bool,
    ) -> (&'static str, Vec<f64>) {
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.unwrap, "Unwrap phase")
                .on_hover_text("Assumes less than π between samples. Opaque gaps reset the phase reference.");
            if optical {
                ui.checkbox(&mut self.opd,"OPD · nm")
                    .on_hover_text("Equivalent path from phase at the selected wavelength. Unwrapping leaves an unknown integer number of waves.");
            }
        });
        let mut values = field.phase_profile(cut.indices.iter().copied(), self.unwrap);
        let path = self.opd && optical;
        let scale = if path { cut.grid.nm() / TAU } else { 1. };
        let (title, suffix) = if path {
            ("Equivalent OPD · nm", "nm")
        } else {
            ("Phase · radians", "rad")
        };
        if self.axis == Axis::Ruler {
            if let Some(delta) = phase_difference(&values, self.unwrap) {
                let kind = if self.unwrap { "unwrapped" } else { "wrapped" };
                ui.label(format!("B − A · {:+.4} {suffix} · {kind}", delta * scale));
            } else {
                ui.weak("Phase gap between A and B");
            }
        }
        if path {
            values.iter_mut().for_each(|v| *v *= scale);
        }
        (title, values)
    }

    pub fn draw(
        &mut self,
        ui: &mut Ui,
        result: &ResultSet,
        view: View,
        data: &Data,
        index: usize,
    ) -> Option<[f64; 2]> {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.axis, Axis::Row, "Row");
            ui.selectable_value(&mut self.axis, Axis::Column, "Column");
            ui.selectable_value(&mut self.axis, Axis::Ruler, "Ruler");
        });
        if self.axis == Axis::Ruler {
            ui.weak("Drag across this plane to measure. Scrub a graph to move the probe.");
        }
        let cut = self.cut(view, data.field().grid(), index)?;
        let unit = if matches!(view.plane(), Plane::Otf | Plane::Spatial) {
            "lp/mm"
        } else {
            "mm"
        };
        let title = match view {
            View::Difference => "Absolute difference",
            View::SamplingError => "Std. error of intensity",
            View::Mtf | View::Ptf => "Modulation",
            _ => "Intensity",
        };
        let values = cut.values(view, result, data);
        if self.axis == Axis::Ruler {
            self.ruler(
                ui,
                &cut,
                unit,
                &values,
                !matches!(
                    view,
                    View::Difference | View::SamplingError | View::Mtf | View::Ptf
                ),
            );
        }
        let plot = |ui: &mut Ui, title, color, values| {
            Chart {
                title,
                x: unit,
                range: cut.range,
                cursor: cut.coordinate(index),
                lines: vec![(color, "", values)],
            }
            .draw_scrub(ui, 148.)
        };
        let mut moved = plot(ui, title, GOLD, values);
        if result.has_phase(view) {
            let (title, values) = self.phase(
                ui,
                &cut,
                data.component(result.p_component),
                view.plane() != Plane::Otf,
            );
            moved = plot(ui, title, AQUA, values).or(moved);
        }
        moved.map(|v| cut.at(v))
    }
}

fn visibility(values: &[f64]) -> Option<f64> {
    let (lo, hi) = values.iter().fold((f64::INFINITY, 0_f64), |(lo, hi), &v| {
        (lo.min(v), hi.max(v))
    });
    (hi > 0.).then(|| (hi - lo) / (hi + lo))
}

fn phase_difference(v: &[f64], unwrap: bool) -> Option<f64> {
    if v.iter().any(|z| !z.is_finite()) {
        return None;
    }
    let d = v.last()? - v.first()?;
    Some(if unwrap {
        d
    } else {
        (d + PI).rem_euclid(TAU) - PI
    })
}

impl Cut {
    fn between(grid: Grid, [a, b]: [[f64; 2]; 2]) -> Option<Self> {
        let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
        let steps = (dx.abs().max(dy.abs()) / grid.pitch_mm()).round() as usize;
        if steps == 0 {
            return None;
        }
        let indices = (0..=steps)
            .map(|j| {
                let u = j as f64 / steps as f64;
                nearest(grid, [a[0] + dx * u, a[1] + dy * u])
            })
            .collect();
        Some(Self {
            grid,
            indices,
            range: [0., dx.hypot(dy)],
        })
    }

    fn coordinate(&self, index: usize) -> Option<f64> {
        let j = self.indices.iter().position(|&i| i == index)?;
        let [a, b] = self.range;
        Some(a + (b - a) * j as f64 / (self.indices.len() - 1) as f64)
    }

    fn at(&self, x: f64) -> [f64; 2] {
        let [a, b] = self.range;
        let t = ((x - a) / (b - a)).clamp(0., 1.);
        let j = (t * (self.indices.len() - 1) as f64).round() as usize;
        self.grid.xy(self.indices[j])
    }

    fn values(&self, view: View, result: &ResultSet, data: &Data) -> Vec<f64> {
        self.indices
            .iter()
            .map(|&i| match view.plane() {
                _ if view == View::Difference => f64::from(result.difference[i]),
                Plane::Output if view == View::SamplingError => result
                    .uncertainty
                    .as_ref()
                    .map_or(0., |e| f64::from(e.sigma[i])),
                Plane::Output => result.detected[i],
                Plane::Psf => data.field().samples()[i].re,
                Plane::Otf => data.field().samples()[i].norm(),
                _ => data.stokes(i)[0],
            })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ruler_matches_young_spacing_and_visibility_in_the_detector_values() {
        let nm = 500.;
        let s = Settings {
            mode: Mode::Experiment,
            width_mm: 1.28,
            samples: 128,
            padding: 2,
            experiment: Experiment {
                period_mm: 0.32,
                slit_mm: 0.06,
                radius_mm: 0.4,
                ..Default::default()
            },
            ..Default::default()
        };
        let result = process::render(
            &egui::Context::default(),
            &s,
            &Assets::default(),
            nm,
            Default::default(),
            &false.into(),
        )
        .unwrap();
        let data = result.plane(Plane::Output).unwrap();
        let g = data.field().grid();
        let mut p = Controls {
            axis: Axis::Ruler,
            ..Default::default()
        };
        let period = s.experiment.distance_mm * nm * 1e-6 / s.experiment.period_mm;
        p.drag(View::Output, g, [0., 0.], [2. * period, 0.]);
        let cut = p.cut(View::Output, g, 0).unwrap();
        let values = cut.values(View::Output, &result, data);
        assert_eq!(values.len(), 17);
        assert!((cut.range[1] / 2. - 1.5625).abs() < 1e-12);
        assert!((visibility(&values).unwrap() - 1.).abs() < 1e-10);
        assert!(values[8] > 0.8 * values[0] && values[4] < 1e-12 * values[0]);
        assert_eq!(cut.at(period), [period, 0.]);
        assert!(p.ends(View::Input, g).is_none());
        assert!(p.ends(View::DetectorLog, g).is_some());
    }

    #[test]
    fn diagonal_ruler_retains_endpoints_at_double_sampling_and_scrubs_both_ways() {
        let g = Grid::new(64, 0.125, 550.).unwrap();
        let at = [[-1.5, 1.], [1.5, -3.]];
        let mut profile = Controls {
            axis: Axis::Ruler,
            ..Default::default()
        };
        profile.drag(View::Input, g, at[0], at[1]);
        let h = Grid::new(128, 0.0625, 550.).unwrap();
        assert_eq!(profile.ends(View::InputPhase, h), Some(at));
        let cut = profile.cut(View::InputPhase, h, 0).unwrap();
        assert_eq!(cut.range, [0., 5.]);
        assert_eq!(cut.at(2.5), [0., -1.]);
        for &i in &cut.indices {
            assert_eq!(cut.at(cut.coordinate(i).unwrap()), h.xy(i));
        }
        let center = nearest(g, [1.5, -1.]);
        for (axis, point) in [(Axis::Column, [1.5, 0.5]), (Axis::Row, [0.5, -1.])] {
            profile.axis = axis;
            assert_eq!(profile.cut(View::Input, g, center).unwrap().at(0.5), point);
        }
        assert!(phase_difference(&[0., f64::NAN, 1.], true).is_none());
        assert!((phase_difference(&[0., 3., 6.], false).unwrap() - (6. - TAU)).abs() < 1e-12);
        assert_eq!(phase_difference(&[0., 3., 6.], true), Some(6.));
    }
}
