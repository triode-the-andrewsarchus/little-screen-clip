mod gestures;
use super::super::measure::hex;
use super::graph::*;
use egui::{Color32, Pos2, Rect, Sense, StrokeKind, Ui, Vec2, vec2};

#[derive(Clone, Copy, PartialEq, Default)]
enum Selection {
    #[default]
    None,
    Node(usize),
    Group(u64),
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
    drag: Option<gestures::Drag>,
    wheel_target: Option<usize>,
    wheel_lines: f32,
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
            wheel_target: None,
            wheel_lines: 0.,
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
    fn history_controls(&mut self, ui: &mut Ui) {
        use egui::{Key, Modifiers};

        // A drag becomes one history entry on release. Don't restore a different
        // graph while the gesture still holds the old node indices.
        let ready = self.drag.is_none() && self.before.is_none();
        let shortcuts = ready && !ui.ctx().text_edit_focused() && !ui.input(|i| i.modifiers.alt);
        // egui's key matching tolerates extra Shift, so consume redo first.
        let redo = shortcuts
            && ui.input_mut(|i| {
                i.consume_key(Modifiers::COMMAND | Modifiers::SHIFT, Key::Z)
                    || i.consume_key(Modifiers::COMMAND, Key::Y)
            });
        let undo = shortcuts && ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Z));
        if ui
            .add_enabled(ready && !self.undo.is_empty(), egui::Button::new("Undo"))
            .on_hover_text("Undo (Ctrl+Z)")
            .clicked()
            || undo
        {
            self.history(true);
        }
        if ui
            .add_enabled(ready && !self.redo.is_empty(), egui::Button::new("Redo"))
            .on_hover_text("Redo (Ctrl+Y or Ctrl+Shift+Z)")
            .clicked()
            || redo
        {
            self.history(false);
        }
    }
    pub fn toolbar(&mut self, ui: &mut Ui) {
        self.history_controls(ui);
        ui.separator();
        if ui
            .add_enabled(
                matches!(self.selected, Selection::Node(_)),
                egui::Button::selectable(self.connect, "Connect"),
            )
            .on_hover_text("Click a node or empty space to connect it to the selected node.")
            .clicked()
        {
            self.connect = !self.connect;
        }
        let can_delete = self.can_delete() && self.drag.is_none();
        let delete_key = can_delete
            && !ui.ctx().egui_wants_keyboard_input()
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Delete));
        if ui
            .add_enabled(can_delete, egui::Button::new("Delete"))
            .clicked()
            || delete_key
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
            if let Some(r) = self.wheel_target.and_then(|i| self.graph.ramps.get(i)) {
                ui.weak(format!("{} colors · scroll to adjust", r.steps + 2));
            } else {
                ui.weak(format!("{} nodes", self.graph.nodes.len()));
            }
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
        match self.selected {
            Selection::Ramp(_) => true,
            Selection::Node(_) => self.graph.nodes.len() > 1,
            Selection::Group(mask) => (mask.count_ones() as usize) < self.graph.nodes.len(),
            Selection::None => false,
        }
    }
    fn delete(&mut self) {
        match self.selected {
            Selection::Node(i) => self.graph.remove(i),
            Selection::Group(_) => {
                for i in (0..self.graph.nodes.len()).rev() {
                    if self.selected.contains(i) {
                        self.graph.remove(i);
                    }
                }
            }
            Selection::Ramp(i) => {
                self.graph.ramps.remove(i);
            }
            Selection::None => return,
        }
        self.select(Selection::Node(0));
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
        let marquee = self.drag_nodes(&r, area, &mut positions);

        let hover = r.hover_pos();
        let ramp = self.ramp_gestures(ui, &r, area, &mut positions);
        let target = |point| gestures::node_at(&positions, point);
        self.draw_ramps(&p, &positions, ramp);
        if r.clicked()
            && let Some(pos) = r.interact_pointer_pos()
        {
            self.click(area, pos, target(pos), ramp);
        }
        let accent = ui.visuals().hyperlink_color;
        let hovered = hover.and_then(target);
        if let Selection::Node(start) = self.selected
            && (self.connect || matches!(self.drag, Some(gestures::Drag::Link(_))))
            && let Some(pos) = hover
        {
            let end = hovered.map_or(pos, |i| positions[i]);
            p.line_segment([positions[start], end], (5., Color32::BLACK));
            p.line_segment([positions[start], end], (2.5, accent));
        }
        for (i, point) in positions.iter().copied().enumerate() {
            let selected = self.selected.contains(i);
            p.circle_filled(point, 17., Color32::BLACK);
            p.circle_filled(point, 14., color(self.graph.nodes[i].rgb));
            if selected || hovered == Some(i) {
                p.circle_stroke(
                    point,
                    17.,
                    (2.5, if selected { accent } else { Color32::WHITE }),
                );
            }
        }
        if let Some(rect) = marquee {
            p.rect(
                rect,
                2.,
                accent.gamma_multiply(0.15),
                (1., accent),
                StrokeKind::Inside,
            );
        }
        r.on_hover_cursor(if hovered.is_some() && ui.input(|i| i.modifiers.shift) {
            egui::CursorIcon::Grab
        } else {
            egui::CursorIcon::Crosshair
        });
    }
    fn promote(&mut self, index: usize, fraction: f32) -> Option<usize> {
        let id = self.graph.split_ramp(index, fraction)?;
        self.select(Selection::Node(id));
        Some(id)
    }
    fn draw_ramps(&self, p: &egui::Painter, points: &[Pos2], hover: Option<usize>) {
        for (i, &r) in self.graph.ramps.iter().enumerate() {
            let (a, b) = (points[r.a], points[r.b]);
            if hover == Some(i) || self.selected == Selection::Ramp(i) {
                p.line_segment([a, b], (25., Color32::WHITE));
            }
            p.line_segment([a, b], (22., Color32::BLACK));
            let colors = self.graph.ramp_colors(r);
            let delta = (b - a) / colors.len() as f32;
            for (j, c) in colors.into_iter().enumerate() {
                let start = a + delta * j as f32;
                p.line_segment([start, start + delta], (16., color(c)));
            }
        }
    }
    fn click(&mut self, rect: Rect, pos: Pos2, node: Option<usize>, ramp: Option<usize>) {
        if let Some(i) = ramp
            && node.is_none()
            && !self.connect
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
        if self.connect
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
            Selection::Group(mask) => {
                ui.weak("Shift-drag a node to move the group");
                picker.heading(format!("{} nodes selected", mask.count_ones()));
                picker.horizontal_wrapped(|ui| {
                    for (i, n) in self.graph.nodes.iter().enumerate() {
                        if self.selected.contains(i) {
                            let (rect, _) =
                                ui.allocate_exact_size(Vec2::splat(30.), Sense::hover());
                            ui.painter().rect_filled(rect, 4., color(n.rgb));
                        }
                    }
                });
                picker.weak("Click a single node to edit its color.");
            }
            Selection::Node(i) => {
                ui.weak(if self.connect {
                    "Click a node or empty space to connect."
                } else if ui.available_width() < 347. {
                    "Drag to link · Shift-drag to move"
                } else {
                    "Click to add · drag to link · Shift-drag to move"
                })
                .on_hover_text(
                    "Click empty space to add a node. Drag across nodes to select a group.",
                );
                let c = &mut self.graph.nodes[i].rgb;
                edit_node(ui, c, &mut self.field);
                picker.horizontal(|ui| self.picker.layout_controls(ui));
                if self.picker.field(picker, height, c) {
                    self.field = hex(color(*c));
                }
            }
            Selection::Ramp(i) => {
                ui.weak("Right-click a shade to make it a node");
                picker.heading("Ramp");
                picker.add_space(12.);
                let colors = self.graph.ramp_colors(self.graph.ramps[i]);
                let r = &mut self.graph.ramps[i];
                let (rect, bar) = picker.allocate_exact_size(
                    vec2(picker.available_width(), height * 0.33),
                    Sense::click(),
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
                if bar.secondary_clicked()
                    && let Some(pos) = bar.interact_pointer_pos()
                {
                    self.promote(i, (pos.x - rect.left()) / rect.width());
                }
            }
            Selection::None => {
                ui.weak("Click to add · drag to select");
                picker.weak("Select a node to edit its color or a link to edit its ramp.");
            }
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

#[test]
fn graph_history_shortcuts_restore_a_split_and_its_selection() {
    use egui::{Event, Key, Modifiers};
    let ctx = egui::Context::default();
    let mut editor = Editor::default();
    let original = editor.graph.clone();
    editor.checkpoint((original.clone(), editor.selected));
    let id = editor.promote(0, 0.5).unwrap();
    let split = editor.graph.clone();
    let press = |editor: &mut Editor, key, shift| {
        let modifiers = Modifiers {
            ctrl: true,
            command: true,
            shift,
            ..Default::default()
        };
        let input = egui::RawInput {
            events: vec![
                Event::ModifiersChanged(modifiers),
                Event::Key {
                    key,
                    physical_key: None,
                    pressed: true,
                    repeat: false,
                    modifiers,
                },
            ],
            ..Default::default()
        };
        let _ = ctx.run_ui(input, |ui| editor.history_controls(ui));
    };
    for (key, shift) in [(Key::Y, false), (Key::Z, true)] {
        press(&mut editor, Key::Z, false);
        assert_eq!(editor.graph, original);
        assert!(editor.selected == Selection::Node(2));
        press(&mut editor, key, shift);
        assert_eq!(editor.graph, split);
        assert!(editor.selected == Selection::Node(id));
    }
}
