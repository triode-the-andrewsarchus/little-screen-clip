use super::*;
use crate::text_editor::PAINTS;
use clip_ui::{
    buttons::ButtonRole::{Destructive, Primary, Secondary},
    icons::Icon,
    ui_ext::swatches,
};

impl Chart {
    pub(in crate::text_editor::builder::chart) fn layer_page(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        at: &mut Cursor,
    ) -> Option<String> {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Drawing order");
            ui.small("Top row draws in front   ·   Double-click a layer to edit");
        });
        egui::ScrollArea::vertical()
            .id_salt("mark_stack")
            .max_height(188.)
            .show(ui, |ui| {
                let colors = WorkbenchColors::from_palette(p);
                for (i, layer) in self.layers.iter().enumerate().rev() {
                    let sheet = Sheet::new(&self.root, self.lite, layer);
                    let response = sheet.row(ui, &colors, i == at.layer);
                    if response.clicked() {
                        at.select(i, &mut self.tools);
                    }
                    if response.double_clicked() {
                        at.page = Page::Build;
                    }
                }
            });
        let sheet = Sheet::new(&self.root, self.lite, &self.layers[at.layer]);
        if !sheet.editable_stack() {
            ui.small("Use Source for layer order and additions in a group, projection or interactive chart.");
            return None;
        }
        let count = self.layers.len();
        let mut action = stack_controls(ui, p, count, at);
        ui.add_space(5.);
        ui.separator();
        if count == MAX_LAYERS {
            ui.small(format!("Up to {MAX_LAYERS} layers can be edited here."));
        } else {
            action = self.tools.overlay.show(ui, p, &sheet).or(action);
        }
        let action = action?;
        let (draft, index) = sheet.change(s, action)?;
        let added = matches!(action, Change::Add(..) | Change::Duplicate);
        at.after_edit(
            sheet.layer,
            Destination::Layer(index, if added { Page::Build } else { Page::Layers }),
        );
        Some(draft)
    }
}

impl Sheet<'_> {
    fn row(&self, ui: &mut Ui, colors: &WorkbenchColors, selected: bool) -> egui::Response {
        let channel = |key| {
            self.binding(key)
                .and_then(|n| n.text("field"))
                .unwrap_or("–")
        };
        let detail = format!(
            "{}   /   {}",
            short(channel("x"), 14),
            short(channel("y"), 14)
        );
        let label = if self.view.get("name").is_some() {
            format!("{}    {}", self.layer.title, short(self.mark(), 16))
        } else {
            format!(
                "{} · {}",
                self.layer.index.unwrap_or(0) + 1,
                short(self.mark(), 16)
            )
        };
        let paint = if self.lite {
            let mark = self.view.get("mark");
            mark.and_then(|m| m.text("color").or_else(|| m.text("fill")))
        } else {
            self.own(self.ink()).and_then(|n| n.text("value"))
        };
        let ink = paint
            .and_then(|v| egui::Color32::from_hex(v).ok())
            .unwrap_or(colors.accent);
        ui.horizontal(|ui| {
            let (rect, thumbnail) = ui.allocate_exact_size(vec2(42., 32.), Sense::click());
            paint_mark(
                ui.painter(),
                rect.shrink(5.),
                clip_ui::ui_ext::trace_ink(colors.panel, ink),
                self.mark(),
            );
            let mut button = egui::Button::selectable(selected, &label).truncate();
            if ui.available_width() > 340. {
                button = button.right_text(&detail);
            }
            ui.add_sized([ui.available_width(), 32.], button)
                .union(thumbnail)
                .on_hover_text(format!("{label}\n{detail}"))
        })
        .inner
    }
}

fn stack_controls(
    ui: &mut Ui,
    p: &AppPalette,
    count: usize,
    at: &mut Cursor,
) -> Option<Change<'static>> {
    let mut action = None;
    ui.horizontal_wrapped(|ui| {
        if ui
            .add(Secondary.button("Edit layer", p).compact())
            .clicked()
        {
            at.page = Page::Build;
        }
        for (name, icon, enabled, edit) in [
            (
                "Raise",
                Icon::ArrowUp,
                at.layer + 1 < count,
                Change::Move(at.layer + 1),
            ),
            (
                "Lower",
                Icon::ArrowDown,
                at.layer > 0,
                Change::Move(at.layer.saturating_sub(1)),
            ),
            (
                "Duplicate",
                Icon::Copy,
                count < MAX_LAYERS,
                Change::Duplicate,
            ),
            ("Remove", Icon::Trash, count > 1, Change::Remove),
        ] {
            let role = if matches!(edit, Change::Remove) {
                Destructive
            } else {
                Secondary
            };
            if ui
                .add_enabled(
                    enabled,
                    role.button_with_icon(Some(icon), name, p).compact(),
                )
                .clicked()
            {
                action = Some(edit);
            }
        }
    });
    action
}

impl Draft {
    fn show<'a>(
        &'a mut self,
        ui: &mut Ui,
        p: &AppPalette,
        sheet: &'a Sheet<'_>,
    ) -> Option<Change<'a>> {
        ui.strong("Add a layer");
        if !sheet.can_overlay() {
            ui.small(
                "Choose a numeric measure and a second axis in Build, or duplicate this layer.",
            );
            return None;
        }
        let colors = WorkbenchColors::from_palette(p);
        ui.horizontal_wrapped(|ui| {
            for (shape, kind, label) in [
                (Overlay::Line, "line", "Line"),
                (Overlay::Points, "symbol", "Points"),
                (Overlay::Labels, "text", "Labels"),
            ] {
                if gallery::mark_choice(ui, &colors, shape == self.shape, 82., kind, label)
                    .clicked()
                    && self.shape != shape
                {
                    self.shape = shape;
                    self.field = None;
                }
            }
        });
        let [base, value] = sheet.overlay_axes();
        let current = sheet.binding(value)?.text("field")?;
        let indices = sheet.measures().collect::<Vec<_>>();
        let default = indices
            .iter()
            .find(|(_, f)| (f.name != current) == (self.shape == Overlay::Line))
            .unwrap_or(&indices[0])
            .0;
        let index = self.field.get_or_insert(default);
        let x = sheet.binding(base)?.text("field")?;
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("{}    {}", base.to_uppercase(), short(x, 18)));
            ui.separator();
            ui.label(value.to_uppercase());
            egui::ComboBox::from_id_salt("overlay_y")
                .width(138.)
                .selected_text(short(&sheet.layer.fields[*index].name, 17))
                .show_ui(ui, |ui| {
                    for &(i, f) in &indices {
                        ui.selectable_value(index, i, short(&f.name, 24));
                    }
                });
        });
        let color = self.color.get_or_insert_with(|| PAINTS[3].into());
        if let Some(ink) = swatches(ui, color, PAINTS) {
            *color = ink;
        }
        let add = ui.add(Primary.button_with_icon(Some(Icon::Plus), "Add layer", p));
        add.clicked().then_some(Change::Add(
            self.shape,
            &sheet.layer.fields[*index].name,
            color,
        ))
    }
}
