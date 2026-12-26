//! A reorderable Pikchr shape strip. Arrows and authored spacing stay in place.
use super::*;
use regex::Regex;
const KINDS: [&str; 5] = ["box", "circle", "ellipse", "oval", "diamond"];
pub(super) struct Pipeline {
    shapes: Vec<Range<usize>>,
    selected: Option<usize>,
    name: String,
    kind: &'static str,
}
impl Pipeline {
    pub fn parse(s: &str) -> Result<Self, String> {
        let shape = Regex::new(r#"^\s*(box|circle|ellipse|oval|diamond)\s+"([^"]*)"\s*$"#).unwrap();
        let mut shapes = vec![];
        let mut offset = 0;
        for statement in s.split_inclusive([';', '\n']) {
            let body = statement.trim_end_matches([';', '\n']);
            let item = body.trim();
            if shape.is_match(item) {
                let at = offset + body.len() - body.trim_start().len();
                shapes.push(at..at + item.len());
            } else if !item.is_empty()
                && !matches!(item, "arrow" | "line" | "right" | "down" | "left" | "up")
            {
                return Err("The strip works with simple sequences of shapes and arrows.".into());
            }
            offset += statement.len();
        }
        Ok(Self {
            shapes,
            selected: None,
            name: String::new(),
            kind: "box",
        })
    }
    pub fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette) -> Option<String> {
        let mut edit = None;
        ui.small("Select a step to change its shape, edit its label or move it.");
        ui.horizontal_wrapped(|ui| {
            for (i, range) in self.shapes.iter().enumerate() {
                let (shape, name) = s[range.clone()].split_once('"').unwrap();
                if i > 0 {
                    ui.label("→");
                }
                if ui
                    .selectable_label(self.selected == Some(i), name.trim_end_matches('"'))
                    .clicked()
                {
                    self.selected = Some(i);
                    self.name = name.trim_end_matches('"').into();
                    self.kind = *KINDS.iter().find(|k| **k == shape.trim()).unwrap();
                }
            }
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            for k in KINDS {
                ui.selectable_value(&mut self.kind, k, k);
            }
        });
        ui.horizontal_wrapped(|ui| {
            field(ui, &mut self.name, "Step label", 142.);
            let body = format!("{} \"{}\"", self.kind, self.name);
            if let Some(i) = self.selected {
                if action(ui, p, "Apply", plain(&self.name)) {
                    edit = Some(replace(s, self.shapes[i].clone(), &body));
                }
                if action(ui, p, "Earlier", i > 0) {
                    edit = Some(swap(
                        s,
                        [self.shapes[i - 1].clone(), self.shapes[i].clone()],
                    ));
                }
                if action(ui, p, "Later", i + 1 < self.shapes.len()) {
                    edit = Some(swap(
                        s,
                        [self.shapes[i].clone(), self.shapes[i + 1].clone()],
                    ));
                }
            }
            if action(ui, p, "Append", plain(&self.name)) {
                let link = if self.shapes.is_empty() {
                    ""
                } else {
                    "arrow; "
                };
                edit = Some(insert(s, s.len(), &format!("{link}{body}")));
            }
        });
        edit
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reorder_without_changing_arrows() {
        let s = include_str!("../../../../../docs/examples/diagrams/pipeline.pikchr");
        let pipe = Pipeline::parse(s).unwrap();
        let next = swap(s, [pipe.shapes[0].clone(), pipe.shapes[1].clone()]);
        assert_eq!(
            {
                let p = Pipeline::parse(&next).unwrap();
                swap(&next, [p.shapes[0].clone(), p.shapes[1].clone()])
            },
            s
        );
        for kind in KINDS {
            super::super::tests::render(Format::Pikchr, &format!("{next}\narrow; {kind} \"Test\""));
        }
    }
}
