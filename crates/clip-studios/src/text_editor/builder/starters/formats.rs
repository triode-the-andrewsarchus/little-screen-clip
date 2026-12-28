//! Explicit format selection for clipboard text with ambiguous syntax.
use super::*;
use egui::{Key, Modifiers, Popup, PopupCloseBehavior};

#[derive(Default, Clone)]
struct Search {
    query: String,
    cursor: usize,
}

fn matches(query: &str) -> Vec<Format> {
    let query = query.trim().trim_start_matches('.').to_ascii_lowercase();
    let alias = match query.as_str() {
        "hdl" | "v" | "vlog" | "verilog" | "vhd" | "vhdl" => Some(Symbolator),
        "vl" | "vl.json" => Some(VegaLite),
        "json5" => Some(Wavedrom),
        _ => Format::from_extension(&query).or_else(|| Format::from_language(&query)),
    };
    let mut formats: Vec<_> = STARTERS.iter().map(|&(f, _, _)| f).collect();
    formats.sort_unstable_by_key(|f| (Some(*f) != alias, f.name()));
    formats.dedup();
    formats.retain(|f| {
        Some(*f) == alias
            || f.name().to_ascii_lowercase().contains(&query)
            || f.source_extension().is_some_and(|ext| ext.contains(&query))
    });
    formats
}

impl Search {
    fn show(&mut self, ui: &mut Ui, mut focus: bool) -> Option<Format> {
        ui.strong("Open as diagram");
        let previous = self.query.clone();
        let enter = text_field(
            ui,
            &mut self.query,
            "Find format or extension",
            &mut focus,
            ui.available_width(),
            48,
        );
        let results = matches(&self.query);
        if results.is_empty() {
            ui.weak("No matching format");
            return None;
        }
        let before = self.cursor;
        if self.query != previous {
            self.cursor = 0;
        } else if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowDown)) {
            self.cursor = (self.cursor + 1).min(results.len() - 1);
        } else if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowUp)) {
            self.cursor = self.cursor.saturating_sub(1);
        }
        if enter {
            return results.get(self.cursor).copied();
        }
        let reveal = before != self.cursor || self.query != previous;
        egui::ScrollArea::vertical()
            .max_height(246.)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                let mut choice = None;
                for (index, format) in results.into_iter().enumerate() {
                    let selected = self.cursor == index;
                    let extension = format.source_extension().unwrap_or_default();
                    let row = ui.add(
                        egui::Button::selectable(selected, format.name())
                            .right_text(egui::RichText::new(format!(".{extension}")).small()),
                    );
                    if selected && reveal {
                        row.scroll_to_me(None);
                    }
                    if row.clicked() {
                        choice = Some(format);
                    }
                }
                choice
            })
            .inner
    }
}

/// Attach a keyboard-searchable menu of editable diagram formats to a button.
/// The host should scope the button ID to the source being opened.
pub fn diagram_format_popup(button: &egui::Response) -> Option<Format> {
    let key = button.id.with("format-search");
    Popup::menu(button)
        .width(256.)
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            let mut state = ui
                .data_mut(|d| d.remove_temp::<Search>(key))
                .unwrap_or_default();
            if button.clicked() {
                state = Search::default();
            }
            let choice = state.show(ui, button.clicked());
            if choice.is_some() {
                ui.close();
            } else {
                ui.data_mut(|d| d.insert_temp(key, state));
            }
            choice
        })?
        .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn format_search_lists_each_editor_once_and_resolves_ambiguous_aliases() {
        let all = matches("");
        assert_eq!(all.len(), 30);
        for format in all {
            assert!(matches(format.name()).contains(&format));
            assert!(matches(format.source_extension().unwrap()).contains(&format));
        }
        for (query, expected) in [
            ("VHDL", Symbolator),
            ("Verilog", Symbolator),
            (".dot", Graphviz),
            (" .MMD ", Mermaid),
            ("vl.json", VegaLite),
        ] {
            assert_eq!(matches(query), [expected]);
        }
        assert_eq!(matches(".v").first(), Some(&Symbolator));
        assert_eq!(matches("vega"), [Vega, VegaLite]);
        assert!(matches("missing").is_empty());
    }
}
