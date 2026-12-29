//! Literal appearance controls for the current layer. A field, expression,
//! conditional encoding or authored per-point option always takes precedence.
use super::*;
use std::ops::RangeInclusive;

#[derive(Default)]
pub(super) struct Draft {
    values: [Option<f64>; 3],
    colors: Vec<String>,
}

struct Setting {
    name: &'static str,
    label: &'static str,
    range: RangeInclusive<f64>,
    default: f64,
    step: f64,
}

impl Sheet<'_> {
    fn settings(&self) -> Vec<Setting> {
        let mut fields = vec![Setting {
            name: "opacity",
            label: "Opacity",
            range: 0.0..=100.,
            default: 100.,
            step: 1.,
        }];
        let (name, label, range, default, step) = match self.mark() {
            "line" | "rule" => ("strokeWidth", "Line width", 0.5..=14., 2., 0.5),
            "point" | "symbol" | "circle" | "square" => ("size", "Point area", 4.0..=640., 64., 4.),
            "rect" | "bar" => ("cornerRadius", "Corners", 0.0..=36., 0., 1.),
            "text" => {
                fields.push(Setting {
                    name: "fontSize",
                    label: "Font size",
                    range: 6.0..=72.,
                    default: 11.,
                    step: 1.,
                });
                if self.setting("dx").is_ok_and(|v| v.is_some()) {
                    ("dx", "X offset", -72.0..=72., 0., 1.)
                } else {
                    ("dy", "Y offset", -72.0..=72., 0., 1.)
                }
            }
            _ => return fields,
        };
        fields.push(Setting {
            name,
            label,
            range,
            default,
            step,
        });
        fields
    }

    // Distinguish a missing literal (use defaults) from a computed value.
    fn setting(&self, key: &str) -> Result<Option<&Node>, &'static str> {
        let binding = if self.lite {
            let Some(ch) = self.binding(key) else {
                return Ok(self.view.get("mark").and_then(|n| n.get(key)));
            };
            Some(ch)
        } else {
            self.phase(key)
                .ok_or("No enter or update properties")?
                .get(key)
        };
        match binding {
            None => Ok(None),
            Some(node) if node.props().len() == 1 && node.get("value").is_some() => {
                Ok(node.get("value"))
            }
            Some(_) => Err("Set by an encoding"),
        }
    }

    pub(super) fn set_appearance(&self, s: &str, key: &str, raw: String) -> Option<String> {
        let current = self.setting(key).ok()?;
        let change = if let Some(node) = current {
            if node.number().is_none() && node.string().is_none() && !node.boolean() {
                return None;
            }
            if self.lite && self.binding(key).is_some() {
                return self.property(s, key, "value", Some(raw));
            }
            node.patch(raw)
        } else if self.lite {
            let mark = self.view.get("mark")?;
            if mark.string().is_some() {
                mark.patch(format!(
                    r#"{{"type": {}, {}: {raw}}}"#,
                    mark.raw(s),
                    quote(key)
                ))
            } else {
                mark.set(s, key, raw)?
            }
        } else {
            self.phase(key)?
                .set(s, key, format!(r#"{{"value": {raw}}}"#))?
        };
        Some(patches(s, vec![change]))
    }

    pub(super) fn appearance(&self, ui: &mut Ui, s: &str, draft: &mut Draft) -> Option<String> {
        let mut edit = None;
        ui.strong(format!("Mark  ·  {}", short(self.mark(), 18)));
        for (i, setting) in self.settings().iter().enumerate() {
            ui.horizontal_wrapped(|ui| {
                ui.add_sized(
                    [84., 24.],
                    egui::Label::new(setting.label).halign(egui::Align::Min),
                );
                match self.setting(setting.name) {
                    Ok(node) if node.is_none_or(|n| n.number().is_some()) => {
                        let original = node.and_then(Node::number);
                        if let Some(value) = setting.slider(ui, original, &mut draft.values[i]) {
                            edit = self.set_appearance(s, setting.name, value);
                        }
                    }
                    Ok(_) => {
                        ui.small("Custom value in Source");
                    }
                    Err(why) => {
                        ui.small(why);
                    }
                }
            });
        }
        self.path_style(ui, s).or(edit)
    }

    fn path_style(&self, ui: &mut Ui, s: &str) -> Option<String> {
        let (label, name, choices) = match self.mark() {
            "point" | "symbol" => (
                "Shape",
                "shape",
                &[
                    "circle",
                    "square",
                    "diamond",
                    "cross",
                    "triangle-up",
                    "triangle-down",
                ][..],
            ),
            "line" | "area" => (
                "Curve",
                "interpolate",
                &[
                    "linear",
                    "monotone",
                    "step",
                    "step-before",
                    "step-after",
                    "basis",
                    "natural",
                ][..],
            ),
            _ => return None,
        };
        let mut edit = None;
        ui.horizontal_wrapped(|ui| {
            if let Ok(cur) = self.setting(name)
                && cur.is_none_or(|n| n.string().is_some())
            {
                ui.label(label);
                let current = cur.and_then(Node::string).unwrap_or(choices[0]);
                if let Some(next) = select(ui, name, current, choices) {
                    edit = self.set_appearance(s, name, quote(&next));
                }
            }
            if self.lite && matches!(self.mark(), "point" | "line") {
                let (key, label) = if self.mark() == "line" {
                    ("point", "Show points")
                } else {
                    ("filled", "Filled")
                };
                if let Ok(cur) = self.setting(key)
                    && cur.is_none_or(Node::boolean)
                {
                    let mut yes = cur.is_some_and(|n| n.raw(s) == "true");
                    if ui.checkbox(&mut yes, label).changed() {
                        edit = self.set_appearance(s, key, yes.to_string());
                    }
                }
            }
        });
        edit
    }
}

impl Setting {
    fn slider(
        &self,
        ui: &mut Ui,
        original: Option<f64>,
        draft: &mut Option<f64>,
    ) -> Option<String> {
        let opacity = self.name == "opacity";
        let factor = if opacity { 100. } else { 1. };
        let current = original.map_or(self.default, |v| v * factor);
        let value = draft.get_or_insert(current);
        let suffix = if opacity {
            " %"
        } else if self.name == "size" {
            " px²"
        } else {
            " px"
        };
        ui.spacing_mut().slider_width = (ui.available_size_before_wrap().x - 128.).clamp(72., 216.);
        let r = ui.add(
            egui::Slider::new(value, self.range.clone())
                .clamping(egui::SliderClamping::Edits)
                .step_by(self.step)
                .suffix(suffix),
        );
        if original.is_none() && *value == current {
            ui.small("Auto");
        }
        let commit =
            r.drag_stopped() || r.lost_focus() || r.changed() && !r.dragged() && !r.has_focus();
        (commit && *value != current).then(|| (*value / factor).to_string())
    }
}

impl Draft {
    pub(super) fn color(&mut self, ui: &mut Ui, index: usize, current: &str) -> Option<String> {
        if self.colors.len() <= index {
            self.colors.resize(index + 1, String::new());
            self.colors[index] = current.into();
        }
        let draft = &mut self.colors[index];
        if ui.available_size_before_wrap().x < 320. {
            ui.end_row();
        }
        let mut color = clip_ui::ui_ext::swatches(ui, current, crate::text_editor::PAINTS);
        let r = ui.add(
            egui::TextEdit::singleline(draft)
                .desired_width(82.)
                .char_limit(9)
                .hint_text("#RRGGBB"),
        );
        if draft != current {
            let valid = draft.starts_with('#')
                && draft.len() == 7
                && egui::Color32::from_hex(draft).is_ok();
            let apply = ButtonRole::Primary.for_ui(ui, "Apply").compact();
            let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            if ui
                .add_enabled(valid, apply)
                .on_disabled_hover_text("Use #RRGGBB")
                .clicked()
                || valid && enter
            {
                color = Some(draft.clone());
            }
        }
        color
    }
}
