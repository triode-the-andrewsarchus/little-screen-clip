//! One scroll region for both axes. The rulers stay on screen and the
//! pointer, the selected block and every glyph use the same cell grid.
use super::*;
use egui::{CursorIcon, Key, PointerButton::Primary, scroll_area::ScrollSource};

struct Sheet {
    bounds: Rect,
    visible: Rect,
    step: Vec2,
}
impl Sheet {
    fn origin(&self, (x, y): Cell) -> Pos2 {
        self.bounds.min + self.step * vec2(x as f32, y as f32)
    }
    fn cell(&self, pt: Pos2) -> Cell {
        let d = (pt - self.bounds.min) / self.step;
        ((d.x as usize).min(COLS - 1), (d.y as usize).min(ROWS - 1))
    }
    fn area(&self, area: Area) -> Rect {
        Rect::from_min_max(
            self.origin(area.start()),
            self.origin(area.end()) + self.step,
        )
    }
}

impl Tools {
    pub fn show(&mut self, ui: &mut Ui, grid: &Grid, s: &str, p: &AppPalette) -> Option<String> {
        if (self.tool != Tool::Select || self.selected.is_some() || self.link.is_some())
            && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape))
        {
            self.switch(Tool::Select);
        }
        let mut next = self.toolbar(ui, grid, p);
        ui.add_space(4.);
        let available = ui.available_size();
        // Keep the cell under the pointer stable as a drawing grows.
        let fit = if let Some((size, scale)) = self.fit
            && (size - available).length() < 1.
        {
            scale
        } else {
            let scale = ((available.x - 41.) / (grid.width + 3) as f32)
                .min((available.y - 48.) / ((grid.rows.len() + 2) as f32 * 1.72))
                .clamp(6., 12.);
            self.fit = Some((available, scale));
            scale
        };
        let step = vec2(1., 1.72) * (fit * 1.15f32.powi(self.level.into())).clamp(5., 29.);
        let mut status = None;
        let mut hover = None;
        egui::ScrollArea::both()
            .id_salt("cell_canvas")
            .auto_shrink([false, false])
            .max_height((available.y - 31.).max(98.))
            .scroll_source(ScrollSource::SCROLL_BAR | ScrollSource::MOUSE_WHEEL)
            .show(ui, |ui| {
                let gutter = vec2(31., 22.);
                let (rect, response) = ui.allocate_exact_size(
                    step * vec2(COLS as f32, ROWS as f32) + gutter,
                    Sense::click_and_drag(),
                );
                let sheet = Sheet {
                    bounds: Rect::from_min_max(rect.min + gutter, rect.max),
                    visible: ui.clip_rect().intersect(rect),
                    step,
                };
                if let Some(at) = self.reveal.take() {
                    let r = sheet.area(Area::new(at, at)).expand(45.);
                    ui.scroll_to_rect_animation(r, None, egui::style::ScrollAnimation::none());
                }
                let mut visible = sheet.visible;
                visible.min += gutter;
                hover = ui
                    .input(|i| {
                        clip_ui::ui_ext::primary_release(i).or_else(|| i.pointer.hover_pos())
                    })
                    .filter(|pt| visible.contains(*pt))
                    .filter(|_| {
                        response.hovered()
                            || response.clicked_by(Primary)
                            || self.drag.is_some()
                            || response.drag_stopped_by(Primary)
                    })
                    .map(|pt| sheet.cell(pt));
                if self.drag.is_some() {
                    drawing::scroll_edges(ui, &response);
                }
                next = next.take().or_else(|| self.keys(ui, &response, grid));
                let (plan, commit) = self.gesture(ui, &response, &sheet, grid, hover);
                let warning = plan.warning(self.replace);
                status = warning.map(String::from);
                sheet.paint(ui, grid, self, hover, &plan);
                if commit {
                    next = Some(plan);
                }
            });
        let edit = next.and_then(|plan| self.commit(grid, s, plan));
        self.footer(ui, grid, status, hover);
        edit
    }

    fn commit(&mut self, grid: &Grid, s: &str, plan: Plan) -> Option<String> {
        if let Some(warning) = plan.warning(self.replace) {
            self.note = Some(warning.into());
            return None;
        }
        let (width, height) = plan
            .stamp
            .keys()
            .fold((grid.width, grid.rows.len()), |(width, height), &(x, y)| {
                (width.max(x + 1), height.max(y + 1))
            });
        if !little_clip_core::diagram::fits_character_grid(grid.format, width, height) {
            self.note = Some(GRID_LIMIT.into());
            return None;
        }
        if self.rename.is_some() {
            self.switch(Tool::Select);
        }
        self.note = None;
        self.selected = plan.target;
        self.link = plan.link;
        self.copy = false;
        (!plan.stamp.is_empty()).then(|| grid.apply(s, &plan.stamp))
    }
    fn keys(&mut self, ui: &Ui, response: &Response, grid: &Grid) -> Option<Plan> {
        if self.tool != Tool::Select
            || !response.has_focus() && ui.memory(|m| m.focused().is_some())
        {
            return None;
        }
        let delete = ui.input(|i| i.key_pressed(Key::Delete));
        if let Some(link) = self.link.and_then(|pt| grid.link_at(pt)) {
            return if delete {
                Some(grid.unlink(link))
            } else if ui.input(|i| i.modifiers.is_none() && i.key_pressed(Key::R)) {
                Some(grid.restyle(link, [link.tips[1], link.tips[0]], link.dashed))
            } else {
                None
            };
        }
        let area = self.selected?;
        if delete {
            return Some(self.change(grid, area, Plan::preview(area.erase(), None)));
        }
        let n = ui.input(|i| if i.modifiers.shift { 5 } else { 1 });
        let (dx, dy) = ui
            .input(|i| {
                [
                    (Key::ArrowLeft, (-n, 0)),
                    (Key::ArrowUp, (0, -n)),
                    (Key::ArrowRight, (n, 0)),
                    (Key::ArrowDown, (0, n)),
                ]
                .into_iter()
                .find(|(key, _)| i.key_pressed(*key))
            })?
            .1;
        let dest = area.shifted((5, 5), ((5 + dx) as usize, (5 + dy) as usize));
        self.reveal = Some(dest.end());
        Some(self.move_block(grid, area, dest, self.copy))
    }
    fn gesture(
        &mut self,
        ui: &Ui,
        response: &Response,
        sheet: &Sheet,
        grid: &Grid,
        pt: Option<Cell>,
    ) -> (Plan, bool) {
        if let Some(label) = self.rename {
            return (self.label(grid, label.start()), false);
        }
        let Some(at) = pt else {
            if response.drag_stopped() {
                self.cancel();
            }
            return (Plan::default(), false);
        };
        if response.double_clicked_by(Primary)
            && self.tool == Tool::Select
            && grid.link_at(at).is_none()
            && let Some(label) = grid.label_at(at)
        {
            self.switch(Tool::Text);
            self.rename = Some(label);
            self.text = grid.read(label);
            return (Plan::default(), false);
        }
        let clicked = response.clicked_by(Primary);
        if (clicked || response.drag_started_by(Primary))
            && let Some(origin) = drawing::press(ui, response)
        {
            let start = sheet.cell(origin);
            self.note = None;
            self.drag = Some(self.begin(ui, grid, start));
        }
        let commit = clicked || response.drag_stopped_by(Primary);
        let plan = if let Some(drag) = self.drag {
            self.plan(grid, drag, at)
        } else if self.tool == Tool::Text {
            self.label(grid, at)
        } else {
            Plan::default()
        };
        if commit {
            self.cancel();
        }
        (plan, commit)
    }

    fn begin(&self, ui: &Ui, grid: &Grid, pt: Cell) -> Drag {
        let mods = ui.input(|i| i.modifiers);
        if self.tool != Tool::Select {
            return Drag::Draw(pt);
        }
        if mods.shift {
            return Drag::Marquee(pt);
        }
        if let Some(a) = self.selected
            && a.end() == pt
            && grid.boxes.contains(&a)
        {
            return Drag::Resize(a);
        }
        let block = self
            .selected
            .filter(|a| a.contains(pt))
            .or_else(|| grid.box_at(pt));
        if let Some(a) = block {
            return Drag::Move(a, pt, self.copy || mods.alt);
        }
        if grid.link_at(pt).is_some() {
            Drag::Endpoint(pt)
        } else {
            Drag::Marquee(pt)
        }
    }
    pub(super) fn change(&self, grid: &Grid, area: Area, plan: Plan) -> Plan {
        if self.cells_only {
            plan
        } else {
            grid.linked(area, plan)
        }
    }
    fn move_block(&self, grid: &Grid, area: Area, dest: Area, copy: bool) -> Plan {
        let plan = grid.transfer(area, dest, copy);
        if copy {
            plan
        } else {
            self.change(grid, area, plan)
        }
    }
    fn plan(&self, grid: &Grid, drag: Drag, pt: Cell) -> Plan {
        match drag {
            Drag::Draw(start) => self.draw(grid, start, pt),
            Drag::Endpoint(start) => {
                let Some(link) = grid.link_at(start) else {
                    return Plan::default();
                };
                if pt == start || !link.ends().contains(&start) {
                    Plan {
                        link: Some(start),
                        ..Default::default()
                    }
                } else {
                    grid.rewire(link, start, pt)
                }
            }
            Drag::Marquee(start) => {
                Plan::preview(Stamp::new(), (start != pt).then(|| Area::new(start, pt)))
            }
            Drag::Move(area, start, copy) => {
                self.move_block(grid, area, area.shifted(start, pt), copy)
            }
            Drag::Resize(area) => self.change(grid, area, grid.resize(area, pt)),
        }
    }

    fn footer(&self, ui: &mut Ui, grid: &Grid, status: Option<String>, hover: Option<Cell>) {
        ui.horizontal_wrapped(|ui| {
            if let Some((x, y)) = hover {
                ui.monospace(format!("{:>3}, {:>3}", x + 1, y + 1));
            }
            if let Some(message) = status.as_ref().or(self.note.as_ref()) {
                ui.colored_label(ui.visuals().warn_fg_color, message);
            } else {
                ui.small(match (self.tool, self.selected) {
                    (Tool::Select, _) if self.link.is_some() => {
                        "Drag either end onto a box  ·  R reverses  ·  Delete removes the connection"
                    }
                    (Tool::Select, Some(_)) => {
                        "Drag corner to resize  ·  Arrow keys nudge  ·  Delete clears"
                    }
                    (Tool::Select, _) => "Drag to select cells  ·  Shift-drag within boxes or across links",
                    (Tool::Box, _) => "Drag opposite corners  ·  Esc to cancel",
                    (Tool::Arrow | Tool::Line, _) => "Drag between cells or from box to box",
                    _ => "Esc returns to Select",
                });
                ui.weak(format!("{} × {}", grid.width, grid.rows.len()));
            }
        });
    }
}

impl Sheet {
    fn paint(&self, ui: &Ui, grid: &Grid, tools: &Tools, pt: Option<Cell>, plan: &Plan) {
        let paint = ui.painter_at(self.visible);
        let base = ui.visuals().extreme_bg_color;
        let fg = ui.visuals().text_color();
        let accent = clip_ui::ui_ext::trace_ink(base, ui.visuals().selection.bg_fill);
        let mut clip = self.visible;
        clip.min += vec2(31., 22.);
        let ink = paint.with_clip_rect(clip);
        paint.rect_filled(self.visible, 4., base);
        let show = Area::new(self.cell(clip.min), self.cell(clip.max));
        self.rulers(&paint, show, pt, fg, accent);
        for &(area, color) in &grid.fills {
            ink.rect_filled(self.area(area).shrink(1.), 3., color.gamma_multiply(0.24));
        }
        let selected = plan.target.or(tools.selected).or(tools.rename);
        let hover = pt.and_then(|p| grid.box_at(p));
        if let Some(a) = selected {
            ink.rect_filled(self.area(a), 2., accent.gamma_multiply(0.10));
        }
        if let Some(point) = pt {
            if tools.tool == Tool::Select
                && tools.drag.is_none()
                && let Some(a) = hover
            {
                ink.rect_stroke(
                    self.area(a),
                    2.,
                    Stroke::new(1., accent.gamma_multiply(0.55)),
                    StrokeKind::Inside,
                );
            }
            ui.ctx().set_cursor_icon(tools.cursor(grid, point));
            ink.rect_filled(
                self.area(Area::new(point, point)),
                1.,
                accent.gamma_multiply(0.33),
            );
        }
        self.glyphs(&ink, grid, show, plan, ui.visuals(), accent);
        if tools.tool == Tool::Select {
            self.connection(&ink, grid, tools, pt, plan, accent);
        }
        if let Some(a) = selected {
            let frame = self.area(a);
            ink.rect_stroke(frame, 2., Stroke::new(1.5, accent), StrokeKind::Inside);
            if tools.tool == Tool::Select
                && (grid.boxes.contains(&a) || matches!(tools.drag, Some(Drag::Resize(_))))
            {
                let rect = Rect::from_center_size(frame.max - vec2(4., 4.), Vec2::splat(9.));
                ink.rect_filled(rect, 1., accent);
                ink.rect_stroke(rect, 1., Stroke::new(1., base), StrokeKind::Inside);
            }
        }
    }
    fn connection(
        &self,
        ink: &egui::Painter,
        grid: &Grid,
        tools: &Tools,
        pt: Option<Cell>,
        plan: &Plan,
        accent: Color32,
    ) {
        if !plan.stamp.is_empty() || tools.selected.is_some() {
            return;
        }
        let selected = tools.link.and_then(|p| grid.link_at(p));
        let Some(link) = selected.or_else(|| pt.and_then(|p| grid.link_at(p))) else {
            return;
        };
        let center = |cell| self.origin(cell) + self.step * 0.5;
        let path: Vec<_> = link.points.iter().copied().map(center).collect();
        let width = self.step.x.clamp(5., 10.);
        ink.add(egui::Shape::line(
            path,
            Stroke::new(width, accent.gamma_multiply(0.25)),
        ));
        for end in link.ends() {
            let stroke = if selected.is_some() { 2. } else { 1. };
            ink.circle_stroke(center(end), width * 0.56, Stroke::new(stroke, accent));
        }
    }

    fn glyphs(
        &self,
        ink: &egui::Painter,
        grid: &Grid,
        show: Area,
        plan: &Plan,
        visuals: &egui::Visuals,
        accent: Color32,
    ) {
        let fg = visuals.text_color();
        let warning = visuals.warn_fg_color;
        for &cell in plan.stamp.keys().filter(|&&c| show.contains(c)) {
            ink.rect_filled(
                self.area(Area::new(cell, cell)),
                0.,
                accent.gamma_multiply(0.16),
            );
        }
        for &cell in plan.conflicts.iter().filter(|&&c| show.contains(c)) {
            ink.rect_filled(
                self.area(Area::new(cell, cell)),
                0.,
                warning.gamma_multiply(0.5),
            );
        }
        let font = FontId::monospace(self.step.x * 1.56);
        for cell in show.cells() {
            let ch = plan
                .stamp
                .get(&cell)
                .copied()
                .unwrap_or_else(|| grid.at(cell));
            let center = self.origin(cell) + self.step * 0.5;
            if ch == ' ' {
                ink.circle_filled(center, 0.8, fg.gamma_multiply(0.18));
            } else {
                ink.text(center, Align2::CENTER_CENTER, ch, font.clone(), fg);
            }
        }
    }
    fn rulers(&self, p: &egui::Painter, r: Area, pt: Option<Cell>, fg: Color32, accent: Color32) {
        let min = self.visible.min;
        for (along, first, last, cursor) in [
            (true, r.left, r.right, pt.map(|c| c.0)),
            (false, r.top, r.bottom, pt.map(|c| c.1)),
        ] {
            for i in first..=last {
                let at = if along {
                    pos2(self.origin((i, 0)).x + self.step.x * 0.5, min.y + 11.)
                } else {
                    pos2(min.x + 15., self.origin((0, i)).y + self.step.y * 0.5)
                };
                let active = cursor == Some(i);
                if !active && i != 0 && !(i + 1).is_multiple_of(5) {
                    continue;
                }
                if !active && cursor.is_some_and(|c| c.abs_diff(i) < 3) {
                    continue;
                }
                p.text(
                    at,
                    Align2::CENTER_CENTER,
                    (i + 1).to_string(),
                    FontId::monospace(11.),
                    if active {
                        accent
                    } else {
                        fg.gamma_multiply(0.7)
                    },
                );
            }
        }
    }
}
impl Tools {
    fn cursor(&self, grid: &Grid, pt: Cell) -> CursorIcon {
        match self.tool {
            Tool::Select
                if self
                    .selected
                    .is_some_and(|a| a.end() == pt && grid.boxes.contains(&a)) =>
            {
                CursorIcon::ResizeNwSe
            }
            Tool::Select
                if self.selected.is_some_and(|a| a.contains(pt)) || grid.box_at(pt).is_some() =>
            {
                CursorIcon::Move
            }
            Tool::Select if grid.link_at(pt).is_some() => CursorIcon::PointingHand,
            Tool::Text => CursorIcon::Text,
            _ => CursorIcon::Crosshair,
        }
    }
}
