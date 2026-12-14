//! Unloaded RC filters and ideal component reactances.
use super::Scrub;
use super::{
    Axis, Electronics, Graph, TAU, Ui, choice, input, number, reading, room, row, unit, view, warn,
};
use egui::{Align2, FontId, Rect, Sense, Stroke, pos2, vec2};

struct Circuit {
    r: f64,
    c: f64,
    l: f64,
    f: f64,
}
impl Circuit {
    fn cutoff(&self) -> f64 {
        1. / (TAU * self.r * self.c)
    }
    fn resonance(&self) -> f64 {
        1. / (TAU * (self.l * self.c).sqrt())
    }
    fn gain(&self, f: f64, high: bool) -> f64 {
        let t = f / self.cutoff();
        let ratio = if high { t.recip() } else { t };
        -10. * (1. + ratio * ratio).log10()
    }
    fn phase(&self, f: f64, high: bool) -> f64 {
        let radians = (f / self.cutoff()).atan();
        if high {
            90. - radians.to_degrees()
        } else {
            -radians.to_degrees()
        }
    }
    fn reactance(&self, f: f64, coil: bool) -> f64 {
        if coil {
            TAU * f * self.l
        } else {
            1. / (TAU * f * self.c)
        }
    }
    fn graph(&self, ui: &mut Ui, h: f32, mode: usize) -> Option<f64> {
        let coil = mode == 2;
        let center = if coil {
            self.resonance()
        } else {
            self.cutoff()
        };
        let span = (self.f / center).log10().abs().ceil().max(2.);
        let x = Axis::decades(center, span, "Hz");
        let y = if coil {
            Axis::decades((self.l / self.c).sqrt(), span, "Ω")
        } else {
            Axis::linear(-20. * span, 0., "dB")
        };
        let primary = ui.visuals().hyperlink_color;
        let secondary = ui.visuals().warn_fg_color;
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(primary, ["Low-pass", "High-pass", "Capacitive |X|"][mode]);
            ui.colored_label(secondary, ["High-pass", "Low-pass", "Inductive |X|"][mode]);
            ui.weak("·  Drag to set frequency");
        });
        let g = Graph::new(ui, h, x, y, Scrub::Horizontal);
        let trace = |f, second| {
            if coil {
                self.reactance(f, second)
            } else {
                self.gain(f, second ^ (mode == 1))
            }
        };
        for (second, ink) in [(true, secondary), (false, primary)] {
            g.trace(ink, |f| trace(f, second));
            g.mark(self.f, trace(self.f, second), ink);
        }
        g.cursor(self.f, ui.visuals().text_color());
        if let Some(f) = g.hover {
            let val = |second| {
                if coil {
                    unit(trace(f, second), "Ω")
                } else {
                    format!("{:.2} dB", trace(f, second))
                }
            };
            ui.monospace(format!(
                "{}   {}   {}",
                unit(f, "Hz"),
                val(false),
                val(true)
            ));
        } else if coil {
            ui.weak("LC resonance occurs where the two reactance magnitudes match.");
        } else {
            ui.weak("At cutoff both curves meet at −3.01 dB. Ideal unloaded outputs.");
        }
        g.drag
    }
    fn phase_plot(&self, ui: &mut Ui, h: f32, high: bool) {
        ui.add_space(8.);
        ui.strong("Phase shift vs. frequency");
        let center = self.cutoff();
        let span = (self.f / center).log10().abs().ceil().max(2.);
        let y = if high {
            Axis::linear(0., 90., "°")
        } else {
            Axis::linear(-90., 0., "°")
        };
        let graph = Graph::new(ui, h, Axis::decades(center, span, "Hz"), y, Scrub::None);
        graph.trace(ui.visuals().hyperlink_color, |f| self.phase(f, high));
        graph.mark(self.f, self.phase(self.f, high), ui.visuals().warn_fg_color);
        if let Some(f) = graph.hover {
            ui.monospace(format!("{}   {:.2}°", unit(f, "Hz"), self.phase(f, high)));
        }
    }
    fn readouts(&self, ui: &mut Ui, mode: usize) {
        if mode == 2 {
            reading(ui, "LC resonance", unit(self.resonance(), "Hz"));
            row(
                ui,
                "Capacitive |X|",
                unit(self.reactance(self.f, false), "Ω"),
            );
            row(ui, "Inductive |X|", unit(self.reactance(self.f, true), "Ω"));
            row(
                ui,
                "Series X",
                unit(
                    if self.f == self.resonance() {
                        0.
                    } else {
                        self.reactance(self.f, true) - self.reactance(self.f, false)
                    },
                    "Ω",
                ),
            );
        } else {
            reading(ui, "RC cutoff", unit(self.cutoff(), "Hz"));
            row(ui, "Time constant", unit(self.r * self.c, "s"));
            row(
                ui,
                "Gain",
                format!("{:.3} dB", self.gain(self.f, mode == 1)),
            );
            row(
                ui,
                "Phase",
                format!("{:.2}°", self.phase(self.f, mode == 1)),
            );
        }
    }
}

fn schematic(ui: &mut Ui, mode: usize, h: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let p = ui.painter_at(r);
    p.rect_filled(r, 6., view::plot_bg(ui));
    let wire = Stroke::new(2., ui.visuals().text_color());
    let accent = Stroke::new(2.6, ui.visuals().hyperlink_color);
    let x = r.left() + 60.;
    let y = r.top() + h * 0.26;
    let x2 = r.right() - 63.;
    let xmid = (x + x2) * 0.5;
    let y2 = r.bottom() - h * 0.17;
    let tap = x + (x2 - x) * 0.73;
    let mid = (y + y2) * 0.5;
    let label = |x, y, s| {
        p.text(
            pos2(x, y),
            Align2::CENTER_CENTER,
            s,
            FontId::monospace(16.),
            wire.color,
        )
    };
    p.hline(x..=x2, y, wire);
    if mode == 2 {
        label(x - 21., y, "A");
        label(x2 + 20., y, "B");
        let a = xmid - 65.;
        let b = xmid + 65.;
        p.rect_filled(
            Rect::from_center_size(pos2(a, y), vec2(80., 7.)),
            0.,
            view::plot_bg(ui),
        );
        let coil = (0..=80)
            .map(|i| {
                let t = i as f32 / 20.;
                pos2(
                    a - 40. + t * 20.,
                    y - 15. * (t * std::f32::consts::PI).sin().abs(),
                )
            })
            .collect();
        p.add(egui::Shape::line(coil, accent));
        label(a, y + 26., "L");
        label(b, y + 26., "C");
        capacitor(ui, pos2(b, y), false, accent);
        label(xmid, y2, "X = 2πfL − 1/(2πfC)");
    } else {
        label(x - 25., y, "In");
        label(x2 + 26., y, "Out");
        let inline = pos2((x + tap) * 0.5, y);
        let shunt = pos2(tap, mid);
        p.vline(tap, y..=y2, wire);
        p.circle_filled(pos2(tap, y), 4., wire.color);
        for (i, w) in [16., 10., 5.].into_iter().enumerate() {
            p.hline(tap - w..=tap + w, y2 + i as f32 * 5., wire);
        }
        let high = mode == 1;
        let (res, cap, size) = if high {
            (shunt, inline, vec2(17., 42.))
        } else {
            (inline, shunt, vec2(60., 18.))
        };
        p.rect(
            Rect::from_center_size(res, size),
            0.,
            view::plot_bg(ui),
            accent,
            egui::StrokeKind::Middle,
        );
        capacitor(ui, cap, !high, accent);
        label(inline.x, y - 29., if high { "C" } else { "R" });
        label(tap + 34., mid, if high { "R" } else { "C" });
        label(inline.x, y2, "fc = 1/(2πRC)");
    }
    for a in [x, x2] {
        p.circle_filled(pos2(a, y), 4., wire.color);
    }
}
fn capacitor(ui: &Ui, at: egui::Pos2, vertical: bool, ink: Stroke) {
    let p = ui.painter();
    p.rect_filled(
        Rect::from_center_size(at, vec2(11., 11.)),
        0.,
        view::plot_bg(ui),
    );
    for d in [-5., 5.] {
        if vertical {
            p.hline(at.x - 18.0..=at.x + 18., at.y + d, ink);
        } else {
            p.vline(at.x + d, at.y - 18.0..=at.y + 18., ink);
        }
    }
}
impl Electronics {
    pub(super) fn reactance(&mut self, ui: &mut Ui) {
        let h = room(ui);
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            choice(
                ui,
                &mut self.response,
                &["RC low-pass", "RC high-pass", "LC reactance"],
            );
            let mode = self.response;
            let [r, c, l, f] = &mut self.rc;
            let r = if mode == 2 {
                Some(1.)
            } else {
                input(ui, "Resistance", r, "Ω")
            };
            let c = input(ui, "Capacitance", c, "F");
            let l = if mode == 2 {
                input(ui, "Inductance", l, "H")
            } else {
                Some(1.)
            };
            let freq = input(ui, "Frequency", f, "Hz");
            ui.weak("SI notation   ·   4k7 Ω   ·   100n F   ·   1m H   ·   10k Hz");
            ui.separator();
            let (Some(r), Some(c), Some(l), Some(freq)) = (r, c, l, freq) else {
                warn(ui, "Enter a positive quantity in each field.");
                return;
            };
            let circuit = Circuit { r, c, l, f: freq };
            circuit.readouts(ui, mode);
            if ui
                .button(if mode == 2 {
                    "Set frequency to resonance"
                } else {
                    "Set frequency to cutoff"
                })
                .clicked()
            {
                *f = if mode == 2 {
                    circuit.resonance()
                } else {
                    circuit.cutoff()
                }
                .to_string();
            }
            if h > 580. && mode != 2 {
                circuit.phase_plot(ui, h - 449., mode == 1);
            }
            let ui = &mut cols[1];
            let diagram = (h * 0.34).max(145.);
            schematic(ui, mode, diagram);
            ui.add_space(6.);
            if let Some(drag) = circuit.graph(ui, h - diagram - 90., mode) {
                *f = number(drag.clamp(1e-18, 1e18));
            }
        });
    }
}
#[test]
fn cutoff_phase_and_reactance() {
    let c = Circuit {
        r: 1000.,
        l: 0.001,
        c: 1e-6,
        f: 60.,
    };
    for high in [false, true] {
        assert!((c.gain(c.cutoff(), high) + 3.0102999566).abs() < 1e-9);
        assert!((c.phase(c.cutoff(), high).abs() - 45.).abs() < 1e-9);
    }
    assert!((c.reactance(c.resonance(), true) - c.reactance(c.resonance(), false)).abs() < 1e-9);
}
