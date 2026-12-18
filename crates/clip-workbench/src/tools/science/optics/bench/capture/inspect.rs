use super::super::{
    imaging::plots::{AQUA, Chart, GOLD},
    light::Stokes,
    polarization,
};
use super::*;

mod measurement;
use measurement::{Measurement, Observation, readings};

fn channels(mask: u8) -> String {
    ['R', 'G', 'B']
        .into_iter()
        .enumerate()
        .filter_map(|(k, c)| (mask & (1 << k) != 0).then_some(c))
        .collect()
}

fn instrument_table(ui: &mut Ui, rows: &[Observation]) {
    ui.weak("Linear recorded units after optional gain matching. * includes a retarder. ! marks clipping. Fit precedes protection.");
    egui::Grid::new("polarimeter-readings")
        .striped(true)
        .show(ui, |ui| {
            for name in ["Angle", "Read", "Fit", "Residual"] {
                ui.weak(name);
            }
            ui.end_row();
            for m in rows {
                ui.label(format!(
                    "{:.1}°{}{}",
                    m.angle,
                    if m.retarder { " *" } else { "" },
                    if m.excluded != 0 {
                        format!(" !−{}", channels(m.excluded))
                    } else if m.clipped {
                        " !".into()
                    } else {
                        String::new()
                    }
                ));
                ui.monospace(format!("{:.5}", m.measured));
                ui.monospace(format!("{:.5}", m.predicted));
                ui.monospace(format!("{:+.5}", m.measured - m.predicted));
                ui.end_row();
            }
        });
}

fn analyzer_plot(ui: &mut Ui, mut angle: f32, stokes: Stokes, rows: Option<&Measurement>) -> f32 {
    let Stokes { i, q, u, .. } = stokes;
    let predict = |deg: f64| {
        let (s, c) = (2. * deg).to_radians().sin_cos();
        0.5 * (i + q * c + u * s)
    };
    let mut lines = vec![(
        AQUA,
        "Source",
        (0..=360).map(|k| predict(k as f64 * 0.5)).collect(),
    )];
    if let Some(m) = rows {
        let [a, b, c, _] = m.raw;
        if (i - a).abs() + (q - b).abs() + (u - c).abs() > 1e-6 {
            lines.push((
                egui::Color32::from_rgb(170, 142, 255),
                "Raw fit",
                (0..=360).map(|k| m.predict(k as f64 * 0.5)).collect(),
            ));
        }
        let mut dots = vec![f64::NAN; 361];
        for row in &m.rows {
            if let Some(value) = row.plain {
                dots[(row.angle * 2.).round() as usize] = value;
            }
        }
        lines.push((GOLD, "Linear samples", dots));
    }
    if let Some(a) = (Chart {
        title: "Ideal analyzer",
        x: "degrees",
        range: [0., 180.],
        cursor: Some(angle as f64),
        lines,
    })
    .draw_scrub_band(ui, 175., &rows.map(Measurement::band).unwrap_or_default())
    {
        angle = a.clamp(0., 180.) as f32;
    }
    ui.label(format!(
        "Predicted at {:.2}° · {:.6}",
        angle,
        predict(angle as f64)
    ));
    if let Some(measurement) = rows {
        measurement.describe(ui, f64::from(angle));
    }
    angle
}

fn apparent_motion(ui: &mut Ui, map: &solve::Map, point: [u32; 2]) {
    use clip_optics::polarimetry::motion::Finding;
    let Some((a, b, finding)) = map.registration.as_ref().and_then(|r| r.motion_at(point)) else {
        return;
    };
    let names = |slots: &[usize]| {
        slots
            .iter()
            .map(|k| (k + 1).to_string())
            .collect::<Vec<_>>()
            .join(" + ")
    };
    let label = ui.label(format!("Total light · slots {} vs {}", names(a), names(b)));
    label.on_hover_text("Calibrated groups cancel the polarization response. A local translation is fitted after allowing gain and offset drift.");
    match finding {
        Finding::Unknown => {
            ui.weak("Too little unclipped detail for a 2D shift estimate.");
        }
        Finding::Quiet => {
            ui.weak("No clear displacement above the detection threshold.");
        }
        Finding::Unresolved => {
            ui.weak("Intensity changed without a clear translation.");
        }
        Finding::Shift {
            pixels: [x, y],
            explained,
        } => {
            ui.monospace(format!("Apparent shift ({x:+.2}, {y:+.2}) native px"));
            ui.weak(format!("A translation explains {:.0}% of the local variation. Motion and misregistration are both possible.", 100.*explained));
        }
    }
}

fn comparison(ui: &mut Ui, reference: [f64; 4], output: [f64; 4], rows: Option<&Measurement>) {
    ui.strong("Virtual capture · known input");
    egui::Grid::new("virtual-capture-reference")
        .striped(true)
        .show(ui, |ui| {
            for title in ["", "Input", "Δ raw fit", "Δ output"] {
                ui.weak(title);
            }
            ui.end_row();
            for (i, label) in ["I", "Q", "U", "V"].iter().enumerate() {
                let known = reference[i];
                ui.label(*label);
                ui.monospace(format!("{known:.5}"));
                ui.monospace(
                    rows.map_or_else(|| "—".into(), |r| format!("{:+.5}", r.raw[i] - known)),
                );
                ui.monospace(format!("{:+.5}", output[i] - known));
                ui.end_row();
            }
        });
}

fn diagnostics(ui: &mut Ui, map: &solve::Map, index: usize) {
    if let Some(q) = map.quality.get(index) {
        ui.monospace(format!(
            "RGB RMS  {:.5}  {:.5}  {:.5}",
            q.residual[0], q.residual[1], q.residual[2]
        ));
        let percent = |a: [u8; 3]| a.map(|v| (100. * v as f64 / 255.).round() as u8);
        ui.label(format!("Confidence {:?} %", percent(q.confidence)));
        if map.redundancy > 0 && q.exact != 7 {
            let [r, g, b] = [0, 1, 2].map(|i| {
                if q.exact & (1 << i) == 0 {
                    format!("{}%", percent(q.consistency)[i])
                } else {
                    "—".into()
                }
            });
            ui.label(format!("Consistency RGB   {r}   {g}   {b}"));
            if q.exact != 0 {
                ui.weak("— No spare reading to check this channel.");
            }
            if q.consistency.iter().any(|v| *v < 155) {
                ui.weak("Possible motion, exposure drift or registration error.");
            }
        } else {
            ui.weak("No redundant exposure to check the fit.");
        }
        if q.recovered != 0 {
            ui.weak(format!(
                "Refit from unsaturated readings · {}. A minus sign marks the excluded colors.",
                channels(q.recovered)
            ));
        }
        let failed = q.clipped & !q.recovered;
        if failed != 0 {
            ui.weak(format!("Unresolved clipping · {}", channels(failed)));
        }
        if q.dark != 0 {
            ui.weak("Low signal relative to the noise setting");
        }
        if q.nonphysical != 0 {
            ui.weak("Unconstrained fit exceeded physical polarization");
        }
    }
}

impl Capture {
    pub(super) fn pixel_inspector(&mut self, ui: &mut Ui) {
        let Some(result) = &self.result else {
            return;
        };
        let map = &result.map;
        let [w, h] = map.size;
        ui.horizontal_wrapped(|ui| {
            ui.strong(map.source_name());
            let original = map
                .registration
                .as_ref()
                .is_none_or(|p| p.working == p.original);
            ui.label(format!(
                "{w} × {h} · {}",
                if map.simulation.is_some() {
                    "Detector grid"
                } else if original {
                    "Native"
                } else {
                    "Preview"
                }
            ));
            if let Some(pitch) = map.pitch_mm {
                let height = pitch * f64::from(h);
                ui.weak(format!("{:.3} µm/px · {height:.3} mm tall", pitch * 1000.));
                if !(0.001..=1000.).contains(&height) {
                    ui.colored_label(
                        ui.visuals().warn_fg_color,
                        "Height outside bench range. Applying keeps the existing source height.",
                    );
                }
            }
            if self.sample.is_none() {
                ui.weak(if map.quality.is_empty() {
                    "Click a pixel for Stokes and analyzer response."
                } else {
                    "Click a pixel to inspect its fit."
                });
            }
        });
        let Some([u, v]) = self.sample else {
            return;
        };
        let x = ((u * w as f32) as u32).min(w - 1);
        let y = ((v * h as f32) as u32).min(h - 1);
        let index = (y * w + x) as usize;
        let pixel = map.pixels[index];
        let mut open = true;
        let mut angle = self.angle;
        let mut channel = self.channel;
        let plot_top = ui.cursor().top() + 32.;
        // Keep the studio header reachable even in short windows. The
        // inspector scrolls independently of the image behind it.
        let screen = ui.ctx().content_rect();
        let top = ui
            .cursor()
            .top()
            .min(screen.bottom() - 180.)
            .max(screen.top());
        let bounds = screen.with_min_y(top);
        egui::Window::new("Polarization sample")
            .default_pos(egui::pos2(ui.max_rect().left() + 12., plot_top))
            .id(ui.scope_id().with("capture-sample"))
            .open(&mut open)
            .resizable(true)
            .constrain_to(bounds)
            .max_height((bounds.height() - 48.).max(80.))
            .default_width(352.)
            .default_height(555.)
            .vscroll(true)
            .show(ui.ctx(), |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("({x}, {y})"));
                    for (value, name) in [
                        (None, "Luma"),
                        (Some(0), "R"),
                        (Some(1), "G"),
                        (Some(2), "B"),
                    ] {
                        ui.selectable_value(&mut channel, value, name);
                    }
                });
                let rows = readings(self, map, x, y, channel);
                let [i, q, u, v] = pixel.state(channel);
                let stokes = Stokes { i, q, u, v };
                polarization::state(ui, stokes);
                angle = analyzer_plot(ui, angle, stokes, rows.as_ref());
                if let Some(reference) = map.incident(index) {
                    comparison(ui, reference.state(channel), [i, q, u, v], rows.as_ref());
                }
                diagnostics(ui, map, index);
                apparent_motion(ui, map, [x, y]);
                if let Some(rows) = &rows {
                    instrument_table(ui, &rows.rows);
                }
                polarization::graphics(ui, stokes, None);
            });
        self.channel = channel;
        if self.angle != angle {
            self.angle = angle;
            if !self.view.uses_angle() {
                self.view = View::Analyzer;
            }
            ui.ctx().request_repaint();
        }
        if !open {
            self.sample = None;
        }
    }
}
