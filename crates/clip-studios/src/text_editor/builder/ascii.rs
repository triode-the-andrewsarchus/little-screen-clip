//! A drag previews a sparse stamp. Only touched rows are patched on release.
use super::*;
use std::collections::BTreeMap;
type Cell = (usize, usize);
type Stamp = BTreeMap<Cell, char>;

#[derive(Default, PartialEq, Clone, Copy)]
enum Tool {
    #[default]
    Box,
    Arrow,
    Line,
    Text,
    Erase,
}
#[derive(Default)]
pub(super) struct Tools {
    tool: Tool,
    text: String,
    drag: Option<Cell>,
    small: bool,
}
pub(super) struct Grid {
    rows: Vec<Vec<char>>,
    width: usize,
}
impl Grid {
    pub fn parse(s: &str) -> Result<Self, String> {
        let rows: Vec<Vec<char>> = s.lines().map(|l| l.chars().collect()).collect();
        let width = rows.iter().map(Vec::len).max().unwrap_or(0);
        if width > 240 || rows.len() > 160 || s.contains('\t') {
            return Err(
                "Canvas supports 240 columns and 160 rows. Expand tabs to spaces first.".into(),
            );
        }
        Ok(Self { rows, width })
    }
    fn paint(
        &self,
        ui: &Ui,
        r: Rect,
        step: egui::Vec2,
        cell: impl Fn(egui::Pos2) -> Cell,
        stamp: &Stamp,
    ) {
        let paint = ui.painter_at(r);
        let accent = ui.visuals().selection.bg_fill;
        let fg = ui.visuals().text_color();
        paint.rect_filled(r, 3., ui.visuals().extreme_bg_color);
        let (a, b) = cell(ui.clip_rect().min);
        let (c, d) = cell(ui.clip_rect().max);
        for y in b..=d {
            for x in a..=c {
                let center = r.min + vec2((x as f32 + 0.5) * step.x, (y as f32 + 0.5) * step.y);
                let preview = stamp.get(&(x, y));
                if preview.is_some() {
                    paint.rect_filled(
                        Rect::from_center_size(center, step),
                        1.,
                        accent.gamma_multiply(0.28),
                    );
                }
                let ch = preview
                    .or_else(|| self.rows.get(y)?.get(x))
                    .copied()
                    .unwrap_or(' ');
                if ch == ' ' {
                    paint.circle_filled(center, 0.8, fg.gamma_multiply(0.22));
                } else {
                    paint.text(
                        center,
                        Align2::CENTER_CENTER,
                        ch,
                        FontId::monospace(1.6 * step.x),
                        fg,
                    );
                }
            }
        }
    }
    fn apply(&self, s: &str, stamp: &Stamp) -> String {
        let mut rows: Vec<_> = s.split_inclusive('\n').map(str::to_owned).collect();
        let nl = newline(s);
        let mut updates = BTreeMap::new();
        for (&(x, y), &ch) in stamp {
            if ch == ' ' && self.rows.get(y).is_none_or(|row| row.len() <= x) {
                continue;
            }
            let row = updates
                .entry(y)
                .or_insert_with(|| self.rows.get(y).cloned().unwrap_or_default());
            row.resize(row.len().max(x + 1), ' ');
            row[x] = ch;
        }
        let Some(&last) = updates.keys().next_back() else {
            return s.to_owned();
        };
        while rows.len() <= last {
            if let Some(row) = rows.last_mut()
                && !row.ends_with('\n')
            {
                row.push_str(nl);
            }
            rows.push(nl.into());
        }
        for (y, row) in updates {
            let end = if rows[y].ends_with("\r\n") {
                "\r\n"
            } else if rows[y].ends_with('\n') {
                "\n"
            } else {
                ""
            };
            rows[y] = row.into_iter().collect::<String>() + end;
        }
        rows.concat()
    }
}
impl Tools {
    pub fn cancel(&mut self) {
        self.drag = None;
    }
    fn stamp(&self, (x, y): Cell, (u, v): Cell) -> Stamp {
        let mut result = Stamp::new();
        let (left, right) = (x.min(u), x.max(u));
        let (top, bottom) = (y.min(v), y.max(v));
        match self.tool {
            Tool::Box if left != right && top != bottom => {
                for i in left..=right {
                    let ch = if i == left || i == right { '+' } else { '-' };
                    result.insert((i, top), ch);
                    result.insert((i, bottom), ch);
                }
                for j in top + 1..bottom {
                    result.insert((left, j), '|');
                    result.insert((right, j), '|');
                }
            }
            Tool::Erase => {
                for j in top..=bottom {
                    for i in left..=right {
                        result.insert((i, j), ' ');
                    }
                }
            }
            Tool::Text => {
                for (i, c) in self.text.chars().take(240 - x).enumerate() {
                    result.insert((x + i, y), c);
                }
            }
            _ => {
                let (tip, head) = if right - left >= bottom - top {
                    result.extend((left..=right).map(|i| ((i, y), '-')));
                    ((u, y), if x > u { '<' } else { '>' })
                } else {
                    result.extend((top..=bottom).map(|j| ((x, j), '|')));
                    ((x, v), if y > v { '^' } else { 'v' })
                };
                if self.tool == Tool::Arrow {
                    result.insert(tip, head);
                }
            }
        }
        result
    }
    pub fn show(&mut self, ui: &mut Ui, grid: &Grid, source: &str) -> Option<String> {
        ui.horizontal_wrapped(|ui| {
            for (tool, name) in [
                (Tool::Box, "Box"),
                (Tool::Arrow, "Arrow"),
                (Tool::Line, "Line"),
                (Tool::Text, "Label"),
                (Tool::Erase, "Erase"),
            ] {
                ui.selectable_value(&mut self.tool, tool, name);
            }
            ui.separator();
            ui.checkbox(&mut self.small, "Compact");
        });
        if self.tool == Tool::Text {
            field(ui, &mut self.text, "Click a cell to stamp text", 220.);
        } else {
            ui.small("Drag on the grid to draw. Release to apply or press Esc to cancel.");
        }
        let mut edit = None;
        egui::ScrollArea::horizontal()
            .id_salt("cell_canvas")
            .show(ui, |ui| {
                let scale = if self.small { 0.8 } else { 1. };
                let step = vec2(10., 18.) * scale;
                let w = (grid.width + 16).clamp(68, 240);
                let h = (grid.rows.len() + 8).clamp(18, 160);
                let (r, response) = ui.allocate_exact_size(
                    vec2(w as f32 * step.x, h as f32 * step.y),
                    Sense::click_and_drag(),
                );
                let cell = |pt: egui::Pos2| {
                    let d = pt - r.min;
                    (
                        ((d.x / step.x) as usize).min(w - 1),
                        ((d.y / step.y) as usize).min(h - 1),
                    )
                };
                if response.drag_started_by(egui::PointerButton::Primary) {
                    self.drag = ui.input(|i| i.pointer.press_origin()).map(cell);
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.cancel();
                }
                let pointer = ui.input(|i| i.pointer.interact_pos()).filter(|pt| {
                    r.contains(*pt)
                        && ui.clip_rect().contains(*pt)
                        && (response.hovered() || self.drag.is_some())
                });
                let mut stamp = Stamp::new();
                if let Some(pt) = pointer {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
                    let end = cell(pt);
                    stamp = self.stamp(self.drag.unwrap_or(end), end);
                    if response.clicked()
                        || (self.drag.is_some()
                            && response.drag_stopped_by(egui::PointerButton::Primary))
                    {
                        edit = Some(grid.apply(source, &stamp));
                    }
                }
                if !response.dragged() {
                    self.cancel();
                }
                grid.paint(ui, r, step, cell, &stamp);
            });
        edit
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn erasing_blank_space_does_not_extend_the_draft() {
        let src = "keep";
        let grid = Grid::parse(src).unwrap();
        let tools = Tools {
            tool: Tool::Erase,
            ..Default::default()
        };
        assert_eq!(grid.apply(src, &tools.stamp((5, 0), (12, 8))), src);
        assert_eq!(grid.apply(src, &tools.stamp((3, 0), (9, 4))), "kee ");
    }

    #[test]
    fn drawing_preserves_untouched_unicode_and_line_endings() {
        let src = "●╰──  \r\n\r\nkeep\n";
        let grid = Grid::parse(src).unwrap();
        let tools = Tools {
            tool: Tool::Arrow,
            ..Default::default()
        };
        assert_eq!(
            grid.apply(src, &tools.stamp((4, 1), (1, 1))),
            "●╰──  \r\n <---\r\nkeep\n"
        );
        assert_eq!(
            Grid::parse("")
                .unwrap()
                .apply("", &Tools::default().stamp((3, 2), (0, 0))),
            "+--+\n|  |\n+--+\n"
        );
    }
}
