//! A borrowed JSON index lets us patch individual values without rewriting
//! unrelated expressions, numeric literals, property order or whitespace.
use super::*;
use serde_json::{Value, value::RawValue};
use std::collections::BTreeMap;

type Object<'a> = BTreeMap<&'a str, &'a RawValue>;
fn object(v: &RawValue) -> Option<Object<'_>> {
    serde_json::from_str(v.get()).ok()
}
fn array(v: &RawValue) -> Option<Vec<&RawValue>> {
    serde_json::from_str(v.get()).ok()
}
fn text(v: &&RawValue) -> Option<String> {
    serde_json::from_str(v.get()).ok()
}
fn quote(v: &str) -> String {
    serde_json::to_string(v).unwrap()
}

struct Property {
    label: String,
    value: String,
    span: Range<usize>,
    options: Vec<String>,
}
struct Row {
    cells: Vec<(String, Range<usize>)>,
    span: Range<usize>,
}
pub(super) struct Chart {
    props: Vec<Property>,
    fields: Vec<String>,
    rows: Vec<Row>,
    numeric: Vec<usize>,
    pub(super) series: usize,
    pub(super) selected: usize,
    drag: Option<(usize, f64)>,
}
struct Index<'a> {
    source: &'a str,
    props: Vec<Property>,
    fields: Vec<String>,
}
impl Index<'_> {
    fn rows(&self, values: &[&RawValue]) -> Vec<Row> {
        let mut rows = vec![];
        for raw in values.iter().take(128) {
            let Some(record) = object(raw) else { break };
            let cells: Vec<_> = self
                .fields
                .iter()
                .filter_map(|k| {
                    let v = record.get(k.as_str())?;
                    let value: Value = serde_json::from_str(v.get()).ok()?;
                    let shown = match value {
                        Value::Number(_) => v.get().to_owned(),
                        Value::String(x) => x,
                        _ => return None,
                    };
                    Some((shown, self.span(v)))
                })
                .collect();
            if cells.len() != self.fields.len() || cells.is_empty() {
                break;
            }
            rows.push(Row {
                cells,
                span: self.span(raw),
            });
        }

        rows
    }

    fn span(&self, v: &RawValue) -> Range<usize> {
        let start = v.get().as_ptr() as usize - self.source.as_ptr() as usize;
        start..start + v.get().len()
    }
    fn choice(&mut self, label: &str, v: Option<&&RawValue>, options: &[&str]) {
        if let Some(raw) = v
            && let Some(value) = text(raw)
        {
            let options = if options.is_empty() {
                self.fields.clone()
            } else {
                options.iter().map(|x| x.to_string()).collect()
            };
            self.props.push(Property {
                label: label.into(),
                value,
                span: self.span(raw),
                options,
            });
        }
    }
    fn lite(&mut self, root: &Object) {
        if let Some(mark) = root.get("mark") {
            let obj = object(mark);
            self.choice(
                "Mark",
                obj.as_ref().and_then(|o| o.get("type")).or(Some(mark)),
                &["bar", "line", "area", "point", "circle", "tick", "square"],
            );
        }
        if let Some(encoding) = root.get("encoding").and_then(|v| object(v)) {
            for (key, label) in [
                ("x", "X axis"),
                ("y", "Y axis"),
                ("color", "Color"),
                ("size", "Size"),
                ("xOffset", "Group"),
            ] {
                if let Some(channel) = encoding.get(key).and_then(|v| object(v)) {
                    self.choice(label, channel.get("field"), &[]);
                    self.choice(
                        &format!("{label} type"),
                        channel.get("type"),
                        &["nominal", "quantitative", "ordinal", "temporal"],
                    );
                    self.choice(
                        &format!("{label} summary"),
                        channel.get("aggregate"),
                        &["mean", "sum", "min", "max", "median", "count"],
                    );
                }
            }
        }
    }
    fn vega(&mut self, root: &Object) {
        if let Some(marks) = root.get("marks").and_then(|v| array(v)) {
            for (i, m) in marks.iter().take(16).enumerate() {
                let Some(mark) = object(m) else { continue };
                if mark.get("type").and_then(text).is_some_and(|t| {
                    matches!(t.as_str(), "rect" | "symbol" | "line" | "area" | "rule")
                }) {
                    self.choice(
                        &format!("Mark {}", i + 1),
                        mark.get("type"),
                        &["rect", "symbol", "line", "area", "rule"],
                    );
                }
                let Some(encode) = mark.get("encode").and_then(|v| object(v)) else {
                    continue;
                };
                for phase in ["enter", "update"] {
                    let Some(style) = encode.get(phase).and_then(|v| object(v)) else {
                        continue;
                    };
                    for k in ["x", "y", "fill", "stroke", "size"] {
                        if let Some(ch) = style.get(k).and_then(|v| object(v)) {
                            let name = format!("{} · {phase} {k}", i + 1);
                            self.choice(&name, ch.get("field"), &[]);
                            if k == "fill" || k == "stroke" {
                                self.choice(
                                    &name,
                                    ch.get("value"),
                                    &["#295f98", "#158672", "#da9b42", "#c94651", "#7956aa"],
                                );
                            }
                        }
                    }
                }
            }
        }
        if let Some(scales) = root.get("scales").and_then(|v| array(v)) {
            for scale in scales.iter().take(16).filter_map(|v| object(v)) {
                if let Some(d) = scale.get("domain").and_then(|v| object(v)) {
                    let name = scale.get("name").and_then(text).unwrap_or_default();
                    self.choice(&format!("{name} domain"), d.get("field"), &[]);
                }
            }
        }
    }
}
impl Chart {
    pub fn parse(f: Format, s: &str) -> Result<Self, String> {
        let root: Object =
            serde_json::from_str(s).map_err(|_| "Chart tools need a JSON specification.")?;
        let lite = f == Format::VegaLite;
        let data = root.get("data").and_then(|v| {
            if lite {
                object(v)
            } else {
                array(v)?.first().and_then(|v| object(v))
            }
        });
        let values = data
            .as_ref()
            .and_then(|o| o.get("values"))
            .and_then(|v| array(v))
            .unwrap_or_default();
        let fields: Vec<String> = values
            .first()
            .and_then(|v| object(v))
            .into_iter()
            .flat_map(|o| o.into_keys())
            .take(24)
            .map(str::to_owned)
            .collect();
        let mut index = Index {
            source: s,
            fields: fields.clone(),
            props: vec![],
        };
        let rows = index.rows(&values);
        if let Some(transforms) = data
            .as_ref()
            .and_then(|o| o.get("transform"))
            .and_then(|v| array(v))
        {
            for t in transforms {
                if let Some(name) = object(t).and_then(|o| o.get("as").and_then(text)) {
                    index.fields.push(name);
                }
            }
        }
        if lite {
            index.lite(&root);
        } else {
            index.vega(&root);
        }
        let numeric = (0..fields.len())
            .filter(|&i| {
                !rows.is_empty()
                    && rows
                        .iter()
                        .all(|r| !s[r.cells[i].1.clone()].starts_with('"'))
            })
            .collect();
        if index.props.is_empty() && rows.is_empty() {
            return Err("Use a single view with an inline dataset or editable marks.".into());
        }
        Ok(Self {
            props: index.props,
            rows,
            fields,
            numeric,
            series: 0,
            selected: 0,
            drag: None,
        })
    }

    fn remove_row(&self, s: &str) -> String {
        let row = &self.rows[self.selected];
        // Remove exactly one delimiter, keeping whitespace around the array.
        let range = if self.selected == 0 {
            row.span.start..self.rows[1].span.start
        } else {
            self.rows[self.selected - 1].span.end..row.span.end
        };
        replace(s, range, "")
    }

    pub fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette) -> Option<String> {
        self.series = self.series.min(self.numeric.len().saturating_sub(1));
        self.selected = self.selected.min(self.rows.len().saturating_sub(1));
        let mut edit = None;
        if !self.numeric.is_empty() {
            ui.horizontal_wrapped(|ui| {
                ui.strong("Inline data");
                for (i, &col) in self.numeric.iter().enumerate() {
                    ui.selectable_value(&mut self.series, i, &self.fields[col]);
                }
                ui.small("Drag a bar to change its value");
            });
            edit = self.bars(ui, s, p);
        }
        edit = self.row_editor(ui, s, p).or(edit);
        ui.separator();
        ui.strong("Marks and channels");
        egui::Grid::new("channels")
            .num_columns(2)
            .spacing([18., 7.])
            .show(ui, |ui| {
                for prop in &self.props {
                    ui.label(&prop.label);
                    ui.horizontal_wrapped(|ui| {
                        for option in &prop.options {
                            if ui.selectable_label(option == &prop.value, option).clicked()
                                && option != &prop.value
                            {
                                edit = Some(replace(s, prop.span.clone(), &quote(option)));
                            }
                        }
                        if !prop.options.contains(&prop.value) {
                            ui.strong(&prop.value);
                        }
                    });
                    ui.end_row();
                }
            });
        edit
    }

    fn row_editor(&mut self, ui: &mut Ui, s: &str, p: &AppPalette) -> Option<String> {
        let mut edit = None;
        if self.numeric.is_empty() && self.rows.len() > 1 {
            ui.horizontal_wrapped(|ui| {
                for k in 0..self.rows.len() {
                    ui.selectable_value(&mut self.selected, k, (k + 1).to_string());
                }
            });
        }
        let can_duplicate = self.rows.len() < 128;
        if let Some(row) = self.rows.get_mut(self.selected) {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Row {}", self.selected + 1));
                for ((value, range), key) in row.cells.iter_mut().zip(&self.fields) {
                    ui.label(key);
                    field(ui, value, key, 76.);
                    let next = if s[range.clone()].starts_with('"') {
                        Some(quote(value))
                    } else {
                        value
                            .parse::<serde_json::Number>()
                            .ok()
                            .map(|n| n.to_string())
                    };
                    if let Some(next) = next
                        && s[range.clone()] != next
                        && action(ui, p, "Set", true)
                    {
                        edit = Some(replace(s, range.clone(), &next));
                    }
                }
                if action(ui, p, "Duplicate row", can_duplicate) {
                    let at = row.span.end;
                    self.selected += 1;
                    edit = Some(replace(
                        s,
                        at..at,
                        &format!(",{}    {}", newline(s), &s[row.span.clone()]),
                    ));
                }
            });
        }
        if edit.is_none()
            && self.rows.len() > 1
            && ui
                .add(ButtonRole::Destructive.button("Remove row", p).compact())
                .clicked()
        {
            return Some(self.remove_row(s));
        }
        edit
    }
    fn bars(&mut self, ui: &mut Ui, s: &str, p: &AppPalette) -> Option<String> {
        let col = self.numeric[self.series];
        let values: Vec<_> = self
            .rows
            .iter()
            .map(|r| s[r.cells[col].1.clone()].parse::<f64>().unwrap_or_default())
            .collect();
        let min = values.iter().copied().fold(0., f64::min) * 1.25;
        let max = values.iter().copied().fold(1., f64::max) * 1.25;
        if !(max - min).is_finite() {
            return None;
        }
        let mut edit = None;
        egui::ScrollArea::horizontal()
            .id_salt("bars")
            .show(ui, |ui| {
                let w = (ui.available_width() / values.len() as f32).clamp(44., 108.);
                let (r, response) = ui.allocate_exact_size(
                    vec2(w * values.len() as f32, 145.),
                    Sense::click_and_drag(),
                );
                let accent = crate::hex_to_c32(&p.harmonies.base);
                let fg = ui.visuals().text_color();
                let paint = ui.painter_at(r);
                let chart = r.shrink2(vec2(0., 22.));
                let y = |v: f64| chart.bottom() - ((v - min) / (max - min)) as f32 * chart.height();
                let index =
                    |pt: egui::Pos2| (((pt.x - r.left()) / w) as usize).min(values.len() - 1);
                if response.clicked()
                    && let Some(pt) = response.interact_pointer_pos()
                {
                    self.selected = index(pt);
                }
                if response.drag_started_by(egui::PointerButton::Primary)
                    && let Some(origin) = ui.input(|i| i.pointer.press_origin())
                {
                    self.selected = index(origin);
                    self.drag = Some((self.selected, values[self.selected]));
                }
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.drag = None;
                }
                if let Some((i, value)) = &mut self.drag
                    && let Some(pt) = response.interact_pointer_pos()
                {
                    let ratio = ((chart.bottom() - pt.y) / chart.height()).clamp(0., 1.);
                    *value = ((min + f64::from(ratio) * (max - min)) * 100.).round() / 100.;
                    if response.drag_stopped() && value.is_finite() {
                        edit = Some(replace(
                            s,
                            self.rows[*i].cells[col].1.clone(),
                            &value.to_string(),
                        ));
                    }
                }
                if !response.dragged() {
                    self.drag = None;
                }
                paint.line_segment(
                    [pos2(r.left(), y(0.)), pos2(r.right(), y(0.))],
                    Stroke::new(1., fg),
                );
                for (i, &v) in values.iter().enumerate() {
                    let value = self.drag.filter(|(k, _)| *k == i).map_or(v, |(_, v)| v);
                    let x = r.left() + w * (i as f32 + 0.5);
                    paint.rect_filled(
                        Rect::from_two_pos(pos2(x - w * 0.34, y(0.)), pos2(x + w * 0.34, y(value))),
                        3.,
                        if i == self.selected {
                            accent
                        } else {
                            accent.gamma_multiply(0.55)
                        },
                    );
                    paint.text(
                        pos2(x, y(value) - if value >= 0. { 10. } else { -10. }),
                        Align2::CENTER_CENTER,
                        value,
                        FontId::monospace(12.),
                        fg,
                    );
                    paint.text(
                        pos2(x, r.bottom() - 7.),
                        Align2::CENTER_CENTER,
                        format!("#{}", i + 1),
                        FontId::monospace(11.),
                        fg,
                    );
                }
            });
        edit
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn removing_edge_rows_keeps_valid_json() {
        let s = r#"{"mark":"bar","data":{"values":[{"x":1}, {"x":2}, {"x":3}]}}"#;
        let mut chart = Chart::parse(Format::VegaLite, s).unwrap();
        for i in 0..3 {
            chart.selected = i;
            let edited = chart.remove_row(s);
            let next = Chart::parse(Format::VegaLite, &edited).unwrap();
            assert_eq!(next.rows.len(), 2);
            assert!(
                next.rows
                    .iter()
                    .all(|r| r.cells[0].0 != (i + 1).to_string())
            );
        }
    }

    #[test]
    fn edit_one_value_preserves_expressions_encoding_and_number_spelling() {
        for (f, s) in [
            (
                Format::Vega,
                include_str!("../../../../../docs/examples/diagrams/native-vega.vega.json"),
            ),
            (
                Format::VegaLite,
                include_str!("../../../../../docs/examples/diagrams/native-vega-lite.vl.json"),
            ),
        ] {
            let chart = Chart::parse(f, s).unwrap();
            let range = chart.rows[0].cells[chart.numeric[0]].1.clone();
            let edited = replace(s, range.clone(), "33.5");
            assert_eq!(replace(&edited, range.start..range.start + 4, &s[range]), s);
            assert!(!chart.props.is_empty());
            super::super::tests::render(f, &edited);
        }
    }
}
