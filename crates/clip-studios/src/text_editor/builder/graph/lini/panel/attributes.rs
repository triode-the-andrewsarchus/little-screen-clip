use super::*;
use crate::text_editor::{FILLS, PAINTS};
use clip_diagrams::diagram::lini::Endpoint;

impl Props<'_> {
    fn chips(&self, ui: &mut Ui, key: &str, label: &str, values: &[&str]) -> Option<String> {
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.label(label);
            for &v in values {
                if ui.selectable_label(self.get(key) == Some(v), v).clicked() {
                    edit = self.set(&[(key, v)]);
                }
            }
            if let Some(current) = self.get(key).filter(|v| !values.contains(v)) {
                ui.weak(short(current, 14));
            }
        });
        edit
    }

    pub(super) fn layout(&self, ui: &mut Ui) -> Option<String> {
        let layout = self.get("layout").unwrap_or("flow");
        if !matches!(layout, "flow" | "grid") {
            ui.weak(format!("Edit the {layout} layout in Source."));
            return None;
        }
        let mut next = None;
        ui.horizontal_wrapped(|ui| {
            let grid = layout == "grid";
            let direction = self.get("direction").unwrap_or("row");
            for (name, key) in [("→ Row", "row"), ("↓ Column", "column")] {
                if ui
                    .selectable_label(!grid && direction == key, name)
                    .clicked()
                {
                    next = if grid {
                        self.set(&[("layout", "flow"), ("direction", key)])
                    } else {
                        self.set(&[("direction", key)])
                    };
                }
            }
            if ui.selectable_label(grid, "Grid").clicked() && !grid {
                next = if self.get("columns").is_some() {
                    self.set(&[("layout", "grid")])
                } else {
                    self.set(&[("layout", "grid"), ("columns", "repeat(2)")])
                };
            }
        });
        if layout == "grid" {
            ui.horizontal_wrapped(|ui| {
                ui.label("Columns");
                for count in ["2", "3", "4", "5"] {
                    let value = format!("repeat({count})");
                    if ui
                        .selectable_label(self.get("columns") == Some(&value), count)
                        .clicked()
                    {
                        next = self.set(&[("columns", &value)]);
                    }
                }
            });
        }
        next = self
            .chips(ui, "gap", "Gap", &["12", "24", "40", "64", "96"])
            .or(next);
        ui.horizontal_wrapped(|ui| {
            ui.label("Routing");
            let routes = &[
                ("Orthogonal", "orthogonal"),
                ("Natural", "natural"),
                ("Straight", "straight"),
            ];
            if let Some(i) = choices(
                ui,
                "routing",
                routes,
                self.get("routing").unwrap_or("orthogonal"),
            ) {
                next = self.set(&[("routing", routes[i].1)]);
            }
        });
        next
    }
    fn styles(&self, ui: &mut Ui, link: bool) -> Option<String> {
        let mut edit = None;
        let mut colors = |label, key, values: &[&str]| {
            if let Some(value) =
                drawing::paint_picker(ui, label, self.get(key).unwrap_or(""), values)
            {
                edit = self.set(&[(key, &value)]);
            }
        };
        if !link {
            colors("Fill", "fill", FILLS);
        }
        colors("Stroke", "stroke", &PAINTS[..7]);
        colors("Text", "color", &PAINTS[..7]);
        self.chips(
            ui,
            "stroke-width",
            "Weight",
            &["1", "1.5", "2", "3", "4", "6"],
        )
        .or(edit)
    }
    fn offset_control(&self, ui: &mut Ui) -> Option<String> {
        let Some(v) = self.offset() else {
            ui.weak("Edit the calculated offset in Source.");
            return None;
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(format!("Offset   {} , {} px", v.x, v.y));
            if v != Vec2::ZERO && ui.selectable_label(false, "Reset").clicked() {
                return self.translate(Vec2::ZERO);
            }
            None
        })
        .inner
    }
}

fn title(ui: &mut Ui, s: &str, item: &Item, field: &mut String, p: &AppPalette) -> Option<String> {
    ui.horizontal_wrapped(|ui| {
        let response = ui.add(
            egui::TextEdit::singleline(field)
                .hint_text("Label")
                .desired_width(174.)
                .char_limit(120),
        );
        let changed =
            item.label_text(s) != field.trim() && !field.trim().chars().any(char::is_control);
        let apply = action(ui, p, "Apply", changed)
            || changed && response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        apply.then(|| edit::rename(s, item, field))
    })
    .inner
}

impl Editor {
    pub(super) fn details(
        &mut self,
        ui: &mut Ui,
        panel: &drawing::Inspector<'_>,
        i: usize,
    ) -> Option<String> {
        let s = panel.source;
        let item = &self.scene.items[i];
        let props = Props::item(s, item);
        let mut next = None;
        match &item.kind {
            Kind::Node { shape, .. } => {
                ui.horizontal_wrapped(|ui| {
                    ui.strong(short(item.address().unwrap_or("Unnamed"), 26));
                    if !s[item.mark.clone()].contains('#')
                        && action(ui, panel.palette, "Assign ID", true)
                    {
                        let at = item.mark.end - 1;
                        next = Some(replace(s, at..at, &format!("#{}", self.next_id)));
                    }
                    let current = &s[shape.clone()];
                    let current = if current.is_empty() { "box" } else { current };
                    if item.body.is_none() && SHAPES.iter().any(|(_, v)| *v == current) {
                        let shape_options = &SHAPES[..SHAPES.len() - 1];
                        if let Some(i) = choices(ui, "shape", shape_options, current) {
                            next = Some(replace(s, shape.clone(), shape_options[i].1));
                        }
                    } else {
                        ui.weak(current);
                    }
                });
                next = title(ui, s, item, &mut self.label, panel.palette).or(next);
                if item.body.is_some() {
                    next = props.layout(ui).or(next);
                }
                next = props.offset_control(ui).or(next);
            }
            Kind::Link { pairs, shared } => {
                ui.horizontal_wrapped(|ui| {
                    ui.strong("Connection");
                    if let Some(i) = choices(ui, "arrow", ARROWS, &s[item.mark.clone()]) {
                        next = Some(replace(s, item.mark.clone(), ARROWS[i].1));
                    }
                });
                if *shared {
                    ui.weak("Label and paint are shared by this statement. Arrow changes apply to the selected operator.");
                } else {
                    next = self.ends(ui, s, item, &pairs[0]).or(next);
                }
                next = title(ui, s, item, &mut self.label, panel.palette).or(next);
            }
        }
        ui.separator();
        next = props.styles(ui, item.trace()).or(next);
        if !item.trace() {
            self.neighbors(ui, s, i);
        }
        next
    }

    fn ends(&self, ui: &mut Ui, s: &str, item: &Item, pair: &[Endpoint; 2]) -> Option<String> {
        let prefix = self
            .scope(item)
            .and_then(Item::address)
            .map(|p| format!("{p}."))
            .unwrap_or_default();
        let mut edit = None;
        for (k, end) in pair.iter().enumerate() {
            let text = &s[end.span.clone()];
            ui.horizontal_wrapped(|ui| {
                let key = if k == 0 { "From" } else { "To" };
                ui.label(key);
                if text.starts_with('|') || end.path.contains('@') {
                    ui.weak(text);
                    return;
                }
                egui::ComboBox::from_id_salt(key)
                    .width(165.)
                    .selected_text(short(text, 20))
                    .show_ui(ui, |ui| {
                        for name in self
                            .nodes
                            .iter()
                            .filter_map(|&i| self.scene.items[i].address())
                        {
                            if let Some(relative) = name.strip_prefix(&prefix)
                                && pair[1 - k].path != name
                                && ui.selectable_label(name == end.path, relative).clicked()
                                && name != end.path
                            {
                                edit = Some(replace(s, end.span.clone(), relative));
                            }
                        }
                    });
            });
        }
        edit
    }
    fn neighbors(&mut self, ui: &mut Ui, s: &str, i: usize) {
        let Some(path) = self.scene.items[i].address() else {
            return;
        };
        let mut pick = None;
        for &(k, j) in &self.links {
            let Kind::Link { pairs, .. } = &self.scene.items[k].kind else {
                continue;
            };
            let [a, b] = &pairs[j];
            if a.path == path || b.path == path {
                let text = self.link_title(s, &self.scene.items[k], &a.path, &b.path);
                if ui.selectable_label(false, short(&text, 38)).clicked() {
                    pick = Some(k);
                }
            }
        }
        if let Some(k) = pick {
            self.select(s, Some(k));
        }
    }
}
