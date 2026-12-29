use super::*;
use clip_ui::buttons::selection_button;

impl Layout {
    pub(super) fn link_ui(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        i: usize,
    ) -> Option<String> {
        let line = &self.links[i];
        if let Some(ends) = line.endpoints() {
            if let Some((next, direct)) = self.route_ui(ui, p, i, ends) {
                let result = self.reroute(s, i, next, direct);
                if result.is_none() && line.bend_count() > 0 {
                    self.tools.notice =
                        Some("No route change. Decorated waypoints must be edited in Source.");
                }
                return result;
            }
        } else {
            ui.small("Drag a round handle onto a shape to attach");
        }
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.small(units(line.bend_count(), "bend"));
            if let Some(index) = self.tools.bend {
                if ui
                    .add(ButtonRole::Secondary.button("Remove bend", p).compact())
                    .clicked()
                {
                    edit = line.bend(s, index, Bend::Remove);
                }
            } else if line.bend_count() > 0 {
                ui.small("Select a bend to move or remove");
            }
            if let Some(Style::Mx(style)) = &line.style {
                let mut dash = line.dashed;
                if ui.checkbox(&mut dash, "Dashed").changed() {
                    let patch = style::mx_set(style, "dashed", if dash { "1" } else { "0" });
                    edit = patch.map(|e| patches(s, vec![e]));
                }
            }
        });
        let Some(style) = &line.style else {
            return edit;
        };
        let patch = match style {
            Style::Mx(source) => terminals(ui, p, source, line.tips),
            Style::Ux(panel) => relation(ui, p, s, panel),
            _ => None,
        };
        let stroke = stroke_ui(ui, s, style);
        patch.or(stroke).map(|e| patches(s, vec![e])).or(edit)
    }

    fn route_ui(
        &self,
        ui: &mut Ui,
        p: &AppPalette,
        i: usize,
        ends: [usize; 2],
    ) -> Option<([usize; 2], bool)> {
        let mut next = ends;
        let mut proposal = None;
        let editable = self.links[i].reattachable();
        ui.add_enabled_ui(editable, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                for (side, index) in ends.into_iter().enumerate() {
                    if side == 1 {
                        ui.label("→");
                    }
                    let name = self.shapes[index].name();
                    egui::ComboBox::from_id_salt(("terminal", side))
                        .width(132.)
                        .selected_text(short(name, 15))
                        .show_ui(ui, |ui| {
                            for (j, shape) in self.shapes.iter().enumerate() {
                                if j == index || self.candidate(i, side, j).is_some() {
                                    let label = format!(
                                        "{}   ·   {}",
                                        short(shape.name(), 28),
                                        short(&shape.id, 16)
                                    );
                                    ui.selectable_value(&mut next[side], j, label);
                                }
                            }
                        })
                        .response
                        .on_hover_text(format!(
                            "{}   ·   {name}",
                            if side == 0 { "Source" } else { "Destination" }
                        ));
                }
            });
        });
        if next != ends {
            return Some((next, false));
        }
        let swapped = [ends[1], ends[0]];
        ui.horizontal_wrapped(|ui| {
            let normal = ButtonRole::Secondary;
            if ui
                .add_enabled(ends[0] != ends[1], normal.button("Auto route", p).compact())
                .on_hover_text("Replace bends with a route around other shapes and occupied runs")
                .clicked()
            {
                proposal = Some((ends, false));
            }
            if ui
                .add_enabled(ends[0] != ends[1], normal.button("Straight", p).compact())
                .on_hover_text("Clear bends and connect the nearest borders")
                .clicked()
            {
                proposal = Some((ends, true));
            }
            if ui
                .add_enabled(
                    self.can_change_ends(i, swapped),
                    normal.button("Reverse", p).compact(),
                )
                .on_hover_text("Swap endpoints and reroute")
                .clicked()
            {
                proposal = Some((swapped, false));
            }
        });
        proposal
    }
}

/// Miniatures deliberately use the same tips and stroke as the drawing.
fn wire_sample(
    ui: &mut Ui,
    p: &AppPalette,
    label: &str,
    selected: bool,
    tips: [Tip; 2],
    dash: bool,
) -> bool {
    let button = ui
        .add(selection_button(None, "", selected, p).min_size(vec2(39., 25.)))
        .on_hover_text(label);
    button.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), selected, label)
    });
    let mut camera = crate::diagram_preview::Camera::default();
    camera.scale = 0.8;
    let mut colors = WorkbenchColors::from_palette(p);
    if selected {
        colors.text_secondary = clip_ui::ui_ext::contrast_text_c32(colors.accent, None, p);
        colors.recessed = colors.accent;
    }
    let scene = Scene {
        camera: &camera,
        r: button.rect,
        paint: ui.painter_at(button.rect),
        colors,
    };
    scene.line(&[pos2(-17., 0.), pos2(17., 0.)], tips, dash, false, None);
    button.clicked()
}

fn terminals(ui: &mut Ui, p: &AppPalette, style: &Text, tips: [Tip; 2]) -> Option<Patch> {
    let mut patch = None;
    for (side, caption, key) in [(0, "Start", "startArrow"), (1, "End", "endArrow")] {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            ui.add_sized(vec2(42., 24.), egui::Label::new(caption));
            for (label, token, tip) in [
                ("None", "none", Tip::Line),
                ("Arrow", "block", Tip::Arrow),
                ("Open", "open", Tip::Inheritance),
                ("Diamond", "diamond", Tip::Diamond(true)),
            ] {
                let mut glyph = [Tip::Line; 2];
                glyph[side] = tip;
                if wire_sample(ui, p, label, tips[side] == tip, glyph, false) {
                    patch = style::mx_set(style, key, token);
                }
            }
        });
    }
    patch
}

fn relation(ui: &mut Ui, p: &AppPalette, s: &str, panel: &Panel) -> Option<Patch> {
    let current = panel.read_value("lt").unwrap_or("-");
    let mut patch = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        for (lt, label) in [
            ("-", "Association"),
            ("->", "Arrow"),
            ("->>", "Inheritance"),
            (".>", "Dependency"),
            (".>>", "Realization"),
            ("<<<<-", "Aggregation"),
            ("<<<<<-", "Composition"),
        ] {
            if wire_sample(
                ui,
                p,
                label,
                lt == current,
                link::uml_tips(lt),
                lt.contains('.'),
            ) {
                patch = panel.set(s, "lt", lt);
            }
        }
    });
    ui.horizontal_wrapped(|ui| {
        ui.label("Multiplicity");
        for key in ["m1", "m2"] {
            if key == "m2" {
                ui.label("→");
            }
            let value = panel.read_value(key).unwrap_or_default();
            egui::ComboBox::from_id_salt(("multiplicity", key))
                .width(70.)
                .selected_text(if value.is_empty() { "None" } else { value })
                .show_ui(ui, |ui| {
                    for option in ["", "1", "*", "0..1", "0..*", "1..*"] {
                        let label = if option.is_empty() { "None" } else { option };
                        if ui.selectable_label(value == option, label).clicked() && value != option
                        {
                            patch = panel.set(s, key, option);
                        }
                    }
                });
        }
    });
    patch
}
