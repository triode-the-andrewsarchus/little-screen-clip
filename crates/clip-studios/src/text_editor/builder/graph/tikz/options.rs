//! Option ranges include nested lists and xcolor expressions. Apply local
//! overrides only, leaving presets and \tikzset definitions untouched.
use super::*;

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub(super) enum Shape {
    Box,
    #[default]
    Round,
    Circle,
    Ellipse,
    Diamond,
}
impl Shape {
    pub fn name(self) -> &'static str {
        match self {
            Self::Box => "Box",
            Self::Round => "Rounded",
            Self::Circle => "Circle",
            Self::Ellipse => "Ellipse",
            Self::Diamond => "Decision",
        }
    }
    pub fn key(self) -> &'static str {
        match self {
            Self::Box => "rectangle",
            Self::Round => "rounded corners",
            Self::Circle => "circle",
            Self::Ellipse => "ellipse",
            Self::Diamond => "diamond",
        }
    }
    pub fn choose(&mut self, ui: &mut Ui, id: &str) {
        egui::ComboBox::from_id_salt(id)
            .width(100.)
            .selected_text(self.name())
            .show_ui(ui, |ui| {
                for opt in [
                    Self::Box,
                    Self::Round,
                    Self::Circle,
                    Self::Ellipse,
                    Self::Diamond,
                ] {
                    ui.selectable_value(self, opt, opt.name());
                }
            });
    }
}

impl Arrow {
    pub(super) fn tikz(self) -> &'static str {
        if self == Self::Line {
            "-"
        } else {
            self.token()
        }
    }
}

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub(super) enum Setting {
    Shape,
    Arrow,
    Dash,
    Weight,
    Draw,
    Fill,
    Bend,
    Text,
}
impl Setting {
    fn matches(self, key: &str) -> bool {
        match self {
            Self::Shape => matches!(
                key,
                "rectangle"
                    | "rounded corners"
                    | "sharp corners"
                    | "ellipse"
                    | "circle"
                    | "diamond"
                    | "shape"
            ),
            Self::Arrow => matches!(key, "->" | "<-" | "<->" | "-" | "arrows"),
            Self::Dash => matches!(
                key,
                "solid"
                    | "dashed"
                    | "dotted"
                    | "loosely dashed"
                    | "densely dashed"
                    | "densely dotted"
                    | "dash pattern"
            ),
            Self::Weight => matches!(
                key,
                "line width"
                    | "ultra thin"
                    | "very thin"
                    | "thin"
                    | "semithick"
                    | "thick"
                    | "very thick"
                    | "ultra thick"
            ),
            Self::Draw => key == "draw",
            Self::Fill => key == "fill",
            Self::Text => key == "text",
            Self::Bend => matches!(key, "bend left" | "bend right"),
        }
    }
}

#[derive(Debug)]
pub(super) struct Options {
    at: usize,
    main: Option<Range<usize>>,
    parts: Vec<Range<usize>>,
}
fn key_value(text: &str) -> (&str, &str) {
    let (key, value) = text.split_once('=').unwrap_or((text, ""));
    (key.trim(), value.trim())
}

impl Options {
    pub fn read(s: &str, at: usize, main: Option<Range<usize>>) -> Self {
        let mut options = Self {
            at,
            main: main.clone(),
            parts: vec![],
        };
        if let Some(span) = main {
            options.add_route(s, span);
        }
        options
    }
    pub fn add_route(&mut self, s: &str, range: Range<usize>) {
        let mut depth = 0i32;
        let mut start = range.start;
        for (i, c) in s[range.clone()].char_indices() {
            match c {
                '{' | '[' | '(' => depth += 1,
                '}' | ']' | ')' => depth -= 1,
                ',' if depth == 0 => {
                    let at = range.start + i;
                    self.part(s, start..at);
                    start = at + 1;
                }
                _ => {}
            }
        }
        self.part(s, start..range.end);
    }
    fn part(&mut self, s: &str, range: Range<usize>) {
        let t = &s[range.clone()];
        if !t.trim().is_empty() && !t.contains('%') {
            let start = range.start + t.len() - t.trim_start().len();
            self.parts.push(start..start + t.trim().len());
        }
    }
    pub fn entries<'a>(
        &'a self,
        s: &'a str,
    ) -> impl DoubleEndedIterator<Item = (&'a str, &'a str)> + 'a {
        self.parts.iter().map(|r| key_value(&s[r.clone()]))
    }
    pub fn radius_ranges(&self, s: &str) -> Option<Vec<Range<usize>>> {
        let mut x = None;
        let mut y = None;
        for span in &self.parts {
            let (key, value) = key_value(&s[span.clone()]);
            let range = span.end - value.len()..span.end;
            match key {
                "radius" if self.parts.len() == 1 => return Some(vec![range]),
                "x radius" if x.is_none() => x = Some(range),
                "y radius" if y.is_none() => y = Some(range),
                _ => return None,
            }
        }
        Some(vec![x?, y?])
    }
    pub fn value<'a>(&self, s: &'a str, setting: Setting) -> Option<&'a str> {
        self.parts
            .iter()
            .rev()
            .map(|r| &s[r.clone()])
            .find(|v| setting.matches(key_value(v).0))
    }
    pub fn shape(&self, s: &str) -> Shape {
        let (key, value) = key_value(self.value(s, Setting::Shape).unwrap_or_default());
        match if key == "shape" { value } else { key } {
            "rounded corners" => Shape::Round,
            "ellipse" => Shape::Ellipse,
            "circle" => Shape::Circle,
            "diamond" => Shape::Diamond,
            _ => Shape::Box,
        }
    }
    pub fn arrow(&self, s: &str) -> Arrow {
        let (key, value) = key_value(self.value(s, Setting::Arrow).unwrap_or_default());
        Arrow::read(if key == "arrows" { value } else { key }).unwrap_or(Arrow::Line)
    }
    pub fn bend(&self, s: &str) -> f32 {
        let Some(v) = self.value(s, Setting::Bend) else {
            return 0.;
        };
        let (side, angle) = key_value(v);
        let sign = if side == "bend left" { 1. } else { -1. };
        sign * angle.parse::<f32>().unwrap_or(30.)
    }
    pub fn color(
        &self,
        s: &str,
        colors: &HashMap<String, color::Color>,
        setting: Setting,
    ) -> String {
        self.entries(s)
            .rev()
            .find_map(|(k, v)| {
                let value = if setting.matches(k) || (setting == Setting::Draw && k == "color") {
                    v.trim_matches(['{', '}'])
                } else if setting == Setting::Draw && v.is_empty() {
                    k
                } else {
                    return None;
                };
                color::parse(value, colors).map(|c| c.hex())
            })
            .unwrap_or_default()
    }
    pub fn patch(&self, s: &str, setting: Setting, token: &str) -> (Range<usize>, String) {
        if let Some(span) = self
            .parts
            .iter()
            .rev()
            .find(|r| setting.matches(key_value(&s[(*r).clone()]).0))
        {
            return (span.clone(), token.into());
        }
        if let Some(r) = &self.main {
            let old = s[r.clone()].trim_end();
            let sep = if old.is_empty() || old.ends_with(',') {
                ""
            } else {
                ","
            };
            return (r.end..r.end, format!("{sep}{token}"));
        }
        (self.at..self.at, format!("[{token}]"))
    }
    pub fn set(&self, s: &str, setting: Setting, token: &str) -> String {
        let (range, value) = self.patch(s, setting, token);
        replace(s, range, &value)
    }
    pub fn paint(&self, s: &str, setting: Setting, hex: &str) -> Option<String> {
        let color = Color32::from_hex(hex).ok()?;
        let key = match setting {
            Setting::Fill => "fill",
            Setting::Draw => "draw",
            Setting::Text => "text",
            _ => return None,
        };
        let rgb = format!(
            "{key}={{rgb,255:red,{};green,{};blue,{}}}",
            color.r(),
            color.g(),
            color.b()
        );
        Some(self.set(s, setting, &rgb))
    }
}
