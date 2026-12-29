use super::*;
mod connection;
mod members;
mod outline;
use clip_ui::buttons::choice;
use clip_ui::icons::Icon;
use link::Bend;

impl Layout {
    pub(in crate::text_editor::builder) fn properties(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        reveal: &mut Option<Span>,
        line: Option<(&str, usize)>,
    ) -> Option<String> {
        let Some(pick) = self.selected else {
            self.outline(ui);
            return None;
        };
        let (label, source) = match pick {
            Pick::Port(port) => (
                self.shapes[port.node].kind.title(),
                self.shapes[port.node].source.clone(),
            ),
            Pick::Link(i) => ("Connection", self.links[i].source.clone()),
        };
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong(label);
            if let Some((document, offset)) = line {
                show_source(
                    ui,
                    p,
                    document,
                    offset + source.start..offset + source.end,
                    reveal,
                );
            } else {
                ui.small("Compressed page");
            }
            if ui
                .add(ButtonRole::Secondary.button("Outline", p).compact())
                .clicked()
            {
                self.select(None);
            }
        });
        self.selected?;
        if self.label(pick).slot.is_some() {
            ui.horizontal_wrapped(|ui| {
                let enter = text_field(ui, &mut self.tools.label, "Label", &mut false, 176., 512);
                let valid = self.label(pick).value != self.tools.label;
                if action(ui, p, "Apply", valid) || valid && enter {
                    edit = self.rename(s, pick, &self.tools.label);
                }
            });
        } else {
            ui.small("Edit formatted labels in Source.");
        }
        let detail = match pick {
            Pick::Port(port) => self.node_ui(ui, s, p, port.node),
            Pick::Link(i) => self.link_ui(ui, s, p, i),
        };
        let can_remove = !self.removable(pick).is_empty();
        if ui
            .add_enabled(
                can_remove,
                ButtonRole::Destructive
                    .button_with_icon(Some(Icon::Trash), "Remove", p)
                    .compact(),
            )
            .on_disabled_hover_text(
                "Keep at least one shape and resolve other references before removing this item.",
            )
            .clicked()
        {
            return self.remove(s, pick);
        }
        if let Pick::Port(port) = pick {
            self.neighbors(ui, port.node);
        }
        detail.or(edit)
    }

    fn node_ui(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, i: usize) -> Option<String> {
        let shape = &self.shapes[i];
        let mut edit = None;
        if shape.kind == Kind::Pool
            && let Some(process) = &self.process
        {
            let available = process.can_add_lane(&self.shapes, i);
            if ui.add_enabled(available, ButtonRole::Secondary.button_with_icon(Some(Icon::Plus),"Lane",p).compact())
                .on_disabled_hover_text("A horizontal pool needs space for its lane title and 150 units below it for each additional lane.")
                .on_hover_text("Put existing activities in the first lane, then add further rows below").clicked() {
                self.focus=Some(Pick::Port(self.shapes.len().into()));
                return process.lane(s,&self.next_id,&self.shapes,i);
            }
        }
        if shape.movable() && bounds_ui(ui, p, shape, &mut self.tools.bounds) {
            return self.move_checked(s, i, self.tools.bounds);
        }
        let current = shape.paint.fill.as_deref().unwrap_or("");
        ui.horizontal_wrapped(|ui| {
            ui.label("Fill");
            if let Some(next) = clip_ui::ui_ext::swatches(ui, current, super::super::super::FILLS)
                && let Some(patch) = shape.paint.fill(s, &next)
            {
                edit = Some(patches(s, vec![patch]));
            }
        });
        if matches!(shape.paint.source, Style::Bpmn { .. })
            && let Some(next) = self.bpmn_kind(ui, i)
        {
            return Some(patches(s, next));
        }
        let patch = match &shape.paint.source {
            Style::Mx(style) if shape.frame.is_none() => change_shape(ui, style, shape.kind),
            Style::Ux(panel) if matches!(shape.kind, Kind::Class | Kind::Note) => {
                edit = panel
                    .member_ui(ui, p, s, &mut self.tools, shape.kind == Kind::Class)
                    .or(edit);
                None
            }
            _ => None,
        };
        let stroke = stroke_ui(ui, s, &shape.paint.source);
        patch.or(stroke).map(|e| patches(s, vec![e])).or(edit)
    }

    fn bpmn_kind(&self, ui: &mut Ui, i: usize) -> Option<Vec<Patch>> {
        let current = self.shapes[i].kind;
        if !(current.task() || current.gateway()) {
            return None;
        }
        let variants: Vec<_> = kind::palette(Format::Bpmn)
            .filter(|&k| self.change_kind(i, k).is_some())
            .collect();
        if variants.is_empty() {
            ui.small("Edit specialized behavior in Source.");
            return None;
        }
        let mut value = current;
        ui.horizontal_wrapped(|ui| {
            ui.label("Type");
            egui::ComboBox::from_id_salt("bpmn_type")
                .selected_text(current.title())
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut value, current, current.title());
                    for kind in variants {
                        ui.selectable_value(&mut value, kind, kind.title());
                    }
                });
        });
        self.change_kind(i, value)
    }
}

fn change_shape(ui: &mut Ui, style: &Text, kind: Kind) -> Option<Patch> {
    let mut next = kind;
    ui.horizontal_wrapped(|ui| {
        ui.label("Shape");
        egui::ComboBox::from_id_salt("shape")
            .selected_text(kind.title())
            .show_ui(ui, |ui| {
                for k in kind::palette(Format::Drawio)
                    .filter(|k| !matches!(k, Kind::Group | Kind::Swimlane))
                {
                    ui.selectable_value(&mut next, k, k.title());
                }
            });
    });
    if next == kind {
        None
    } else {
        style::mx_shape(style, next)
    }
}

fn bounds_ui(ui: &mut Ui, p: &AppPalette, shape: &Shape, bounds: &mut Rect) -> bool {
    let mut changed = false;
    let mut size = bounds.size();
    ui.horizontal_wrapped(|ui| {
        for (label, v) in [
            ("X", &mut bounds.min.x),
            ("Y", &mut bounds.min.y),
            ("W", &mut size.x),
            ("H", &mut size.y),
        ] {
            let range = if matches!(label, "X" | "Y") {
                -16384.0..=16384.0
            } else {
                1.0..=8192.0
            };
            ui.add(
                egui::DragValue::new(v)
                    .prefix(format!("{label} "))
                    .range(range)
                    .fixed_decimals(0),
            );
        }
        bounds.max = bounds.min + size;
        changed = *bounds != shape.rect() && action(ui, p, "Set bounds", true);
    });
    changed
}

fn stroke_ui(ui: &mut Ui, s: &str, style: &Style) -> Option<Patch> {
    ui.horizontal_wrapped(|ui| {
        ui.label("Stroke");
        let next = clip_ui::ui_ext::swatches(
            ui,
            style.ink().unwrap_or_default(),
            &crate::text_editor::PAINTS[..7],
        )?;
        style.stroke(s, &next)
    })
    .inner
}
