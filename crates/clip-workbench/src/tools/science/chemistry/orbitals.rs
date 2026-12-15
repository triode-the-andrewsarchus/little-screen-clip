//! Neutral configurations from the reference table. Ionic occupancies
//! illustrate outer-shell removal, not measured free-ion ground states.
use super::{ELEMENTS, LazyLock, maps::PHYSICAL, view};
use egui::{Align2, Color32, FontId, Rect, Sense, Ui, vec2};

const ORDER: [&str; 19] = [
    "1s", "2s", "2p", "3s", "3p", "4s", "3d", "4p", "5s", "4d", "5p", "6s", "4f", "5d", "6p", "7s",
    "5f", "6d", "7p",
];
type Filling = [u8; 19];
fn level(i: usize) -> usize {
    (ORDER[i].as_bytes()[0] - b'1') as usize
}
fn boxes(i: usize) -> u8 {
    match ORDER[i].as_bytes()[1] {
        b's' => 1,
        b'p' => 3,
        b'd' => 5,
        _ => 7,
    }
}
fn simple(mut n: usize) -> Filling {
    std::array::from_fn(|i| {
        let count = n.min(2 * boxes(i) as usize);
        n -= count;
        count as u8
    })
}
fn neutral(z: usize) -> Filling {
    let mut occ = [0; 19];
    for piece in PHYSICAL[z - 1].filling.split_whitespace() {
        if piece.starts_with('[') {
            let core = piece.trim_matches(['[', ']']);
            let index = ELEMENTS.iter().position(|e| e.symbol == core).unwrap();
            occ = simple(index + 1);
        } else {
            let i = ORDER.iter().position(|&o| piece.starts_with(o)).unwrap();
            occ[i] = piece[2..].parse().unwrap_or(1);
        }
    }
    occ
}
fn ion(mut occ: Filling, q: i32) -> Filling {
    for _ in 0..q.max(0) {
        if let Some(i) = (0..19)
            .filter(|&i| occ[i] > 0)
            .max_by_key(|&i| (level(i), boxes(i)))
        {
            occ[i] -= 1;
        }
    }
    for _ in 0..(-q).max(0) {
        if let Some(i) = (0..19).find(|&i| occ[i] < 2 * boxes(i)) {
            occ[i] += 1;
        }
    }
    occ
}
fn shells(f: &Filling) -> [u8; 7] {
    let mut out = [0; 7];
    for (i, &n) in f.iter().enumerate() {
        out[level(i)] += n;
    }
    out
}
struct Radius {
    z: usize,
    q: i32,
    pm: f32,
    coord: &'static str,
    spin: &'static str,
}
static RADII: LazyLock<Vec<Radius>> = LazyLock::new(|| {
    include_str!("data/radii.tsv")
        .lines()
        .map(|row| {
            let mut r = row.split('\t');
            Radius {
                z: r.next().unwrap().parse().unwrap(),
                q: r.next().unwrap().parse().unwrap(),
                pm: r.next().unwrap().parse().unwrap(),
                coord: r.next().unwrap(),
                spin: r.next().unwrap_or_default(),
            }
        })
        .collect()
});
fn charges(z: usize) -> Vec<i32> {
    let mut states: Vec<i32> = ELEMENTS[z - 1].properties[3]
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .chain(RADII.iter().filter(|r| r.z == z).map(|r| r.q))
        .filter(|&q| q != 0 && (0..=118).contains(&(z as i32 - q)))
        .collect();
    states.sort_unstable();
    states.dedup();
    states
}

#[derive(Default)]
pub(super) struct Panel {
    z: usize,
    q: i32,
}
impl Panel {
    pub fn show(&mut self, ui: &mut Ui, z: usize) {
        if self.z != z {
            self.z = z;
            self.q = 0;
        }
        let base = neutral(z);
        let standard = simple(z);
        let e = &ELEMENTS[z - 1];
        ui.horizontal_wrapped(|ui| {
            ui.label("Charge");
            ui.selectable_value(&mut self.q, 0, "0");
            for q in charges(z) {
                ui.selectable_value(&mut self.q, q, format!("{q:+}"));
            }
        });
        let f = ion(base, self.q);
        let n = shells(&f);
        ui.horizontal(|ui| {
            bohr(ui, e.symbol, n);
            ui.vertical(|ui| {
                ui.strong(format!("{} electrons", z as i32 - self.q));
                let counts = n
                    .iter()
                    .take_while(|&&c| c > 0)
                    .map(u8::to_string)
                    .collect::<Vec<_>>()
                    .join(" · ");
                if !counts.is_empty() {
                    ui.label(counts);
                }
                if self.q == 0 {
                    ui.weak(if e.orbitals.contains("predicted") {
                        "Predicted configuration"
                    } else {
                        "Neutral configuration"
                    });
                    ui.label(PHYSICAL[z - 1].filling);
                } else {
                    radius(ui, z, self.q);
                }
            });
        });
        ui.separator();
        ui.strong("Aufbau order");
        if base != standard {
            ui.colored_label(
                view::trace_color(ui, Color32::from_rgb(240, 179, 86)),
                "Amber · neutral filling exception",
            );
        }
        if self.q != 0 {
            ui.colored_label(ui.visuals().hyperlink_color, "Blue · changed with charge");
        }
        for (i, &count) in f.iter().enumerate() {
            if count == 0 && base[i] == 0 && standard[i] == 0 {
                continue;
            }
            let color = if count != base[i] {
                ui.visuals().hyperlink_color
            } else if base[i] != standard[i] {
                view::trace_color(ui, Color32::from_rgb(240, 179, 86))
            } else {
                ui.visuals().text_color()
            };
            orbital(ui, i, count, color);
        }
        ui.weak("Ion model removes electrons at the highest principal level first. Formal oxidation states can differ from free-ion charges. Shell spacing is schematic.");
    }
}
fn radius(ui: &mut Ui, z: usize, q: i32) {
    if let Some(r) = RADII.iter().find(|r| r.z == z && r.q == q) {
        ui.weak("Ionic radius");
        ui.strong(format!("{} pm", r.pm));
        ui.label(format!("Coord. {}  {}",r.coord,r.spin)).on_hover_text("Shannon effective radius. Octahedral and high-spin values preferred. HS means high spin, LS low spin.");
        let (rect, _) =
            ui.allocate_exact_size(vec2(ui.available_width().min(134.), 6.), Sense::hover());
        ui.painter().rect_filled(rect, 3., view::plot_grid(ui));
        ui.painter().rect_filled(
            Rect::from_min_size(rect.min, vec2(rect.width() * (r.pm / 225.).min(1.), 6.)),
            3.,
            ui.visuals().hyperlink_color,
        );
    } else {
        ui.weak("No ionic radius listed");
    }
}
fn bohr(ui: &mut Ui, symbol: &str, n: [u8; 7]) {
    let side = (ui.available_width() * 0.46).min(185.);
    let (r, _) = ui.allocate_exact_size(vec2(side, side), Sense::hover());
    let p = ui.painter();
    let outer = n.iter().rposition(|&v| v != 0);
    p.text(
        r.center(),
        Align2::CENTER_CENTER,
        symbol,
        FontId::proportional(15.),
        ui.visuals().text_color(),
    );
    let Some(outer) = outer else { return };
    for (i, &count) in n.iter().enumerate().take(outer + 1) {
        let radius = 15. + (r.width() / 2. - 19.) * (i + 1) as f32 / (outer + 1) as f32;
        let ring = view::plot_grid(ui).lerp_to_gamma(ui.visuals().text_color(), 0.26);
        p.circle_stroke(r.center(), radius, (1., ring));
        let color = if i == outer {
            ui.visuals().hyperlink_color
        } else {
            ui.visuals().text_color()
        };
        for k in 0..count {
            let angle = std::f32::consts::TAU * k as f32 / count as f32 + i as f32 * 0.51;
            p.circle_filled(
                r.center() + egui::Vec2::angled(angle) * radius,
                if outer < 4 { 3.5 } else { 2.45 },
                color,
            );
        }
    }
}
fn orbital(ui: &mut Ui, i: usize, count: u8, color: Color32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 21.), Sense::hover());
    let p = ui.painter();
    let text = |x, t: &str| {
        p.text(
            r.left_center() + vec2(x, 0.),
            Align2::CENTER_CENTER,
            t,
            FontId::monospace(14.),
            color,
        );
    };
    text(21., &format!("{}{}", ORDER[i], count));
    for k in 0..boxes(i) {
        let x = 63. + k as f32 * 30.;
        let b = Rect::from_center_size(r.left_center() + vec2(x, 0.), vec2(27., 21.));
        p.rect_filled(b, 3., view::plot_bg(ui));
        text(
            x,
            if count > k + boxes(i) {
                "↑↓"
            } else if count > k {
                "↑"
            } else {
                ""
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn electron_mass_balance_and_exceptions() {
        for z in 1..=118 {
            let f = neutral(z);
            assert_eq!(f.iter().sum::<u8>() as usize, z);
            for q in charges(z) {
                assert_eq!(i32::from(ion(f, q).iter().sum::<u8>()), z as i32 - q);
            }
            assert!(f.iter().enumerate().all(|(i, n)| *n <= 2 * boxes(i)));
        }
        for z in [24, 29, 46] {
            assert_ne!(simple(z), neutral(z));
        }
        assert_eq!(shells(&ion(neutral(26), 3)), [2, 8, 13, 0, 0, 0, 0]);
        assert_eq!(shells(&ion(neutral(8), -2)), [2, 8, 0, 0, 0, 0, 0]);
    }
}
