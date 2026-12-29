//! The native renderer owns layout. Dropping on a step creates a successor,
//! on a link inserts a step, and on the paper adds a standalone declaration.
use super::*;
use crate::text_editor::builder::CanvasShape;
use clip_ui::{buttons::selection_button, ui_appearance::WorkbenchColors};
use egui::{Painter, Pos2, Ui, Vec2, vec2};

fn glyph(paint: &Painter, shape: Shape, rect: Rect, ink: Color32, bg: Color32) {
    let (kind, scale) = match shape {
        Shape::Box | Shape::Subroutine => (CanvasShape::Box, 0.2),
        Shape::Rounded => (CanvasShape::Box, 0.77),
        Shape::Stadium => (CanvasShape::Round, 0.7),
        Shape::Circle => (CanvasShape::Ellipse, 0.7),
        Shape::Decision => (CanvasShape::Diamond, 0.7),
        Shape::Database => (CanvasShape::Storage, 0.5),
    };
    let r = match shape {
        Shape::Circle => Rect::from_center_size(rect.center(), Vec2::splat(rect.height())),
        Shape::Database => rect.shrink2(vec2(2., 0.)),
        _ => rect,
    };
    let stroke = Stroke::new(1.45, ink);
    kind.paint(paint, r, bg, stroke, scale);
    if shape == Shape::Subroutine {
        for x in [rect.left() + 4., rect.right() - 4.] {
            paint.vline(x, rect.y_range(), stroke);
        }
    }
}

fn hint(ui: &Ui, at: Pos2, shape: Shape, text: &str, palette: &AppPalette) {
    let colors = WorkbenchColors::from_palette(palette);
    let paint = ui.ctx().layer_painter(egui::LayerId::new(
        egui::Order::Tooltip,
        ui.scope_id().with("new_step"),
    ));
    let galley = paint.layout_no_wrap(
        text.to_owned(),
        egui::TextStyle::Button.resolve(ui.style()),
        colors.text_primary,
    );
    let rect = clip_ui::ui_ext::clamp_overlay_rect(
        at + vec2(12., 16.),
        galley.size() + vec2(50., 14.),
        ui.ctx().content_rect(),
    );
    paint.rect(
        rect,
        5.,
        colors.raised,
        (1., colors.accent),
        egui::StrokeKind::Inside,
    );
    glyph(
        &paint,
        shape,
        Rect::from_center_size(rect.left_center() + vec2(19., 0.), vec2(22., 16.)),
        colors.accent,
        colors.recessed,
    );
    paint.galley(rect.min + vec2(40., 7.), galley, colors.text_primary);
}

/// A pictorial choice still needs a spoken label and a focus target.
fn choice(
    ui: &mut Ui,
    palette: &AppPalette,
    active: bool,
    name: &str,
    size: Vec2,
    sense: Sense,
) -> (egui::Response, Color32) {
    let r = ui.add_sized(
        size,
        selection_button(None, "", active, palette).sense(sense),
    );
    r.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), active, name));
    let colors = WorkbenchColors::from_palette(palette);
    let fg = if active {
        clip_ui::ui_ext::contrast_text_c32(colors.accent, None, palette)
    } else {
        colors.text_primary
    };
    (r, fg)
}

fn sample(paint: &Painter, rect: Rect, style: mermaid::Connector, ink: Color32) {
    use mermaid::Connector::*;
    let a = rect.left_center() + vec2(8., 0.);
    let z = rect.right_center() - vec2(8., 0.);
    let line = Stroke::new(if style == Thick { 3.6 } else { 1.7 }, ink);
    if style == Dotted {
        paint.extend(egui::Shape::dashed_line(&[a, z], line, 3., 3.));
    } else {
        paint.line_segment([a, z], line);
    }
    let arrow = |end: Pos2, side: f32| {
        let tip = end + vec2(side, 0.);
        let base = tip - vec2(7. * side, 0.);
        paint.add(egui::Shape::convex_polygon(
            vec![tip, base + vec2(0., 4.5), base - vec2(0., 4.5)],
            ink,
            Stroke::NONE,
        ));
    };
    if style != Plain {
        arrow(z, 1.)
    }
    if style == Both {
        arrow(a, -1.)
    }
}

impl MermaidEditor {
    pub(super) fn connectors(
        &mut self,
        ui: &mut Ui,
        palette: &AppPalette,
        model: &Model,
        id: &str,
    ) {
        use mermaid::Connector::*;
        let Some(operator) = model.editable.operator(id) else {
            ui.weak("Use Source to change this link’s stroke or endpoints.");
            return;
        };
        let source = model.editable.source();
        let current = &source[operator];
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            let w = ((ui.available_width() + 4.) / mermaid::Connector::ALL.len() as f32 - 4.)
                .floor()
                .clamp(42., 66.);
            for style in mermaid::Connector::ALL {
                let name = match style {
                    Arrow => "Arrow",
                    Dotted => "Dotted arrow",
                    Thick => "Thick arrow",
                    Plain => "Plain line",
                    Both => "Two-way arrow",
                };
                let active = current == style.token();
                let (r, ink) = choice(ui, palette, active, name, vec2(w, 30.), Sense::click());
                sample(ui.painter(), r.rect, style, ink);
                if r.on_hover_text(format!("{name}  {}", style.token()))
                    .clicked()
                    && !active
                {
                    self.queue(Change::Connector {
                        id: id.into(),
                        style,
                    });
                }
            }
        });
        if model.editable.can_reconnect(id)
            && let Some(edge) = model.editable.edges.iter().find(|e| e.id == id)
        {
            self.endpoints(ui, palette, edge);
        }
    }

    fn gallery(&mut self, ui: &mut Ui, palette: &AppPalette) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            let width = ((ui.available_width() + 4.) / Shape::ALL.len() as f32 - 4.)
                .floor()
                .clamp(29., 44.);
            for shape in Shape::ALL {
                let (r, fg) = choice(
                    ui,
                    palette,
                    self.shape == shape,
                    shape.name(),
                    vec2(width, 32.),
                    Sense::click_and_drag(),
                );
                let rect = Rect::from_center_size(r.rect.center(), vec2(22., 16.));
                glyph(ui.painter(), shape, rect, fg, fg.gamma_multiply(0.12));
                if r.clicked() || r.drag_started_by(egui::PointerButton::Primary) {
                    self.shape = shape;
                    self.placing = r.drag_started();
                    self.link = None;
                }
                r.on_hover_cursor(egui::CursorIcon::Grab)
                    .on_hover_text(format!(
                        "{} · Drop on a step to connect, an arrow to insert or the paper to add",
                        shape.name()
                    ));
            }
        });
    }

    fn add(&mut self, model: &Model, target: Option<&Target>) {
        let id = model.editable.next_id();
        if let Some(Target::Edge(edge)) = target {
            self.queue(Change::Insert {
                edge: edge.clone(),
                id,
                label: self.new_label.clone(),
                shape: self.shape,
            });
            return;
        }
        let mut changes = vec![Change::AddNode {
            id: id.clone(),
            label: self.new_label.clone(),
            shape: self.shape,
        }];
        if let Some(Target::Node(from)) = target {
            changes.push(Change::Connect {
                from: from.clone(),
                to: id,
                label: self.connection_label.clone(),
            });
        }
        self.transaction(changes);
    }

    pub(super) fn add_panel(&mut self, ui: &mut Ui, palette: &AppPalette, model: &Model) {
        ui.horizontal(|ui| {
            ui.strong("Add step");
            ui.weak(format!("· {}", self.shape.name()));
        });
        let label = ui.add(
            egui::TextEdit::singleline(&mut self.new_label)
                .hint_text("Step name")
                .char_limit(256)
                .desired_width(ui.available_width()),
        );
        let enter = label.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        self.gallery(ui, palette);
        let valid = !self.new_label.trim().is_empty();
        ui.horizontal_wrapped(|ui| {
            let add = ui
                .add_enabled(valid, ButtonRole::Secondary.button("Add node", palette))
                .clicked();
            if valid && (add || enter) {
                self.add(model, None);
            }
            let (name, tip) = match self.selected.as_ref() {
                Some(Target::Node(_)) => (
                    "Add after",
                    "Connect the selected step to a new one using the connection label",
                ),
                Some(Target::Edge(id)) if model.editable.operator(id).is_some() => (
                    "Insert step",
                    "Split this arrow and keep its label on the incoming link",
                ),
                _ => return,
            };
            if ui
                .add_enabled(valid, ButtonRole::Primary.button(name, palette))
                .on_hover_text(tip)
                .clicked()
            {
                self.add(model, self.selected.clone().as_ref());
            }
        });
    }

    pub(super) fn drop_step(
        &mut self,
        ui: &Ui,
        model: &Model,
        area: Rect,
        target: Option<&Target>,
        palette: &AppPalette,
    ) {
        let (position, down, released) = ui.input(|i| {
            (
                clip_ui::ui_ext::primary_release(i).or_else(|| i.pointer.interact_pos()),
                clip_ui::ui_ext::drag_held(i),
                i.pointer.primary_released(),
            )
        });
        self.placing = down;
        let Some(point) = position else { return };
        let inside = area.contains(point);
        let (caption, allowed) = if self.new_label.trim().is_empty() {
            ("Enter a step name".to_owned(), false)
        } else if !inside {
            ("Drop on the diagram".to_owned(), false)
        } else {
            match target {
                Some(Target::Node(id)) => (
                    format!("Add after {}", super::super::builder::short(id, 24)),
                    true,
                ),
                Some(Target::Edge(id)) if model.editable.operator(id).is_some() => {
                    ("Insert on this arrow".to_owned(), true)
                }
                Some(Target::Edge(_)) => ("This link needs a source edit".to_owned(), false),
                None => ("Add standalone step".to_owned(), true),
            }
        };
        if released && allowed {
            self.add(model, target);
        } else if down {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
            hint(ui, point, self.shape, &caption, palette);
        }
    }
}
