use super::{
    Camera, Figure, Kind, Point, SHAPES,
    construction::{self, Constraint, Item, Joint, Link, Node, Shape},
    drawing::{self, Mesh},
    history, number, numeric,
};
use crate::tools::{art::ToolExport, layout};
use egui::{Align2, Color32, FontId, Key, Rect, Sense, Stroke, Ui, util::undoer::Undoer, vec2};

type Encoder = fn(&[Item], &[drawing::Segment]) -> String;
const MAX_ITEMS: usize = 160;
const MESHES: [(Mesh, &str); 4] = [
    (Mesh::None, "Off"),
    (Mesh::Hull, "Convex hull"),
    (Mesh::Triangles, "Delaunay"),
    (Mesh::Voronoi, "Voronoi"),
];
fn name(kind: Shape) -> &'static str {
    match kind {
        Shape::Point => "Point",
        Shape::Line => "Line",
        Shape::Circle => "Circle",
    }
}
pub(super) struct Sketch {
    items: Vec<Item>,
    undo: Undoer<Vec<Item>>,
    selected: Option<usize>,
    mesh: Mesh,
    camera: Camera,
    pending: Option<Node>,
    tool: Option<Shape>,
    snap: bool,
    grid: bool,
    drag: Option<(usize, usize)>,
}
impl Default for Sketch {
    fn default() -> Self {
        Self {
            items: vec![],
            undo: Undoer::default(),
            selected: None,
            mesh: Mesh::None,
            camera: Camera::default(),
            pending: None,
            tool: Some(Shape::Line),
            snap: true,
            grid: false,
            drag: None,
        }
    }
}

impl Sketch {
    pub(super) fn history(&mut self, ui: &mut Ui) {
        if history(ui, &mut self.undo, &mut self.items) {
            self.selected = None;
            self.pending = None;
            self.drag = None;
        }
        if ui
            .add_enabled(!self.items.is_empty(), egui::Button::new("Clear"))
            .clicked()
        {
            self.items.clear();
            self.drag = None;
            self.selected = None;
            self.pending = None;
            self.camera.scale = 0.;
        }
    }
    pub(super) fn show(&mut self, ui: &mut Ui, fig: &Figure, export: &mut ToolExport) {
        self.toolbar(ui, fig);
        layout::panes(ui, ui.available_height(), 336., |left, right| {
            egui::ScrollArea::vertical()
                .id_salt("cad.inspector")
                .show(left, |ui| self.sidebar(ui, export));
            self.canvas(right);
        });
    }
    fn sidebar(&mut self, ui: &mut Ui, export: &mut ToolExport) {
        self.inspector(ui);
        let invalid = self.solve();
        if let Some(i) = invalid {
            let reason = if self.items[i].kind != Shape::Point && self.items[i].length() < 1e-9 {
                "Move the coincident handles apart."
            } else {
                "Snap lost. Move the parent back or detach the point."
            };
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("Check #{} before exporting. {reason}", i + 1),
            );
        }
        ui.separator();
        ui.heading("Point geometry");
        ui.horizontal_wrapped(|ui| {
            for (mesh, label) in MESHES {
                ui.selectable_value(&mut self.mesh, mesh, label);
            }
        });
        ui.weak(
            "Uses points, line ends and circle centers. Visible edges are included in exports.",
        );
        ui.separator();
        ui.heading("Export in mm");
        ui.add_enabled_ui(!self.items.is_empty() && invalid.is_none(), |ui| {
            let formats: [(&'static str, Encoder); 2] =
                [("sketch.svg", drawing::svg), ("sketch.dxf", drawing::dxf)];
            for (file, encode) in formats {
                let items = self.items.clone();
                let mesh = self.mesh;
                export.bytes_export(ui, file, move |_| {
                    let edges = drawing::edges(&items, mesh);
                    Ok(encode(&items, &edges).into_bytes())
                });
            }
        });
        export.export_status(ui, &["sketch.svg", "sketch.dxf"]);
    }
    fn toolbar(&mut self, ui: &mut Ui, fig: &Figure) {
        ui.horizontal_wrapped(|ui| {
            let old = self.tool;
            ui.selectable_value(&mut self.tool, None, "Select / move");
            for kind in [Shape::Point, Shape::Line, Shape::Circle] {
                ui.selectable_value(&mut self.tool, Some(kind), name(kind));
            }
            if old != self.tool {
                self.pending = None;
            }
            ui.separator();
            ui.checkbox(&mut self.snap, "Snap").on_hover_text(
                "Link to earlier points, midpoints, intersections, perpendiculars and tangents.",
            );
            ui.checkbox(&mut self.grid, "Grid snap");
            if ui.button("Fit").clicked() {
                self.camera.scale = 0.;
            }
            let label = SHAPES
                .iter()
                .find(|(k, _)| *k == fig.kind)
                .map_or("figure", |(_, s)| *s);
            let count = if fig.kind == Kind::Circle {
                1
            } else {
                fig.vertices().len()
            };
            let add = egui::Button::new(format!("Add {}", label.to_lowercase()));
            if ui
                .add_enabled(self.items.len() + count <= MAX_ITEMS, add)
                .on_hover_text("Insert the current shape from the measurements view")
                .clicked()
            {
                self.insert_figure(fig);
            }
        });
        let hint = match (self.tool, self.pending) {
            (None, _) => "Drag handles to reshape. Drag the grid to pan. Scroll to zoom.",
            _ if self.items.len() >= MAX_ITEMS => {
                "Sketch limit reached. Select a shape to edit or delete it."
            }
            (Some(Shape::Point), _) => "Click to place points. Right-click to switch to selection.",
            (Some(Shape::Line), Some(_)) if !self.snap => "Choose the end. Right-click to cancel.",
            (Some(Shape::Line), Some(_)) => {
                "Choose the end. Gold rings mark perpendiculars and tangents. Right-click to cancel."
            }
            (Some(Shape::Line), None) => {
                "Click a start and an end to draw a line. Right-click to switch to selection."
            }
            (Some(Shape::Circle), Some(_)) => {
                "Click the rim to set the radius. Right-click to cancel."
            }
            (Some(Shape::Circle), None) => {
                "Click the center and then the rim. Right-click to switch to selection."
            }
        };
        ui.weak(hint);
    }
    fn insert_figure(&mut self, fig: &Figure) {
        let first = self.items.len();
        if fig.kind == Kind::Circle {
            self.items.push(Item::new(
                Shape::Circle,
                Node::free(fig.handles[0]),
                Node::free(fig.handles[1]),
            ));
        } else {
            let points = fig.vertices();
            for (i, (a, b)) in super::edges(&points).enumerate() {
                let mut from = Node::free(a);
                let mut to = Node::free(b);
                if i > 0 {
                    from.link = Some(Link {
                        index: first + i - 1,
                        joint: Joint::Handle(1),
                    });
                }
                if i + 1 == points.len() {
                    to.link = Some(Link {
                        index: first,
                        joint: Joint::Handle(0),
                    });
                }
                self.items.push(Item::new(Shape::Line, from, to));
            }
        }
        self.pending = None;
        self.tool = None;
        self.selected = Some(first);
        self.camera.scale = 0.;
    }
    fn solve(&mut self) -> Option<usize> {
        let mut error = None;
        for i in 0..self.items.len() {
            let (earlier, rest) = self.items.split_at_mut(i);
            let item = &mut rest[0];
            if !item.solve(earlier) || (item.kind != Shape::Point && item.length() < 1e-9) {
                error.get_or_insert(i);
            }
        }
        error
    }
    fn inspector(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Sketch");
            ui.weak(format!("{} objects", self.items.len()));
        });
        if self.items.is_empty() {
            ui.label("Draw on the grid or add the shape from the previous tab.");
            return;
        }
        egui::ComboBox::from_id_salt("selected")
            .selected_text(self.selected.map_or_else(
                || "Choose an object".to_string(),
                |i| format!("#{}   {}", i + 1, name(self.items[i].kind)),
            ))
            .width(ui.available_width())
            .show_ui(ui, |ui| {
                for (i, item) in self.items.iter().enumerate() {
                    ui.selectable_value(
                        &mut self.selected,
                        Some(i),
                        format!("#{}   {}", i + 1, name(item.kind)),
                    );
                }
            });
        let Some(i) = self.selected else { return };
        let step = self.camera.step().min(1.);
        let item = &mut self.items[i];
        for j in 0..item.count() {
            edit_node(ui, item, j, step);
        }
        if item.kind != Shape::Point {
            constraint_ui(ui, item, step);
        }
        let delete = !ui.ctx().text_edit_focused()
            && ui.input_mut(|input| input.consume_key(egui::Modifiers::NONE, Key::Delete));
        if ui.button("Delete object").clicked() || delete {
            self.drag = None;
            construction::remove(&mut self.items, i);
            self.pending = None;
            self.selected = None;
        }
    }
    fn snap(&self, p: Point, index: usize, origin: Option<Point>) -> Node {
        if self.snap
            && let Some(node) =
                construction::nearest(&self.items[..index], p, origin, 11. / self.camera.scale)
        {
            return node;
        }
        if self.grid {
            let step = self.camera.step();
            return Node::free(Point::new((p.re / step).round(), (p.im / step).round()) * step);
        }
        Node::free(p)
    }
    fn add(&mut self, kind: Shape, node: Node) {
        if self.items.len() >= MAX_ITEMS {
            return;
        }
        let start = match (kind, self.pending) {
            (Shape::Point, _) => node,
            (_, None) => {
                self.pending = Some(node);
                return;
            }
            (_, Some(a)) if (node.point - a.point).norm() < 1e-9 => return,
            (_, Some(a)) => a,
        };
        self.selected = Some(self.items.len());
        self.items.push(Item::new(kind, start, node));
        self.pending = None;
    }
    fn canvas(&mut self, ui: &mut Ui) {
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
        if self.camera.scale == 0. {
            self.camera.fit_bounds(drawing::bounds(&self.items), rect);
        }
        self.camera.zoom(ui, rect, &response);
        if response.secondary_clicked() && self.pending.take().is_none() {
            self.tool = None;
        }
        let cursor = response
            .interact_pointer_pos()
            .or_else(|| response.hover_pos())
            .map(|p| self.camera.world(rect, p));
        let preview = cursor.and_then(|p| self.pointer(p, &response));
        if response.dragged() && self.drag.is_none() {
            self.camera.focus -= self.camera.vector(response.drag_delta());
        }
        if !response.dragged() {
            self.drag = None;
        }
        let invalid = self.solve();
        self.paint(ui, rect, preview, invalid);
    }
    fn paint(&self, ui: &Ui, rect: Rect, preview: Option<Node>, invalid: Option<usize>) {
        let painter = ui.painter_at(rect);
        let ink = ui.visuals().text_color();
        painter.rect_filled(rect, 8., ui.visuals().extreme_bg_color);
        self.camera.grid(&painter, rect, ink);
        let view = View {
            painter,
            rect,
            camera: &self.camera,
        };
        let accent = ui.visuals().selection.bg_fill;
        for edge in drawing::edges(&self.items, self.mesh) {
            view.line(edge, Stroke::new(1.6, Color32::from_rgb(34, 167, 146)));
        }
        for (i, &item) in self.items.iter().enumerate() {
            let chosen = Some(i) == self.selected;
            let color = if invalid == Some(i) {
                ui.visuals().warn_fg_color
            } else if chosen {
                accent
            } else {
                ink
            };
            view.object(item, color, chosen);
        }
        if self.snap
            && self.tool == Some(Shape::Line)
            && let Some(start) = self.pending
        {
            for point in construction::guides(&self.items, start.point) {
                let at = self.camera.screen(rect, point);
                view.painter
                    .circle_stroke(at, 6., Stroke::new(1.5, ui.visuals().warn_fg_color));
            }
        }
        if let Some(node) = preview {
            view.preview(node, self.pending, self.tool, accent);
        }
    }
    fn pointer(&mut self, p: Point, response: &egui::Response) -> Option<Node> {
        if let Some(kind) = self.tool {
            if response.dragged() || self.items.len() >= MAX_ITEMS {
                return None;
            }
            let origin = self
                .pending
                .filter(|_| kind == Shape::Line)
                .map(|n| n.point);
            let node = self.snap(p, self.items.len(), origin);
            if response.clicked() {
                self.add(kind, node);
            }
            return Some(node);
        }
        if response.drag_started() {
            let start = p - self
                .camera
                .vector(response.total_drag_delta().unwrap_or_default());
            self.drag = self.handle_at(start);
        }
        if response.clicked() {
            self.selected = self.handle_at(p).map(|h| h.0).or_else(|| {
                self.items
                    .iter()
                    .rposition(|item| item.distance(p) < 9. / self.camera.scale)
            });
        }
        let (i, j) = self.drag?;
        self.selected = Some(i);
        let item = self.items[i];
        let from = (j == 1 && item.kind == Shape::Line).then_some(item.ends[0].point);
        let node = if j == 1 && item.lock != Constraint::Free {
            Node::free(p)
        } else {
            self.snap(p, i, from)
        };
        move_end(&mut self.items[i], j, node);
        Some(node)
    }
    fn handle_at(&self, p: Point) -> Option<(usize, usize)> {
        self.items
            .iter()
            .enumerate()
            .flat_map(|(i, item)| (0..item.count()).map(move |j| (i, j)))
            .filter_map(|(i, j)| {
                let node = self.items[i].ends[j];
                let distance = (node.point - p).norm() * self.camera.scale;
                (distance < 12.).then_some((
                    (i, j),
                    distance + if node.link.is_some() { 0.1 } else { 0. },
                ))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|t| t.0)
    }
}
fn move_end(item: &mut Item, j: usize, node: Node) {
    if j == 0 && item.kind == Shape::Circle && item.ends[1].link.is_none() {
        item.ends[1].point += node.point - item.ends[0].point;
    }
    item.ends[j] = node;
}
fn edit_node(ui: &mut Ui, item: &mut Item, j: usize, step: f64) {
    let label = match item.kind {
        Shape::Point => "Position",
        Shape::Circle => ["Center", "Rim"][j],
        Shape::Line => ["Start", "End"][j],
    };
    ui.horizontal_wrapped(|ui| {
        ui.strong(label);
        if let Some(link) = item.ends[j].link {
            ui.weak(link.label());
            if ui.small_button("Detach").clicked() {
                item.ends[j].link = None;
            }
        }
    });
    let mut p = item.ends[j].point;
    ui.horizontal_wrapped(|ui| {
        let x = numeric(ui, &mut p.re, "x ", step);
        let y = numeric(ui, &mut p.im, "y ", step);
        if x || y {
            if j == 1 {
                item.lock = Constraint::Free;
            }
            move_end(item, j, Node::free(p));
        }
    });
}
fn constraint_ui(ui: &mut Ui, item: &mut Item, step: f64) {
    let label = if item.kind == Shape::Circle {
        "Radius"
    } else {
        "Length"
    };
    ui.horizontal_wrapped(|ui| {
        ui.strong(format!("{label}  {} mm", number(item.length())));
        if item.kind == Shape::Line {
            ui.weak(format!(
                "{:.2}°",
                (item.ends[1].point - item.ends[0].point).arg().to_degrees()
            ));
        }
    });
    let old = item.lock;
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut item.lock, Constraint::Free, "Free");
        if item.kind == Shape::Line {
            ui.selectable_value(&mut item.lock, Constraint::Horizontal, "Horizontal");
            ui.selectable_value(&mut item.lock, Constraint::Vertical, "Vertical");
        }
        if ui
            .selectable_label(
                matches!(item.lock, Constraint::Length(_)),
                format!("Fix {}", label.to_lowercase()),
            )
            .clicked()
        {
            item.lock = Constraint::Length(item.length().max(1e-6));
        }
        if let Constraint::Length(d) = &mut item.lock {
            ui.add(
                egui::DragValue::new(d)
                    .range(1e-9..=1e8)
                    .speed(step / 100.)
                    .suffix(" mm")
                    .max_decimals(9),
            );
        }
    });
    if item.lock != old {
        item.ends[1].link = None;
    }
}
struct View<'a> {
    painter: egui::Painter,
    rect: Rect,
    camera: &'a Camera,
}
impl View<'_> {
    fn line(&self, points: [Point; 2], stroke: Stroke) {
        self.painter
            .line_segment(points.map(|p| self.camera.screen(self.rect, p)), stroke);
    }
    fn object(&self, item: Item, color: Color32, selected: bool) {
        let stroke = Stroke::new(if selected { 2.8 } else { 1.8 }, color);
        let screen = |p| self.camera.screen(self.rect, p);
        match item.kind {
            Shape::Circle => {
                self.painter.circle_stroke(
                    screen(item.ends[0].point),
                    (item.length() * self.camera.scale) as f32,
                    stroke,
                );
                if selected {
                    self.line(item.coords(), Stroke::new(1., color.gamma_multiply(0.6)));
                }
            }
            Shape::Line => self.line(item.coords(), stroke),
            _ => {}
        }
        for n in &item.ends[..item.count()] {
            let radius = if selected || item.kind == Shape::Point {
                5.
            } else {
                3.
            };
            self.painter.circle_filled(screen(n.point), radius, color);
            if n.link.is_some() {
                self.painter
                    .circle_stroke(screen(n.point), radius + 3., Stroke::new(1., color));
            }
        }
    }
    fn preview(&self, node: Node, start: Option<Node>, kind: Option<Shape>, color: Color32) {
        if let (Some(a), Some(shape)) = (start, kind) {
            self.object(Item::new(shape, a, node), color, true);
        }
        let pos = self.camera.screen(self.rect, node.point);
        self.painter.circle_stroke(pos, 8., Stroke::new(1.5, color));
        let label = node.link.map_or_else(
            || format!("{:.3}, {:.3}", node.point.re, node.point.im),
            Link::label,
        );
        let (dx, align) = if self.rect.right() - pos.x < 190. {
            (-12., Align2::RIGHT_BOTTOM)
        } else {
            (12., Align2::LEFT_BOTTOM)
        };
        self.painter.text(
            pos + vec2(dx, -9.),
            align,
            label,
            FontId::proportional(14.),
            color,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inserted_triangle_keeps_shared_corners_when_moved() {
        let mut s = Sketch::default();
        s.insert_figure(&Figure::new(Kind::Triangle));
        s.items[0].ends[0].point = Point::I;
        assert!(s.solve().is_none());
        assert_eq!(s.items[2].ends[1].point, Point::I);
        assert_eq!(s.handle_at(Point::I), Some((0, 0)));
    }
}
