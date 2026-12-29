//! A Euclidean construction in world units. Screen coordinates are only used for interaction.
mod construction;
mod drawing;
mod sketch;
use super::super::history;
use super::{Ui, card, number, row};
use egui::{
    Align2, Color32, DragValue, FontId, Key, Pos2, Rect, Sense, Stroke, Vec2, util::undoer::Undoer,
    vec2,
};
use num_complex::Complex64 as Point;
use std::f64::consts::{PI, TAU};

#[derive(Clone, Copy, Default, PartialEq)]
enum Kind {
    #[default]
    Triangle,
    Rectangle,
    Circle,
    Regular,
    Polygon,
}
const SHAPES: [(Kind, &str); 5] = [
    (Kind::Triangle, "Triangle"),
    (Kind::Rectangle, "Rectangle"),
    (Kind::Circle, "Circle"),
    (Kind::Regular, "Regular polygon"),
    (Kind::Polygon, "Free polygon"),
];
#[derive(Clone, PartialEq)]
struct Figure {
    kind: Kind,
    handles: Vec<Point>,
    sides: usize,
}
impl Figure {
    fn new(kind: Kind) -> Self {
        let handles = match kind {
            Kind::Triangle => vec![Point::new(0., 0.), Point::new(4., 0.), Point::new(0., 3.)],
            Kind::Rectangle => vec![Point::new(-3., -2.), Point::new(3., 2.)],
            Kind::Circle | Kind::Regular => vec![Point::ZERO, Point::new(3., 0.)],
            Kind::Polygon => vec![
                Point::new(-3., -2.),
                Point::new(3., -2.),
                Point::new(3., 1.),
                Point::new(0., 3.),
                Point::new(-3., 1.),
            ],
        };
        Self {
            kind,
            handles,
            sides: 6,
        }
    }
    fn radius(&self) -> f64 {
        (self.handles[1] - self.handles[0]).norm()
    }
    fn vertices(&self) -> Vec<Point> {
        let (a, b) = (self.handles[0], self.handles[1]);
        match self.kind {
            Kind::Rectangle => vec![a, Point::new(b.re, a.im), b, Point::new(a.re, b.im)],
            Kind::Regular => (0..self.sides)
                .map(|i| a + (b - a) * Point::from_polar(1., TAU * i as f64 / self.sides as f64))
                .collect(),
            _ => self.handles.clone(),
        }
    }
    fn radial(&self) -> bool {
        matches!(self.kind, Kind::Regular | Kind::Circle)
    }
    fn set_handle(&mut self, i: usize, p: Point) {
        if i == 0 && self.radial() {
            let movement = p - self.handles[0];
            self.handles[1] += movement;
        }
        self.handles[i] = p;
    }
    fn measures(&self) -> Vec<(&'static str, String)> {
        let mut out = vec![];
        let mut add = |name, x| out.push((name, number(x)));
        let radius = self.radius();
        if self.kind == Kind::Circle {
            add("Radius", radius);
            add("Diameter", 2. * radius);
            add("Circumference", TAU * radius);
            if radius > 0. {
                add("Area", PI * radius * radius);
            }
            return out;
        }
        let v = self.vertices();
        let perimeter = edges(&v).map(|(a, b)| (a - b).norm()).sum::<f64>();
        add("Perimeter", perimeter);
        let Some((area, center)) = area_center(&v) else {
            return out;
        };
        add("Area", area);
        match self.kind {
            Kind::Triangle => {
                let (a, b, c) = (
                    (v[1] - v[0]).norm(),
                    (v[2] - v[1]).norm(),
                    (v[0] - v[2]).norm(),
                );
                add("Height to AB", 2. * area / a);
                add("Inradius", 2. * area / perimeter);
                add("Circumradius", a * b * c / (4. * area));
                for (i, name) in ["Angle A", "Angle B", "Angle C"].into_iter().enumerate() {
                    let angle = ((v[(i + 1) % 3] - v[i]) / (v[(i + 2) % 3] - v[i]))
                        .arg()
                        .abs()
                        .to_degrees();
                    out.push((name, format!("{}°", number(angle))));
                }
            }
            Kind::Rectangle => {
                add("Width", (v[1] - v[0]).norm());
                add("Height", (v[2] - v[1]).norm());
                add("Diagonal", radius);
            }
            Kind::Regular => {
                add("Side", perimeter / self.sides as f64);
                add("Apothem", radius * (PI / self.sides as f64).cos());
                out.push((
                    "Interior angle",
                    format!("{}°", number(180. - 360. / self.sides as f64)),
                ));
            }
            _ => {}
        }
        let center = if self.kind == Kind::Regular {
            self.handles[0]
        } else {
            center
        };
        out.push((
            "Centroid",
            format!("{}, {}", number(center.re), number(center.im)),
        ));
        out
    }
}
fn edges(v: &[Point]) -> impl Iterator<Item = (Point, Point)> + '_ {
    v.iter().copied().zip(v.iter().copied().cycle().skip(1))
}
fn cross(a: Point, b: Point) -> f64 {
    (a.conj() * b).im
}
fn intersects((a, b): (Point, Point), (c, d): (Point, Point)) -> bool {
    let side = |a, b, c| cross(b - a, c - a);
    let separated = |a: f64, b: f64, c: f64, d: f64| a.max(b) < c.min(d) || c.max(d) < a.min(b);
    !separated(a.re, b.re, c.re, d.re)
        && !separated(a.im, b.im, c.im, d.im)
        && side(a, b, c) * side(a, b, d) <= 0.
        && side(c, d, a) * side(c, d, b) <= 0.
}
fn area_center(v: &[Point]) -> Option<(f64, Point)> {
    let origin = v[0];
    let mut total = 0.;
    let mut moment = Point::ZERO;
    for (i, (a, b)) in edges(v).enumerate() {
        if a == b {
            return None;
        }
        for (j, e) in edges(v).enumerate().skip(i + 2) {
            if (i != 0 || j != v.len() - 1) && intersects((a, b), e) {
                return None;
            }
        }
        let weight = cross(a - origin, b - origin);
        total += weight;
        moment += ((a - origin) + (b - origin)) * weight;
    }
    (total != 0.).then(|| (total.abs() / 2., origin + moment / (3. * total)))
}

#[derive(Default)]
struct Camera {
    focus: Point,
    scale: f64,
}
impl Camera {
    fn fit(&mut self, fig: &Figure, rect: Rect) {
        let bounds = if fig.radial() {
            let offset = Point::new(1., 1.) * fig.radius();
            [fig.handles[0] - offset, fig.handles[0] + offset]
        } else {
            drawing::point_bounds(fig.vertices().into_iter())
        };
        self.fit_bounds(bounds, rect);
    }
    fn fit_bounds(&mut self, [min, max]: [Point; 2], rect: Rect) {
        self.focus = (max + min) / 2.;
        let span = max - min;
        // Limit the margin to a quarter per edge on small canvases.
        let width = (rect.width() - 100.).max(rect.width() * 0.5).max(1.);
        let height = (rect.height() - 96.).max(rect.height() * 0.5).max(1.);
        self.scale = (width as f64 / span.re)
            .min(height as f64 / span.im)
            .clamp(1e-5, 1e6);
        if span.norm() == 0. {
            self.scale = 50.;
        }
    }
    fn zoom(&mut self, ui: &Ui, r: Rect, response: &egui::Response) {
        if response.hovered()
            && let Some(mouse) = response.hover_pos()
        {
            let scroll = ui.input_mut(|input| std::mem::take(&mut input.smooth_scroll_delta.y));
            let world = self.world(r, mouse);
            self.scale = (self.scale * (f64::from(scroll) * 0.004).exp()).clamp(1e-5, 1e6);
            self.focus += world - self.world(r, mouse);
        }
    }
    fn vector(&self, delta: Vec2) -> Point {
        Point::new(delta.x as f64, -delta.y as f64) / self.scale
    }
    fn world(&self, r: Rect, p: Pos2) -> Point {
        self.focus + self.vector(p - r.center())
    }
    fn screen(&self, r: Rect, p: Point) -> Pos2 {
        let p = (p - self.focus) * self.scale;
        r.center() + vec2(p.re as f32, -p.im as f32)
    }
    fn step(&self) -> f64 {
        let desired = 55. / self.scale;
        let order = 10f64.powf(desired.log10().floor());
        let n = desired / order;
        order
            * if n < 1.5 {
                1.
            } else if n < 3.5 {
                2.
            } else if n < 7.5 {
                5.
            } else {
                10.
            }
    }
    fn grid(&self, p: &egui::Painter, r: Rect, ink: Color32) {
        let start = self.world(r, r.left_bottom());
        let end = self.world(r, r.right_top());
        let step = self.step();
        for (lo, hi, vertical) in [(start.re, end.re, true), (start.im, end.im, false)] {
            for i in (lo / step).ceil() as i64..=(hi / step).floor() as i64 {
                let x = i as f64 * step;
                let stroke = Stroke::new(1., ink.gamma_multiply(if i == 0 { 0.45 } else { 0.12 }));
                let pos = self.screen(r, Point::new(x, x));
                let label = if vertical {
                    p.vline(pos.x, r.y_range(), stroke);
                    egui::pos2(pos.x, r.bottom() - 11.)
                } else {
                    p.hline(r.x_range(), pos.y, stroke);
                    egui::pos2(r.left() + 22., pos.y)
                };
                p.text(
                    label,
                    Align2::CENTER_CENTER,
                    number(x),
                    FontId::monospace(11.),
                    ink.gamma_multiply(0.78),
                );
            }
        }
    }
}
pub(in crate::tools) struct Geometry {
    pub(in crate::tools) export: crate::tools::art::ToolExport,
    pub(super) in_sketch: bool,
    sketch: sketch::Sketch,
    fig: Figure,
    camera: Camera,
    undo: Undoer<Figure>,
    selected: usize,
    snap: bool,
    dimensions: bool,
    centroid: bool,
}
impl Default for Geometry {
    fn default() -> Self {
        Self {
            export: Default::default(),
            in_sketch: false,
            sketch: Default::default(),
            fig: Figure::new(Kind::Triangle),
            camera: Camera::default(),
            undo: Undoer::default(),
            selected: 0,
            snap: false,
            dimensions: true,
            centroid: true,
        }
    }
}
fn name(i: usize) -> String {
    ((b'A' + i as u8) as char).to_string()
}
fn numeric(ui: &mut Ui, value: &mut f64, prefix: &str, step: f64) -> bool {
    ui.add(
        DragValue::new(value)
            .speed(step / 100.)
            .prefix(prefix)
            .range(-1e8..=1e8)
            .max_decimals(9),
    )
    .changed()
}
impl Geometry {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            let before = self.fig.kind;
            for (kind, label) in SHAPES {
                if ui
                    .selectable_label(!self.in_sketch && self.fig.kind == kind, label)
                    .clicked()
                {
                    self.in_sketch = false;
                    self.fig.kind = kind;
                }
            }
            ui.selectable_value(&mut self.in_sketch, true, "CAD sketch");
            ui.separator();
            if self.in_sketch {
                self.sketch.history(ui);
                return;
            }
            if ui.button("Reset").clicked() || self.fig.kind != before {
                self.fig = Figure::new(self.fig.kind);
                self.camera.scale = 0.;
                self.selected = 0;
            }
            history(ui, &mut self.undo, &mut self.fig);
        });
        if self.in_sketch {
            self.sketch.show(ui, &self.fig, &mut self.export);
            return;
        }
        self.selected = self.selected.min(self.fig.handles.len() - 1);
        ui.horizontal_wrapped(|ui| {
            if ui.button("Fit").clicked() {
                self.camera.scale = 0.;
            }
            ui.checkbox(&mut self.snap, "Snap to grid");
            ui.checkbox(&mut self.dimensions, "Dimensions");
            if !self.fig.radial() {
                ui.checkbox(&mut self.centroid, "Centroid");
            }
            ui.weak("Drag a point to reshape or the grid to pan. Scroll to zoom.");
        });
        let width = (ui.available_width() * 0.63).max(220.);
        let height = ui.available_height().max(180.);
        ui.horizontal_top(|ui| {
            let (r, response) =
                ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
            if self.camera.scale == 0. {
                self.camera.fit(&self.fig, r);
            }
            self.canvas(ui, r, response);
            ui.vertical(|ui| {
                egui::ScrollArea::vertical()
                    .id_salt("measurements")
                    .show(ui, |ui| {
                        card(ui, "Edit point", |ui| self.controls(ui));
                        card(ui, "Measurements", |ui| {
                            let results = self.fig.measures();
                            if !results.iter().any(|(label, _)| *label == "Area") {
                                ui.colored_label(
                                    ui.visuals().warn_fg_color,
                                    "Separate coincident points and uncross edges to measure area.",
                                );
                            }
                            ui.spacing_mut().item_spacing.y = 3.;
                            for (label, x) in &results {
                                row(ui, label, x);
                            }
                            if ui.button("Copy measurements").clicked() {
                                ui.ctx().copy_text(
                                    results
                                        .iter()
                                        .map(|(k, v)| format!("{k}\t{v}"))
                                        .collect::<Vec<_>>()
                                        .join("\n"),
                                );
                            }
                        });
                    });
            });
        });
    }
    fn controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for i in 0..self.fig.handles.len() {
                let title = if self.fig.radial() {
                    ["Center", "Rim"][i].to_owned()
                } else {
                    name(i)
                };
                ui.selectable_value(&mut self.selected, i, title);
            }
        });
        let mut p = self.fig.handles[self.selected];
        let step = self.camera.step();
        ui.horizontal_wrapped(|ui| {
            numeric(ui, &mut p.re, "x  ", step);
            numeric(ui, &mut p.im, "y  ", step);
        });
        if p != self.fig.handles[self.selected] {
            self.fig.set_handle(self.selected, p);
        }
        if self.fig.radial() {
            let mut radius = self.fig.radius();
            if ui
                .add(
                    DragValue::new(&mut radius)
                        .prefix("Radius  ")
                        .speed(step / 100.)
                        .range(0.0..=1e8)
                        .max_decimals(9),
                )
                .changed()
            {
                let center = self.fig.handles[0];
                self.fig.handles[1] =
                    center + Point::from_polar(radius, (self.fig.handles[1] - center).arg());
            }
        }
        if self.fig.kind == Kind::Regular {
            ui.horizontal(|ui| {
                ui.label("Sides");
                ui.add(egui::Slider::new(&mut self.fig.sides, 3..=24));
            });
        }
        if self.fig.kind == Kind::Polygon {
            self.polygon_controls(ui);
        }
    }
    fn polygon_controls(&mut self, ui: &mut Ui) {
        let v = &mut self.fig.handles;
        let i = self.selected;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(v.len() < 24, egui::Button::new("Split edge"))
                .on_hover_text("Insert a point midway to the next vertex")
                .clicked()
            {
                v.insert(i + 1, (v[i] + v[(i + 1) % v.len()]) / 2.);
                self.selected += 1;
            }
            let delete = !ui.ctx().text_edit_focused()
                && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::Delete));
            if v.len() > 3 && (ui.button("Remove point").clicked() || delete) {
                v.remove(i);
                self.selected = i.min(v.len() - 1);
            }
        });
    }
    fn canvas(&mut self, ui: &mut Ui, r: Rect, response: egui::Response) {
        let cam = &mut self.camera;
        if response.double_clicked() {
            cam.fit(&self.fig, r);
        }
        if response.dragged() {
            cam.focus -= cam.vector(response.drag_delta());
        }
        cam.zoom(ui, r, &response);
        let painter = ui.painter_at(r);
        let ink = ui.visuals().text_color();
        painter.rect_filled(r, 8., ui.visuals().extreme_bg_color);
        cam.grid(&painter, r, ink);
        for i in 0..self.fig.handles.len() {
            let pos = cam.screen(r, self.fig.handles[i]);
            let hit = Rect::from_center_size(pos, vec2(28., 28.)).intersect(r);
            let handle = ui
                .interact(
                    hit,
                    ui.scope_id().with(("vertex", i)),
                    Sense::click_and_drag(),
                )
                .on_hover_cursor(egui::CursorIcon::Grab);
            if handle.clicked() || handle.dragged() {
                self.selected = i;
            }
            if handle.dragged()
                && let Some(cursor) = handle.interact_pointer_pos()
            {
                let mut p = cam.world(r, cursor);
                if self.snap {
                    let step = cam.step();
                    p = Point::new((p.re / step).round(), (p.im / step).round()) * step;
                }
                self.fig.set_handle(i, p);
            }
        }
        self.draw(
            &painter,
            r,
            ink,
            ui.visuals().hyperlink_color,
            ui.visuals().extreme_bg_color,
        );
    }
    fn draw(&self, p: &egui::Painter, r: Rect, ink: Color32, color: Color32, background: Color32) {
        let screen = |a| self.camera.screen(r, a);
        let dimension = |position: Pos2, value: String| {
            let galley = p.layout_no_wrap(value, FontId::monospace(14.), ink);
            let rect = Rect::from_center_size(position, galley.size());
            p.rect_filled(rect.expand(2.), 3., background);
            p.galley(rect.min, galley, ink);
        };
        let v = self.fig.vertices();
        let stroke = Stroke::new(2.5, color);
        let radial = self.fig.radial();
        if self.fig.kind == Kind::Circle {
            let radius = (self.fig.radius() * self.camera.scale) as f32;
            p.circle(screen(v[0]), radius, color.gamma_multiply(0.13), stroke);
        } else {
            if self.fig.kind != Kind::Polygon {
                p.add(egui::Shape::convex_polygon(
                    v.iter().copied().map(screen).collect(),
                    color.gamma_multiply(0.13),
                    Stroke::NONE,
                ));
            }
            for (a, b) in edges(&v) {
                let (start, end) = (screen(a), screen(b));
                p.line_segment([start, end], stroke);
                if self.dimensions && start.distance(end) > 75. {
                    let label = start.lerp(end, 0.5) + (end - start).normalized().rot90() * 17.;
                    dimension(label, number((b - a).norm()));
                }
            }
        }
        if radial {
            let line = [screen(self.fig.handles[0]), screen(self.fig.handles[1])];
            p.line_segment(line, Stroke::new(1.5, color));
            if self.dimensions {
                dimension(
                    line[0].lerp(line[1], 0.5) - vec2(0., 14.),
                    format!("r = {}", number(self.fig.radius())),
                );
            }
        }
        if self.centroid
            && !radial
            && let Some((_, center)) = area_center(&v)
        {
            let pos = screen(center);
            p.circle(pos, 5., background, Stroke::new(1.5, ink));
            p.line_segment(
                [pos - vec2(9., 0.), pos + vec2(9., 0.)],
                Stroke::new(1., ink),
            );
            p.line_segment(
                [pos - vec2(0., 9.), pos + vec2(0., 9.)],
                Stroke::new(1., ink),
            );
            if self.dimensions {
                dimension(
                    pos + vec2(0., 20.),
                    format!("({}, {})", number(center.re), number(center.im)),
                );
            }
        }
        for (i, &a) in self.fig.handles.iter().enumerate() {
            let pos = screen(a);
            let tint = if i == self.selected {
                Color32::from_rgb(244, 162, 40)
            } else {
                color
            };
            p.circle(pos, 7., tint, Stroke::new(1.5, ink));
            if !radial {
                p.text(
                    pos + vec2(12., -17.),
                    Align2::CENTER_CENTER,
                    name(i),
                    FontId::proportional(16.),
                    ink,
                );
            }
        }
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn fit_on_small_canvas_keeps_geometry_visible() {
        let mut camera = Camera::default();
        camera.fit_bounds(
            [Point::ZERO, Point::new(10., 20.)],
            Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(80., 60.)),
        );
        assert_eq!(camera.scale, 1.5);
    }
    use super::*;
    #[test]
    fn shoelace_handles_orientation_and_rejects_crossings() {
        let mut v = Figure::new(Kind::Rectangle).vertices();
        assert_eq!(area_center(&v), Some((24., Point::ZERO)));
        v.reverse();
        assert_eq!(area_center(&v), Some((24., Point::ZERO)));
        v.swap(1, 2);
        assert!(area_center(&v).is_none());
    }
    #[test]
    fn canonical_figures() {
        let f = Figure::new(Kind::Triangle);
        let m = f.measures();
        assert!(m.contains(&("Area", "6".into())) && m.contains(&("Angle A", "90°".into())));
        let mut f = Figure::new(Kind::Circle);
        f.set_handle(0, Point::new(-3., 4.));
        assert_eq!(f.radius(), 3.);
        f.set_handle(1, f.handles[0]);
        assert!(!f.measures().iter().any(|(label, _)| *label == "Area"));
        let mut regular = Figure::new(Kind::Regular);
        regular.sides = 4;
        assert!((area_center(&regular.vertices()).unwrap().0 - 18.).abs() < 1e-12);
    }
    #[test]
    fn transform_inverts() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(700., 420.));
        let mut c = Camera::default();
        c.fit(&Figure::new(Kind::Triangle), rect);
        let p = Point::new(1.5, 2.);
        assert!((c.world(rect, c.screen(rect, p)) - p).norm() < 1e-6);
    }
}
