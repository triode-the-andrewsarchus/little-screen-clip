use super::super::surface::paint_picker;
use super::*;
use crate::text_editor::{FILLS, PAINTS};
use clip_ui::buttons::toggle;
use options::Setting;

#[derive(Default)]
pub(super) struct Form {
    label: String,
    bend: f32,
    points: Vec<Vec2>,
    radius: String,
}
impl Form {
    pub fn read(s: &str, item: &Item) -> Self {
        Self {
            label: item.text(s).into(),
            points: item.points.iter().map(Point::value).collect(),
            radius: item.radius.as_ref().map_or("", |r| &s[r.clone()]).into(),
            bend: item.options.bend(s),
        }
    }
}

impl Picture {
    pub(in crate::text_editor::builder::graph) fn modes(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
        selection: Option<Pick>,
    ) -> bool {
        let old = (view.schematic, view.matrix);
        let mut current = old;
        ui.add_space(5.);
        ui.horizontal_wrapped(|ui| {
            for (label, state) in [
                ("Canvas", (false, false)),
                ("Nodes", (true, false)),
                ("Matrix", (false, true)),
            ] {
                ui.add_enabled_ui(state == (false, false) || self.end.is_some(), |ui| {
                    ui.selectable_value(&mut current, state, label);
                });
            }
            if old == (false, false) {
                ui.separator();
                toggle(ui, &mut view.snap, "Snap")
                    .on_hover_text("Round to 0.25 cm. Hold Shift to invert.");
                view.controls(ui, p);
            }
        });
        if old == current {
            return false;
        }
        self.cancel();
        if current == (false, false) {
            let selected =
                selection.and_then(|p| self.items.iter().position(|item| item.pick == Some(p)));
            self.select(s, selected);
        }
        (view.schematic, view.matrix) = current;
        view.reset();
        true
    }

    pub(super) fn toolbar(&mut self, ui: &mut Ui) {
        let before = self.input.tool;
        ui.horizontal_wrapped(|ui| {
            for (tool, label) in [
                (Tool::Select, "Select"),
                (Tool::Connect, "Connect"),
                (Tool::Node, "Node"),
                (Tool::Line, "Line"),
                (Tool::Rectangle, "Rectangle"),
                (Tool::Circle, "Circle"),
                (Tool::Curve, "Curve"),
            ] {
                let enabled = match tool {
                    Tool::Select => true,
                    Tool::Connect => self.end.is_some(),
                    _ => self.end.is_some() && self.mapping.is_some(),
                };
                ui.add_enabled_ui(enabled, |ui| {
                    ui.selectable_value(&mut self.input.tool, tool, label);
                })
                .response
                .on_disabled_hover_text("Placement needs one TikZ picture with ordinary axes.");
            }
        });
        if self.input.tool != before {
            self.cancel();
            self.note = None;
            self.name.clear();
        }
        if self.input.tool != Tool::Select {
            ui.horizontal_wrapped(|ui| {
                if matches!(self.input.tool, Tool::Connect | Tool::Line | Tool::Curve) {
                    self.new_arrow.choose(ui, "tikz_new_arrow");
                }
                if self.input.tool == Tool::Connect {
                    self.new_route.choose(ui);
                }
                if self.input.tool == Tool::Node {
                    self.shape.choose(ui, "tikz_node_shape");
                }
                if matches!(self.input.tool, Tool::Node | Tool::Connect) {
                    field(ui, &mut self.name, "Optional label", 174.);
                }
                ui.small(self.help());
            });
        }
    }

    fn help(&self) -> &'static str {
        match self.input.tool {
            Tool::Select => "Select a shape or drag it to move",
            Tool::Node => "Click to place the node",
            Tool::Connect if self.input.start.is_some() => "Choose the destination",
            Tool::Connect => "Drag between nodes or click each in turn",
            Tool::Circle => "Drag from the center to set the radius",
            Tool::Rectangle => "Drag between opposite corners",
            Tool::Curve => "Drag between ends, then adjust the handles",
            Tool::Line => "Drag between endpoints",
        }
    }

    fn outline(&mut self, ui: &mut Ui, s: &str) {
        ui.horizontal(|ui| {
            ui.strong("Objects");
            ui.small(self.items.len().to_string());
        });
        if self.items.is_empty() {
            ui.label("Select a drawing tool to start.");
            return;
        }
        let mut next = None;
        for (i, item) in self.items.iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                ui.add_sized(
                    [84., 23.],
                    egui::Label::new(egui::RichText::new(item.kind.name()).weak()).truncate(),
                );
                if ui.selectable_label(false, item.title(s)).clicked() {
                    next = Some(i);
                }
            });
        }
        if next.is_some() {
            self.select(s, next);
            self.input.tool = Tool::Select;
        }
        ui.separator();
        ui.small("The canvas includes macro and loop output. Edit those definitions in Source.");
    }

    pub(in crate::text_editor::builder::graph) fn properties(
        &mut self,
        ui: &mut Ui,
        mut panel: drawing::Inspector<'_>,
    ) -> Option<String> {
        let s = panel.source;
        let Some(i) = self.selected else {
            self.outline(ui, s);
            return None;
        };
        let item = &self.items[i];
        let mut back = false;
        ui.horizontal_wrapped(|ui| {
            back = ui.selectable_label(false, "‹ Objects").clicked();
            ui.strong(item.kind.name());
            if let Some(id) = item.name() {
                ui.monospace(short(id, 17));
            }
            panel.line(ui, item.range.clone());
        });
        if back {
            self.select(s, None);
            return None;
        }
        let mut edit = self.form.caption(ui, s, panel.palette, item);
        if item.kind == Command::Connect {
            let [a, b] = [&item.refs[0], &item.refs[1]];
            let symbol = match item.options.arrow(s) {
                Arrow::Forward => "→",
                Arrow::Reverse => "←",
                Arrow::Both => "↔",
                Arrow::Line => "—",
            };
            ui.label(format!(
                "{}  {symbol}  {}",
                &s[a.span.clone()],
                &s[b.span.clone()]
            ));
        }
        if item.kind != Command::Coordinate {
            ui.separator();
            edit = self.form.style(ui, s, item, &self.colors).or(edit);
        }
        if !item.points.is_empty() {
            ui.separator();
            edit = self.form.coordinates(ui, s, panel.palette, item).or(edit);
        }
        ui.separator();
        let mut remove = false;
        ui.horizontal_wrapped(|ui| {
            if item.name().is_some()
                && ui
                    .add(
                        ButtonRole::Secondary
                            .button("Connect…", panel.palette)
                            .compact(),
                    )
                    .clicked()
            {
                self.input.tool = Tool::Connect;
                self.name.clear();
                self.input.start = Some(i);
            }
            if let Some(range) = item.removable(s)
                && ui
                    .add(
                        ButtonRole::Destructive
                            .button("Remove", panel.palette)
                            .compact(),
                    )
                    .clicked()
            {
                edit = Some(replace(s, range, ""));
                remove = true;
            }
        });
        if !remove && edit.is_some() {
            self.request(panel.view);
        }
        edit
    }
}

impl Form {
    fn caption(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, item: &Item) -> Option<String> {
        if item.label.is_none() && item.label_at.is_none() {
            return None;
        }
        if !edit::literal(item.text(s)) {
            ui.label(item.title(s));
            ui.weak("Edit this formatted label in Source.");
            return None;
        }
        let valid = edit::literal(&self.label);
        let apply = ui
            .horizontal_wrapped(|ui| {
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.label)
                        .desired_width(194.)
                        .hint_text("Label or inline math")
                        .char_limit(220),
                );
                let changed = valid && self.label != item.text(s);
                action(ui, p, "Apply", changed)
                    || (changed
                        && field.lost_focus()
                        && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            })
            .inner;
        if !valid {
            ui.weak("Use plain text or a balanced inline formula.");
        }
        if apply {
            item.caption(s, &self.label)
        } else {
            None
        }
    }
    fn coordinates(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, item: &Item) -> Option<String> {
        ui.strong("Position  ·  cm");
        let mut changes = Vec::new();
        for (i, (original, v)) in item.points.iter().zip(&mut self.points).enumerate() {
            let label = if item.kind == Command::Curve && i > 0 && i + 1 < item.points.len() {
                format!("Handle {i}")
            } else if i == 0 {
                "Start".into()
            } else if i + 1 == item.points.len() {
                "End".into()
            } else {
                format!("Point {}", i + 1)
            };
            ui.horizontal_wrapped(|ui| {
                ui.add_sized([70., 23.], egui::Label::new(label));
                for (axis, n) in [("X ", &mut v.x), ("Y ", &mut v.y)] {
                    ui.add(
                        egui::DragValue::new(n)
                            .speed(0.05)
                            .max_decimals(4)
                            .range(-1000.0..=1000.0)
                            .prefix(axis),
                    );
                }
            });
            if v.is_finite() {
                original.changes(*v, &mut changes);
            }
        }
        if let Some(span) = &item.radius {
            ui.horizontal(|ui| {
                ui.label("Radius");
                field(ui, &mut self.radius, "Radius", 96.);
            });
            if self.radius != s[span.clone()]
                && self
                    .radius
                    .parse::<f32>()
                    .is_ok_and(|r| r > 0. && r < 1000.)
            {
                changes.push((span.clone(), self.radius.clone()));
            }
        }
        if action(ui, p, "Apply position", !changes.is_empty()) {
            return Some(patches(s, changes));
        }
        None
    }

    fn style(
        &mut self,
        ui: &mut Ui,
        s: &str,
        item: &Item,
        colors: &HashMap<String, color::Color>,
    ) -> Option<String> {
        let opts = &item.options;
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            if item.kind == Command::Node {
                let mut shape = opts.shape(s);
                shape.choose(ui, "tikz_shape");
                if shape != opts.shape(s) {
                    edit = Some(opts.set(s, Setting::Shape, shape.key()));
                }
            } else if matches!(item.kind, Command::Connect | Command::Line | Command::Curve) {
                let mut arrow = opts.arrow(s);
                arrow.choose(ui, "tikz_arrow");
                if arrow != opts.arrow(s) {
                    edit = Some(opts.set(s, Setting::Arrow, arrow.tikz()));
                }
            }
            if let Some(pattern) =
                preset(ui, s, opts, Setting::Dash, &["solid", "dashed", "dotted"])
            {
                edit = Some(pattern);
            }
            if let Some(weight) = preset(
                ui,
                s,
                opts,
                Setting::Weight,
                &["thin", "semithick", "thick", "very thick"],
            ) {
                edit = Some(weight);
            }
        });
        if matches!(item.kind, Command::Connect | Command::Line) && item.route.is_some() {
            edit = self.curvature(ui, s, item).or(edit);
        }
        for (label, kind, colorset) in [
            ("Fill", Setting::Fill, FILLS),
            ("Stroke", Setting::Draw, &PAINTS[..7]),
            ("Text", Setting::Text, &PAINTS[..7]),
        ] {
            if kind == Setting::Fill
                && !matches!(
                    item.kind,
                    Command::Node | Command::Circle | Command::Rectangle | Command::Path
                )
                || kind == Setting::Text && item.label.is_none()
            {
                continue;
            }
            let current = opts.color(s, colors, kind);
            if let Some(color) = paint_picker(ui, label, &current, colorset) {
                edit = opts.paint(s, kind, &color);
            }
        }
        edit
    }

    fn curvature(&mut self, ui: &mut Ui, s: &str, item: &Item) -> Option<String> {
        let mut apply = false;
        ui.horizontal_wrapped(|ui| {
            ui.label("Bend");
            let response = ui.add(
                egui::Slider::new(&mut self.bend, -90.0..=90.0)
                    .suffix("°")
                    .step_by(1.),
            );
            apply = response.drag_stopped() || (response.changed() && !response.dragged());
            if ui.small_button("Straight").clicked() {
                self.bend = 0.;
                apply = true;
            }
        });
        if apply && (self.bend - item.options.bend(s)).abs() > 0.001 {
            item.bend(s, self.bend)
        } else {
            None
        }
    }
}

fn preset(ui: &mut Ui, s: &str, opts: &Options, kind: Setting, choices: &[&str]) -> Option<String> {
    let old = opts.value(s, kind).unwrap_or(if kind == Setting::Dash {
        "solid"
    } else {
        "Weight"
    });
    egui::ComboBox::from_id_salt(("tikz_preset", choices[0]))
        .width(87.)
        .selected_text(short(old, 13))
        .show_ui(ui, |ui| {
            for &option in choices {
                if ui.selectable_label(old == option, option).clicked() && old != option {
                    return Some(opts.set(s, kind, option));
                }
            }
            None
        })
        .inner
        .flatten()
}
