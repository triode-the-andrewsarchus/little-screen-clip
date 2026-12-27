use super::*;
use crate::text_editor::{FILLS, PAINTS};
use clip_ui::buttons::{choice, selection_button, toggle};
use drawing::paint_picker;

const SHAPES: [Class; 8] = [
    Class::Box,
    Class::Circle,
    Class::Diamond,
    Class::Cylinder,
    Class::Oval,
    Class::Ellipse,
    Class::File,
    Class::Text,
];

#[derive(Default)]
pub(super) struct Form {
    label: String,
    line: usize,
    pub focus: bool,
    size: Option<Vec2>,
}

impl Form {
    pub fn read(s: &str, item: &Item) -> Self {
        let mut form = Self::default();
        form.field(s, item, 0);
        form
    }
    fn field(&mut self, s: &str, item: &Item, i: usize) {
        self.line = i;
        self.label = item
            .labels()
            .nth(i)
            .map(|r| {
                s[r.start + 1..r.end - 1]
                    .replace(r#"\""#, "\"")
                    .replace(r"\\", r"\")
            })
            .unwrap_or_default();
    }

    fn caption(&mut self, ui: &mut Ui, p: &AppPalette, s: &str, item: &Item) -> Option<String> {
        let lines = item.labels().count();
        if lines > 1 {
            ui.horizontal_wrapped(|ui| {
                ui.small("Caption");
                for i in 0..lines {
                    if ui
                        .selectable_label(i == self.line, (i + 1).to_string())
                        .clicked()
                    {
                        self.field(s, item, i);
                    }
                }
            });
        }
        ui.horizontal_wrapped(|ui| {
            let mut edit = egui::TextEdit::singleline(&mut self.label)
                .desired_width(168.)
                .hint_text("Label")
                .char_limit(180)
                .show(ui);
            if std::mem::take(&mut self.focus) {
                clip_ui::ui_ext::focus_text(ui.ctx(), &mut edit, self.label.chars().count());
            }
            let old = item.labels().nth(self.line).map_or("", |r| &s[r]);
            let valid = !self.label.trim().is_empty() && edit::quoted(&self.label) != old;
            let enter = edit.response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            (action(ui, p, "Apply", valid) || (valid && enter))
                .then(|| item.rename(s, self.line, &self.label))
        })
        .inner
    }

    fn geometry(&mut self, ui: &mut Ui, p: &AppPalette, s: &str, item: &Item) -> Option<String> {
        let bounds = item.bounds?;
        let pos = bounds.center();
        ui.small(format!(
            "Center   {} , {}   in",
            decimal(pos.x),
            decimal(pos.y)
        ));
        if !item.resizable() {
            return None;
        }
        let size = self.size.get_or_insert(bounds.size());
        let mut change = None;
        ui.horizontal_wrapped(|ui| {
            let circle = item.class == Class::Circle;
            ui.add(
                egui::DragValue::new(&mut size.x)
                    .prefix(if circle { "Ø " } else { "W " })
                    .speed(0.01)
                    .range(0.05..=100.)
                    .max_decimals(3),
            );
            if circle {
                size.y = size.x;
            } else {
                ui.add(
                    egui::DragValue::new(&mut size.y)
                        .prefix("H ")
                        .speed(0.01)
                        .range(0.05..=100.)
                        .max_decimals(3),
                );
            }
            if action(ui, p, "Resize", *size != bounds.size()) {
                change = item.resized(s, *size);
            }
            if item.labels().next().is_some()
                && item.keyword(&[Kw::Fit]).is_none()
                && ui
                    .add(ButtonRole::Secondary.button("Fit label", p).compact())
                    .clicked()
            {
                change = Some(item.suffix(s, "fit"));
            }
        });
        change
    }
}

pub(super) struct Add {
    pub class: Class,
    pub label: String,
    pub arrow: bool,
    pub direct: bool,
    pub color: Option<String>,
}

impl Default for Add {
    fn default() -> Self {
        Self {
            class: Class::Box,
            label: String::new(),
            arrow: true,
            direct: false,
            color: None,
        }
    }
}

impl Add {
    pub fn body(&self) -> String {
        let label = self.label.trim();
        let caption = if label.is_empty() {
            if self.class == Class::Text {
                " \"Text\"".to_owned()
            } else {
                String::new()
            }
        } else {
            format!(" {}", edit::quoted(label))
        };
        let style = self
            .color
            .as_deref()
            .and_then(|s| s.strip_prefix('#'))
            .map(|hex| format!(" fill 0x{hex}"))
            .unwrap_or_default();
        let fit = if label.chars().count() > 7 && self.class != Class::Text {
            " fit"
        } else {
            ""
        };
        format!("{}{caption}{fit}{style}", self.class.name())
    }

    pub fn link(&self, a: &str, b: &str, way: &str, chop: &str) -> String {
        let class = if self.arrow { "arrow" } else { "line" };
        let caption = if self.label.trim().is_empty() {
            String::new()
        } else {
            format!(" {} above", edit::quoted(&self.label))
        };
        format!("{class} from {a}{way} to {b}{chop}{caption}")
    }
}

pub(super) fn symbol(
    painter: &egui::Painter,
    class: Class,
    r: Rect,
    fill: Color32,
    stroke: Stroke,
) {
    use canvas::Shape;
    let shape = match class {
        Class::Diamond => Shape::Diamond,
        Class::Ellipse | Class::Circle => Shape::Ellipse,
        Class::Oval => Shape::Round,
        Class::File => Shape::File,
        Class::Cylinder => Shape::Storage,
        Class::Text => {
            painter.text(
                r.center(),
                Align2::CENTER_CENTER,
                "T",
                FontId::proportional(18.),
                stroke.color,
            );
            return;
        }
        _ => Shape::Box,
    };
    shape.paint(painter, r, fill, stroke, 0.42)
}

fn shapes(ui: &mut Ui, p: &AppPalette, current: Class) -> Option<Class> {
    let mut next = None;
    let colors = clip_ui::ui_appearance::WorkbenchColors::from_palette(p);
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 4.;
        for shape in SHAPES {
            let button = selection_button(None, "", shape == current, p);
            let response = ui
                .add_sized(vec2(34., 32.), button)
                .on_hover_text(shape.name());
            response.widget_info(|| {
                egui::WidgetInfo::selected(
                    egui::Role::Button,
                    response.enabled(),
                    shape == current,
                    shape.name(),
                )
            });
            let size = match shape {
                Class::File => vec2(15., 20.),
                Class::Circle => Vec2::splat(17.),
                _ => vec2(22., 16.),
            };
            let ink = if shape == current {
                clip_ui::ui_ext::contrast_text_c32(colors.accent, None, p)
            } else {
                colors.text_primary
            };
            symbol(
                ui.painter(),
                shape,
                Rect::from_center_size(response.rect.center(), size),
                ink.gamma_multiply(0.13),
                Stroke::new(1.4, ink),
            );
            if response.clicked() && shape != current {
                next = Some(shape);
            }
        }
    });
    next
}

impl Figure {
    pub(super) fn toolbar(&mut self, ui: &mut Ui, p: &AppPalette, view: &mut View) {
        let last = self.input.tool;
        ui.add_space(4.);
        ui.horizontal_wrapped(|ui| {
            for (tool, title) in [
                (Tool::Select, "Select"),
                (Tool::Shape, "Shape"),
                (Tool::Connect, "Connect"),
                (Tool::Line, "Line"),
            ] {
                choice(ui, &mut self.input.tool, tool, title);
            }
            ui.separator();
            toggle(ui, &mut view.snap, "Snap")
                .on_hover_text("Round to ⅛ inch. Hold Shift to invert.");
            view.controls(ui, p);
        });
        ui.add_space(5.);
        if self.input.tool != last {
            self.select("", None);
            self.add.label.clear();
        }
    }

    pub fn properties(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let s = panel.source;
        let p = panel.palette;
        let Some(i) = self.selected else {
            return self.start_panel(ui, panel);
        };
        let item = &self.items[i];
        let mut change = None;
        ui.horizontal_wrapped(|ui| {
            ui.strong(item.name.as_deref().unwrap_or(item.class.name()));
            if item.name.is_some() {
                ui.weak(item.class.name());
            }
            panel.line(ui, item.statement.clone());
        });
        change = self.form.caption(ui, p, s, item).or(change);
        if item.line() {
            change = item.connection(ui, p, s).or(change);
        } else {
            if let Some(class) = shapes(ui, p, item.class) {
                change = Some(item.change_class(s, class));
            }
            change = self.form.geometry(ui, p, s, item).or(change);
        }
        ui.separator();
        change = item.style(ui, s).or(change);
        ui.separator();

        if self.flow && !item.line() {
            change = self.order_buttons(ui, panel, i).or(change);
        }
        if change.is_some() {
            panel.view.focus.get_or_insert_with(|| i.to_string());
        }
        let enabled = !item.protected && self.items.len() > 1 && !(item.line() && self.flow);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add(ButtonRole::Secondary.button("Done", p).compact())
                .clicked()
            {
                self.selected = None;
            }
            if ui
                .add_enabled(
                    enabled,
                    ButtonRole::Destructive.button("Remove", p).compact(),
                )
                .on_disabled_hover_text(
                    "Keep one object. Referenced shapes and implicit links must stay in place.",
                )
                .clicked()
            {
                change = self.delete(s, i);
            }
        });
        change
    }
    fn order_buttons(&self, ui: &mut Ui, panel: &mut Inspector<'_>, i: usize) -> Option<String> {
        let (s, p) = (panel.source, panel.palette);
        let mut change = None;
        ui.horizontal_wrapped(|ui| {
            for (title, other) in [
                ("Earlier", i.checked_sub(2)),
                ("Later", (i + 2 < self.items.len()).then_some(i + 2)),
            ] {
                if ui
                    .add_enabled(
                        other.is_some(),
                        ButtonRole::Secondary.button(title, p).compact(),
                    )
                    .clicked()
                    && let Some(j) = other
                {
                    change = Some(self.reorder(s, i, j));
                    panel.view.focus = Some(j.to_string());
                }
            }
        });
        change
    }

    fn start_panel(&mut self, ui: &mut Ui, panel: &mut Inspector<'_>) -> Option<String> {
        let (s, p) = (panel.source, panel.palette);
        if matches!(self.input.tool, Tool::Connect | Tool::Line) {
            ui.strong(if self.input.tool == Tool::Connect {
                "Link shapes"
            } else {
                "Draw a line"
            });
            ui.horizontal_wrapped(|ui| {
                choice(ui, &mut self.add.arrow, true, "Arrow");
                choice(ui, &mut self.add.arrow, false, "Line");
            });
            field(ui, &mut self.add.label, "Link label", 180.);
            if self.input.tool == Tool::Connect {
                ui.horizontal_wrapped(|ui| {
                    choice(ui, &mut self.add.direct, false, "Auto route");
                    choice(ui, &mut self.add.direct, true, "Straight");
                });
                ui.small(
                    "Drag between shapes or click the two ends. Unnamed shapes get stable names.",
                );
            } else {
                ui.small("Drag between two points. Adjust the ends using the circular handles.");
            }
            return None;
        }
        ui.strong(if self.flow {
            "Add a step"
        } else {
            "Add a shape"
        });
        if let Some(kind) = shapes(ui, p, self.add.class) {
            self.add.class = kind;
            self.input.tool = Tool::Shape;
        }
        let mut change = None;
        ui.horizontal_wrapped(|ui| {
            field(ui, &mut self.add.label, "Label", 146.);
            if self.flow && action(ui, p, "Append", true) {
                change = self.add_object(s, None);
                panel.view.focus = Some((self.items.len() + 1).to_string());
            }
            if self.input.tool == Tool::Select
                && ui
                    .add(ButtonRole::Secondary.button("Place", p).compact())
                    .clicked()
            {
                self.input.tool = Tool::Shape;
            }
        });
        if let Some(color) =
            paint_picker(ui, "Fill", self.add.color.as_deref().unwrap_or(""), FILLS)
        {
            self.add.color = Some(color);
        }
        if self.flow {
            ui.separator();
            if ui
                .add(ButtonRole::Secondary.button("Free layout", p).compact())
                .clicked()
            {
                change = self.pin(s, None);
            }
            ui.small("Append keeps the flow automatic. Dragging a step pins all positions and attaches the arrows.");
        }
        ui.separator();
        self.outline(ui, s);
        change
    }

    fn title(&self, s: &str, i: usize) -> String {
        let item = &self.items[i];
        let label = short(item.caption(s), 16);
        if !item.line() {
            return format!("{}   ·   {label}", item.class.name());
        }
        let pair = item.path().or_else(|| {
            self.flow
                .then(|| (self.items[i - 1].caption(s), self.items[i + 1].caption(s)))
        });
        let Some((from, to)) = pair else {
            return format!("{}   ·   path {}", item.class.name(), i + 1);
        };
        let arrow = if item.class == Class::Arrow {
            "→"
        } else {
            "—"
        };
        let path = format!("{} {arrow} {}", short(from, 12), short(to, 12));
        if item.labels().next().is_some() {
            format!("{path}   ·   {label}")
        } else {
            path
        }
    }

    fn outline(&mut self, ui: &mut Ui, s: &str) {
        let links = self.items.iter().filter(|i| i.line()).count();
        outline_heading(ui, "shape", self.items.len() - links, links);
        for i in 0..self.items.len() {
            if ui.selectable_label(false, self.title(s, i)).clicked() {
                self.input.tool = Tool::Select;
                self.select(s, Some(i));
                break;
            }
        }
    }
}

impl Item {
    fn connection(&self, ui: &mut Ui, p: &AppPalette, s: &str) -> Option<String> {
        let mut change = None;
        ui.horizontal_wrapped(|ui| {
            for kind in [Class::Arrow, Class::Line, Class::Spline] {
                if ui
                    .selectable_label(kind == self.class, kind.name())
                    .clicked()
                {
                    change = Some(self.change_class(s, kind));
                }
            }
            if self.path().is_some()
                && ui
                    .add(ButtonRole::Secondary.button("Reverse", p).compact())
                    .clicked()
            {
                change = self.reverse(s);
            }
            if self.keyword(&[Kw::Then]).is_some()
                && ui
                    .add(ButtonRole::Secondary.button("Straighten", p).compact())
                    .clicked()
            {
                change = self.straighten(s);
            }
        });
        change
    }

    fn style(&self, ui: &mut Ui, s: &str) -> Option<String> {
        let mut change = None;
        for (kw, name, colors) in [
            (Kw::Fill, "Fill", FILLS),
            (Kw::Color, "Stroke", &PAINTS[..7]),
        ] {
            if kw == Kw::Fill && (self.line() || self.class == Class::Text) {
                continue;
            }
            let current = self.color(kw);
            if current.is_none() && self.keyword(&[kw]).is_some() {
                ui.small(format!("{name} uses an expression."));
                continue;
            }
            if let Some(color) = paint_picker(ui, name, current.as_deref().unwrap_or(""), colors) {
                change = self.recolor(s, kw, &color);
            }
        }
        if self.class != Class::Text {
            ui.horizontal_wrapped(|ui| {
                let active = self
                    .keyword(&[Kw::Dashed, Kw::Dotted, Kw::Solid])
                    .map_or("solid", |i| self.attrs[i].tok().text.as_str());
                for style in ["solid", "dashed", "dotted"] {
                    if ui.selectable_label(style == active, style).clicked() && style != active {
                        change = self.pattern(s, style);
                    }
                }
            });
        }
        change
    }
}
