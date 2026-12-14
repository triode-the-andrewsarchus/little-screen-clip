//! Each sector selects the quantities on the right-hand side of one equation.
use super::Scrub;
use super::{Axis, Electronics, Graph, Ui, choice, input, reading, room, unit, view, warn};
use egui::{Color32, FontId, Mesh, Pos2, Sense, Vec2, vec2};
use std::f32::consts::{FRAC_PI_4, FRAC_PI_6};

const SYMBOLS: [&str; 4] = ["V", "I", "R", "P"];
const LABELS: [&str; 4] = ["Voltage", "Current", "Resistance", "Power"];
const UNITS: [&str; 4] = ["V", "A", "Ω", "W"];
const PAIRS: [[usize; 2]; 6] = [[0, 1], [0, 2], [1, 2], [0, 3], [1, 3], [2, 3]];
const FORMULAS: [(&str, usize); 12] = [
    ("I × R", 2),
    ("P / I", 4),
    ("√(P R)", 5),
    ("V / R", 1),
    ("P / V", 3),
    ("√(P / R)", 5),
    ("V / I", 0),
    ("V² / P", 3),
    ("P / I²", 4),
    ("V × I", 0),
    ("V² / R", 1),
    ("I² × R", 2),
];

fn solve(pair: usize, x: f64, y: f64) -> [f64; 4] {
    let (v, i) = match pair {
        0 => (x, y),
        1 => (x, x / y),
        2 => (x * y, x),
        3 => (x, y / x),
        4 => (y / x, x),
        _ => ((x * y).sqrt(), (y / x).sqrt()),
    };
    [v, i, v / i, v * i]
}
fn hit(delta: Vec2, r: f32) -> Option<usize> {
    if !(0.21..=1.).contains(&(delta.length() / r)) {
        return None;
    }
    let angle = (delta.angle() + 3. * FRAC_PI_4).rem_euclid(std::f32::consts::TAU);
    Some(((angle / FRAC_PI_6) as usize).min(11))
}
fn radial(index: f32) -> Vec2 {
    Vec2::angled(index * FRAC_PI_6 - 3. * FRAC_PI_4)
}
fn sector(center: Pos2, r: f32, index: usize, ink: Color32) -> Mesh {
    let mut mesh = Mesh::default();
    for j in 0..=18 {
        let dir = radial(index as f32 + 0.012 + 0.976 * j as f32 / 18.) * r;
        mesh.colored_vertex(center + dir * 0.21, ink);
        mesh.colored_vertex(center + dir, ink);
        if j > 0 {
            let i = 2 * j;
            mesh.add_triangle(i - 2, i - 1, i);
            mesh.add_triangle(i - 1, i + 1, i);
        }
    }
    mesh
}

fn wheel(ui: &mut Ui, active: &mut usize, h: f32) {
    let w = ui.available_width();
    let r = (w.min(h) * 0.5 - 5.).min(338.);
    let (rect, response) = ui.allocate_exact_size(vec2(w, 2. * r + 10.), Sense::click());
    let c = rect.center();
    let hover = response.hover_pos().and_then(|p| hit(p - c, r));
    if let Some(i) = hover {
        if response.clicked() {
            *active = i;
        }
        response
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text(format!("{} = {}", LABELS[i / 3], FORMULAS[i].0));
    }
    let p = ui.painter();
    let colors = [
        (61, 170, 224),
        (237, 164, 32),
        (46, 185, 134),
        (196, 126, 223),
    ]
    .map(|(r, g, b)| view::trace_color(ui, Color32::from_rgb(r, g, b)));
    let bg = view::plot_bg(ui);
    let ink = ui.visuals().text_color();
    for (i, (formula, pair)) in FORMULAS.iter().enumerate() {
        let shade = colors[i / 3];
        let selected = i == *active;
        let linked = *pair == FORMULAS[*active].1;
        let strength = if selected {
            1.
        } else if hover == Some(i) {
            0.4
        } else if linked {
            0.31
        } else {
            0.13
        };
        p.add(egui::Shape::mesh(sector(
            c,
            r,
            i,
            bg.lerp_to_gamma(shade, strength),
        )));
        let pos = c + radial(i as f32 + 0.5) * r * 0.746;
        p.text(
            pos,
            egui::Align2::CENTER_CENTER,
            *formula,
            FontId::proportional((r * 0.076).clamp(12., 23.)),
            if selected { bg } else { ink },
        );
        if i % 3 == 1 {
            p.text(
                c + radial(i as f32 + 0.5) * r * 0.385,
                egui::Align2::CENTER_CENTER,
                SYMBOLS[i / 3],
                FontId::proportional(r * 0.145),
                if selected { bg } else { shade },
            );
        }
    }
    p.circle_filled(c, r * 0.193, bg);
    p.text(
        c,
        egui::Align2::CENTER_CENTER,
        SYMBOLS[*active / 3],
        FontId::proportional(r * 0.205),
        colors[*active / 3],
    );
}
impl Electronics {
    pub(super) fn ohm(&mut self, ui: &mut Ui) {
        let h = room(ui);
        ui.columns(2, |cols| {
            wheel(&mut cols[0], &mut self.wedge, h);
            let ui = &mut cols[1];
            ui.strong("Choose a formula on the wheel or select two known values");
            let mut pair = FORMULAS[self.wedge].1;
            choice(
                ui,
                &mut pair,
                &["V + I", "V + R", "I + R", "V + P", "I + P", "R + P"],
            );
            if pair != FORMULAS[self.wedge].1 {
                self.wedge = FORMULAS.iter().position(|(_, p)| *p == pair).unwrap();
            }
            let [a, b] = PAIRS[pair];
            let x = input(ui, LABELS[a], &mut self.values[a], UNITS[a]);
            let y = input(ui, LABELS[b], &mut self.values[b], UNITS[b]);
            let (Some(x), Some(y)) = (x, y) else {
                warn(
                    ui,
                    "Use positive DC values, including prefixes like 20m or 4k7.",
                );
                return;
            };
            let v = solve(pair, x, y);
            ui.separator();
            for i in std::iter::once(self.wedge)
                .chain((0..12).filter(|i| *i != self.wedge && FORMULAS[*i].1 == pair))
            {
                let k = i / 3;
                self.values[k] = v[k].to_string();
                reading(
                    ui,
                    &format!("{} = {} =", SYMBOLS[k], FORMULAS[i].0),
                    unit(v[k], UNITS[k]),
                );
            }
            ui.separator();
            ui.label(format!("Current vs. resistance at {}", unit(v[0], "V")));
            let graph = Graph::new(
                ui,
                (h - 325.).max(125.),
                Axis::decades(v[2], 1., "Ω"),
                Axis::decades(v[1], 1., "A"),
                Scrub::None,
            );
            graph.trace(ui.visuals().hyperlink_color, |r| v[0] / r);
            graph.mark(v[2], v[1], ui.visuals().warn_fg_color);
            if let Some(r) = graph.hover {
                ui.monospace(format!("{}  →  {}", unit(r, "Ω"), unit(v[0] / r, "A")));
            } else {
                ui.weak("Positive DC quantities  ·  SI prefixes accepted (20m, 4k7)");
            }
        });
    }
}
#[test]
fn all_wedges_select_the_correct_two_inputs() {
    let target = [5., 0.02, 250., 0.1];
    for (i, (_, pair)) in FORMULAS.iter().enumerate() {
        assert_eq!(hit(radial(i as f32 + 0.5) * 76., 100.), Some(i));
        let [a, b] = PAIRS[*pair];
        assert!(![a, b].contains(&(i / 3)));
        for (value, expected) in solve(*pair, target[a], target[b]).into_iter().zip(target) {
            assert!((value - expected).abs() < 1e-10);
        }
    }
    assert_eq!(hit(Vec2::ZERO, 100.), None);
}
