use super::super::controls::reset_field;
use super::{
    super::{Project, V, light::Stokes},
    train::{Surface, Train, pupil_sample},
};
use super::{plots::GOLD, view};
use egui::{Color32, Rect, Sense, Shape, Ui, pos2, vec2};
use serde::{Deserialize, Serialize};
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(in super::super) struct Stray {
    pub active: bool,
    pub scatter: f64,
    pub barrel: f64,
    pub boost: f64,
    pub only: Option<[usize; 2]>,
}
impl Default for Stray {
    fn default() -> Self {
        Self {
            active: false,
            scatter: 0.,
            barrel: 0.,
            boost: 1.,
            only: None,
        }
    }
}
impl Stray {
    pub fn valid(&self) -> bool {
        (0.0..=0.5).contains(&self.scatter)
            && (0.0..=0.5).contains(&self.barrel)
            && (1.0..=2000.).contains(&self.boost)
    }
    pub fn controls(&mut self, ui: &mut Ui) {
        let d = Self::default();
        ui.strong("Stray light");
        ui.checkbox(&mut self.active, "Trace double reflections");
        reset_field(
            ui,
            "Ghost gain",
            &mut self.boost,
            d.boost,
            1.0..=2000.,
            "×",
            1.,
        );
        reset_field(
            ui,
            "Surface scatter",
            &mut self.scatter,
            d.scatter,
            0.0..=0.5,
            "",
            0.001,
        );
        reset_field(
            ui,
            "Barrel return",
            &mut self.barrel,
            d.barrel,
            0.0..=0.5,
            "",
            0.001,
        );
        ui.weak("Gain 1× uses Fresnel power. Scatter and wall return are diffuse approximations.");
        ui.separator();
    }
    pub fn diffuse(&self, out: &mut [f32], width: usize) {
        if self.scatter == 0. && self.barrel == 0. {
            return;
        }
        let h = out.len() / width;
        let mut rows = vec![0.; h];
        let mut cols = vec![0.; width];
        for (y, row) in out.chunks(width).enumerate() {
            for (x, &v) in row.iter().enumerate() {
                rows[y] += v / width as f32;
                cols[x] += v / h as f32;
            }
        }
        let mean = rows.iter().sum::<f32>() / h as f32;
        let a = self.scatter as f32;
        for (y, row) in out.chunks_mut(width).enumerate() {
            for (x, v) in row.iter_mut().enumerate() {
                let edge = |x: usize, n: usize| ((x as f32 + 0.5) * 2. / n as f32 - 1.).powi(4);
                let wall = edge(x, width) * rows[y] + edge(y, h) * cols[x];
                *v = *v * (1. - a) + a * mean + wall * self.barrel as f32 * 0.5;
            }
        }
    }
}
fn name(s: Surface) -> String {
    format!("{}.{}", s.number + 1, s.face + 1)
}
pub(super) fn rank(t: &Train) -> Vec<([usize; 2], f64)> {
    let glass: Vec<_> = t
        .surfaces
        .iter()
        .enumerate()
        .filter(|(_, s)| s.part.refractive())
        .map(|(i, s)| {
            let (a, b) = s.media(546.1);
            let film = if a == 1. || b == 1. {
                s.part.film
            } else {
                Default::default()
            };
            (i, film.coeffs(a, b, 1., 546.1, true)[0].norm_sqr())
        })
        .collect();
    let mut pairs = vec![];
    for (j, &(b, r)) in glass.iter().enumerate() {
        for &(a, q) in &glass[..j] {
            pairs.push(([a, b], r * q));
        }
    }
    pairs.sort_by(|a, b| b.1.total_cmp(&a.1));
    pairs.truncate(12);
    pairs
}
pub(in super::super) fn paths(ui: &mut Ui, p: &mut Project, h: f32, selected: &mut usize) {
    let Ok(t) = Train::build(&p.scene, &p.imaging) else {
        return;
    };
    let pairs = rank(&t);
    if pairs.is_empty() {
        ui.weak(
            "No reflecting pair. Add a glass block or choose a thick lens from Lens assemblies.",
        );
        return;
    }
    let mut choice = p.imaging.stray.only;
    ui.columns(2, |cols| {
        let ui = &mut cols[0];
        ui.horizontal(|ui| {
            ui.strong("Ghost paths");
            ui.selectable_value(&mut choice, None, "Composite");
        });
        ui.weak("Part.face   ·   Select to isolate   ·   Up to 12 pairs by green reflectance");
        egui::ScrollArea::vertical()
            .id_salt("ghosts")
            .max_height((h - 80.).max(80.))
            .show(ui, |ui| {
                for &(path, power) in &pairs {
                    let [a, b] = path;
                    let (first, second) = (t.surfaces[b], t.surfaces[a]);
                    let label = format!(
                        "{}  →  {}     {:.5}%  ·  normal incidence",
                        name(first),
                        name(second),
                        power * 100.
                    );
                    if ui.selectable_label(choice == Some(path), label).clicked() {
                        choice = Some(path);
                        *selected = first.number;
                    }
                }
            });
        let ui = &mut cols[1];
        let path = choice.unwrap_or(pairs[0].0);
        if pairs.iter().any(|v| v.0 == path) {
            let [a, b] = path;
            ui.strong(format!(
                "Axial source   ·   {} → {}",
                name(t.surfaces[b]),
                name(t.surfaces[a])
            ));
            draw(ui, &t, path, (h - 48.).max(100.));
        } else {
            choice = None;
        }
    });
    if p.imaging.stray.only != choice {
        p.imaging.stray.only = choice;
        p.imaging.stray.active = true;
        if choice.is_some() && p.imaging.stray.boost == 1. {
            p.imaging.stray.boost = 100.;
        }
    }
}
fn draw(ui: &mut Ui, t: &Train, path: [usize; 2], h: f32) {
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
    let painter = ui.painter_at(r);
    painter.rect_filled(r, 5., view::plot_bg(ui));
    let zone = r.shrink(14.);
    let scale = t
        .surfaces
        .iter()
        .map(|s| s.origin.y.abs() + s.part.half)
        .fold(t.source.half, f64::max);
    let xy = |x: f64, y: f64| {
        pos2(
            zone.left()
                + zone.width() * ((x - t.source.pos.x) / (t.plate.pos.x - t.source.pos.x)) as f32,
            zone.center().y + zone.height() * 0.45 * (y / scale) as f32,
        )
    };
    for (i, s) in t.surfaces.iter().enumerate() {
        let a = xy(s.origin.x, s.origin.y - s.part.half);
        let b = xy(s.origin.x, s.origin.y + s.part.half);
        painter.rect_filled(
            Rect::from_two_pos(a - vec2(1., 0.), b + vec2(1., 0.)),
            1.,
            if path.contains(&i) {
                GOLD
            } else {
                ui.visuals().weak_text_color()
            },
        );
    }
    let mut power = 0.;
    for i in 0..96 {
        let Some(ray) = t.launch(V::zeros(), pupil_sample(i, 96), 0.) else {
            continue;
        };
        let mut points = vec![];
        if let Some(hit) = t.follow(
            ray,
            546.1,
            Stokes::emit(t.source, 0., 546.1),
            Some(path),
            |pt| points.push(xy(pt.x, pt.y)),
        ) {
            if hit.point.y.abs() <= t.plate.half {
                power += hit.flux / 96.;
            }
            if i % 4 == 0 {
                painter.add(Shape::line(
                    points,
                    (1., Color32::from_rgba_unmultiplied(82, 192, 201, 110)),
                ));
            }
        }
    }
    painter.text(
        zone.left_top(),
        egui::Align2::LEFT_TOP,
        format!("Plate power {:.6}%  ·  546 nm", power * 100.),
        egui::FontId::proportional(13.),
        ui.visuals().text_color(),
    );
}
