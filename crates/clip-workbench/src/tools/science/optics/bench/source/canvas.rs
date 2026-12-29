use super::super::view;
use super::{
    model::{Direction, MAX_MARKS, MAX_POINTS, Mark, Paint, Polarization},
    *,
};
use clip_optics::mask::paint::{Shape, Stroke};
use egui::{Color32, Rect, Sense, pos2, vec2};

pub(super) struct Brush {
    pub paint: Paint,
    pub saved_state: Polarization,
    pub saved_direction: Direction,
    pub shape: Shape,
    pub width: f64,
    pub softness: f64,
    pub opacity: f32,
    pub active: Option<usize>,
}
impl Default for Brush {
    fn default() -> Self {
        let state = Polarization {
            axis: 90.,
            degree: 1.,
            ellipticity: 0.,
        };
        Self {
            paint: Paint::State(state),
            saved_state: state,
            saved_direction: Direction {
                tilt: 50.,
                azimuth: 30.,
            },
            shape: Shape::Brush,
            width: 0.065,
            softness: 0.2,
            opacity: 1.,
            active: None,
        }
    }
}
impl Brush {
    fn begin(&mut self, d: &mut Design, at: [f64; 2]) {
        if d.marks.len() >= MAX_MARKS || d.point_count() >= MAX_POINTS {
            return;
        }
        let radius = d.height_mm * self.width;
        self.active = Some(d.marks.len());
        d.marks.push(Mark {
            paint: self.paint,
            shape: Stroke {
                shape: self.shape,
                radius_mm: radius,
                feather_mm: radius * self.softness,
                points: vec![at],
                conjugate: false,
                ..Default::default()
            },
            amount: self.opacity,
        });
    }
    fn update(&mut self, d: &mut Design, at: [f64; 2]) {
        let full = d.point_count() >= MAX_POINTS;
        let Some(mark) = self.active.and_then(|k| d.marks.get_mut(k)) else {
            return;
        };
        if mark.shape.shape != Shape::Brush && mark.shape.points.len() > 1 {
            mark.shape.points[1] = at;
        } else if !full
            && mark.shape.points.len() < 2048
            && let Some(&p) = mark.shape.points.last()
            && (p[0] - at[0]).hypot(p[1] - at[1]) > 1e-6
        {
            mark.shape.points.push(at);
        }
    }
}

impl Editor {
    fn layer(&mut self, ui: &mut Ui, d: &Design, save: &mut ToolExport) {
        ui.horizontal_wrapped(|ui| {
            for (v, label) in [
                (View::Analyzer, "Analyzer"),
                (View::Total, "Total"),
                (View::Degree, "Degree"),
                (View::Angle, "Axis"),
                (View::Circular, "Circular"),
            ] {
                if ui
                    .selectable_label(self.view == v && self.guide.is_none(), label)
                    .clicked()
                {
                    self.view = v;
                    self.guide = None;
                }
            }
            if d.mode != Mode::Painted {
                ui.separator();
                ui.weak("Guides");
                for guide in [
                    Guide::Normal,
                    Guide::Depth,
                    Guide::Material,
                    Guide::Specular,
                    Guide::Body,
                ] {
                    ui.selectable_value(&mut self.guide, Some(guide), guide.label());
                }
            }
            ui.separator();
            if ui.button("Fit").clicked() {
                self.viewport.fit();
            }
            ui.weak(format!("{:.0}%", self.viewport.zoom * 100.));
        });
        ui.horizontal_wrapped(|ui| {
            ui.set_min_height(24.);
            if self.view == View::Analyzer && self.guide.is_none() {
                ui.add(
                    egui::Slider::new(&mut self.angle, 0.0..=180.)
                        .text("Analyzer")
                        .suffix("°"),
                );
            }
            if let Some(p) = &self.pipeline.shown {
                let map = p.result.map.clone();
                let (view, angle) = (self.view, self.angle);
                if let Some(g) = self.guide {
                    if let Some((_, _, img)) = p.guides.iter().find(|v| v.0 == g) {
                        let img = img.clone();
                        save.png_export(ui, "source-guide.png", move |_| Ok((*img).clone()));
                    }
                } else {
                    save.png_export(ui, "source-view.png", move |_| Ok(map.image(view, angle)));
                }
            }
            save.export_status(
                ui,
                &["source.lscstokes", "source-view.png", "source-guide.png"],
            );
        });
        ui.weak(match self.guide {
            Some(Guide::Depth) => "Height toward the camera · white is near.",
            Some(Guide::Material) => "Black uses material A. White uses material B.",
            Some(Guide::Normal) => {
                "R right, G up, B toward viewer. Paint a normal to change local reflection."
            }
            Some(Guide::Specular | Guide::Body) => {
                "Approximate separation from the selected lighting and surfaces."
            }
            None if self.picking => "Click the photo to set the color of material B.",
            None => "Drag to paint · Middle-drag to pan · Scroll to zoom · Hover to inspect",
        });
    }

    pub(super) fn canvas(&mut self, ui: &mut Ui, d: &mut Design, save: &mut ToolExport) {
        self.layer(ui, d, save);
        if let Some(error) = &self.pipeline.error {
            ui.colored_label(ui.visuals().warn_fg_color, error);
            return;
        }
        let Some(p) = &self.pipeline.shown else {
            ui.weak("Preparing source…");
            return;
        };
        let (id, size) = if let Some(g) = self.guide {
            let Some((_, texture, _)) = p.guides.iter().find(|v| v.0 == g) else {
                return;
            };
            (texture.id(), texture.resolution_vec2())
        } else {
            self.pipeline
                .analyzer
                .show(ui, &p.result, self.view, self.angle)
        };
        let (outer, response) = ui.allocate_exact_size(
            ui.available_size().max(vec2(1., 1.)),
            Sense::click_and_drag(),
        );
        let painter = ui.painter_at(outer);
        painter.rect_filled(outer, 4., view::plot_bg(ui));
        let area = self.viewport.edit(ui, outer, &response, size);
        painter.image(
            id,
            area,
            Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)),
            Color32::WHITE,
        );
        if !area.is_positive() {
            return;
        }
        let mm = d.height_mm / area.height() as f64;
        let to_mm = |p: egui::Pos2| {
            [
                (p.x - area.center().x) as f64 * mm,
                (p.y - area.center().y) as f64 * mm,
            ]
        };
        let primary = egui::PointerButton::Primary;
        let drawing = response.dragged_by(primary);
        let pos = response
            .hover_pos()
            .or_else(|| response.interact_pointer_pos());
        if let Some(at) = pos.filter(|v| area.intersect(outer).contains(*v)) {
            let uv = (at - area.min) / area.size();
            let map = &p.result.map;
            let [w, h] = map.size;
            let x = ((uv.x * w as f32) as u32).min(w - 1);
            let y = ((uv.y * h as f32) as u32).min(h - 1);
            let pixel = map.pixels[(x + w * y) as usize];
            if self.picking {
                if response.clicked_by(primary) {
                    d.seed = pixel.i.map(egui::ecolor::gamma_u8_from_linear_f32);
                    self.picking = false;
                    self.guide = Some(Guide::Material);
                }
            } else {
                let radius = (self.brush.width * d.height_mm / mm) as f32;
                for (width, color) in [(3., Color32::BLACK), (1.3, Color32::WHITE)] {
                    painter.circle_stroke(at, radius, (width, color));
                }
                if response.clicked_by(primary) || response.drag_started_by(primary) {
                    let start = ui
                        .input(|i| i.pointer.press_origin())
                        .filter(|p| area.contains(*p))
                        .unwrap_or(at);
                    self.brush.begin(d, to_mm(start));
                }
                if drawing || response.drag_stopped_by(primary) {
                    self.brush.update(d, to_mm(at));
                }
                if !drawing {
                    let [i, q, u, v] = pixel.state(None);
                    response.clone().on_hover_text(format!(
                        "({x}, {y}) · I {i:.4}  Q {q:+.4}  U {u:+.4}  V {v:+.4}\nDoP {:.1}%",
                        100. * pixel.degree()
                    ));
                }
            }
        }
        if !ui.input(|i| i.pointer.primary_down()) {
            self.brush.active = None;
        }
        self.outline(ui, &painter, d, area, mm);
    }

    fn outline(&self, ui: &Ui, painter: &egui::Painter, d: &Design, area: Rect, mm: f64) {
        if let Some(m) = self.brush.active.and_then(|i| d.marks.get(i)) {
            let points: Vec<_> = m
                .shape
                .points
                .iter()
                .map(|p| area.center() + vec2((p[0] / mm) as f32, (p[1] / mm) as f32))
                .collect();
            if points.len() > 1 {
                let (a, b) = (points[0], points[points.len() - 1]);
                let stroke = egui::Stroke::new(1.6, super::super::accent(ui));
                match m.shape.shape {
                    Shape::Disk => {
                        painter.circle_stroke(a, a.distance(b), stroke);
                    }
                    Shape::Rectangle => {
                        painter.rect_stroke(
                            Rect::from_two_pos(a, b),
                            0.,
                            stroke,
                            egui::StrokeKind::Inside,
                        );
                    }
                    _ => {
                        painter.add(egui::Shape::line(points, stroke));
                    }
                }
            }
        }
    }
}
