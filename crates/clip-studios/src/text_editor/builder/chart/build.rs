use super::*;
use clip_ui::{icons::Icon, ui_ext::icon_button};
use egui::{CursorIcon, DragAndDrop};

struct Chip {
    layer: Arc<()>,
    index: usize,
}

struct Slot<'a> {
    key: &'a str,
    label: &'a str,
}

impl Chart {
    pub(in crate::text_editor::builder) fn drop_zones(
        &self,
        ui: &Ui,
        r: Rect,
        s: &str,
        p: &AppPalette,
        at: &Cursor,
    ) -> Option<String> {
        if at.page != Page::Build || r.width() < 125. || r.height() < 140. {
            return None;
        }
        let sheet = Sheet::new(&self.root, self.lite, self.layers.get(at.layer)?);
        let chip = sheet.dragging(ui)?;
        let field = sheet.layer.fields.get(chip)?;
        let colors = WorkbenchColors::from_palette(p);
        let bounds = r.shrink(8.);
        let left = bounds.left() + (bounds.width() * 0.26).clamp(56., 104.);
        let bottom = bounds.bottom() - (bounds.height() * 0.22).clamp(44., 88.);
        let corner = pos2(left, bottom);
        let zones = [
            (
                "x",
                "X axis",
                Rect::from_min_max(pos2(bounds.left(), bottom + 2.), bounds.right_bottom()),
            ),
            (
                "y",
                "Y axis",
                Rect::from_min_max(bounds.left_top(), corner - vec2(2., 2.)),
            ),
            (
                sheet.ink(),
                "Color",
                Rect::from_min_max(
                    pos2(left + 2., bounds.top()),
                    pos2(bounds.right(), bottom - 2.),
                ),
            ),
        ];
        let paint = ui.painter_at(r);
        let released = ui.input(clip_ui::ui_ext::primary_release);
        for (key, name, rect) in zones {
            let okay = sheet.can_assign(key) && sheet.compatible(key, field);
            let hot =
                released.map_or_else(|| ui.rect_contains_pointer(rect), |pt| rect.contains(pt));
            paint_zone(&paint, rect, &colors, hot, okay, name, &field.name);
            if hot && released.is_some() {
                DragAndDrop::clear_payload(ui.ctx());
                return sheet.assign(s, key, chip);
            }
        }
        None
    }
}

fn paint_zone(
    paint: &egui::Painter,
    rect: Rect,
    colors: &WorkbenchColors,
    hot: bool,
    okay: bool,
    name: &str,
    field: &str,
) {
    let (bg, ink) = if hot && okay {
        (colors.raised, colors.accent)
    } else {
        (colors.recessed, colors.text_primary)
    };
    let border = if okay { colors.accent } else { colors.border };
    let label = if okay { name } else { "Locked" };
    paint.rect(
        rect,
        6.,
        bg.gamma_multiply(if hot { 0.90 } else { 0.73 }),
        Stroke::new(if hot { 2.5 } else { 1. }, border),
        StrokeKind::Inside,
    );
    paint.text(
        rect.center() - vec2(0., 8.),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(14.),
        ink,
    );
    if okay {
        let limit = (rect.width() / 9.) as usize;
        paint.text(
            rect.center() + vec2(0., 10.),
            Align2::CENTER_CENTER,
            short(field, limit),
            FontId::monospace(12.),
            ink,
        );
    }
}
impl Sheet<'_> {
    fn dragging(&self, ui: &Ui) -> Option<usize> {
        let payload = DragAndDrop::payload::<Chip>(ui.ctx())?;
        Arc::ptr_eq(&self.layer.tag, &payload.layer).then_some(payload.index)
    }

    pub(super) fn ink(&self) -> &'static str {
        if self.lite {
            "color"
        } else if matches!(self.mark(), "line" | "rule") {
            "stroke"
        } else {
            "fill"
        }
    }

    fn channels(&self) -> Vec<Slot<'static>> {
        let mut slots = vec![("x", "X axis"), ("y", "Y axis")];
        for (key, label) in [("x2", "X end"), ("y2", "Y end")] {
            if self
                .binding(key)
                .is_some_and(|ch| ch.text("field").is_some())
            {
                slots.push((key, label));
            }
        }
        if self.mark() == "text" {
            slots.push(("text", "Label"));
        }
        if self.lite {
            slots.push(("color", "Color"));
            if let Some(key) = self.offset() {
                slots.push((key, "Group"));
            }
            if matches!(self.mark(), "circle" | "point" | "square" | "tick" | "line")
                || self.binding("size").is_some()
            {
                slots.push(("size", "Size"));
            }
            if self.mark() == "point" || self.binding("shape").is_some() {
                slots.push(("shape", "Shape"));
            }
            if matches!(self.mark(), "line" | "area") || self.binding("detail").is_some() {
                slots.push(("detail", "Detail"));
            }
            slots.extend([("opacity", "Opacity"), ("tooltip", "Tooltip")]);
        } else {
            if !matches!(self.mark(), "line" | "rule") {
                slots.push(("fill", "Fill"));
            }
            slots.push(("stroke", "Stroke"));
            if self.mark() == "symbol" || self.own("size").is_some() {
                slots.push(("size", "Size"));
            }
            slots.push(("opacity", "Opacity"));
        }
        slots
            .into_iter()
            .map(|(key, label)| Slot { key, label })
            .collect()
    }

    fn offset(&self) -> Option<&'static str> {
        if self.binding("yOffset").is_some() {
            return Some("yOffset");
        }
        if self.binding("xOffset").is_some() {
            return Some("xOffset");
        }
        if !matches!(self.mark(), "bar" | "rect" | "tick") {
            return None;
        }
        Some(
            if self.binding("x").and_then(|n| n.text("type")) == Some("quantitative") {
                "yOffset"
            } else {
                "xOffset"
            },
        )
    }

    pub(super) fn build(
        &self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        tools: &mut Tools,
    ) -> Option<String> {
        let colors = WorkbenchColors::from_palette(p);
        let mut edit = self.marks(ui, s, &colors);
        ui.add_space(6.);
        ui.horizontal_wrapped(|ui| {
            ui.strong("Fields");
            ui.small("Drag to a channel or onto the preview");
        });
        self.palette(ui, s, &mut tools.field);
        ui.add_space(5.);
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.strong("Channels");
            if self.can_transpose()
                && ui
                    .add(
                        ButtonRole::Secondary
                            .button_with_icon(Some(Icon::Swap), "Swap axes", p)
                            .compact(),
                    )
                    .clicked()
            {
                edit = self.transpose(s);
            }
            if let Some(i) = tools.field {
                ui.small(format!(
                    "Assign {} with a click",
                    short(&self.layer.fields[i].name, 20)
                ));
            }
        });
        if ui.available_width() >= 506. {
            ui.horizontal(|ui| {
                let mut column = |label: &str, width: f32| {
                    ui.add_sized(
                        [width, 18.],
                        egui::Label::new(egui::RichText::new(label).small())
                            .halign(egui::Align::Min),
                    );
                };
                column("Channel", 61.);
                column("Field", 150.);
                if self.lite {
                    column("Type", 116.);
                    column("Summary", 86.);
                } else {
                    column("Scale", 100.);
                }
            });
        }
        for slot in self.channels() {
            ui.push_id(slot.key, |ui| {
                ui.horizontal_wrapped(|ui| {
                    if let Some(change) = self.channel(ui, s, p, tools, &slot, &colors) {
                        edit = Some(change);
                    }
                });
            });
        }
        edit
    }

    fn channel(
        &self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        tools: &mut Tools,
        slot: &Slot<'_>,
        colors: &WorkbenchColors,
    ) -> Option<String> {
        let mut edit = None;
        let width = ui.available_width();
        ui.add_sized(
            [61., 30.],
            egui::Label::new(slot.label).halign(egui::Align::Min),
        )
        .on_hover_text(slot.key);
        let active = self.dragging(ui).or(tools.field);
        if let Some(field) = self.target(ui, slot, active, colors) {
            edit = self.assign(s, slot.key, field);
            tools.field = None;
        }
        if let Some(channel) = self.binding(slot.key) {
            if self.lite
                && self.can_assign(slot.key)
                && channel.text("field").is_some()
                && !matches!(slot.key, "x2" | "y2")
            {
                if width < 506. {
                    ui.end_row();
                    ui.add_space((width - 280.).clamp(0., 61. + ui.spacing().item_spacing.x));
                }
                edit = self.properties(ui, s, slot.key, channel).or(edit);
            } else if let Some(scale) = channel.text("scale") {
                ui.small(short(scale, 20));
            }
            let detach = if self.own(slot.key).is_none() {
                ui.small("Inherited");
                false
            } else if self.lite && self.can_assign(slot.key) {
                ui.add(icon_button(Icon::Close, 14., colors.raised, None, p).compact())
                    .on_hover_text(format!("Remove this layer’s {} encoding", slot.label))
                    .clicked()
            } else if let Some(value) = self.fixed_style(slot.key) {
                ui.add(ButtonRole::Secondary.button("Fixed", p).compact())
                    .on_hover_text(format!(
                        "Detach this field and set {} to {value}. Adjust it in Style.",
                        slot.label
                    ))
                    .clicked()
            } else {
                false
            };
            if detach {
                edit = self.clear(s, slot.key);
            }
        }
        edit
    }

    fn palette(&self, ui: &mut Ui, s: &str, selected: &mut Option<usize>) {
        if self.layer.fields.is_empty() {
            ui.small(if self.layer.linked {
                "This layer has no declared fields. Edit its field bindings in Source."
            } else {
                "Fields need inline records. Check Data for supported columns."
            });
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for (index, f) in self.layer.fields.iter().enumerate() {
                let kind = match f.kind {
                    Kind::Number => "#",
                    Kind::Computed => "fx",
                    Kind::Bool => "T/F",
                    Kind::Text => "Aa",
                    Kind::Temporal => "Date",
                    Kind::Ordinal => "1…",
                };
                let label = format!("{kind}   {}", short(&f.name, 17));
                let active = *selected == Some(index);
                let r = ui.add(
                    egui::Button::new(label)
                        .selected(active)
                        .sense(Sense::click_and_drag())
                        .min_size(vec2(0., 30.)),
                );
                r.dnd_set_drag_payload(Chip {
                    layer: self.layer.tag.clone(),
                    index,
                });
                if r.on_hover_cursor(CursorIcon::Grab)
                    .on_hover_ui(|ui| {
                        ui.strong(short(&f.name, 56));
                        let examples = self
                            .rows()
                            .iter()
                            .take(3)
                            .filter_map(|r| r.get(&f.name))
                            .map(|v| short(v.string().unwrap_or_else(|| v.raw(s)), 24))
                            .collect::<Vec<_>>();
                        if f.kind == Kind::Computed {
                            ui.label("Calculated by the chart");
                        } else if self.layer.linked {
                            ui.label("Declared in the chart. Linked rows are read-only.");
                        } else {
                            ui.label(examples.join("   ·   "));
                        }
                        ui.small("Drag or click to assign");
                    })
                    .clicked()
                {
                    *selected = (!active).then_some(index);
                }
            }
        });
    }

    fn target(
        &self,
        ui: &mut Ui,
        slot: &Slot<'_>,
        active: Option<usize>,
        colors: &WorkbenchColors,
    ) -> Option<usize> {
        let key = slot.key;
        let channel = self.binding(key);
        let name = channel
            .and_then(|n| n.text("field").or_else(|| n.text("value")))
            .unwrap_or(if channel.is_some() {
                "Custom"
            } else {
                "+  Add field"
            });
        let allowed = self.can_assign(key);
        if !allowed {
            ui.add_enabled(
                false,
                egui::Button::new(short(name, 18)).min_size(vec2(150., 28.)),
            )
            .on_disabled_hover_text("Edit this expression or conditional mapping in Source");
            return None;
        }
        if let Some(i) = active {
            let valid = self.compatible(key, &self.layer.fields[i]);
            let ink = if valid { colors.accent } else { colors.border };
            let r = ui.add_enabled(
                valid,
                egui::Button::new(short(name, 16))
                    .stroke(Stroke::new(1., ink))
                    .min_size(vec2(150., 28.)),
            );
            if r.dnd_hover_payload::<Chip>().is_some() && valid {
                ui.painter()
                    .rect_stroke(r.rect, 5., Stroke::new(2.5, ink), StrokeKind::Inside);
            }
            let clicked = r.clicked() || r.dnd_release_payload::<Chip>().is_some();
            r.on_disabled_hover_text("This field is incompatible with the channel or scale");
            return (clicked && valid).then_some(i);
        }
        let mut chosen = None;
        egui::ComboBox::from_id_salt("channel")
            .selected_text(short(name, 16))
            .width(150.)
            .show_ui(ui, |ui| {
                for (i, f) in self.layer.fields.iter().enumerate() {
                    ui.add_enabled_ui(self.compatible(key, f), |ui| {
                        if ui
                            .selectable_label(name == f.name, short(&f.name, 30))
                            .clicked()
                        {
                            chosen = Some(i);
                        }
                    });
                }
                if self.layer.fields.is_empty() {
                    ui.label("No fields");
                }
            });
        chosen
    }

    fn properties(&self, ui: &mut Ui, s: &str, key: &str, channel: &Node) -> Option<String> {
        let inferred = if matches!(key, "xOffset" | "yOffset") {
            "nominal"
        } else {
            "auto"
        };
        let kind = channel.text("type").unwrap_or(inferred);
        let mut edit = None;
        if let Some(next) = select(
            ui,
            "type",
            kind,
            &["nominal", "quantitative", "ordinal", "temporal"],
        ) {
            edit = self.property(s, key, "type", Some(quote(&next)));
        }
        if channel
            .get("aggregate")
            .is_none_or(|n| n.string().is_some())
            && !matches!(key, "xOffset" | "yOffset" | "shape" | "detail")
        {
            let stats = if kind == "quantitative" {
                &[
                    "Raw", "mean", "sum", "min", "max", "median", "count", "distinct",
                ][..]
            } else {
                &["Raw", "count", "distinct"][..]
            };
            if let Some(next) = select(
                ui,
                "stat",
                channel.text("aggregate").unwrap_or("Raw"),
                stats,
            ) {
                edit = self.property(s, key, "aggregate", (next != "Raw").then(|| quote(&next)));
            }
        }
        edit
    }
}
