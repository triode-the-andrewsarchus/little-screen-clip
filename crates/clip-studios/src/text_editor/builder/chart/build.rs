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
        for (key, name, rect) in zones {
            let okay = sheet.can_assign(key) && sheet.compatible(key, field);
            let hot = ui.rect_contains_pointer(rect);
            paint_zone(&paint, rect, &colors, hot, okay, name, &field.name);
            if hot && ui.input(|i| i.pointer.any_released()) {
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

    fn ink(&self) -> &'static str {
        if self.lite {
            "color"
        } else if matches!(self.mark(), "line" | "rule") {
            "stroke"
        } else {
            "fill"
        }
    }

    fn channels(&self) -> Vec<Slot<'static>> {
        let mut slots = vec![
            Slot {
                key: "x",
                label: "X axis",
            },
            Slot {
                key: "y",
                label: "Y axis",
            },
        ];
        if self.lite {
            slots.push(Slot {
                key: "color",
                label: "Color",
            });
            let horizontal = self.binding("yOffset").is_some()
                || self.binding("xOffset").is_none()
                    && self.binding("x").and_then(|n| n.text("type")) == Some("quantitative");
            let offset = if horizontal { "yOffset" } else { "xOffset" };
            slots.push(Slot {
                key: offset,
                label: "Group",
            });
            if matches!(self.mark(), "circle" | "point" | "square" | "tick" | "line")
                || self.binding("size").is_some()
            {
                slots.push(Slot {
                    key: "size",
                    label: "Size",
                });
            }
            if self.mark() == "point" || self.binding("shape").is_some() {
                slots.push(Slot {
                    key: "shape",
                    label: "Shape",
                });
            }
            slots.push(Slot {
                key: "opacity",
                label: "Opacity",
            });
            slots.push(Slot {
                key: "tooltip",
                label: "Tooltip",
            });
        } else {
            for (key, label) in [("fill", "Fill"), ("stroke", "Stroke"), ("size", "Size")] {
                if key != "size" || self.mark() == "symbol" || self.binding(key).is_some() {
                    slots.push(Slot { key, label });
                }
            }
        }
        slots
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
        self.palette(ui, &mut tools.field);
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
            if self.lite && channel.text("field").is_some() {
                edit = self.properties(ui, s, slot.key, channel).or(edit);
            } else if let Some(scale) = channel.text("scale") {
                ui.small(format!("Scale · {}", short(scale, 20)));
            }
            if self.own(slot.key).is_none() {
                ui.small("Inherited");
            } else if self.lite
                && self.can_assign(slot.key)
                && ui
                    .add(icon_button(Icon::Close, 14., colors.raised, None, p).compact())
                    .on_hover_text(format!("Remove this layer’s {} encoding", slot.label))
                    .clicked()
            {
                edit = self.clear(s, slot.key);
            }
        }
        edit
    }

    fn palette(&self, ui: &mut Ui, selected: &mut Option<usize>) {
        if self.layer.fields.is_empty() {
            ui.small("Fields need inline records. Check Data for supported columns.");
            return;
        }
        ui.horizontal_wrapped(|ui| {
            for (index, f) in self.layer.fields.iter().enumerate() {
                let kind = match f.kind {
                    Kind::Number => "#",
                    Kind::Computed => "fx",
                    Kind::Bool => "T/F",
                    Kind::Text => "Aa",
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
                    .on_hover_text(format!("{} · Drag or click to assign", f.name))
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
            r.on_disabled_hover_text("Choose a numeric field here");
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
            && !matches!(key, "xOffset" | "yOffset" | "shape")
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
