use super::*;
use clip_ui::buttons::toggle;

impl Tools {
    pub fn cancel(&mut self) {
        self.drag = None;
    }

    pub(super) fn switch(&mut self, tool: Tool) {
        self.cancel();
        self.tool = tool;
        self.note = None;
        self.copy = false;
        self.cells_only = false;
        self.rename = None;
        self.replace = false;
        self.text.clear();
        self.selected = None;
        self.link = None;
        self.focus_label = tool == Tool::Text;
    }
    pub(super) fn toolbar(&mut self, ui: &mut Ui, grid: &Grid, p: &AppPalette) -> Option<Plan> {
        let mut tool = self.tool;
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            for (mode, name) in [
                (Tool::Select, "Select"),
                (Tool::Box, "Box"),
                (Tool::Arrow, "Arrow"),
                (Tool::Line, "Line"),
                (Tool::Text, "Label"),
                (Tool::Erase, "Erase"),
            ] {
                ui.selectable_value(&mut tool, mode, name);
            }
            ui.separator();
            if let Some(step) = canvas::View::scale_controls(ui, p) {
                self.level = if step == 0 {
                    self.fit = None;
                    0
                } else {
                    (self.level + step).clamp(-4, 7)
                };
                self.reveal = Some(if step == 0 {
                    (0, 0)
                } else {
                    self.selected.map_or((0, 0), Area::start)
                });
            }
            ui.separator();
            toggle(ui, &mut self.replace, "Overwrite")
                .on_hover_text("Allow this tool to replace occupied cells");
        });
        if tool != self.tool {
            self.switch(tool);
        }
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.set_min_height(32.);
            match self.tool {
                Tool::Select => edit = self.selection_controls(ui, p, grid),
                Tool::Box => {
                    field(ui, &mut self.text, "Box label", 134.);
                    toggle(ui, &mut self.rounded, "Rounded");
                    if grid.format == Format::Ditaa {
                        ditaa_controls(ui, &mut self.shape, &mut self.tint);
                    }
                }
                Tool::Arrow | Tool::Line => {
                    for (route, name) in [
                        (Route::Auto, "Auto"),
                        (Route::Straight, "Straight"),
                        (Route::Across, "Horizontal first"),
                        (Route::Down, "Vertical first"),
                    ] {
                        ui.selectable_value(&mut self.route, route, name);
                    }
                    if grid.format == Format::Ditaa {
                        toggle(ui, &mut self.dashed, "Dashed");
                    }
                }
                Tool::Text => edit = self.label_controls(ui, p, grid),
                Tool::Erase => {
                    ui.small("Drag to erase a rectangle. Esc cancels the gesture.");
                }
            }
        });
        edit
    }
    fn selection_controls(&mut self, ui: &mut Ui, p: &AppPalette, grid: &Grid) -> Option<Plan> {
        if let Some(link) = self.link.and_then(|p| grid.link_at(p)) {
            return grid.link_controls(ui, p, link);
        }
        let Some(area) = self.selected else {
            ui.small("Select a box or connection  ·  Double-click a label to edit");
            return None;
        };
        ui.strong(format!("{} × {}", area.width(), area.height()));
        toggle(ui, &mut self.copy, "Copy on drag")
            .on_hover_text("You can also hold Alt while dragging");
        if ui
            .add(ButtonRole::Destructive.button("Delete", p).compact())
            .clicked()
        {
            return Some(self.change(grid, area, Plan::preview(area.erase(), None)));
        }
        if grid.boxes.contains(&area) {
            toggle(ui, &mut self.cells_only, "Cells only")
                .on_hover_text("Move or remove just these cells and leave lines behind");
        }
        if grid.format == Format::Ditaa && grid.boxes.contains(&area) {
            return grid.edit_style(ui, area);
        }
        ui.small("Drag to move  ·  Shift-drag to reselect");
        None
    }
    fn label_controls(&mut self, ui: &mut Ui, p: &AppPalette, grid: &Grid) -> Option<Plan> {
        let mut field = egui::TextEdit::singleline(&mut self.text)
            .desired_width(203.)
            .char_limit(COLS)
            .hint_text("Label text")
            .show(ui);
        if std::mem::take(&mut self.focus_label) {
            clip_ui::ui_ext::focus_text(ui.ctx(), &mut field, self.text.chars().count());
        }
        if let Some(label) = self.rename {
            let confirm =
                field.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if action(ui, p, "Apply", self.text != grid.read(label)) || confirm {
                return Some(self.label(grid, label.start()));
            }
            if ui.small_button("Cancel").clicked() {
                self.switch(Tool::Select);
            }
        } else {
            ui.small("Click a cell to place the label");
        }
        None
    }
}

fn ditaa_controls(ui: &mut Ui, shape: &mut usize, tint: &mut Option<usize>) {
    use pen::{COLORS, SHAPES};
    egui::ComboBox::from_id_salt("ditaa_shape")
        .width(107.)
        .selected_text(SHAPES[*shape].0)
        .show_ui(ui, |ui| {
            for (i, (name, _)) in SHAPES.iter().enumerate() {
                ui.selectable_value(shape, i, *name);
            }
        });
    let choice = tint.map_or("", |i| COLORS[i]);
    if let Some(picked) = clip_ui::ui_ext::swatches(ui, choice, &COLORS) {
        let next = COLORS.iter().position(|c| *c == picked);
        *tint = if next == *tint { None } else { next };
    }
}

impl Grid {
    fn link_controls(&self, ui: &mut Ui, p: &AppPalette, link: &connect::Run) -> Option<Plan> {
        ui.strong("Connection");
        let mut tips = link.tips;
        for (ends, sample, help) in [
            ([false, false], "────", "Plain line"),
            ([false, true], "───►", "Arrow toward the second end"),
            ([true, false], "◄───", "Arrow toward the first end"),
            ([true, true], "◄──►", "Arrows at both ends"),
        ] {
            ui.selectable_value(&mut tips, ends, egui::RichText::new(sample).monospace())
                .on_hover_text(help);
        }
        let mut dashed = link.dashed;
        if self.format == Format::Ditaa {
            toggle(ui, &mut dashed, "Dashed");
        }
        if ui
            .add(ButtonRole::Destructive.button("Delete", p).compact())
            .clicked()
        {
            return Some(self.unlink(link));
        }
        (tips != link.tips || dashed != link.dashed).then(|| self.restyle(link, tips, dashed))
    }

    /// Locate actual tokens on the interior rows, never reflow other text.
    pub(super) fn token(&self, area: Area, keys: &[&str]) -> Option<(usize, Area)> {
        for y in area.top + 1..area.bottom {
            let slice = &self.rows[y][area.left + 1..area.right];
            for (i, &key) in keys.iter().enumerate().filter(|(_, k)| !k.is_empty()) {
                if let Some(offset) = slice
                    .windows(key.len())
                    .position(|w| w.iter().copied().eq(key.chars()))
                {
                    let x = area.left + 1 + offset;
                    return Some((i, Area::new((x, y), (x + key.len() - 1, y))));
                }
            }
        }
        None
    }
    fn edit_style(&self, ui: &mut Ui, area: Area) -> Option<Plan> {
        let tags = pen::SHAPES.map(|(_, key)| key);
        let shape = self.token(area, &tags);
        let tint = self.token(area, &pen::TINTS);
        let mut index = shape.map_or(0, |s| s.0);
        let mut color = tint.map(|s| s.0);
        ditaa_controls(ui, &mut index, &mut color);
        let (before, new) = if index != shape.map_or(0, |s| s.0) {
            (shape, tags[index])
        } else if color != tint.map(|s| s.0) {
            (tint, color.map_or("", |i| pen::TINTS[i]))
        } else {
            return None;
        };
        Some(self.style(area, before.map(|(_, a)| a), new))
    }

    pub(super) fn style(&self, area: Area, before: Option<Area>, new: &str) -> Plan {
        let mut cells = before.map_or_else(Stamp::new, Area::erase);
        if !new.is_empty() {
            let fits = |(x, y): Cell| {
                x + new.len() <= area.right
                    && (x..x + new.len())
                        .all(|u| self.at((u, y)) == ' ' || cells.contains_key(&(u, y)))
            };
            let positions = (area.top + 1..area.bottom)
                .rev()
                .flat_map(|y| (area.left + 1..area.right).map(move |x| (x, y)));
            let Some(at) = before
                .map(Area::start)
                .into_iter()
                .chain(positions)
                .find(|&pt| fits(pt))
            else {
                return Plan::blocked("Resize the box to make room for its style");
            };
            pen::write(&mut cells, at, new);
        }
        Plan::preview(cells, Some(area))
    }
}
