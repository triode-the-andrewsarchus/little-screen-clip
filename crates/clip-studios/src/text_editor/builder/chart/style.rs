use super::tuning::Draft;
use super::*;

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
            ui.horizontal_wrapped(|ui| {
                ui.label("Title");
                if let Some(value) =
                    edited_title(ui, p, &mut tools.title, current, "Chart title", 245.)
                {
                    let patch = if let Some(node) = text {
                        Some(node.patch(value))
                    } else {
                        self.root.set(s, "title", value)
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
        edit = self.appearance(ui, s, &mut tools.tuning).or(edit);
        edit = if self.lite {
            self.lite_colors(ui, s, &mut tools.tuning)
        } else {
            self.vega_colors(ui, s, &mut tools.tuning)
        }
        .or(edit);
        ui.add_space(6.);
        ui.separator();
        ui.strong("Axes");
        for (i, axis) in ["x", "y"].into_iter().enumerate() {
            let change = ui
                .push_id(axis, |ui| {
                    self.axis(ui, s, p, axis, &mut tools.axis_title[i])
                })
                .inner;
            edit = change.or(edit);
        }
        if !self.lite {
            edit = self.domains(ui, s).or(edit);
        }
        edit
    }

    fn axis_node(&self, key: &str) -> Option<&Node> {
        let ch = self.binding(key).filter(|n| n.object())?;
        if self.lite {
            return Some(ch);
        }
        let scale = ch.text("scale")?;
        let mut matches = self
            .root
            .elements("axes")
            .iter()
            .filter(|ax| ax.text("scale") == Some(scale));
        let axis = matches.next()?;
        matches.next().is_none().then_some(axis)
    }

    fn axis_setting(
        &self,
        s: &str,
        key: &str,
        ch: &Node,
        name: &str,
        value: &str,
    ) -> Option<String> {
        if !self.lite {
            return Some(patches(s, vec![ch.set(s, name, value)?]));
        }
        let raw = if let Some(axis) = ch.get("axis") {
            axis.changed(s, vec![axis.set(s, name, value)?])
        } else {
            format!("{{{}: {value}}}", quote(name))
        };
        self.property(s, key, "axis", Some(raw))
    }

    fn axis_title(
        &self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        (key, ch): (&str, &Node),
        draft: &mut Option<String>,
    ) -> Option<String> {
        let node = ch
            .get("axis")
            .filter(|n| n.get("title").is_some())
            .unwrap_or(ch);
        if node.get("title").is_some_and(|n| n.string().is_none()) {
            return None;
        }
        let title = edited_title(
            ui,
            p,
            draft,
            node.text("title").unwrap_or_default(),
            ch.text("field").unwrap_or("Axis title"),
            134.,
        )?;
        if self.lite && std::ptr::eq(node, ch) {
            self.property(s, key, "title", Some(title))
        } else {
            self.axis_setting(s, key, ch, "title", &title)
        }
    }

    fn axis(
        &self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        key: &str,
        draft: &mut Option<String>,
    ) -> Option<String> {
        let ch = self.axis_node(key)?;
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong(if key == "x" { "X" } else { "Y" });
            edit = self.axis_title(ui, s, p, (key, ch), draft);
            if self.lite && ch.get("sort").is_none_or(|n| n.string().is_some()) {
                if ui.available_size_before_wrap().x < 130. {
                    ui.end_row();
                }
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
            let axis = if self.lite { ch.get("axis") } else { Some(ch) };
            if axis.is_none_or(Node::object)
                && let Some(v) = grid_choice(ui, s, axis.and_then(|ax| ax.get("grid")))
            {
                edit = self.axis_setting(s, key, ch, "grid", v);
            }
            if self.lite && ch.get("axis").is_none_or(|ax| ax.raw(s) == "null") {
                let mut visible = ch.get("axis").is_none();
                if ui.checkbox(&mut visible, "Show axis").changed() {
                    edit = self.property(s, key, "axis", (!visible).then(|| "null".into()));
                }
            }
        });
        edit
    }

    fn lite_colors(&self, ui: &mut Ui, s: &str, draft: &mut Draft) -> Option<String> {
        if let Some(color) = self.binding("color") {
            return self.mapped_color(ui, s, color, draft);
        }
        let mark = self.view.get("mark")?;
        let prop = if matches!(self.mark(), "line" | "rule") {
            "stroke"
        } else {
            "fill"
        };
        let key = if mark.get(prop).is_some() {
            prop
        } else {
            "color"
        };
        if mark.get(key).is_some_and(|n| n.string().is_none()) {
            ui.small("Custom paint in Source");
            return None;
        }
        let ink = ui
            .horizontal_wrapped(|ui| {
                ui.label("Paint");
                draft.color(ui, 0, mark.text(key).unwrap_or_default())
            })
            .inner?;
        self.set_appearance(s, key, quote(&ink))
    }

    fn mapped_color(
        &self,
        ui: &mut Ui,
        s: &str,
        color: &Node,
        draft: &mut Draft,
    ) -> Option<String> {
        if let Some(scale) = color.get("scale")
            && !scale.elements("range").is_empty()
        {
            let mut edit = None;
            for (i, stop) in scale.elements("range").iter().take(8).enumerate() {
                if let Some(current) = stop.string() {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(format!("Color {}", i + 1));
                        if let Some(next) = draft.color(ui, i, current) {
                            let updated = scale.changed(s, vec![stop.patch(quote(&next))]);
                            edit = self.property(s, "color", "scale", Some(updated));
                        }
                    });
                }
            }
            return edit;
        }
        if let Some(current) = color.text("value") {
            let ink = ui
                .horizontal_wrapped(|ui| draft.color(ui, 0, current))
                .inner?;
            return self.property(s, "color", "value", Some(quote(&ink)));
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
            let scheme = ui
                .horizontal(|ui| {
                    ui.label("Palette");
                    select(ui, "scheme", current, &schemes)
                })
                .inner?;
            let raw = match scale {
                None => serde_json::json!({"scheme":scheme}).to_string(),
                Some(node) => node.changed(s, vec![node.set(s, "scheme", quote(&scheme))?]),
            };
            return self.property(s, "color", "scale", Some(raw));
        }
        ui.small("Color uses a custom mapping. Edit it in Source.");
        None
    }

    fn vega_colors(&self, ui: &mut Ui, s: &str, draft: &mut Draft) -> Option<String> {
        let mut edit = None;
        for (i, key) in ["fill", "stroke"].into_iter().enumerate() {
            if key == "fill" && matches!(self.mark(), "line" | "rule") {
                continue;
            }
            ui.horizontal_wrapped(|ui| {
                ui.label(if key == "fill" { "Fill" } else { "Stroke" });
                let ch = self.own(key);
                if ch.is_some_and(|n| n.text("value").is_none()) {
                    ui.small("Mapped or computed paint");
                    return;
                }
                let current = ch.and_then(|n| n.text("value")).unwrap_or_default();
                if let Some(ink) = draft.color(ui, i, current) {
                    edit = self.set_appearance(s, key, quote(&ink));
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
            let columns = if let Some(node) = domain.get("field") {
                std::slice::from_ref(node)
            } else {
                domain.elements("fields")
            };
            if columns.is_empty() || columns.iter().any(|f| f.string().is_none()) {
                continue;
            }
            ui.push_id(i, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(short(scale.text("name").unwrap_or("Scale"), 20));
                    ui.small(scale.text("type").unwrap_or("linear"));
                    for (k, node) in columns.iter().take(16).enumerate() {
                        if let Some(next) = ui
                            .push_id(k, |ui| {
                                select(ui, "field", node.string().unwrap_or_default(), &fields)
                            })
                            .inner
                        {
                            edit = Some(patches(s, vec![node.patch(quote(&next))]));
                        }
                    }
                })
            });
        }
        edit
    }
}

fn grid_choice(ui: &mut Ui, s: &str, grid: Option<&Node>) -> Option<&'static str> {
    let current = match grid.map(|n| n.raw(s)) {
        None => "Auto",
        Some("true") => "On",
        Some("false") => "Off",
        _ => return None,
    };
    if ui.available_size_before_wrap().x < 130. {
        ui.end_row();
    }
    ui.label("Grid");
    select(ui, "grid", current, &["On", "Off"])
        .map(|next| if next == "On" { "true" } else { "false" })
}

fn edited_title(
    ui: &mut Ui,
    p: &AppPalette,
    draft: &mut Option<String>,
    current: &str,
    hint: &str,
    width: f32,
) -> Option<String> {
    let value = draft.get_or_insert_with(|| current.to_owned());
    let width = width.min((ui.available_size_before_wrap().x - 72.).max(88.));
    let enter = text_field(ui, value, hint, &mut false, width, 512);
    let changed = value != current;
    (action(ui, p, "Apply", changed) || enter && changed).then(|| quote(value))
}
