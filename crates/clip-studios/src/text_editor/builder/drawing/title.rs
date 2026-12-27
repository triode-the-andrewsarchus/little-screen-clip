use super::*;

/// Keep a click on the heading inside the design surface. Only a standalone
/// title matching the parsed diagram can be replaced. YAML, rich titles and
/// conflicting declarations stay with Source.
pub(in super::super) struct Title {
    text: String,
    draft: String,
    slot: Option<Slot>,
}

enum Slot {
    Existing(Range<usize>),
    Missing { at: usize, quoted: bool },
}

impl Slot {
    fn locate(s: &str, title: &str) -> Option<Self> {
        let (family, header) = mermaid_header(s)?;
        let mut matches = statements(&s[header.end..]).filter_map(|(t, at, _)| {
            let suffix = t.strip_prefix("title")?;
            if !suffix.starts_with(char::is_whitespace) {
                return None;
            }
            let raw = suffix.trim_start();
            let offset = header.end + at + t.len() - raw.len();
            Some((offset, raw))
        });
        let Some((offset, raw)) = matches.next() else {
            return (title.is_empty() && !s[header.clone()].contains(';')).then_some(
                Self::Missing {
                    at: header.end,
                    quoted: matches!(family, "xychart" | "xychart-beta"),
                },
            );
        };
        if matches.next().is_some() {
            return None;
        }
        let quoted = raw.strip_prefix('"').and_then(|v| v.strip_suffix('"'));
        let start = offset + usize::from(quoted.is_some());
        (quoted.unwrap_or(raw) == title).then_some(Self::Existing(start..start + title.len()))
    }

    fn write(&self, s: &str, title: &str) -> String {
        match self {
            Self::Existing(range) => replace(s, range.clone(), title),
            Self::Missing { at, quoted } => {
                let quote = if *quoted { "\"" } else { "" };
                insert(s, *at, &format!("    title {quote}{title}{quote}"))
            }
        }
    }
}

impl Title {
    pub fn read(s: &str, value: Option<String>) -> Self {
        let text = value.unwrap_or_default();
        let slot = Slot::locate(s, &text);
        Self {
            draft: text.clone(),
            text,
            slot,
        }
    }
    pub fn show(&mut self, ui: &mut Ui, s: &str, p: &AppPalette, limit: usize) -> Option<String> {
        let heading = if self.text.is_empty() {
            "+ Title".into()
        } else {
            short(&self.text, limit)
        };
        let Some(slot) = &self.slot else {
            ui.strong(heading)
                .on_hover_text("Edit this title in Source");
            return None;
        };
        let label = egui::Label::new(egui::RichText::new(heading).strong()).sense(Sense::click());
        let response = ui
            .add(label)
            .on_hover_cursor(egui::CursorIcon::PointingHand)
            .on_hover_text("Edit diagram title");
        if response.clicked() {
            self.draft.clone_from(&self.text);
        }
        egui::Popup::menu(&response)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                ui.set_min_width(250.);
                ui.strong("Diagram title");
                let field = ui.add(
                    egui::TextEdit::singleline(&mut self.draft)
                        .char_limit(120)
                        .desired_width(250.),
                );
                if response.clicked() {
                    field.request_focus();
                }
                let new = self.draft.trim();
                let valid = plain(new) && new != self.text;
                let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if action(ui, p, "Apply", valid) || valid && enter {
                    ui.close();
                    return Some(slot.write(s, new));
                }
                if !new.is_empty() && !plain(new) {
                    ui.weak("Use Source for special characters.");
                }
                None
            })?
            .inner
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn titles_respect_front_matter_comments_and_quoting() {
        let s =
            "---\r\ntitle: Metadata\r\n---\r\n%% title Test\r\nxychart-beta\r\n  line [1,2]\r\n";
        let added = Slot::locate(s, "").unwrap().write(s, "Reviews");
        assert_eq!(
            added,
            s.replace("  line", "    title \"Reviews\"\r\n  line")
        );
        let next = Slot::locate(&added, "Reviews")
            .unwrap()
            .write(&added, "Calls");
        assert_eq!(next, added.replace("Reviews", "Calls"));
        assert!(Slot::locate("pie title Total\n    \"Compile\": 32", "Total").is_none());
        assert!(Slot::locate("pie\n    title A\n    title B\n", "B").is_none());
    }
}
