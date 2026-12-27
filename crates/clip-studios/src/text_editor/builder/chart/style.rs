use super::*;
use clip_ui::ui_ext::swatches;

const PAINTS: &[&str] = &[
    "#295f98", "#158672", "#da9b42", "#c94651", "#7956aa", "#087fa4", "#404659", "#b2f2bb",
    "#d0ebff", "#ffffff",
];

impl Sheet<'_> {
    pub(super) fn style(
        &self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        tools: &mut Tools,
    ) -> Option<String> {
        let mut edit = None;
        ui.strong("Chart");
        let title = self.root.get("title");
        let text = title.and_then(|n| n.get("text")).or(title);
        if text.is_none_or(|n| n.string().is_some()) {
            let current = text.and_then(Node::string).unwrap_or_default();
            let value = tools.title.get_or_insert_with(|| current.to_owned());
            ui.horizontal_wrapped(|ui| {
                ui.label("Title");
                field(ui, value, "Chart title", 245.);
                if action(ui, p, "Apply", value != current) {
                    let patch = if let Some(node) = text {
                        Some(node.patch(quote(value)))
                    } else {
                        self.root.set(s, "title", quote(value))
                    };
                    edit = patch.map(|e| patches(s, vec![e]));
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            let mut changes = Vec::new();
            for (i, key) in ["width", "height"].into_iter().enumerate() {
                let Some(n) = self.root.get(key).and_then(Node::number) else {
                    continue;
                };
                let v = tools.dimensions[i].get_or_insert(n);
                ui.label(key);
                ui.add(
                    egui::DragValue::new(v)
                        .range(32.0..=4096.)
                        .suffix(" px")
                        .speed(2.),
                );
                if *v != n
                    && let Some(patch) = self.root.set(s, key, v.round().to_string())
                {
                    changes.push(patch);
                }
            }
            if !changes.is_empty() && action(ui, p, "Resize", true) {
                edit = Some(patches(s, changes));
            }
        });
        ui.add_space(6.);
        ui.separator();
        ui.strong("Layer paint");
        if self.lite {
            edit = self.lite_colors(ui, s).or(edit);
        } else {
            edit = self.vega_colors(ui, s).or(edit);
        }
        ui.add_space(6.);
        ui.separator();
        if self.lite {
            ui.strong("Axes");
            for (i, axis) in ["x", "y"].into_iter().enumerate() {
                if let Some(n) = self.binding(axis).filter(|n| n.object()) {
                    let change = ui
                        .push_id(axis, |ui| {
                            self.axis(ui, s, p, (axis, n), &mut tools.axis_title[i])
                        })
                        .inner;
                    edit = change.or(edit);
                }
            }
        } else {
            edit = self.domains(ui, s).or(edit);
        }
        edit
    }

    fn axis(
        &self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        (key, ch): (&str, &Node),
        draft: &mut Option<String>,
    ) -> Option<String> {
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong(if key == "x" { "X" } else { "Y" });
            if ch.get("title").is_none_or(|n| n.string().is_some()) {
                let current = ch.text("title").unwrap_or_default();
                let value = draft.get_or_insert_with(|| current.to_owned());
                field(ui, value, ch.text("field").unwrap_or("Axis title"), 160.);
                if action(ui, p, "Apply", value != current) {
                    edit = self.property(s, key, "title", Some(quote(value)));
                }
            }
            if ch.get("sort").is_none_or(|n| n.string().is_some()) {
                ui.label("Sort");
                if let Some(next) = select(
                    ui,
                    "order",
                    ch.text("sort").unwrap_or("Auto"),
                    &["Auto", "ascending", "descending"],
                ) {
                    edit = self.property(s, key, "sort", (next != "Auto").then(|| quote(&next)));
                }
            }
            if ch.get("axis").is_none_or(|ax| ax.raw(s) == "null") {
                let mut visible = ch.get("axis").is_none();
                if ui.checkbox(&mut visible, "Show axis").changed() {
                    edit = self.property(s, key, "axis", (!visible).then(|| "null".into()));
                }
            }
        });
        edit
    }

    fn lite_colors(&self, ui: &mut Ui, s: &str) -> Option<String> {
        if let Some(color) = self.binding("color") {
            return self.mapped_color(ui, s, color);
        }
        let mark = self.view.get("mark")?;
        let key = if mark.get("fill").is_some() {
            "fill"
        } else {
            "color"
        };
        let paint = swatches(ui, mark.text(key).unwrap_or_default(), PAINTS)?;
        let patch = if let Some(kind) = mark.string() {
            mark.patch(serde_json::json!({"type":kind,"color":paint}).to_string())
        } else {
            mark.set(s, key, quote(&paint))?
        };
        Some(patches(s, vec![patch]))
    }

    fn mapped_color(&self, ui: &mut Ui, s: &str, color: &Node) -> Option<String> {
        if let Some(scale) = color.get("scale")
            && !scale.elements("range").is_empty()
            && self.own("color").is_some()
        {
            return palette_stops(ui, s, scale);
        }
        if let Some(current) = color.text("value") {
            return self.property(
                s,
                "color",
                "value",
                Some(quote(&swatches(ui, current, PAINTS)?)),
            );
        }
        if color.text("field").is_some()
            && color
                .get("scale")
                .is_none_or(|n| n.object() && n.get("range").is_none())
        {
            let scale = color.get("scale");
            let current = scale.and_then(|n| n.text("scheme")).unwrap_or("Auto");
            let schemes = [
                "category10",
                "tableau10",
                "set2",
                "dark2",
                "viridis",
                "blues",
                "greens",
                "redblue",
            ];
            let scheme = select(ui, "scheme", current, &schemes)?;
            let raw = match scale {
                None => serde_json::json!({"scheme":scheme}).to_string(),
                Some(node) => node.changed(s, vec![node.set(s, "scheme", quote(&scheme))?]),
            };
            return self.property(s, "color", "scale", Some(raw));
        }
        ui.small("Color uses a custom mapping. Edit it in Source.");
        None
    }

    fn vega_colors(&self, ui: &mut Ui, s: &str) -> Option<String> {
        let mut edit = None;
        for key in ["fill", "stroke"] {
            let Some(phase) = self.phase(key) else {
                continue;
            };
            ui.horizontal_wrapped(|ui| {
                ui.label(key);
                let ch = phase.get(key);
                if ch.is_some_and(|n| n.text("value").is_none()) {
                    ui.small("Mapped or computed paint");
                    return;
                }
                let current = ch.and_then(|n| n.text("value")).unwrap_or_default();
                if let Some(color) = swatches(ui, current, PAINTS) {
                    let patch = match ch {
                        Some(node) => node.set(s, "value", quote(&color)),
                        None => phase.set(s, key, serde_json::json!({"value":color}).to_string()),
                    };
                    edit = patch.map(|e| patches(s, vec![e]));
                }
            });
        }
        edit
    }

    fn domains(&self, ui: &mut Ui, s: &str) -> Option<String> {
        ui.strong("Scale domains");
        ui.small("A domain applies to every mark using that scale.");
        let mut edit = None;
        let mut fields = vec![];
        for f in &self.layer.fields {
            fields.push(f.name.as_str());
        }
        let data = self.view.get("from").and_then(|n| n.text("data"));
        for (i, scale) in self.root.elements("scales").iter().take(32).enumerate() {
            let Some(domain) = scale.get("domain").filter(|n| n.text("data") == data) else {
                continue;
            };
            if let Some(current) = domain.text("field") {
                ui.push_id(i, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(short(scale.text("name").unwrap_or("Scale"), 20));
                        if let Some(next) = select(ui, "field", current, &fields) {
                            edit = domain
                                .set(s, "field", quote(&next))
                                .map(|e| patches(s, vec![e]));
                        }
                        ui.small(scale.text("type").unwrap_or("linear"));
                    })
                });
            }
        }
        edit
    }
}

fn palette_stops(ui: &mut Ui, s: &str, scale: &Node) -> Option<String> {
    let mut edit = None;
    for (i, stop) in scale.elements("range").iter().take(8).enumerate() {
        if let Some(current) = stop.string() {
            ui.horizontal_wrapped(|ui| {
                ui.label(format!("Color {}", i + 1));
                if let Some(next) = swatches(ui, current, PAINTS) {
                    edit = Some(replace(s, stop.span.clone(), &quote(&next)));
                }
            });
        }
    }
    edit
}
