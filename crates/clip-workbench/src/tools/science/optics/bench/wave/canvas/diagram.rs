//! An axial paraxial construction. Spacing labels are physical. Each gap
//! also reserves room for its label, so the drawing is not to scale in z.
use super::*;
use clip_optics::relay::Lens;

struct Geometry {
    gaps: [f64; 4],
    focal: [f64; 2],
    centers: [f64; 2],
    object: f64,
    aperture: [f64; 2],
}

impl Geometry {
    fn new(s: &Settings, nm: f64) -> Self {
        let lenses = s.relay.lenses;
        let focal = lenses.map(|l| l.focal(s.reference_nm(nm)));
        let ideal = s.relay.model == Model::Ideal;
        let gaps = std::array::from_fn(|i| {
            let l = lenses[i / 2];
            if ideal {
                focal[i / 2]
            } else {
                l.focal_mm + l.offsets_mm[i % 2]
            }
        });
        let object = s.width_mm * 0.5;
        let centers = lenses.map(|l| if ideal { 0. } else { l.center_mm[1] });
        let aperture = if ideal {
            [object * 1.4, object * (1. + focal[1] / focal[0])]
        } else {
            lenses.map(|l| l.radius_mm)
        };
        Self {
            gaps,
            focal,
            centers,
            object,
            aperture,
        }
    }
    fn ray(&self, opening: f64) -> [f64; 5] {
        let mut heights = [0.; 5];
        heights[0] = -0.58 * self.object;
        let aim = self.centers[0] + opening * self.aperture[0];
        let mut slope = (aim - heights[0]) / self.gaps[0];
        for (i, gap) in self.gaps.iter().enumerate() {
            heights[i + 1] = heights[i] + slope * gap;
            if i % 2 == 0 {
                slope -= (heights[i + 1] - self.centers[i / 2]) / self.focal[i / 2];
            }
        }
        heights
    }
    fn frame(&self, area: Rect) -> Frame {
        let span = area.width() - 60.;
        let reserved = (span * 0.2).min(76.);
        let sum = self.gaps.iter().sum::<f64>();
        let mut x = [area.left() + 30.; 5];
        for (i, gap) in self.gaps.iter().enumerate() {
            x[i + 1] = x[i] + reserved + (span - reserved * 4.) * (*gap / sum) as f32;
        }
        let extent = (0..2)
            .map(|i| self.centers[i].abs() + self.aperture[i])
            .fold(self.object, f64::max);
        Frame {
            x,
            y: area.center().y,
            mm_per_point: extent / 25.,
        }
    }
}

struct Frame {
    x: [f32; 5],
    y: f32,
    mm_per_point: f64,
}
impl Frame {
    fn at(&self, index: usize, mm: f64) -> Pos2 {
        pos2(
            self.x[index],
            self.y + (mm / self.mm_per_point).clamp(-26., 26.) as f32,
        )
    }

    fn construction(&self, ui: &Ui, area: Rect, g: &Geometry) {
        let p = ui.painter_at(area);
        p.rect_filled(area, 5., ui.visuals().faint_bg_color);
        let weak = ui.visuals().weak_text_color();
        p.hline(
            self.x[0]..=self.x[4],
            self.y,
            (1., weak.gamma_multiply(0.36)),
        );
        for k in [-0.58, 0.58] {
            let ray = g.ray(k);
            let points = ray
                .into_iter()
                .enumerate()
                .map(|(i, h)| self.at(i, h))
                .collect();
            p.add(egui::Shape::line(points, (1.3, GOLD.gamma_multiply(0.78))));
            for i in [0, 4] {
                p.circle_filled(self.at(i, ray[i]), 2.8, GOLD);
            }
        }
        let ink = ui.visuals().text_color();
        for i in [0, 4] {
            let half = if i == 0 {
                g.object
            } else {
                g.object * g.focal[1] / g.focal[0]
            };
            p.line_segment([self.at(i, -half), self.at(i, half)], (1.6, ink));
        }
        for (i, label) in ["Object", "Lens 1", "Mask", "Lens 2", "Image"]
            .iter()
            .enumerate()
        {
            p.text(
                pos2(self.x[i], self.y - 36.),
                Align2::CENTER_CENTER,
                *label,
                FontId::proportional(11.5),
                ink,
            );
        }
        for (i, d) in g.gaps.iter().enumerate() {
            let width = self.x[i + 1] - self.x[i];
            let label = if width > 85. {
                format!("{d:.2} mm")
            } else if width > 48. {
                format!("{d:.2}")
            } else {
                format!("{d:.0}")
            };
            p.text(
                pos2(self.x[i] + 0.5 * width, self.y + 35.),
                Align2::CENTER_CENTER,
                label,
                FontId::proportional(11.),
                weak,
            );
        }
    }

    fn lens(&self, ui: &mut Ui, g: &Geometry, index: usize, l: &mut Lens, ideal: bool) {
        let i = 2 * index + 1;
        let center = self.at(i, g.centers[index]);
        let top = self.at(i, g.centers[index] - g.aperture[index]);
        let bottom = self.at(i, g.centers[index] + g.aperture[index]);
        let rect = Rect::from_center_size(center, vec2(18., (bottom.y - top.y).max(18.)));
        let drag = ui
            .interact(rect, ui.scope_id().with(("4f-lens", index)), Sense::drag())
            .on_hover_cursor(if ideal {
                egui::CursorIcon::ResizeHorizontal
            } else {
                egui::CursorIcon::Grab
            })
            .on_hover_text(if ideal {
                "Drag horizontally to change focal length. Both adjacent spaces stay in focus."
            } else {
                "Drag axially to redistribute adjacent gaps, or vertically to decenter the lens."
            });
        let edge = if drag.hovered() || drag.dragged() {
            Color32::WHITE
        } else {
            AQUA
        };
        ui.painter().add(egui::Shape::convex_polygon(
            vec![top, center + Vec2::X * 5., bottom, center - Vec2::X * 5.],
            AQUA.gamma_multiply(0.55),
            (1.4, edge),
        ));
        if drag.dragged() {
            adjust_lens(l, ideal, drag.drag_delta(), self.mm_per_point);
        }
    }
}

fn adjust_lens(l: &mut Lens, ideal: bool, delta: Vec2, scale: f64) {
    if ideal {
        // Proportional control covers millimeter and meter-scale relays.
        let min = l
            .offsets_mm
            .iter()
            .fold(0.01f64, |a, &d| a.max(1e-6 - d))
            .min(10000.);
        l.focal_mm = (l.focal_mm * (0.008 * delta.x as f64).exp()).clamp(min, 10000.);
    } else {
        let lower = (-l.focal_mm + 1e-6).max(-1e4);
        let [a, b] = l.offsets_mm;
        let min = (lower - a).max(b - 1e4);
        let max = (1e4 - a).min(b - lower);
        let step = (delta.x as f64 * l.focal_mm * 0.001).max(min).min(max);
        l.offsets_mm = [a + step, b - step];
        l.center_mm[1] = (l.center_mm[1] + delta.y as f64 * scale).clamp(-100., 100.);
    }
}

impl Frame {
    fn aperture(&self, ui: &mut Ui, m: &mut Mask) {
        let p = ui.painter();
        let center = m.center_mm[1];
        let top = self.at(2, center - m.radius_mm);
        let bottom = self.at(2, center + m.radius_mm);
        let edge = (3., ui.visuals().text_color());
        match m.preset {
            Preset::Clear => {}
            Preset::LowPass => {
                p.line_segment([pos2(self.x[2], self.y - 26.), top], edge);
                p.line_segment([bottom, pos2(self.x[2], self.y + 26.)], edge);
            }
            Preset::HighPass | Preset::DarkField | Preset::PhaseContrast => {
                p.line_segment([top, bottom], edge);
            }
            _ => {
                p.line_segment(
                    [pos2(self.x[2], self.y - 24.), pos2(self.x[2], self.y + 24.)],
                    (2., GOLD),
                );
                return;
            }
        }
        let grip = self.at(2, center) - Vec2::X * 12.;
        let spread = (6. - (bottom.y - top.y) * 0.5).max(0.);
        for (i, point) in [grip, top - Vec2::Y * spread, bottom + Vec2::Y * spread]
            .into_iter()
            .enumerate()
        {
            let delta = self.drag_handle(ui, m, i, point);
            if delta == 0. {
                continue;
            }
            if m.preset == Preset::Clear {
                m.preset = Preset::LowPass;
            }
            if i == 0 {
                m.center_mm[1] = (center + delta).clamp(-1e4, 1e4);
            } else {
                let increase = if i == 1 { -delta } else { delta };
                m.radius_mm = (m.radius_mm + increase).clamp(1e-7, 1e4);
            }
        }
    }

    fn drag_handle(&self, ui: &mut Ui, m: &Mask, i: usize, point: Pos2) -> f64 {
        let (cursor, color, title) = if i == 0 {
            (
                egui::CursorIcon::Grab,
                AQUA,
                format!("Shift filter vertically · {:.4} mm", m.center_mm[1]),
            )
        } else {
            (
                egui::CursorIcon::ResizeVertical,
                GOLD,
                format!("Drag to set aperture radius · {:.4} mm", m.radius_mm),
            )
        };
        let id = ui.scope_id().with(("diaphragm", i));
        let hit = ui
            .interact(
                Rect::from_center_size(point, Vec2::splat(12.)),
                id,
                Sense::drag(),
            )
            .on_hover_cursor(cursor)
            .on_hover_text(title);
        let color = if hit.hovered() || hit.dragged() {
            ui.visuals().strong_text_color()
        } else {
            color
        };
        ui.painter().circle_filled(point, 3.9, color);
        hit.drag_delta().y as f64 * self.mm_per_point
    }
}

pub(super) fn draw(ui: &mut Ui, s: &mut Settings, nm: f64) {
    if ui.available_width() < 220. {
        return;
    }
    let (rect, info) = ui.allocate_exact_size(vec2(ui.available_width(), 92.), Sense::hover());
    let g = Geometry::new(s, nm);
    let frame = g.frame(rect);
    frame.construction(ui, rect, &g);
    for (i, lens) in s.relay.lenses.iter_mut().enumerate() {
        frame.lens(ui, &g, i, lens, s.relay.model == Model::Ideal);
    }
    frame.aperture(ui, &mut s.mask);
    info.on_hover_text("Paraxial guide rays before masking. Distances are in mm. Drag a lens or a colored handle at the mask.");
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unequal_lenses_invert_each_object_point_at_the_actual_reference_wavelength() {
        let mut s = Settings::default();
        s.relay.lenses[1].focal_mm = 45.;
        s.relay.lenses[0].dispersion = 0.05;
        let g = Geometry::new(&s, 650.);
        let image = -0.58 * g.object * s.relay.magnification(650.);
        for fraction in [-1., 0., 1.] {
            let h = g.ray(fraction);
            assert!((h[4] - image).abs() < 1e-10);
            assert!((h[2] - (h[1] + 0.58 * g.object)).abs() < 1e-10);
        }
    }

    #[test]
    fn general_drag_keeps_other_stations_fixed_and_all_distances_positive() {
        let mut l = Lens::default();
        for delta in [7., -5000., 10000., 0.] {
            adjust_lens(&mut l, false, vec2(delta, 1.), 0.002);
            assert!(l.valid());
            assert!(l.offsets_mm.iter().sum::<f64>().abs() < 1e-12);
        }
        assert_eq!(l.center_mm, [0., 0.008]);
    }
}
