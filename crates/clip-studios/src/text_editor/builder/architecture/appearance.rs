//! Native output adjustments use ordinary C4 directives. Existing named
//! options retain their argument slots. Opaque positional styles are left
//! intact and receive an explicit override after the last statement.
use super::*;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Target {
    Layout,
    Element(String),
    Link(String, String),
}

impl Target {
    fn statement(&self, assignments: &str) -> String {
        match self {
            Self::Layout => format!("UpdateLayoutConfig({assignments})"),
            Self::Element(id) => format!("UpdateElementStyle({id}, {assignments})"),
            Self::Link(a, b) => format!("UpdateRelStyle({a}, {b}, {assignments})"),
        }
    }

    fn dimensions(&self) -> Option<[&'static str; 2]> {
        match self {
            Self::Layout => Some(["c4ShapeInRow", "c4BoundaryInRow"]),
            Self::Link(..) => Some(["offsetX", "offsetY"]),
            _ => None,
        }
    }
}

#[derive(Default)]
struct Directives {
    slots: BTreeMap<String, Range<usize>>,
    statements: Vec<Range<usize>>,
}

#[derive(Default)]
pub(super) struct Output {
    entries: BTreeMap<Target, Directives>,
    pub rows: [i32; 2],
    draft: [i32; 2],
}

impl Output {
    pub fn register<'a>(
        &mut self,
        key: Target,
        statement: Range<usize>,
        args: impl Iterator<Item = (&'a str, Range<usize>)>,
    ) {
        let entry = self.entries.entry(key.clone()).or_default();
        entry.statements.push(statement);
        let spec = &mut entry.slots;
        for (i, (tag, span)) in args.enumerate() {
            let Some(name) = tag.strip_prefix("c4 ") else {
                continue;
            };
            let field = if key == Target::Layout {
                // Merman and Mermaid apply these in argument order, even
                // when the source supplies explicit argument names.
                match i {
                    0 => "c4ShapeInRow",
                    1 => "c4BoundaryInRow",
                    _ => continue,
                }
            } else if name.ends_with(" value") {
                // Empty values have no symbol. Never infer positional keys.
                spec.clear();
                continue;
            } else {
                // In a relation, fields three and four are converted to
                // numbers even when named as colors. A fresh color directive
                // avoids modifying those positions in place.
                if matches!(key, Target::Link(..))
                    && i >= 2
                    && matches!(name, "lineColor" | "textColor")
                {
                    spec.remove(name);
                    continue;
                }
                name
            };
            spec.insert(field.to_owned(), span);
        }
    }

    /// A style directly following a relation moves with that step. Leave
    /// shared style sections in place. Refuse to move a step past one of
    /// its own detached directives, which would silently change the output.
    pub fn step(
        &self,
        s: &str,
        key: &Target,
        head: &Range<usize>,
        crossed: &Range<usize>,
    ) -> Option<Range<usize>> {
        let mut block = drawing::entry_line(s, head.clone())?;
        for style in self
            .entries
            .get(key)
            .into_iter()
            .flat_map(|d| &d.statements)
        {
            let line = drawing::entry_line(s, style.clone())?;
            if block.end == line.start {
                block.end = line.end;
            } else if crossed.contains(&style.start) {
                return None;
            }
        }
        Some(block)
    }

    /// Deleting a C4 row also removes only its own style directives.
    /// Preserve any comment, including its original indentation and ending.
    pub fn removal(&self, s: &str, key: &Target, head: &Range<usize>) -> Option<Vec<Range<usize>>> {
        let styles = self
            .entries
            .get(key)
            .into_iter()
            .flat_map(|d| &d.statements);
        std::iter::once(head)
            .chain(styles)
            .map(|span| {
                let line = drawing::entry_line(s, span.clone())?;
                let tail = s[span.end..line.end].trim_start();
                if tail.starts_with("%%") {
                    Some(span.start..line.end - tail.len())
                } else {
                    tail.is_empty().then_some(line)
                }
            })
            .collect()
    }

    fn read<'a>(&self, s: &'a str, key: &Target, field: &str) -> Option<&'a str> {
        let span = self.entries.get(key)?.slots.get(field)?;
        s.get(span.clone())
    }

    pub fn ink(&self, s: &str, key: &Target) -> Option<egui::Color32> {
        let field = match key {
            Target::Element(_) => "bgColor",
            Target::Link(..) => "lineColor",
            Target::Layout => return None,
        };
        egui::Color32::from_hex(self.read(s, key, field)?).ok()
    }

    pub fn set(&self, s: &str, key: &Target, changes: &[(&str, String)]) -> String {
        let slots = self.entries.get(key).map(|d| &d.slots);
        let mut edits = Vec::new();
        let mut new = Vec::new();
        for (field, value) in changes {
            if let Some(span) = slots.and_then(|fields| fields.get(*field)) {
                if key == &Target::Layout
                    && s[span.clone()].trim().parse::<i32>().ok() == value.parse::<i32>().ok()
                {
                    continue;
                }
                edits.push((span.clone(), value.clone()));
            } else {
                new.push(format!(r#"${field}="{value}""#));
            }
        }
        // Both layout positions must be present whenever a directive is added.
        if !new.is_empty() && key == &Target::Layout {
            edits.clear();
            new = changes
                .iter()
                .map(|(field, value)| format!(r#"${field}="{value}""#))
                .collect();
        }
        let edited = patches(s, edits);
        if new.is_empty() {
            return edited;
        }
        let line = key.statement(&new.join(", "));
        insert(&edited, edited.len(), &format!("    {line}"))
    }

    pub fn menu(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, key: Target) -> Option<String> {
        let label = if key == Target::Layout {
            "Layout"
        } else {
            "Style"
        };
        let response = ui
            .add(ButtonRole::Secondary.button(label, p).compact())
            .on_hover_text("Change the native rendered output");
        egui::Popup::menu(&response)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.spacing_mut().item_spacing.x = 4.;
                if key == Target::Layout {
                    ui.strong("Rendered layout");
                } else if let Some(change) = self.swatches(ui, s, &key) {
                    ui.close();
                    return Some(change);
                }
                self.spacing(ui, s, p, &key, response.clicked())
            })?
            .inner
    }

    fn swatches(&self, ui: &mut Ui, s: &str, key: &Target) -> Option<String> {
        let (label, ink, text) = match key {
            Target::Element(_) => ("Fill", "bgColor", "fontColor"),
            Target::Link(..) => ("Line", "lineColor", "textColor"),
            Target::Layout => return None,
        };
        let paints = crate::text_editor::PAINTS;
        ui.strong("Rendered colors");
        for (label, field, colors) in [(label, ink, &paints[..7]), ("Text", text, &paints[3..])] {
            let now = self.read(s, key, field).unwrap_or_default();
            if let Some(chosen) = drawing::paint_picker(ui, label, now, colors) {
                return Some(self.set(s, key, &[(field, chosen)]));
            }
        }
        None
    }

    fn spacing(
        &mut self,
        ui: &mut Ui,
        s: &str,
        p: &AppPalette,
        key: &Target,
        open: bool,
    ) -> Option<String> {
        let dimensions = key.dimensions()?;
        let (original, labels, min, max) = if key == &Target::Layout {
            (self.rows, ["Elements per row", "Boundaries per row"], 1, 64)
        } else {
            ui.separator();
            ui.strong("Rendered label offset");
            let pair = dimensions.map(|k| {
                self.read(s, key, k)
                    .and_then(|value| value.parse().ok())
                    .unwrap_or(0)
            });
            (pair, ["Horizontal", "Vertical"], -600, 600)
        };
        if open {
            self.draft = original;
        }
        for (j, label) in labels.into_iter().enumerate() {
            ui.horizontal(|ui| {
                ui.add_sized([134., 24.], egui::Label::new(label));
                ui.add(egui::DragValue::new(&mut self.draft[j]).range(min..=max));
            });
        }
        if action(ui, p, "Apply", self.draft != original) {
            ui.close();
            let mut changes = Vec::new();
            for (i, field) in dimensions.into_iter().enumerate() {
                if self.draft[i] != original[i] || key == &Target::Layout {
                    changes.push((field, self.draft[i].to_string()));
                }
            }
            Some(self.set(s, key, &changes))
        } else {
            None
        }
    }
}
