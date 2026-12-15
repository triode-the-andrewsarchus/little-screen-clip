//! Ground states only. Keep mass, abundances and decay labels together so
//! the formula envelope and the nuclide inspector agree.
use super::{ELEMENTS, LazyLock, value, view};
use egui::{Color32, Rect, Sense, Ui, vec2};

pub(crate) struct Isotope {
    pub a: usize,
    pub mass: f64,
    /// Natural atom fraction, zero if no abundance is listed.
    pub abundance: f64,
    lifetime: &'static str,
    modes: &'static str,
}
static DATA: LazyLock<[Vec<Isotope>; 118]> = LazyLock::new(|| {
    let mut data: [Vec<Isotope>; 118] = std::array::from_fn(|_| Vec::new());
    for line in include_str!("data/isotopes.tsv").lines() {
        let mut fields = line.split('\t');
        let z: usize = fields.next().unwrap().parse().unwrap();
        data[z - 1].push(Isotope {
            a: fields.next().unwrap().parse().unwrap(),
            mass: fields.next().unwrap().parse().unwrap(),
            abundance: fields.next().unwrap().parse::<f64>().unwrap_or_default() / 100.,
            lifetime: fields.next().unwrap(),
            modes: fields.next().unwrap_or_default(),
        });
    }
    data
});

pub(crate) fn isotopes(z: usize) -> &'static [Isotope] {
    &DATA[z - 1]
}

fn find(z: usize, a: usize) -> Option<&'static Isotope> {
    DATA.get(z.checked_sub(1)?)?.iter().find(|n| n.a == a)
}

fn preferred(z: usize) -> usize {
    let natural = isotopes(z)
        .iter()
        .max_by(|a, b| a.abundance.total_cmp(&b.abundance))
        .unwrap();
    if natural.abundance > 0. {
        return natural.a;
    }
    let target = ELEMENTS[z - 1].weight();
    isotopes(z)
        .iter()
        .min_by(|a, b| (a.mass - target).abs().total_cmp(&(b.mass - target).abs()))
        .unwrap()
        .a
}
fn mode(name: &str) -> &str {
    match name {
        "A" => "α",
        "B-" => "β−",
        "B+" | "e+" => "β+",
        "2B-" => "2β−",
        "2B+" => "2β+",
        "EC+B+" => "EC/β+",
        "B-n" => "β−n",
        "B+p" => "β+p",
        _ => name,
    }
}
fn next(z: usize, n: &Isotope) -> Option<(usize, &'static Isotope)> {
    let (dz, da) = match n.modes.split(',').next()? {
        "A" => (-2, -4),
        "B-" => (1, 0),
        "B+" | "EC" | "EC+B+" | "e+" => (-1, 0),
        "2B-" => (2, 0),
        "2B+" => (-2, 0),
        "p" => (-1, -1),
        "n" => (0, -1),
        "B-n" => (1, -1),
        "B+p" => (-2, -1),
        _ => return None,
    };
    let z = z.checked_add_signed(dz)?;
    Some((z, find(z, n.a.checked_add_signed(da)?)?))
}

fn defect(z: usize, n: &Isotope) -> f64 {
    // Using neutral H cancels the electron rest masses. Atomic binding
    // energy corrections are omitted, as in textbook mass-defect estimates.
    z as f64 * 1.007825031898 + (n.a - z) as f64 * 1.00866491606 - n.mass
}

#[derive(Default)]
pub(super) struct Panel {
    z: usize,
    a: usize,
    all: bool,
}

impl Panel {
    pub fn show(&mut self, ui: &mut Ui, z: usize) -> Option<usize> {
        self.select(z);
        self.strip(ui, z);
        let n = find(z, self.a)?;
        ui.horizontal_wrapped(|ui| {
            ui.heading(format!("{}-{}", ELEMENTS[z - 1].symbol, self.a));
            ui.weak(format!("{z} protons · {} neutrons", n.a - z));
        });
        value(ui, "Atomic mass", format!("{:.9} u", n.mass));
        value(ui, "Half-life", n.lifetime);
        if !n.modes.is_empty() {
            value(
                ui,
                "Decay",
                n.modes.split(',').map(mode).collect::<Vec<_>>().join(" · "),
            );
        }
        let dm = defect(z, n);
        value(ui, "Mass defect", format!("{dm:.7} u"));
        value(
            ui,
            "Binding energy",
            format!("{:.3} MeV", dm * 931.49410242),
        );
        value(
            ui,
            "Per nucleon",
            format!("{:.3} MeV", dm * 931.49410242 / n.a as f64),
        );
        let jump = chain(ui, z, n);
        self.table(ui, z);
        if let Some((to, a)) = jump {
            self.z = to;
            self.a = a;
            return Some(to);
        }
        None
    }
    fn select(&mut self, z: usize) {
        if self.z != z {
            self.a = preferred(z);
            self.z = z;
            self.all = isotopes(z).iter().all(|i| i.abundance == 0.);
        }
    }
    fn strip(&mut self, ui: &mut Ui, z: usize) {
        let row = isotopes(z);
        let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), 46.), Sense::click());
        let step = r.width() / row.len() as f32;
        let hovered = response
            .hover_pos()
            .map(|p| ((p.x - r.left()) / step) as usize);
        for (i, n) in row.iter().enumerate() {
            let h = 10. + n.abundance.sqrt() as f32 * 29.;
            let left = r.left() + i as f32 * step;
            let rect = Rect::from_min_max(
                egui::pos2(left, r.bottom() - h),
                egui::pos2(left + step * 0.89, r.bottom()),
            );
            let color = if n.a == self.a {
                ui.visuals().hyperlink_color
            } else if n.abundance > 0. {
                view::trace_color(ui, Color32::from_rgb(80, 203, 151))
            } else {
                ui.visuals().weak_text_color()
            };
            ui.painter().rect_filled(rect, 1., color);
            if Some(i) == hovered {
                ui.painter().line_segment(
                    [rect.center_top(), egui::pos2(rect.center().x, r.top())],
                    (1., color),
                );
                if response.clicked() {
                    self.a = n.a;
                }
            }
        }
        if let Some(n) = hovered.and_then(|i| row.get(i)) {
            response.on_hover_text_at_pointer(format!(
                "{}-{} · {}\n{}",
                ELEMENTS[z - 1].symbol,
                n.a,
                n.lifetime,
                abundance(n)
            ));
        }
        ui.weak(format!(
            "Mass number {}–{} · height ∝ √abundance",
            row[0].a,
            row.last().unwrap().a
        ));
    }
    fn table(&mut self, ui: &mut Ui, z: usize) {
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.strong("Isotopes");
            ui.checkbox(
                &mut self.all,
                format!("All {} ground states", isotopes(z).len()),
            );
        });
        egui::Grid::new("nuclides").striped(true).show(ui, |ui| {
            for label in ["Mass", "Abundance", "Half-life", "Mode"] {
                ui.weak(label);
            }
            ui.end_row();
            let current = self.a;
            for n in isotopes(z)
                .iter()
                .filter(|n| self.all || n.abundance > 0. || n.a == current)
            {
                ui.selectable_value(&mut self.a, n.a, n.a.to_string());
                ui.label(abundance(n));
                ui.label(n.lifetime);
                ui.label(mode(n.modes.split(',').next().unwrap_or_default()));
                ui.end_row();
            }
        });
    }
}
fn abundance(n: &Isotope) -> String {
    if n.abundance > 0. {
        format!("{}%", (n.abundance * 1e8).round() / 1e6)
    } else {
        "—".into()
    }
}
fn chain(ui: &mut Ui, mut z: usize, mut n: &'static Isotope) -> Option<(usize, usize)> {
    next(z, n)?;
    ui.separator();
    ui.strong("Decay path").on_hover_text("One listed route through ground states. Minor branches and metastable intermediates are omitted. EC means electron capture.");
    let mut jump = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().interact_size.y = 23.;
        for _ in 0..24 {
            if ui
                .button(format!("{}-{}", ELEMENTS[z - 1].symbol, n.a))
                .on_hover_text(n.lifetime)
                .clicked()
            {
                jump = Some((z, n.a));
            }
            let Some(pair) = next(z, n) else { break };
            ui.weak(format!("{} →", mode(n.modes.split(',').next().unwrap())));
            (z, n) = pair;
        }
    });
    jump
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn uranium_chain_reaches_stable_lead() {
        let mut z = 92;
        let mut n = find(z, 238).unwrap();
        for _ in 0..14 {
            (z, n) = next(z, n).unwrap();
        }
        assert_eq!((z, n.a, n.lifetime), (82, 206, "Stable"));
    }
    #[test]
    fn natural_fractions_and_binding_agree() {
        for z in 1..=118 {
            assert!(find(z, preferred(z)).is_some());
            for n in isotopes(z) {
                if n.lifetime == "Stable" {
                    assert!(n.abundance > 0. && n.modes.is_empty());
                }
            }
            let sum = isotopes(z).iter().map(|i| i.abundance).sum::<f64>();
            assert!(sum == 0. || (sum - 1.).abs() < 0.002, "{z} {sum}");
        }
        assert!((defect(26, find(26, 56).unwrap()) * 931.494 / 56. - 8.79).abs() < 0.01);
    }
}
