use super::*;
use clip_ui::buttons::{ButtonRole::Destructive, toggle};

impl Surface for Chart {
    fn cancel(&mut self) {
        if let Some((i, _)) = self.drag.take() {
            self.values = self.points[i].pos.map(|n| n.to_string());
        }
    }
    fn selected(&self) -> Option<Pick> {
        self.selected
    }
    fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, view: &mut View) -> Option<String> {
        if let Some(id) = view.focus.take() {
            let pick = if let Some(index) = id.strip_prefix('h') {
                index
                    .parse::<usize>()
                    .ok()
                    .filter(|&i| i < 8)
                    .map(Pick::Link)
            } else {
                id.parse::<usize>()
                    .ok()
                    .filter(|&i| i < self.points.len())
                    .map(Pick::from)
            };
            self.select(pick);
        }
        ui.add_space(6.);
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            edit = self.title.show(ui, s, p, 26);
            field(ui, &mut self.name, "Name, then click to place", 192.);
            if action(ui, p, "Add at center", plain(&self.name)) {
                view.focus = Some(self.points.len().to_string());
                edit = Some(self.append(s, [0.5, 0.5]));
            }
            toggle(ui, &mut view.snap, "Snap 0.05");
        });
        ui.add_space(4.);
        edit = self.plot(ui, s, p, view).or(edit);
        ui.small("Drag points to move · Click an axis or heading to rename · Double-click empty space to add");
        edit
    }
    fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let edit = match self.selected {
            Some(Pick::Link(i)) => {
                ui.strong(CAPTIONS[i]);
                let heading = &self.headings[i];
                if panel.rename(ui, &mut self.rename, &heading.text) {
                    panel.view.focus = Some(format!("h{i}"));
                    return Some(self.set_caption(panel.source, i));
                }
                None
            }
            Some(Pick::Port(port)) => self.point(ui, panel, port.node),
            None => None,
        };
        self.list(ui, panel.palette);
        edit
    }
}

impl Chart {
    fn point(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) -> Option<String> {
        let pt = &self.points[i];
        let s = panel.source;
        let p = panel.palette;
        ui.horizontal(|ui| {
            ui.strong("Point");
            panel.line(ui, pt.span.clone());
        });
        let mut edit = None;
        if panel.rename(ui, &mut self.rename, &pt.name) {
            edit = Some(replace(s, pt.label.clone(), self.rename.trim()));
        }
        ui.horizontal_wrapped(|ui| {
            ui.label("X");
            field(ui, &mut self.values[0], "0–1", 65.);
            ui.label("Y");
            field(ui, &mut self.values[1], "0–1", 65.);
            let pos = number(&self.values[0])
                .zip(number(&self.values[1]))
                .map(|(x, y)| [x, y]);
            if action(ui, p, "Move", pos.is_some_and(|v| v != pt.pos)) {
                edit = Some(pt.move_to(s, pos.unwrap()));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label("Size");
            for v in [4, 7, 10, 14] {
                if ui
                    .selectable_label(pt.radius == v as f32, v.to_string())
                    .clicked()
                {
                    edit = Some(pt.property(s, "radius", &v.to_string()));
                }
            }
            if let Some(line) = drawing::entry_line(s, pt.span.clone())
                && ui.add(Destructive.button("Remove", p).compact()).clicked()
            {
                edit = Some(replace(s, line, ""));
            }
        });
        if let Some(color) = clip_ui::ui_ext::swatches(
            ui,
            pt.color.as_deref().unwrap_or(""),
            super::super::super::FILLS,
        ) {
            edit = Some(pt.property(s, "color", &color));
        }
        if edit.is_some() {
            panel.view.focus = Some(i.to_string());
        }
        edit
    }
    fn list(&mut self, ui: &mut Ui, p: &AppPalette) {
        ui.separator();
        ui.strong(units(self.points.len(), "point"));
        let mut selected = None;
        for (i, pt) in self.points.iter().enumerate() {
            ui.horizontal(|ui| {
                let color = pt
                    .color
                    .as_deref()
                    .map_or_else(|| drawing::series(p, i), clip_ui::hex_to_c32);
                let (r, _) = ui.allocate_exact_size(Vec2::splat(12.), Sense::hover());
                ui.painter().circle_filled(r.center(), 5., color);
                let pick = Pick::from(i);
                if ui
                    .selectable_label(self.selected == Some(pick), short(&pt.name, 19))
                    .clicked()
                {
                    selected = Some(pick);
                }
                ui.weak(format!("{:.2}   ·   {:.2}", pt.pos[0], pt.pos[1]));
            });
        }
        if let Some(pick) = selected {
            self.select(Some(pick));
        }
    }
}
