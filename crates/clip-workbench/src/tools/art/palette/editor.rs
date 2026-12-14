use super::super::measure::hex;
use super::graph::*;
use egui::{Color32, Pos2, Rect, Sense, StrokeKind, Ui, Vec2, vec2};

#[derive(Clone, Copy, PartialEq, Default)]
enum Selection {
    #[default]
    None,
    Node(usize),
    Ramp(usize),
}

pub struct Editor {
    pub graph: Graph,
    selected: Selection,
    connect: bool,
    field: String,
    picker: super::picker::Picker,
    steps: u8,
    undo: Vec<(Graph, Selection)>,
    redo: Vec<(Graph, Selection)>,
    drag: Option<usize>,
    before: Option<(Graph, Selection)>,
}
impl Default for Editor {
    fn default() -> Self {
        let mut s = Self {
            graph: Graph::default(),
            selected: Selection::None,
            connect: false,
            field: String::new(),
            picker: Default::default(),
            steps: 3,
            undo: vec![],
            redo: vec![],
            drag: None,
            before: None,
        };
        s.select(Selection::Node(2));
        s
    }
}
impl Editor {
    fn select(&mut self, selection: Selection) {
        self.selected = selection;
        self.connect = false;
        if let Selection::Node(i) = selection {
            self.field = hex(color(self.graph.nodes[i].rgb));
        }
    }
    pub fn replace(&mut self, graph: Graph) {
        self.drag = None;
        self.before = None;
        self.checkpoint((self.graph.clone(), self.selected));
        self.graph = graph;
        self.select(Selection::Node(0));
    }
    fn checkpoint(&mut self, g: (Graph, Selection)) {
        if self.undo.len() == 80 {
            self.undo.remove(0);
        }
        self.undo.push(g);
        self.redo.clear();
    }
    fn history(&mut self, back: bool) {
        let (from, to) = if back {
            (&mut self.undo, &mut self.redo)
        } else {
            (&mut self.redo, &mut self.undo)
        };
        if let Some((g, selected)) = from.pop() {
            to.push((std::mem::replace(&mut self.graph, g), self.selected));
            self.select(selected);
        }
    }
    pub fn toolbar(&mut self, ui: &mut Ui) {
        if ui
            .add_enabled(!self.undo.is_empty(), egui::Button::new("Undo"))
            .clicked()
        {
            self.history(true);
        }
        if ui
            .add_enabled(!self.redo.is_empty(), egui::Button::new("Redo"))
            .clicked()
        {
            self.history(false);
        }
        ui.separator();
        if ui
            .add_enabled(
                matches!(self.selected, Selection::Node(_)),
                egui::Button::selectable(self.connect, "Connect"),
            )
            .on_hover_text(
                "Choose another node or a blank point to create a ramp. Shift-click also connects.",
            )
            .clicked()
        {
            self.connect = !self.connect;
        }
        if ui
            .add_enabled(self.can_delete(), egui::Button::new("Delete"))
            .clicked()
        {
            self.checkpoint((self.graph.clone(), self.selected));
            self.delete();
        }
        ui.separator();
        if ui
            .button("New")
            .on_hover_text("Start with one color")
            .clicked()
        {
            self.replace(Graph::from_colors(vec![[63, 165, 214]]));
        }
        if ui.button("Example").clicked() {
            self.replace(Graph::default());
        }
    }
    pub fn show(&mut self, ui: &mut Ui, picker: &mut Ui, height: f32) {
        ui.horizontal(|ui| {
            ui.strong("Color ramps");
            ui.weak(format!("{} nodes", self.graph.nodes.len()));
            ui.set_min_height(ui.spacing().interact_size.y);
        });
        let old = (self.graph.clone(), self.selected);
        self.canvas(ui, height);
        self.inspector(ui, picker, height);
        if self.graph != old.0 && self.before.is_none() {
            self.before = Some(old);
        }
        if !ui.input(|i| i.pointer.primary_down())
            && let Some(g) = self.before.take()
            && g.0 != self.graph
        {
            self.checkpoint(g);
        }
    }
    fn can_delete(&self) -> bool {
        matches!(self.selected, Selection::Ramp(_))
            || (self.graph.nodes.len() > 1 && matches!(self.selected, Selection::Node(_)))
    }
    fn delete(&mut self) {
        match self.selected {
            Selection::Node(i) => self.graph.remove(i),
            Selection::Ramp(i) => {
                self.graph.ramps.remove(i);
            }
            Selection::None => return,
        }
        self.select(Selection::Node(0));
    }
    fn drag_node(&mut self, r: &egui::Response, area: Rect, positions: &mut [Pos2]) {
        if r.drag_started() {
            self.drag = r
                .ctx
                .input(|i| i.pointer.press_origin())
                .and_then(|point| positions.iter().rposition(|p| p.distance(point) <= 18.));
            if let Some(i) = self.drag {
                self.select(Selection::Node(i));
            }
        }
        if r.dragged()
            && let Some(i) = self.drag
            && let Some(pos) = r.interact_pointer_pos()
        {
            positions[i] = area.clamp(pos);
            self.graph.nodes[i].pos = ((area.clamp(pos) - area.min) / area.size()).into();
        }
        if r.drag_stopped() {
            self.drag = None;
        }
    }
    fn canvas(&mut self, ui: &mut Ui, height: f32) {
        let (rect, r) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 7., Color32::from_rgb(22, 25, 32));
        let area = rect.shrink(20.);
        let mut positions: Vec<_> = self
            .graph
            .nodes
            .iter()
            .map(|n| area.min + Vec2::from(n.pos) * area.size())
            .collect();
        self.drag_node(&r, area, &mut positions);
        let target = |point: Pos2| positions.iter().rposition(|p| p.distance(point) <= 18.);
        let hover = r.hover_pos();
        let ramp = self.draw_ramps(&p, &positions, hover);
        if r.clicked()
            && let Some(pos) = r.interact_pointer_pos()
        {
            self.click(
                area,
                pos,
                target(pos),
                ramp,
                ui.input(|i| i.modifiers.shift),
            );
        }
        let accent = ui.visuals().hyperlink_color;
        for (i, point) in positions.iter().copied().enumerate() {
            let selected = self.selected == Selection::Node(i);
            if selected
                && self.connect
                && let Some(pos) = hover
            {
                p.line_segment([point, pos], (2., accent));
            }
            p.circle_filled(point, 17., Color32::BLACK);
            p.circle_filled(point, 14., color(self.graph.nodes[i].rgb));
            if selected || hover.and_then(target) == Some(i) {
                p.circle_stroke(
                    point,
                    17.,
                    (2.5, if selected { accent } else { Color32::WHITE }),
                );
            }
        }
        r.on_hover_cursor(egui::CursorIcon::Crosshair);
    }
    fn draw_ramps(&self, p: &egui::Painter, points: &[Pos2], hover: Option<Pos2>) -> Option<usize> {
        let mut hit = None;
        for (i, &r) in self.graph.ramps.iter().enumerate() {
            let (a, b) = (points[r.a], points[r.b]);
            let dist = |pos: Pos2| {
                let ab = b - a;
                let t = ((pos - a).dot(ab) / ab.length_sq().max(1e-5)).clamp(0., 1.);
                (a + ab * t).distance(pos)
            };
            let over = hover.is_some_and(|pos| dist(pos) < 10.);
            if over {
                hit = Some(i);
            }
            let selected = self.selected == Selection::Ramp(i);
            if over || selected {
                p.line_segment([a, b], (21., Color32::WHITE));
            }
            let colors = self.graph.ramp_colors(r);
            let delta = (b - a) / colors.len() as f32;
            for (j, c) in colors.into_iter().enumerate() {
                let start = a + delta * j as f32;
                p.line_segment([start, start + delta], (16., color(c)));
            }
        }
        hit
    }
    fn click(
        &mut self,
        rect: Rect,
        pos: Pos2,
        node: Option<usize>,
        ramp: Option<usize>,
        shift: bool,
    ) {
        if let Some(i) = ramp
            && node.is_none()
            && !self.connect
            && !shift
        {
            self.select(Selection::Ramp(i));
            return;
        }
        let id = if let Some(id) = node {
            id
        } else {
            if self.graph.nodes.len() >= MAX_NODES {
                return;
            }
            let pos = ((rect.clamp(pos) - rect.min) / rect.size()).into();
            let rgb = match self.selected {
                Selection::Node(i) => self.graph.nodes[i].rgb,
                _ => [230, 144, 67],
            };
            self.graph.nodes.push(Node { pos, rgb });
            self.graph.nodes.len() - 1
        };
        if (shift || self.connect)
            && let Selection::Node(i) = self.selected
        {
            self.graph.connect(i, id, self.steps);
        }
        self.select(Selection::Node(id));
    }
    pub fn assign(&mut self, c: Rgb) {
        if let Selection::Node(i) = self.selected
            && self.graph.nodes[i].rgb != c
        {
            self.checkpoint((self.graph.clone(), self.selected));
            self.graph.nodes[i].rgb = c;
            self.select(Selection::Node(i));
        }
    }
    pub fn node_selected(&self) -> bool {
        matches!(self.selected, Selection::Node(_))
    }
    fn inspector(&mut self, ui: &mut Ui, picker: &mut Ui, height: f32) {
        match self.selected {
            Selection::Node(i) => {
                ui.weak(if self.connect {
                    "Click a node or empty space to connect."
                } else {
                    "Click to add · Shift-click to link"
                });
                let c = &mut self.graph.nodes[i].rgb;
                edit_node(ui, c, &mut self.field);
                if self.picker.show(picker, height, c) {
                    self.field = hex(color(*c));
                }
            }
            Selection::Ramp(i) => {
                ui.weak("Select a node to edit its color");
                picker.heading("Ramp");
                picker.add_space(12.);
                let colors = self.graph.ramp_colors(self.graph.ramps[i]);
                let r = &mut self.graph.ramps[i];
                let (rect, _) = picker.allocate_exact_size(
                    vec2(picker.available_width(), height * 0.33),
                    Sense::hover(),
                );
                for (i, &c) in colors.iter().enumerate() {
                    let w = rect.width() / colors.len() as f32;
                    let cell = Rect::from_min_size(
                        rect.min + vec2(w * i as f32, 0.),
                        vec2(w, rect.height()),
                    );
                    picker.painter().rect_filled(cell, 0., color(c));
                }
                picker.add_space(8.);
                picker.label("Colors between nodes");
                picker.spacing_mut().slider_width = (picker.available_width() - 80.).max(50.);
                picker.add(egui::Slider::new(&mut r.steps, 0..=MAX_STEPS));
                self.steps = r.steps;
                picker.horizontal(|ui| {
                    ui.label("Blend");
                    ui.selectable_value(&mut r.perceptual, true, "OKLab");
                    ui.selectable_value(&mut r.perceptual, false, "RGB");
                });
                let ends = [r.a, r.b];
                picker.horizontal(|ui| {
                    for id in ends {
                        if ui
                            .button(format!("Edit {}", hex(color(self.graph.nodes[id].rgb))))
                            .clicked()
                        {
                            self.select(Selection::Node(id));
                        }
                    }
                });
            }
            _ => {}
        }
    }
}

fn edit_node(ui: &mut Ui, c: &mut Rgb, field: &mut String) {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(44., 30.), Sense::hover());
        ui.painter().rect_filled(rect, 4., color(*c));
        ui.painter().rect_stroke(
            rect,
            4.,
            ui.visuals().widgets.noninteractive.bg_stroke,
            StrokeKind::Inside,
        );
        let edit = ui.add(
            egui::TextEdit::singleline(field)
                .desired_width(84.)
                .char_limit(7)
                .align(egui::Align2::LEFT_CENTER),
        );
        let text = field.trim_start_matches('#');
        if edit.changed()
            && text.len() == 6
            && let Ok(n) = u32::from_str_radix(text, 16)
        {
            let [_, r, g, b] = n.to_be_bytes();
            *c = [r, g, b];
        }
        if edit.lost_focus() {
            *field = hex(color(*c));
        }
        ui.weak(format!("RGB   {}  {}  {}", c[0], c[1], c[2]));
    });
}

#[test]
fn eyedropper_undo_and_redo_keep_the_edited_node_selected() {
    let mut editor = Editor::default();
    let original = editor.graph.clone();
    editor.assign([33, 138, 194]);
    editor.history(true);
    assert_eq!(editor.graph, original);
    assert!(editor.selected == Selection::Node(2));
    editor.history(false);
    assert_eq!(editor.graph.nodes[2].rgb, [33, 138, 194]);
    assert_eq!(editor.field, "#218AC2");
}
