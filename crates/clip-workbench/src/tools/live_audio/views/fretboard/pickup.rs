//! Ideal plucked-string velocity sampled by one or two magnetic apertures.
use super::*;
use std::f32::consts::PI;

#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq)]
struct Pickup {
    kind: usize,
    distance: f32,
    gain: f32,
}

const KINDS: [&str; 4] = ["Off", "Single coil", "P-90", "Humbucker"];

impl Pickup {
    fn response(&self, k: f32, length: f32) -> f32 {
        let (width, spacing) = match self.kind {
            1 => (6., 0.),
            2 => (13., 0.),
            3 => (7., 18.),
            _ => return 0.,
        };
        // The string beyond the stop or bridge contributes no motion.
        let sample = |center: f32| {
            let lo = (center - width * 0.5).clamp(0., length);
            let hi = (center + width * 0.5).clamp(0., length);
            ((k * lo).cos() - (k * hi).cos()) / (k * width)
        };
        self.gain
            * 0.5
            * (sample(self.distance - spacing * 0.5) + sample(self.distance + spacing * 0.5))
    }

    fn edit(&mut self, ui: &mut Ui, id: &str, color: Color32) {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(trace_color(ui, color), id);
            egui::ComboBox::from_id_salt(id)
                .width(138.)
                .selected_text(KINDS[self.kind])
                .show_ui(ui, |ui| {
                    for (i, name) in KINDS.iter().enumerate() {
                        ui.selectable_value(&mut self.kind, i, *name);
                    }
                });
            ui.add_enabled_ui(self.kind != 0, |ui| {
                ui.add(
                    egui::DragValue::new(&mut self.distance)
                        .range(5.0..=320.)
                        .suffix(" mm")
                        .fixed_decimals(1)
                        .speed(0.5),
                )
                .on_hover_text("Center distance from bridge");
                ui.spacing_mut().slider_width = 88.;
                ui.add(
                    egui::Slider::new(&mut self.gain, 0.0..=1.)
                        .text("Level")
                        .fixed_decimals(2),
                );
            });
        });
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, PartialEq)]
pub struct Rig {
    bridge: Pickup,
    neck: Pickup,
    reverse: bool,
    pluck: f32,
}

impl Default for Rig {
    fn default() -> Self {
        Self {
            bridge: Pickup {
                kind: 1,
                distance: 42.,
                gain: 1.,
            },
            neck: Pickup {
                kind: 3,
                distance: 158.,
                gain: 0.7,
            },
            reverse: false,
            pluck: 0.19,
        }
    }
}

impl Rig {
    pub(super) fn valid(&self) -> bool {
        (0.01..=0.99).contains(&self.pluck)
            && [&self.neck, &self.bridge].iter().all(|p| {
                p.kind < KINDS.len()
                    && (5.0..=320.).contains(&p.distance)
                    && (0.0..=1.).contains(&p.gain)
            })
    }

    fn amplitude(&self, n: usize, length: f32) -> f32 {
        let h = n as f32 * PI;
        let velocity = (self.pluck * h).sin() / (h * self.pluck * (1. - self.pluck));
        let a = self.bridge.response(h / length, length);
        let b = self.neck.response(h / length, length);
        velocity * if self.reverse { a - b } else { a + b }
    }

    pub fn show(&mut self, ui: &mut Ui, neck: &Neck, position: Position, reference: f32) {
        let length = 25.4 * neck.length(position.wire) * 2f32.powf(-position.fret as f32 / 12.);
        let fundamental = neck.wires[position.wire].hz(position.fret, reference);
        self.diagram(ui, length);
        if ui.available_width() > 1030. && ui.available_height() < 470. {
            ui.columns(2, |cols| {
                self.controls(&mut cols[0]);
                self.chart(&mut cols[1], length, fundamental, reference);
            });
        } else {
            self.controls(ui);
            self.chart(ui, length, fundamental, reference);
        }
    }

    fn controls(&mut self, ui: &mut Ui) {
        self.bridge.edit(ui, "Bridge", GOLD);
        self.neck.edit(ui, "Neck", AQUA);
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(trace_color(ui, BLUE), "Pluck");
            ui.add(
                egui::Slider::new(&mut self.pluck, 0.01..=0.99)
                    .custom_formatter(|v, _| format!("{:.1}%", v * 100.))
                    .custom_parser(|s| Some(s.trim_end_matches('%').parse::<f64>().ok()? / 100.)),
            );
            ui.checkbox(&mut self.reverse, "Invert neck");
        });
    }
    fn diagram(&mut self, ui: &mut Ui, length: f32) {
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 59.), Sense::hover());
        let p = ui.painter();
        let line = r.shrink2(vec2(18., 0.));
        let ink = ui.visuals().text_color();
        let y = r.bottom() - 16.;
        p.hline(line.x_range(), y, (2., ink));
        for x in [line.left(), line.right()] {
            p.vline(x, y - 10. ..=y + 10., (4., ink));
        }
        p.text(
            line.left_top(),
            Align2::LEFT_TOP,
            format!("{length:.0} mm vibrating"),
            FontId::proportional(14.),
            ink,
        );
        let mut pick = self.pluck * length;
        for (index, (d, name, color, enabled)) in [
            (&mut self.neck.distance, "Neck", AQUA, self.neck.kind != 0),
            (&mut pick, "Pluck", BLUE, true),
            (
                &mut self.bridge.distance,
                "Bridge",
                GOLD,
                self.bridge.kind != 0,
            ),
        ]
        .into_iter()
        .enumerate()
        {
            if !enabled {
                continue;
            }
            let x = line.right() - (*d / length).min(1.) * line.width();
            let center = pos2(x, y + [-7., 0., 7.][index]);
            let ink = trace_color(ui, color);
            let size = vec2(19., 17.);
            p.rect_filled(Rect::from_center_size(center, size), 3., ink);
            p.text(
                center,
                Align2::CENTER_CENTER,
                &name[..1],
                FontId::monospace(13.),
                if ui.visuals().dark_mode {
                    Color32::BLACK
                } else {
                    Color32::WHITE
                },
            );
            let label = format!("{name} {:.0}", *d);
            let res = ui
                .interact(
                    Rect::from_center_size(center, vec2(22., 16.)),
                    ui.scope_id().with(("pickup", index)),
                    Sense::drag(),
                )
                .on_hover_cursor(egui::CursorIcon::ResizeHorizontal);
            if let Some(pt) = res.interact_pointer_pos()
                && res.dragged()
            {
                *d = ((line.right() - pt.x) * length / line.width()).clamp(0., length);
                if index != 1 {
                    *d = d.clamp(5., 320.);
                }
            }
            res.on_hover_text(format!("{label} mm from bridge. Drag to move."));
        }
        if pick != self.pluck * length {
            self.pluck = (pick / length).clamp(0.01, 0.99);
        }
        p.text(
            line.right_top(),
            Align2::RIGHT_TOP,
            "Drag N, P or B   ·   distance from bridge (mm)",
            FontId::proportional(14.),
            ink,
        );
    }

    fn chart(&self, ui: &mut Ui, length: f32, hz: f32, reference: f32) {
        if hz > 20000. {
            ui.weak("Fundamental above 20 kHz");
            return;
        }
        let count = ((20000. / hz).floor() as usize).clamp(1, 48);
        let levels: Vec<_> = (1..=count)
            .map(|n| self.amplitude(n, length).abs())
            .collect();
        let max = levels.iter().copied().fold(0f32, f32::max);
        let (r, res) = graph(ui, ui.available_height().clamp(150., 640.));
        let p = ui.painter();
        let ink = ui.visuals().text_color();
        let font = FontId::monospace(12.);
        if max < 1e-5 {
            p.text(
                r.center(),
                Align2::CENTER_CENTER,
                "No pickup signal",
                font,
                ink,
            );
            return;
        }
        let chart = Rect::from_min_max(r.min + vec2(37., 30.), r.max - vec2(8., 22.));
        for db in [0, -20, -40, -60] {
            let y = chart.top() - db as f32 / 60. * chart.height();
            p.hline(chart.x_range(), y, (1., plot_grid(ui)));
            p.text(
                pos2(chart.left() - 6., y),
                Align2::RIGHT_CENTER,
                db,
                font.clone(),
                ink,
            );
        }
        let width = chart.width() / count as f32;
        let mut label = "Harmonics   ·   dB relative to strongest".to_owned();
        for (i, a) in levels.iter().enumerate() {
            let db = meter::db(a / max);
            let x = chart.left() + (i as f32 + 0.5) * width;
            let y = chart.top() - db.max(-60.) / 60. * chart.height();
            let n = i + 1;
            let freq = hz * n as f32;
            let midi = tuner::midi(freq, reference).round() as i32;
            let [red, green, blue] = spectrum::OCTAVE[midi.rem_euclid(12) as usize];
            let color = trace_color(ui, Color32::from_rgb(red, green, blue));
            let w = (width * 0.7).min(32.);
            p.rect_filled(
                Rect::from_min_max(pos2(x - w / 2., y), pos2(x + w / 2., chart.bottom())),
                2.,
                color,
            );
            if n == 1 || n % 4 == 0 || width > 23. {
                p.text(
                    pos2(x, chart.bottom() + 10.),
                    Align2::CENTER_CENTER,
                    n,
                    font.clone(),
                    ink,
                );
            }
            if res
                .hover_pos()
                .is_some_and(|pt| (pt.x - x).abs() < width / 2.)
            {
                label = format!("H{n}   {}   {freq:.1} Hz   {db:.1} dB", tuner::label(midi));
                p.vline(x, chart.y_range(), (1., ink));
            }
        }
        p.text(r.min + vec2(10., 6.), Align2::LEFT_TOP, label, font, ink);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn midpoint_pluck_and_pickup_each_reject_even_harmonics() {
        let mut rig = Rig {
            pluck: 0.5,
            ..Default::default()
        };
        assert!(rig.amplitude(1, 640.).abs() > 0.1);
        assert!(rig.amplitude(2, 640.).abs() < 1e-5);
        rig.pluck = 0.13;
        rig.neck.kind = 0;
        rig.bridge.distance = 160.;
        assert!(rig.amplitude(2, 640.).abs() > 0.1);
        assert!(rig.amplitude(2, 320.).abs() < 1e-5);
        rig.neck = rig.bridge.clone();
        rig.reverse = true;
        assert_eq!(rig.amplitude(1, 640.), 0.);
    }
}
