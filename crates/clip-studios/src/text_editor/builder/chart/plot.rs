//! Direct editing of paired numeric observations. Each point addresses a
//! single raw row. Expressions, bins and aggregates have no such inverse.
use super::super::numbers::{Extent, compact_number};
use super::*;
use egui::{Pos2, Response};

pub(super) struct Plot {
    columns: [usize; 2],
    axes: [Extent; 2],
    points: Vec<[f64; 2]>,
    colors: Vec<egui::Color32>,
}

pub(super) struct Drag {
    row: usize,
    start: Pos2,
    value: [f64; 2],
}

impl Sheet<'_> {
    fn axis_column(&self, key: &str) -> Option<usize> {
        let ch = self.binding(key)?;
        if ["bin", "timeUnit", "aggregate", "condition", "stack"]
            .iter()
            .any(|k| ch.get(k).is_some())
        {
            return None;
        }
        if self.lite && ch.text("type").is_some_and(|kind| kind != "quantitative") {
            return None;
        }
        let field = ch.text("field")?;
        self.layer
            .numeric
            .iter()
            .copied()
            .find(|&i| self.layer.fields[i].name == field)
    }

    fn limits(&self, key: &str) -> Option<[f64; 2]> {
        let channel = self.binding(key)?;
        let scale = if self.lite {
            channel.get("scale")?
        } else {
            self.scale(channel.text("scale")?)?
        };
        let [a, b] = scale.elements("domain") else {
            return None;
        };
        Some([a.number()?, b.number()?])
    }

    fn plot_colors(&self) -> Option<Vec<egui::Color32>> {
        if !self.lite {
            let paint = self.own(self.ink())?.text("value")?;
            return Some(vec![egui::Color32::from_hex(paint).ok()?]);
        }
        let color = self.binding("color")?;
        if color.text("type") != Some("nominal")
            || color.get("condition").is_some()
            || color.get("sort").is_some()
        {
            return None;
        }
        let field = color.text("field")?;
        let scale = color.get("scale")?;
        let values = self
            .rows()
            .iter()
            .map(|row| row.text(field))
            .collect::<Option<Vec<_>>>()?;
        category_ink(scale, values)
    }

    pub(super) fn plot(&self) -> Option<Plot> {
        if !self.root.elements("transform").is_empty()
            || !self.view.elements("transform").is_empty()
            || dataset(self.root, self.view).is_some_and(|d| !d.elements("transform").is_empty())
        {
            return None;
        }
        let columns = [self.axis_column("x")?, self.axis_column("y")?];
        if columns[0] == columns[1] {
            return None;
        }
        let [x, y] = columns.map(|i| &self.layer.fields[i].name);
        let points = self
            .rows()
            .iter()
            .map(|row| Some([row.get(x)?.number()?, row.get(y)?.number()?]))
            .collect::<Option<Vec<_>>>()?;
        let axes = [
            extent(&points, 0, self.limits("x"))?,
            extent(&points, 1, self.limits("y"))?,
        ];
        Some(Plot {
            columns,
            axes,
            points,
            colors: self.plot_colors().unwrap_or_default(),
        })
    }
}

fn category_ink(scale: &Node, values: Vec<&str>) -> Option<Vec<egui::Color32>> {
    let palette = scale.elements("range");
    let order = if let Some(domain) = scale.get("domain") {
        domain
            .items()?
            .iter()
            .map(Node::string)
            .collect::<Option<Vec<_>>>()?
    } else {
        let mut names = values.clone();
        names.sort_unstable();
        names.dedup();
        names
    };
    if order.len() > palette.len() {
        return None;
    }
    let colors = order
        .into_iter()
        .zip(palette)
        .map(|(name, ink)| (name, ink.string()))
        .collect::<std::collections::BTreeMap<_, _>>();
    values
        .iter()
        .map(|name| egui::Color32::from_hex(colors.get(name).copied().flatten()?).ok())
        .collect()
}

fn extent(points: &[[f64; 2]], axis: usize, domain: Option<[f64; 2]>) -> Option<Extent> {
    let (lo, hi) = points
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
            (lo.min(p[axis]), hi.max(p[axis]))
        });
    if let Some([a, b]) = domain
        && a <= lo
        && hi <= b
    {
        return Extent::between(a, b);
    }
    let span = if hi == lo { hi.abs().max(1.) } else { hi - lo };
    let pad = span * 0.1;
    Extent::between(if lo >= 0. && lo < span { 0. } else { lo - pad }, hi + pad)
}

impl Plot {
    fn map(&self, grid: Rect, [x, y]: [f64; 2]) -> Pos2 {
        pos2(
            grid.left() + grid.width() * self.axes[0].fraction(x),
            grid.bottom() - grid.height() * self.axes[1].fraction(y),
        )
    }

    fn values(&self, grid: Rect, pos: Pos2) -> [f64; 2] {
        [
            self.axes[0].value((pos.x - grid.left()) / grid.width()),
            self.axes[1].value((grid.bottom() - pos.y) / grid.height()),
        ]
    }

    // Prefer the selected record on a tie for hover and drag. Only a
    // deliberate click advances to the next coincident point.
    fn hit(&self, grid: Rect, pos: Pos2, first: usize) -> Option<usize> {
        let count = self.points.len();
        (0..count)
            .map(|i| (i + first) % count)
            .map(|i| (i, self.map(grid, self.points[i]).distance_sq(pos)))
            .filter(|(_, d)| *d <= 144.)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(i, _)| i)
    }

    fn update(
        &self,
        sheet: &Sheet<'_>,
        s: &str,
        row: usize,
        value: [f64; 2],
        copy: bool,
    ) -> Option<String> {
        if !value.iter().all(|v| v.is_finite()) {
            return None;
        }
        let source = sheet.rows().get(row)?;
        let mut edits = vec![];
        for (i, column) in self.columns.into_iter().enumerate() {
            if self.points[row][i] != value[i] {
                let cell = source.get(&sheet.layer.fields[column].name)?;
                edits.push(cell.patch(value[i].to_string()));
            }
        }
        if copy {
            return sheet.insert_row(s, row, &source.changed(s, edits));
        }
        (!edits.is_empty()).then(|| patches(s, edits))
    }

    fn interact(
        &self,
        ui: &Ui,
        r: &Response,
        grid: Rect,
        at: &mut Cursor,
        drag: &mut Option<Drag>,
    ) {
        if r.clicked()
            && let Some(pos) = r.interact_pointer_pos()
            && let Some(row) = self.hit(grid, pos, at.row + 1)
        {
            at.row = row;
            at.column = self.columns[1];
            r.request_focus();
        }
        if r.drag_started_by(egui::PointerButton::Primary)
            && let Some(start) = ui.input(|i| i.pointer.press_origin())
            && let Some(row) = self.hit(grid, start, at.row)
        {
            at.row = row;
            at.column = self.columns[1];
            *drag = Some(Drag {
                row,
                start,
                value: self.points[row],
            });
            r.request_focus();
        }
        if !r.dragged() && !r.drag_stopped() {
            *drag = None;
        }
        if let Some(drag) = drag
            && let Some(pos) = clip_ui::ui_ext::drag_position(ui, r)
        {
            let delta = pos - drag.start;
            let old = self.points[drag.row];
            drag.value = self.values(grid, self.map(grid, old) + delta);
            let fixed = usize::from(delta.x.abs() > delta.y.abs());
            if ui.input(|i| i.modifiers.shift) || delta[fixed].abs() < 1. {
                drag.value[fixed] = old[fixed];
            }
        }
    }

    pub(super) fn show(
        &self,
        ui: &mut Ui,
        p: &AppPalette,
        sheet: &Sheet<'_>,
        s: &str,
        at: &mut Cursor,
        active: &mut Option<Drag>,
    ) -> Option<String> {
        let colors = WorkbenchColors::from_palette(p);
        let (area, r) = ui.allocate_exact_size(
            vec2(ui.available_width().max(1.), 180.),
            Sense::click_and_drag(),
        );
        if area.width() < 120. {
            return None;
        }
        let grid = Rect::from_min_max(area.min + vec2(57., 23.), area.max - vec2(24., 26.));
        self.interact(ui, &r, grid, at, active);
        let pos = r.hover_pos();
        let hover = pos.and_then(|pt| self.hit(grid, pt, at.row));
        let focus = active.as_ref().map(|d| d.row).or(hover).unwrap_or(at.row);
        let value = active.as_ref().map_or(self.points[focus], |d| d.value);
        let paint = ui.painter_at(area);
        paint.rect_filled(area, 5., colors.recessed);
        self.grid(&paint, grid, &colors);
        let path = matches!(sheet.mark(), "line" | "area")
            && ["xOffset", "yOffset", "detail", "color", "order"]
                .iter()
                .all(|key| sheet.binding(key).is_none());
        self.marks(&paint, grid, &colors, (focus, value), at.row, path);
        let [x, y] = self.columns.map(|k| short(&sheet.layer.fields[k].name, 14));
        let label = sheet.row_label(focus);
        let summary = format!(
            "{label}    ·    {x}  {}    ·    {y}  {}",
            compact_number(value[0], 80.),
            compact_number(value[1], 80.)
        );
        paint.text(
            area.center_top() + vec2(0., 3.),
            Align2::CENTER_TOP,
            short(&summary, (area.width() / 8.) as usize),
            FontId::proportional(13.),
            colors.text_primary,
        );
        if r.drag_stopped()
            && let Some(drag) = active.take()
        {
            return self.update(sheet, s, drag.row, drag.value, false);
        }
        if !r.double_clicked() || hover.is_some() {
            let cursor = if hover.is_some() {
                egui::CursorIcon::Grab
            } else {
                egui::CursorIcon::Crosshair
            };
            r.on_hover_cursor(cursor).on_hover_text(
                "Drag to edit X and Y · Hold Shift to lock one axis\n\
                 Double-click empty space to copy this row at new coordinates",
            );
            return None;
        }
        let pos = pos.filter(|p| grid.contains(*p))?;
        let result = self.update(sheet, s, at.row, self.values(grid, pos), true)?;
        at.after_edit(sheet.layer, Destination::Row(at.row + 1));
        Some(result)
    }

    fn grid(&self, paint: &egui::Painter, grid: Rect, colors: &WorkbenchColors) {
        for (i, axis) in self.axes.iter().enumerate() {
            let count = if i == 0 {
                grid.width() / 78.
            } else {
                grid.height() / 32.
            };
            for value in axis.ticks(f64::from(count)) {
                let f = axis.fraction(value);
                let (a, b, origin, align) = if i == 0 {
                    let x = grid.left() + f * grid.width();
                    (
                        pos2(x, grid.top()),
                        pos2(x, grid.bottom()),
                        pos2(x, grid.bottom() + 5.),
                        Align2::CENTER_TOP,
                    )
                } else {
                    let y = grid.bottom() - f * grid.height();
                    (
                        pos2(grid.left(), y),
                        pos2(grid.right(), y),
                        pos2(grid.left() - 6., y),
                        Align2::RIGHT_CENTER,
                    )
                };
                paint.line_segment([a, b], Stroke::new(1., colors.border_subtle));
                paint.text(
                    origin,
                    align,
                    compact_number(value, 50.),
                    FontId::monospace(11.),
                    colors.text_secondary,
                );
            }
        }
    }

    fn marks(
        &self,
        paint: &egui::Painter,
        grid: Rect,
        c: &WorkbenchColors,
        (focus, value): (usize, [f64; 2]),
        selected: usize,
        path: bool,
    ) {
        let mut previous = None;
        let center = self.map(grid, value);
        for (i, &point) in self.points.iter().enumerate() {
            let pos = if i == focus {
                center
            } else {
                self.map(grid, point)
            };
            let color = self
                .colors
                .get(i)
                .or_else(|| self.colors.first())
                .map_or(c.accent, |&ink| clip_ui::ui_ext::trace_ink(c.recessed, ink));
            if let Some(prev) = previous
                && path
            {
                paint.line_segment([prev, pos], Stroke::new(1.75, color));
            }
            let radius = if self.points.len() > 100 { 3. } else { 5. };
            paint.circle(pos, radius, color, Stroke::new(1., c.recessed));
            if i == selected {
                paint.circle_stroke(pos, radius + 3., Stroke::new(2., c.text_primary));
            }
            previous = Some(pos);
        }
        let guide = Stroke::new(1.25, c.focus);
        paint.line_segment([pos2(grid.left(), center.y), center], guide);
        paint.line_segment([pos2(center.x, grid.bottom()), center], guide);
        paint.circle(center, 5., c.focus, Stroke::new(1., c.recessed));
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{LITE, json, sheet};
    use super::*;
    use crate::text_editor::builder::tests::render;
    use Format::VegaLite;

    const ROUTES: &str = include_str!("../../../../../../docs/examples/diagrams/routes.vl.json");

    #[test]
    fn one_point_edits_two_cells_while_preserving_the_rest_of_the_spec() {
        let source = ROUTES.replace("\"km\": 8,", "\"km\": 8.00e0,");
        let chart = Chart::parse(VegaLite, &source).unwrap();
        let spec = sheet(&chart);
        let plot = spec.layer.plot.as_ref().unwrap();
        let grid = Rect::from_min_size(Pos2::ZERO, vec2(320., 260.));
        let point = plot.map(grid, plot.points[0]);
        assert_eq!(point, pos2(80., 192.));
        assert_eq!(plot.hit(grid, point, 3), Some(0));
        let coords = plot.values(grid, point + vec2(15., -20.));
        let changed = plot.update(&spec, &source, 0, coords, false).unwrap();
        assert_eq!(
            changed,
            source.replace("8.00e0,", "9.5,").replace(": 68,", ": 88,")
        );
        let locked = plot.update(&spec, &source, 0, [8., 88.], false).unwrap();
        assert_eq!(locked, source.replace(": 68,", ": 88,"));
        render(VegaLite, &changed);
    }

    #[test]
    fn placing_a_copy_of_the_last_row_preserves_identity_and_unedited_fields() {
        let chart = Chart::parse(VegaLite, ROUTES).unwrap();
        let spec = sheet(&chart);
        let plot = spec.layer.plot.as_ref().unwrap();
        let copy = plot.update(&spec, ROUTES, 7, [31., 188.], true).unwrap();
        let table = &json(&copy)["data"]["values"];
        assert_eq!(
            table[8],
            serde_json::json!({"trail":"Riverside","km":31,"climb":188,"surface":"Paved"})
        );
        let after = Chart::parse(VegaLite, &copy).unwrap();
        assert_eq!(sheet(&after).remove_row(&copy, 8).unwrap(), ROUTES);
        assert!(
            plot.update(&spec, ROUTES, 0, [f64::NAN, 0.], false)
                .is_none()
        );
        render(VegaLite, &copy);
    }

    #[test]
    fn overlapping_points_cycle_without_giving_aggregates_fake_handles() {
        let source = ROUTES.replace("\"km\": 16, \"climb\": 124", "\"km\": 8, \"climb\": 68");
        let chart = Chart::parse(VegaLite, &source).unwrap();
        let plot = chart.layers[0].plot.as_ref().unwrap();
        let grid = Rect::from_min_size(Pos2::ZERO, vec2(320., 260.));
        let point = pos2(80., 192.);
        let selected = plot.hit(grid, point, 1).unwrap();
        assert_eq!(selected, 1);
        assert_eq!(plot.hit(grid, point, selected), Some(1));
        assert_eq!(plot.hit(grid, point, selected + 1), Some(0));
        for source in [
            LITE.to_owned(),
            ROUTES.replace(
                r#""field": "climb""#,
                r#""field":"climb","aggregate":"mean""#,
            ),
            ROUTES.replace(
                r#""mark":"#,
                r#""transform":[{"filter":"datum.km > 5"}], "mark":"#,
            ),
        ] {
            let chart = Chart::parse(VegaLite, &source).unwrap();
            assert!(chart.layers[0].plot.is_none());
        }
    }

    #[test]
    fn large_inline_tables_keep_their_fields_up_to_the_display_limit() {
        let mut spec = json(ROUTES);
        let row = spec["data"]["values"][0].clone();
        for count in [256, MAX_ROWS, MAX_ROWS + 1] {
            spec["data"]["values"] = serde_json::Value::Array(vec![row.clone(); count]);
            let text = spec.to_string();
            let chart = Chart::parse(VegaLite, &text).unwrap();
            let spec = sheet(&chart);
            assert_eq!(spec.layer.plot.is_some(), count <= MAX_ROWS);
            assert_eq!(
                spec.insert_row(&text, 0, &row.to_string()).is_some(),
                count < MAX_ROWS
            );
        }
    }
}
