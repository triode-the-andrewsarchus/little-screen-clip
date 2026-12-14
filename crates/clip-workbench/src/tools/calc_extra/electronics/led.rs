//! Series LED design from a specified forward drop or a typical I–V curve.
use super::Scrub;
use super::{Axis, Graph, Ui, bracket, input, reading, room, row, unit, view, warn};
use egui::{Color32, Stroke};

// Kingbright, page 3 of each linked datasheet, Ta = 25 °C. Approximate
// readings digitized from the plotted axes, rounded to 10 mV. Characterize
// only the shared interval, including during resistor rounding. These are
// typical devices, not worst cases. The colors are labels, not spectra.
const MA: [f64; 10] = [1., 2., 3., 5., 7.5, 10., 12.5, 15., 17.5, 20.];
struct Die {
    name: &'static str,
    part: &'static str,
    ink: Color32,
    vf: [f64; MA.len()],
}
const RGB: &str = "WP154A4SUREQBFZGC"; // DSAJ8687, V.11A
#[expect(
    clippy::approx_constant,
    reason = "3.14 volts is a sampled forward drop"
)]
const DIES: &[Die] = &[
    Die {
        name: "Red",
        part: RGB,
        ink: Color32::from_rgb(244, 81, 79),
        vf: [1.70, 1.75, 1.78, 1.82, 1.83, 1.85, 1.86, 1.87, 1.89, 1.90],
    },
    Die {
        name: "Orange",
        part: "WP7113SEC",
        ink: Color32::from_rgb(245, 126, 36), // DSAF2420, V.9A
        vf: [1.77, 1.83, 1.85, 1.88, 1.91, 1.93, 1.96, 1.97, 1.99, 2.00],
    },
    Die {
        name: "Yellow",
        part: "WP7113SYCK",
        ink: Color32::from_rgb(237, 197, 33), // DSAF6187, V.12B
        vf: [1.80, 1.83, 1.86, 1.89, 1.92, 1.94, 1.96, 1.98, 1.99, 2.00],
    },
    Die {
        name: "Green",
        part: RGB,
        ink: Color32::from_rgb(34, 180, 108),
        vf: [2.51, 2.62, 2.69, 2.82, 2.91, 2.98, 3.07, 3.14, 3.21, 3.29],
    },
    Die {
        name: "Blue",
        part: RGB,
        ink: Color32::from_rgb(61, 139, 253),
        vf: [2.56, 2.65, 2.70, 2.81, 2.90, 2.99, 3.08, 3.16, 3.23, 3.29],
    },
    Die {
        name: "White",
        part: "WP7113VW1C",
        ink: Color32::WHITE, // DSAJ9217, V.7B
        vf: [2.56, 2.65, 2.71, 2.81, 2.90, 2.99, 3.08, 3.16, 3.23, 3.29],
    },
];
const CUSTOM: usize = DIES.len();
fn forward(die: usize, ma: f64) -> Option<f64> {
    if !(1.0..=20.).contains(&ma) {
        return None;
    }
    let i = MA.partition_point(|i| *i < ma).max(1);
    let t = (ma - MA[i - 1]) / (MA[i] - MA[i - 1]);
    let v = DIES.get(die)?.vf;
    Some(v[i - 1] + t * (v[i] - v[i - 1]))
}
struct Design {
    volts: f64,
    count: f64,
    ma: f64,
    vf: f64,
    resistor: f64,
    ideal: f64,
}
impl Design {
    fn new(volts: f64, count: u32, ma: f64, vf: f64) -> Option<Self> {
        let count = f64::from(count);
        let ideal = (volts - vf * count) * 1000. / ma;
        if ideal <= 0. {
            return None;
        }
        Some(Self {
            volts,
            count,
            ma,
            vf,
            resistor: bracket(ideal, 1).1,
            ideal,
        })
    }
    fn current(&self, drop: f64) -> f64 {
        (self.volts - self.count * drop) * 1000. / self.resistor
    }
    fn operating_point(&self, die: usize) -> Option<f64> {
        if die == CUSTOM {
            return Some(self.current(self.vf));
        }
        // Intersect each linear segment with I = (Vs − N Vf) / R.
        for i in 1..MA.len() {
            let a = self.current(DIES[die].vf[i - 1]) - MA[i - 1];
            let b = self.current(DIES[die].vf[i]) - MA[i];
            if a >= -1e-10 && b <= 1e-10 {
                return Some((MA[i - 1] + a * (MA[i] - MA[i - 1]) / (a - b)).clamp(1., 20.));
            }
        }
        None
    }
    fn results(&self, ui: &mut Ui, die: usize) {
        reading(ui, "E24 at or above", unit(self.resistor, "Ω"));
        row(ui, "Ideal resistor", unit(self.ideal, "Ω"));
        row(ui, "Vf at target", format!("{:.3} V per LED", self.vf));
        if self.count > 1. {
            row(ui, "Total drop", unit(self.vf * self.count, "V"));
        }
        if let Some(ma) = self.operating_point(die) {
            row(ui, "E24 current", format!("≈ {ma:.2} mA"));
            row(
                ui,
                "Resistor power",
                unit((ma / 1000.).powi(2) * self.resistor, "W"),
            );
        } else {
            ui.weak("E24 current is below the 1 mA model limit.");
        }
    }
    fn schematic(&self, ui: &mut Ui, die: usize, height: f32) {
        use egui::{Align2, FontId, Rect, Sense, StrokeKind, pos2, vec2};
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let p = ui.painter_at(r);
        p.rect_filled(r, 6., view::plot_bg(ui));
        let ink = ui.visuals().text_color();
        let wire = Stroke::new(2., ink);
        let color = DIES
            .get(die)
            .map(|d| view::trace_color(ui, d.ink))
            .unwrap_or(ink);
        let y = r.center().y;
        let start = r.left() + 64.;
        let end = r.right() - 62.;
        let led = r.left() + 0.68 * r.width();
        let resistor = r.left() + 0.3 * r.width();
        p.hline(start..=end, y, wire);
        for x in [start, end] {
            p.circle_filled(pos2(x, y), 4., ink);
        }
        let part = Rect::from_center_size(pos2(resistor, y), vec2(72., 22.));
        p.rect(part, 0., view::plot_bg(ui), wire, StrokeKind::Middle);
        p.add(egui::Shape::convex_polygon(
            vec![
                pos2(led - 15., y - 17.),
                pos2(led + 15., y),
                pos2(led - 15., y + 17.),
            ],
            color,
            Stroke::NONE,
        ));
        p.vline(led + 15., y - 17.0..=y + 17., Stroke::new(3., color));
        for off in [0., 13.] {
            p.arrow(
                pos2(led - 13. + off, y - 21.),
                vec2(18., -16.),
                Stroke::new(1.7, color),
            );
        }
        let label = |x, y, v| {
            p.text(
                pos2(x, y),
                Align2::CENTER_CENTER,
                v,
                FontId::monospace(15.),
                ink,
            )
        };
        label(start, y - 27., unit(self.volts, "V"));
        label(end, y - 27., "0 V".into());
        label(resistor, y + 32., unit(self.resistor, "Ω"));
        label(led, y + 32., format!("{} × LED", self.count));
    }
    fn graph(design: Option<&Self>, ui: &mut Ui, h: f32, die: usize) -> Option<f64> {
        let ink = view::trace_color(ui, DIES[die].ink);
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(
                ink,
                format!(
                    "{}  {:.2}–{:.2} V",
                    DIES[die].name, DIES[die].vf[0], DIES[die].vf[9]
                ),
            );
            ui.strong("╌  E24 load line");
            ui.colored_label(ui.visuals().warn_fg_color, "○  Operating point");
        });
        let g = Graph::new(
            ui,
            h,
            Axis::linear(1.5, 3.5, "V"),
            Axis::linear(0., 20., "mA"),
            Scrub::Vertical,
        );
        for i in (0..DIES.len()).filter(|i| *i != die).chain([die]) {
            let color = view::trace_color(ui, DIES[i].ink);
            let stroke = if i == die {
                Stroke::new(3.5, color)
            } else {
                Stroke::new(1.5, color.gamma_multiply(0.38))
            };
            g.line(DIES[i].vf.into_iter().zip(MA), stroke);
        }
        if let Some(d) = design {
            let left = d.current(1.5).min(20.);
            let right = d.current(3.5).max(0.);
            if left >= right {
                let ends = [left, right].map(|ma| {
                    let v = (d.volts - ma * 0.001 * d.resistor) / d.count;
                    (v.clamp(1.5, 3.5), ma)
                });
                g.dashed(ends, Stroke::new(1.9, ui.visuals().text_color()));
            }
            g.mark(d.vf, d.ma, ink);
            if let Some(ma) = d.operating_point(die)
                && let Some(v) = forward(die, ma)
            {
                g.ring(v, ma, ui.visuals().warn_fg_color, view::plot_bg(ui));
            }
        }
        if let Some(ma) = g.hover_y
            && let Some(v) = forward(die, ma)
        {
            ui.monospace(format!("{ma:.2} mA   →   {v:.2} V per LED"));
            g.mark(v, ma, ink);
        } else {
            ui.weak("Forward voltage per LED  ·  Drag vertically to set target current.");
        }
        g.drag
    }
}
pub(super) struct Led {
    die: usize,
    supply: String,
    drop: String,
    current: String,
    count: u32,
}
impl Default for Led {
    fn default() -> Self {
        Self {
            die: 0,
            supply: "5".into(),
            drop: "2.1".into(),
            current: "15".into(),
            count: 1,
        }
    }
}
fn presets(ui: &mut Ui, label: &str, value: &mut String, steps: &[&str]) {
    ui.horizontal_wrapped(|ui| {
        ui.label(label);
        for &s in steps {
            if ui.selectable_label(value == s, s).clicked() {
                *value = s.to_string();
            }
        }
    });
}
fn milliamps(text: &str) -> Option<f64> {
    let s = text.trim();
    if s.ends_with('A') || s.ends_with(['m', 'u', 'µ', 'μ']) {
        super::quantity(s, "A").map(|a| a * 1000.)
    } else {
        super::quantity(s, "mA")
    }
}
impl Led {
    fn inputs(&mut self, ui: &mut Ui) -> Result<Design, &'static str> {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            ui.spacing_mut().button_padding.x = 5.;
            for (i, d) in DIES.iter().enumerate() {
                let label = egui::RichText::new(d.name);
                let button = egui::Button::selectable(self.die == i, label);
                let response = ui.add(button);
                let line = response.rect.shrink2(egui::vec2(3., 2.));
                ui.painter()
                    .hline(line.x_range(), line.bottom(), Stroke::new(3., d.ink));
                if response
                    .on_hover_text(format!("Kingbright {}", d.part))
                    .clicked()
                {
                    self.die = i;
                }
            }
            ui.selectable_value(&mut self.die, CUSTOM, "Custom Vf");
        });
        let volts = input(ui, "Supply", &mut self.supply, "V");
        presets(
            ui,
            "Volts",
            &mut self.supply,
            &["3.3", "5", "9", "12", "24"],
        );
        super::field(ui, "Target (mA)", &mut self.current);
        presets(
            ui,
            "mA",
            &mut self.current,
            &["1", "2", "5", "10", "15", "20"],
        );
        ui.horizontal(|ui| {
            ui.label("LEDs in series");
            ui.add(egui::DragValue::new(&mut self.count).range(1..=100));
        });
        let custom = if self.die == CUSTOM {
            input(ui, "Vf per LED", &mut self.drop, "V")
        } else {
            None
        };
        let volts = volts.ok_or("Enter a positive supply voltage.")?;
        let ma = milliamps(&self.current).ok_or("Enter a positive target current in mA.")?;
        let vf = if self.die == CUSTOM {
            custom.ok_or("Enter the forward voltage of one LED.")?
        } else {
            forward(self.die, ma)
                .ok_or("The curves cover 1–20 mA. For other currents, use Custom Vf.")?
        };
        Design::new(volts, self.count, ma, vf)
            .ok_or("Supply must exceed the total LED forward drop.")
    }
    fn custom_graph(ui: &mut Ui, h: f32, result: Option<&Design>) {
        ui.strong("Current vs. series resistance");
        if let Some(d) = result {
            let g = Graph::new(
                ui,
                h - 160.,
                Axis::decades(d.ideal, 1., "Ω"),
                Axis::decades(d.ma, 1., "mA"),
                Scrub::None,
            );
            g.trace(ui.visuals().hyperlink_color, |r| d.ma * d.ideal / r);
            g.mark(d.resistor, d.current(d.vf), ui.visuals().warn_fg_color);
            if let Some(r) = g.hover {
                ui.monospace(format!(
                    "{} → {}",
                    unit(r, "Ω"),
                    unit(d.ma * d.ideal / r / 1000., "A")
                ));
            }
        }
        ui.weak("Fixed forward voltage per LED. Use the datasheet value at your target current. No diode curve is assumed.");
    }
    pub(super) fn show(&mut self, ui: &mut Ui) {
        let h = room(ui);
        ui.columns(2, |cols| {
            let result = self.inputs(&mut cols[0]);
            cols[0].separator();
            match &result {
                Ok(d) => {
                    d.results(&mut cols[0], self.die);
                    let remaining = cols[0].clip_rect().bottom() - cols[0].cursor().top();
                    if remaining > 115. {
                        d.schematic(&mut cols[0], self.die, (remaining - 12.).min(225.));
                    }
                }
                Err(msg) => warn(&mut cols[0], msg),
            }
            let ui = &mut cols[1];
            let design = result.as_ref().ok();
            if self.die == CUSTOM {
                Self::custom_graph(ui, h, design);
            } else {
                if let Some(y) = Design::graph(design, ui, h - 188., self.die) {
                    self.current = super::number((y.clamp(1., 20.) * 10.).round() / 10.);
                }
                let part = DIES[self.die].part;
                ui.hyperlink_to(
                    format!("Kingbright {part}  ·  p. 3"),
                    format!("https://www.kingbrightusa.com/images/catalog/SPEC/{part}.pdf#page=3"),
                );
                ui.weak("Typical, 25 °C  ·  Interpolated from 1–20 mA. Actual parts vary.");
            }
            ui.weak("Check ratings, temperature and resistor tolerance.");
        });
    }
}
#[test]
fn operating_current_is_the_intersection() {
    for die in 0..DIES.len() {
        for ma in [2., 5., 11., 20.] {
            let d = Design::new(9., 2, ma, forward(die, ma).unwrap()).unwrap();
            let current = d.operating_point(die).unwrap();
            assert!(current <= ma + 1e-10);
            assert!((d.current(forward(die, current).unwrap()) - current).abs() < 1e-10);
        }
    }
    assert!(forward(0, 0.99).is_none() && forward(2, 21.).is_none());
    assert!(Design::new(3.3, 2, 10., 2.).is_none());
    assert!(
        Design::new(5., 1, 1., 1.7)
            .unwrap()
            .operating_point(0)
            .is_some()
    );
}

#[test]
fn explicit_and_implicit_current_units() {
    for s in ["15", "15m", "15 mA", "0.015A", "15000uA"] {
        assert!((milliamps(s).unwrap() - 15.).abs() < 1e-9);
    }
}

#[test]
fn all_published_curves_are_monotone_and_include_their_knots() {
    for (i, d) in DIES.iter().enumerate() {
        assert!(d.vf.windows(2).all(|w| w[0] < w[1]));
        for (m, v) in MA.into_iter().zip(d.vf) {
            assert_eq!(forward(i, m), Some(v));
        }
        assert!(forward(i, 0.99).is_none() && forward(i, 20.01).is_none());
    }
    assert!(forward(CUSTOM, 10.).is_none());
    assert_eq!(
        Design::new(5., 1, 10., 2.).unwrap().operating_point(CUSTOM),
        Some(10.)
    );
}
