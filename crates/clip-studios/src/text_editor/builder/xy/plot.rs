use super::*;
use clip_ui::ui_appearance::WorkbenchColors;
use egui::{Color32, Painter};

struct Grid {
    rect: Rect,
    horizontal: bool,
    step: f32,
}

struct Mark {
    cell: Cell,
    pos: Pos2,
    bar: Option<Rect>,
}

impl Grid {
    fn new(r: Rect, n: usize, horizontal: bool) -> Self {
        let left: f32 = if horizontal { 92. } else { 72. };
        let rect = Rect::from_min_max(
            r.min + vec2(left.min(r.width() * 0.30), r.height().min(200.) * 0.14),
            r.max - vec2(27., r.height().min(200.) * 0.21),
        );
        let step = if horizontal {
            rect.height()
        } else {
            rect.width()
        } / n as f32;
        Self {
            rect,
            horizontal,
            step,
        }
    }
    fn pos(&self, category: f32, t: f32) -> Pos2 {
        let x = category * self.step;
        let y = t.clamp(0., 1.);
        if self.horizontal {
            pos2(
                self.rect.left() + self.rect.width() * y,
                self.rect.top() + x,
            )
        } else {
            pos2(
                self.rect.left() + x,
                self.rect.bottom() - self.rect.height() * y,
            )
        }
    }
    fn shift(&self, delta: Vec2) -> f32 {
        if self.horizontal {
            delta.x / self.rect.width()
        } else {
            -delta.y / self.rect.height()
        }
    }
    fn lines(&self, paint: &Painter, c: &WorkbenchColors, chart: &Chart) {
        let count = if self.horizontal {
            self.rect.width() / 78.
        } else {
            self.rect.height() / 52.
        };
        for value in chart.scale.ticks(f64::from(count)) {
            let t = chart.scale.fraction(value);
            let a = self.pos(0., t);
            let b = self.pos(chart.categories.len() as f32, t);
            paint.line_segment([a, b], Stroke::new(1., c.border_subtle));
            let (offset, align) = if self.horizontal {
                (vec2(0., -5.), Align2::CENTER_BOTTOM)
            } else {
                (vec2(-9., 0.), Align2::RIGHT_CENTER)
            };
            paint.text(
                a + offset,
                align,
                compact_number(value, 58.),
                FontId::monospace(12.),
                c.text_secondary,
            );
        }
        let base = chart.scale.fraction(0.);
        paint.line_segment(
            [
                self.pos(0., base),
                self.pos(chart.categories.len() as f32, base),
            ],
            Stroke::new(1.25, c.border),
        );
        for (i, name) in chart.categories.iter().enumerate() {
            let pos = self.pos(i as f32 + 0.5, 0.);
            let (offset, align, limit) = if self.horizontal {
                (vec2(-11., 0.), Align2::RIGHT_CENTER, 11)
            } else {
                (vec2(0., 12.), Align2::CENTER_TOP, (self.step / 8.) as usize)
            };
            let ink = if chart.selected.col == i {
                c.accent
            } else {
                c.text_secondary
            };
            paint.text(
                pos + offset,
                align,
                short(name, limit.saturating_sub(1).max(2)),
                FontId::proportional(14.),
                ink,
            );
        }
    }
    fn marks(&self, chart: &Chart) -> Vec<Vec<Mark>> {
        let groups = chart.series.iter().filter(|r| r.kind == Kind::Bar).count() as f32;
        let size = (self.step * 0.68 / groups.max(1.)).min(70.);
        let mut track = 0.;
        chart
            .series
            .iter()
            .enumerate()
            .map(|(row, series)| {
                let offset = if series.kind == Kind::Bar {
                    track += 1.;
                    (track - 0.5 - groups * 0.5) * size / self.step
                } else {
                    0.
                };
                series
                    .values
                    .iter()
                    .enumerate()
                    .map(|(col, &n)| {
                        let cell = Cell { row, col };
                        let value = chart
                            .drag
                            .filter(|(i, ..)| *i == cell)
                            .map_or(n, |(_, _, v)| v);
                        let x = col as f32 + 0.5 + offset;
                        let pos = self.pos(x, chart.scale.fraction(value));
                        let bar = (series.kind == Kind::Bar).then(|| {
                            let radius = (size * 0.45).max(0.5);
                            let pad = if self.horizontal {
                                vec2(0., radius)
                            } else {
                                vec2(radius, 0.)
                            };
                            Rect::from_two_pos(self.pos(x, chart.scale.fraction(0.)), pos)
                                .expand2(pad)
                        });
                        Mark { cell, pos, bar }
                    })
                    .collect()
            })
            .collect()
    }
}

fn hit(marks: &[Vec<Mark>], pt: Pos2, active: usize) -> Option<Cell> {
    let distance = |m: &Mark| m.pos.distance_sq(pt) + if m.cell.row == active { 0. } else { 1. };
    let iter = || marks.iter().flatten();
    iter()
        .filter(|m| m.pos.distance(pt) <= 12.)
        .min_by(|a, b| distance(a).total_cmp(&distance(b)))
        .or_else(|| iter().find(|m| m.bar.is_some_and(|r| r.contains(pt))))
        .map(|m| m.cell)
}

fn series(paint: &Painter, marks: &[Mark], color: Color32, kind: Kind) {
    match kind {
        Kind::Bar => {
            for mark in marks {
                if let Some(r) = mark.bar {
                    paint.rect_filled(r, 3., color.gamma_multiply(0.55));
                    paint.rect_stroke(r, 3., Stroke::new(1., color), StrokeKind::Inside);
                }
            }
        }
        Kind::Line => {
            paint.add(egui::Shape::line(
                marks.iter().map(|m| m.pos).collect(),
                Stroke::new(2.5, color),
            ));
        }
    }
}

fn points(
    paint: &Painter,
    marks: &[Mark],
    color: Color32,
    c: &WorkbenchColors,
    chosen: Cell,
    hover: Option<Cell>,
) {
    for m in marks {
        if m.cell == chosen || hover == Some(m.cell) {
            paint.circle_filled(m.pos, 10., c.recessed);
            paint.circle_stroke(m.pos, 10., Stroke::new(2., color));
        }
        paint.circle_filled(m.pos, 5., color);
        paint.circle_stroke(m.pos, 5., Stroke::new(1., c.recessed));
    }
}

impl Chart {
    pub(super) fn plot(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        view: &mut View,
    ) -> Option<String> {
        let available = vec2(ui.available_width().max(160.), drawing::height(ui, view));
        let n = self.categories.len() as f32;
        let size = if self.horizontal {
            vec2(available.x, available.y.max(70. + n * 40.))
        } else {
            vec2(available.x.max(99. + n * 53.), available.y)
        };
        egui::ScrollArea::new([!self.horizontal, self.horizontal])
            .id_salt("xy_plot")
            .max_height(available.y)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let (r, response) = ui.allocate_exact_size(size, Sense::click_and_drag());
                let grid = Grid::new(r, self.categories.len(), self.horizontal);
                let paint = ui.painter_at(r);
                let c = WorkbenchColors::from_palette(p);
                paint.rect_filled(r, 6., c.recessed);
                grid.lines(&paint, &c, self);
                let marks = grid.marks(self);
                let hover = response
                    .hover_pos()
                    .and_then(|pt| hit(&marks, pt, self.selected.row));
                for kind in [Kind::Bar, Kind::Line] {
                    for (i, row) in marks
                        .iter()
                        .enumerate()
                        .filter(|(i, _)| self.series[*i].kind == kind)
                    {
                        series(&paint, row, drawing::series(p, i), kind);
                    }
                }
                for (i, row) in marks.iter().enumerate() {
                    points(&paint, row, drawing::series(p, i), &c, self.selected, hover);
                }
                self.bubble(&paint, &c, &marks, hover.unwrap_or(self.selected));
                self.pointer(ui, &grid, response, &marks, s, view)
            })
            .inner
    }

    fn bubble(&self, paint: &Painter, c: &WorkbenchColors, marks: &[Vec<Mark>], at: Cell) {
        let (at, v) = self
            .drag
            .map_or((at, self.number(at)), |(cell, _, v)| (cell, v));
        let m = &marks[at.row][at.col];
        let row = &self.series[at.row];
        let label = row
            .labels
            .get(at.col)
            .filter(|s| !s.is_empty())
            .map_or_else(|| row.heading(at.row), Clone::clone);
        let text = format!("{}   {}", short(&label, 15), compact_number(v, 72.));
        let galley = paint.layout_no_wrap(text, FontId::proportional(13.), c.text_primary);
        let clip = paint.clip_rect();
        if !clip.contains(m.pos) {
            return;
        }
        let size = galley.size() + vec2(16., 8.);
        let above = m.pos.y - size.y - 15.;
        let y = if above < clip.top() {
            m.pos.y + 14.
        } else {
            above
        };
        let x = (m.pos.x - size.x * 0.5)
            .min(clip.right() - size.x - 3.)
            .max(clip.left() + 3.);
        let tag = Rect::from_min_size(pos2(x, y), size);
        paint.rect_filled(tag, 5., c.raised);
        paint.rect_stroke(tag, 5., Stroke::new(1., c.border), StrokeKind::Inside);
        paint.galley(tag.min + vec2(8., 4.), galley, c.text_primary);
    }

    fn shifted(&self, cell: Cell, shift: f32, precise: bool) -> f64 {
        let value = self.number(cell);
        if shift.abs() < f32::EPSILON {
            return value;
        }
        let t = self.scale.fraction(value).clamp(0., 1.) + shift;
        let v = self.scale.value(t);
        if !precise && self.series[cell.row].values.iter().all(|n| n.fract() == 0.) {
            v.round().clamp(self.scale.value(0.), self.scale.value(1.))
        } else {
            v
        }
    }

    fn pointer(
        &mut self,
        ui: &Ui,
        g: &Grid,
        response: egui::Response,
        marks: &[Vec<Mark>],
        s: &str,
        view: &mut View,
    ) -> Option<String> {
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.cancel();
            return None;
        }
        if response.clicked() || response.drag_started() {
            response.request_focus();
            let pt = ui
                .input(|i| i.pointer.press_origin())
                .or_else(|| response.interact_pointer_pos())?;
            if let Some(cell) = hit(marks, pt, self.selected.row) {
                self.select(cell.row, cell.col);
                if response.drag_started() {
                    self.drag = Some((cell, pt, self.number(cell)));
                }
            }
        }
        if let Some((cell, start, _)) = self.drag {
            let pos = response.interact_pointer_pos().unwrap_or(start);
            let shift = g.shift(pos - start);
            let v = self.shifted(cell, shift, ui.input(|i| i.modifiers.shift));
            self.drag = Some((cell, start, v));
            if response.drag_stopped() {
                self.cancel();
                view.field_focus = Some(cell.into());
                return Some(self.edit(s, cell, v));
            }
        }
        if self.drag.is_some()
            || response
                .hover_pos()
                .and_then(|pt| hit(marks, pt, self.selected.row))
                .is_some()
        {
            response.on_hover_cursor(if self.horizontal {
                egui::CursorIcon::ResizeHorizontal
            } else {
                egui::CursorIcon::ResizeVertical
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn perpendicular_drag_and_category_spacing_follow_orientation() {
        let rect = Rect::from_min_size(pos2(87., 49.), vec2(700., 483.));
        for horizontal in [false, true] {
            let grid = Grid::new(rect, 4, horizontal);
            let delta = grid.pos(0.5, 0.75) - grid.pos(0.5, 0.25);
            assert!((grid.shift(delta) - 0.5).abs() < 1e-5);
            assert_eq!(grid.shift(grid.pos(2.5, 0.25) - grid.pos(0.5, 0.25)), 0.);
            let center = grid.pos(2., 0.5);
            assert!(center.distance(grid.rect.center()) < 1.);
        }
    }

    #[test]
    fn active_marker_wins_a_tie_and_a_line_point_wins_over_bar_body() {
        let bar = Cell::default();
        let line = Cell { row: 1, col: 0 };
        let top = pos2(110., 50.);
        let mut marks = vec![
            vec![Mark {
                cell: bar,
                pos: top,
                bar: Some(Rect::from_two_pos(pos2(90., 50.), pos2(130., 300.))),
            }],
            vec![Mark {
                cell: line,
                pos: top,
                bar: None,
            }],
        ];
        assert_eq!(hit(&marks, top, 0), Some(bar));
        assert_eq!(hit(&marks, top, 1), Some(line));
        let inner = pos2(110., 190.);
        marks[1][0].pos = inner;
        assert_eq!(hit(&marks, inner, 0), Some(line));
        assert_eq!(hit(&marks, inner + vec2(0., 44.), 1), Some(bar));
        assert_eq!(hit(&marks, inner + vec2(100., 0.), 1), None);
    }
}
