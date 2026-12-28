//! An adjacency matrix over board identities. Headings can be interleaved
//! with nodes and multiple source statements can occupy the same cell.
use super::*;
use clip_ui::ui_ext::fitted_line;
use egui::{Key, Modifiers};
use std::collections::BTreeMap;

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Axis(usize),
    Cell([usize; 2]),
}

struct Matrix<'a> {
    board: &'a Board,
    axes: Vec<usize>,
    links: BTreeMap<[usize; 2], Vec<usize>>,
}

impl Board {
    pub fn graph(
        &mut self,
        ui: &mut Ui,
        view: &mut View,
        height: f32,
        p: &AppPalette,
    ) -> Option<Gesture> {
        if !view.matrix {
            return self.show(ui, view, height, p);
        }
        self.cancel();
        let matrix = Matrix::new(self);
        if matrix.axes.is_empty() {
            ui.weak("Add a node to start connecting the diagram.");
            return None;
        }
        let hint = if self.undirected {
            "Undirected · Either side of the diagonal edits the same connection"
        } else {
            "From row → to column   ·   Select an empty cell to link, a dot to inspect"
        };
        ui.small(hint).on_hover_text("Use the arrow keys and Enter. Select a numbered cell again to inspect the next connection.");
        let colors = WorkbenchColors::from_palette(p);
        egui::ScrollArea::both()
            .id_salt("matrix")
            .max_height((height - 26.).max(100.))
            .auto_shrink([false, false])
            .show_viewport(ui, |ui, viewport| {
                matrix.show(ui, viewport, &mut view.matrix_cursor, colors)
            })
            .inner
    }
}

impl<'a> Matrix<'a> {
    fn new(board: &'a Board) -> Self {
        let mut enabled = board.cards.iter().map(|c| !c.section).collect::<Vec<_>>();
        let mut links = BTreeMap::<_, Vec<_>>::new();
        for (k, wire) in board.wires.iter().enumerate() {
            let (a, b) = (wire.from.node, wire.to.node);
            if a >= enabled.len() || b >= enabled.len() {
                continue;
            }
            // A heading that is already an endpoint must remain inspectable.
            enabled[a] = true;
            enabled[b] = true;
            links.entry([a, b]).or_default().push(k);
            if board.undirected && a != b {
                links.entry([b, a]).or_default().push(k);
            }
        }
        let axes = enabled
            .into_iter()
            .enumerate()
            .filter_map(|(i, yes)| yes.then_some(i))
            .collect();
        Self { board, axes, links }
    }

    fn card(&self, index: usize) -> &Card {
        &self.board.cards[self.axes[index]]
    }

    fn entries(&self, [row, col]: [usize; 2]) -> &[usize] {
        self.links
            .get(&[self.axes[row], self.axes[col]])
            .map_or(&[], Vec::as_slice)
    }

    fn action(&self, target: Target) -> Option<Gesture> {
        let cell = match target {
            Target::Axis(i) => return Some(Gesture::Select(Some(self.axes[i].into()))),
            Target::Cell(cell) => cell,
        };
        let [row, col] = cell;
        let entries = self.entries(cell);
        if entries.is_empty() {
            return (row != col && !self.card(row).section && !self.card(col).section)
                .then(|| Gesture::Join(self.axes[row].into(), self.axes[col].into()));
        }
        let next = entries
            .iter()
            .position(|&i| self.board.selected == Some(Pick::Link(i)))
            .map_or(0, |pos| (pos + 1) % entries.len());
        Some(Gesture::Select(Some(Pick::Link(entries[next]))))
    }

    fn tooltip(&self, target: Target) -> String {
        let [row, col] = match target {
            Target::Cell(at) => at,
            Target::Axis(i) => return self.card(i).title.clone(),
        };
        let direction = if self.board.undirected {
            " ↔ "
        } else {
            " → "
        };
        let mut text = format!(
            "{}{}{}",
            self.card(row).title,
            direction,
            self.card(col).title
        );
        let entries = self.entries([row, col]);
        if entries.len() > 1 {
            text.push_str(&format!(
                "\n{} links · Select again to cycle",
                entries.len()
            ));
        }
        for &i in entries.iter().take(6) {
            let label = self.board.wires[i].label.trim();
            if !label.is_empty() {
                text.push('\n');
                text.push_str(label);
            }
        }
        text
    }

    fn show(
        &self,
        ui: &mut Ui,
        viewport: Rect,
        cursor: &mut [usize; 2],
        colors: WorkbenchColors,
    ) -> Option<Gesture> {
        let n = self.axes.len();
        let mut grid = Grid::new(ui, viewport, n, colors);
        let (r, response) = ui.allocate_exact_size(grid.size(n), Sense::click());
        grid.origin = r.min;
        let hover = response.hover_pos().and_then(|pt| grid.hit(pt, n));
        if let Some(target) = hover {
            let tip = response.clone().on_hover_text(self.tooltip(target));
            if self.action(target).is_some() {
                tip.on_hover_cursor(egui::CursorIcon::PointingHand);
            }
        }
        for x in cursor.iter_mut() {
            *x = (*x).min(n - 1);
        }
        let focus = response.has_focus();
        if focus && step(ui, response.id, cursor, n) {
            ui.scroll_to_rect(
                grid.cell(*cursor)
                    .expand2(vec2(3., 3.))
                    .union(Rect::from_min_size(
                        grid.cell(*cursor).min - grid.header,
                        grid.header,
                    )),
                None,
            );
        }
        let target = hover.or_else(|| focus.then_some(Target::Cell(*cursor)));
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::Role::Button,
                ui.is_enabled(),
                self.tooltip(Target::Cell(*cursor)),
            )
        });
        grid.paint(ui, self, target, focus.then_some(*cursor));
        if !response.clicked() {
            return None;
        }
        response.request_focus();
        let picked = if response.clicked_by(egui::PointerButton::Primary)
            && response.interact_pointer_pos().is_some()
        {
            hover?
        } else {
            Target::Cell(*cursor)
        };
        if let Target::Cell(at) = picked {
            *cursor = at;
        }
        self.action(picked)
    }
}

fn step(ui: &Ui, id: egui::Id, cursor: &mut [usize; 2], n: usize) -> bool {
    drawing::lock_arrows(ui, id);
    ui.input_mut(|i| {
        for (key, index, delta) in [
            (Key::ArrowUp, 0, -1),
            (Key::ArrowDown, 0, 1),
            (Key::ArrowLeft, 1, -1),
            (Key::ArrowRight, 1, 1),
        ] {
            if i.consume_key(Modifiers::NONE, key) {
                cursor[index] = cursor[index].saturating_add_signed(delta).min(n - 1);
                return true;
            }
        }
        false
    })
}

struct Grid {
    origin: Pos2,
    viewport: Rect,
    header: Vec2,
    step: Vec2,
    c: WorkbenchColors,
}

impl Grid {
    fn new(ui: &Ui, viewport: Rect, n: usize, c: WorkbenchColors) -> Self {
        let width = (viewport.width() - 12.).max(140.);
        let names = (width * 0.28).clamp(104., 188.);
        let step = ((width - names) / n as f32).clamp(36., 144.);
        Self {
            origin: ui.next_widget_position(),
            viewport,
            header: vec2(names, 36.),
            step: vec2(step, if step > 60. { 42. } else { 35. }),
            c,
        }
    }
    fn size(&self, n: usize) -> Vec2 {
        self.header + self.step * n as f32
    }
    fn cell(&self, [row, col]: [usize; 2]) -> Rect {
        Rect::from_min_size(
            self.origin + self.header + self.step * vec2(col as f32, row as f32),
            self.step,
        )
    }
    fn corner(&self) -> Rect {
        Rect::from_min_size(self.origin + self.viewport.min.to_vec2(), self.header)
    }

    fn hit(&self, pt: Pos2, n: usize) -> Option<Target> {
        let corner = self.corner();
        let v = (pt - self.origin - self.header) / self.step;
        let (row, col) = (v.y.floor() as usize, v.x.floor() as usize);
        match (pt.x < corner.right(), pt.y < corner.bottom()) {
            (true, false) if row < n => Some(Target::Axis(row)),
            (false, true) if col < n => Some(Target::Axis(col)),
            (false, false) if row < n && col < n => Some(Target::Cell([row, col])),
            _ => None,
        }
    }

    fn paint(&self, ui: &Ui, m: &Matrix<'_>, hover: Option<Target>, focus: Option<[usize; 2]>) {
        let n = m.axes.len();
        let corner = self.corner();
        let visible = Rect::from_min_size(self.origin, self.size(n)).intersect(ui.clip_rect());
        let body = Rect::from_min_max(corner.max, visible.max);
        let paint = ui.painter_at(body);
        let start = (self.viewport.min.to_vec2() / self.step).floor();
        let end = (self.viewport.max.to_vec2() / self.step).ceil();
        let rows = start.y as usize..(end.y as usize).min(n);
        let cols = start.x as usize..(end.x as usize).min(n);
        for i in rows.clone() {
            for j in cols.clone() {
                let at = [i, j];
                let hot = hover == Some(Target::Cell(at));
                self.draw_cell(&paint, m, at, hot, focus == Some(at));
            }
        }
        let names = ui.painter_at(Rect::from_min_max(corner.left_bottom(), visible.max));
        let titles = ui.painter_at(Rect::from_min_max(corner.right_top(), visible.max));
        for i in rows {
            let r = Rect::from_min_size(
                pos2(corner.left(), self.cell([i, 0]).top()),
                vec2(self.header.x, self.step.y),
            );
            self.heading(&names, m, i, r, hover, false);
        }
        for j in cols {
            let r = Rect::from_min_size(
                pos2(self.cell([0, j]).left(), corner.top()),
                vec2(self.step.x, self.header.y),
            );
            self.heading(&titles, m, j, r, hover, true);
        }
        let paint = ui.painter_at(visible);
        let title = if m.board.undirected {
            "Nodes"
        } else {
            "From   /   To"
        };
        paint.rect_filled(corner.shrink(1.), 4., self.c.recessed);
        fitted_line(
            Align2::LEFT_CENTER,
            &paint,
            corner.shrink(9.),
            title,
            13.,
            self.c.text_secondary,
        );
    }

    fn heading(
        &self,
        paint: &egui::Painter,
        m: &Matrix<'_>,
        i: usize,
        r: Rect,
        hover: Option<Target>,
        column: bool,
    ) {
        let hit = match hover {
            Some(Target::Cell(cell)) => cell[usize::from(column)] == i,
            Some(Target::Axis(j)) => i == j,
            None => false,
        };
        let active = matches!(m.board.selected,Some(Pick::Port(p)) if p.node==m.axes[i]);
        let ink = if active || hit {
            self.c.accent
        } else {
            self.c.text_primary
        };
        paint.rect_filled(
            r.shrink(1.),
            4.,
            if active || hit {
                self.c.accent.gamma_multiply(0.12)
            } else {
                self.c.raised
            },
        );
        let title = &m.card(i).title;
        if column {
            let text = if self.step.x < 70. {
                format!("{:02}", i + 1)
            } else {
                title.clone()
            };
            fitted_line(Align2::CENTER_CENTER, paint, r.shrink(5.), &text, 13., ink);
        } else {
            let mut label = r.shrink(8.);
            paint.text(
                label.left_center(),
                Align2::LEFT_CENTER,
                format!("{:02}", i + 1),
                FontId::monospace(12.),
                self.c.text_secondary,
            );
            label.min.x += 27.;
            fitted_line(Align2::LEFT_CENTER, paint, label, title, 14., ink);
        }
    }

    fn draw_cell(
        &self,
        paint: &egui::Painter,
        m: &Matrix<'_>,
        at: [usize; 2],
        hot: bool,
        focus: bool,
    ) {
        let [row, col] = at;
        let cell = self.cell(at).shrink(1.5);
        let links = m.entries(at);
        let selected = matches!(m.board.selected,Some(Pick::Link(i)) if links.contains(&i));
        let fill = if hot || selected {
            self.c.accent.gamma_multiply(0.19)
        } else {
            self.c.recessed
        };
        paint.rect_filled(cell, 4., fill);
        if focus || selected {
            paint.rect_stroke(
                cell,
                4.,
                Stroke::new(if selected { 2. } else { 1.3 }, self.c.accent),
                StrokeKind::Inside,
            );
        }
        let center = cell.center();
        match links.len() {
            0 if row == col || m.card(row).section || m.card(col).section => {
                paint.line_segment(
                    [center - vec2(4., 4.), center + vec2(4., 4.)],
                    (1., self.c.text_muted),
                );
            }
            0 if hot || focus => {
                paint.text(
                    center,
                    Align2::CENTER_CENTER,
                    "+",
                    FontId::proportional(20.),
                    self.c.accent,
                );
            }
            0 => (),
            1 => {
                paint.circle_filled(center, 6., self.c.accent);
            }
            n => {
                paint.circle_filled(center, 12., self.c.accent);
                paint.text(
                    center,
                    Align2::CENTER_CENTER,
                    n,
                    FontId::monospace(if n > 99 { 11. } else { 13. }),
                    self.c.panel,
                );
            }
        }
    }
}
