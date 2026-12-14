use super::*;
use crate::WorkbenchView;
use egui::{Key, Modifiers, TextEdit};
#[derive(Default)]
pub(crate) struct Finder {
    pub(crate) open: bool,
    query: String,
    index: usize,
    focus: bool,
}
impl Finder {
    pub(crate) fn toggle(&mut self) {
        self.open = !self.open;
        self.focus = self.open;
        self.index = 0;
        self.query.clear();
    }
    pub(crate) fn keys(&mut self, ctx: &egui::Context) -> bool {
        if ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::K)) {
            self.toggle();
            return true;
        }
        if self.open && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
            self.open = false;
            return true;
        }
        self.open
    }
    pub(crate) fn dismiss(&mut self) {
        self.open = false;
    }
}
fn suggestion(text: &str) -> &'static str {
    let t = text.trim();
    if t.starts_with("http://") || t.starts_with("https://") {
        "URL"
    } else if t.starts_with(['{', '[']) {
        "Structured data"
    } else if t.contains('\n') && t.contains([',', '\t']) {
        "Table"
    } else if uuid::Uuid::parse_str(t).is_ok() {
        "UUID"
    } else if t.parse::<std::net::IpAddr>().is_ok() {
        "Ping"
    } else if t.starts_with("0x") {
        "Bit math"
    } else if t.chars().count() == 1 {
        "Character lookup"
    } else if t.split_whitespace().count() > 4 {
        "Text analysis"
    } else if t.chars().all(|c| c.is_alphabetic()) {
        "Word lookup"
    } else {
        "Standard"
    }
}
type Entry = (bool, Category, usize, &'static str, &'static str);
fn matches(query: &str, suggested: Option<&str>) -> Vec<Entry> {
    let mut entries = Vec::new();
    for (_, section, title, _) in crate::WorkbenchApp::SECTIONS {
        let WorkbenchView::Tools(category) = section else {
            continue;
        };
        let labels = match category {
            Category::Networking => network::Network::labels(),
            Category::Art => art::Art::labels(),
            _ => Tools::labels(category),
        };
        for (index, name) in labels.into_iter().enumerate() {
            let text = format!("{title} {name}").to_lowercase();
            if query.split_whitespace().all(|word| text.contains(word)) {
                let score = if query.is_empty() {
                    suggested != Some(name)
                } else {
                    !name.to_lowercase().starts_with(query)
                };
                entries.push((score, category, index, title, name));
            }
        }
    }
    entries.sort_by_key(|e| e.0);
    entries
}
impl Tools {
    pub(crate) fn find(
        &mut self,
        ui: &mut Ui,
        view: &mut WorkbenchView,
        slots: &crate::SlotManager,
    ) -> bool {
        if !self.finder.open {
            return false;
        }
        self.suspend();
        let f = &mut self.finder;
        let suggested = slots.left_hand().and_then(|v| match &v.payload {
            crate::ClipPayload::Text(s) | crate::ClipPayload::Markdown(s)
                if s.len() < 65536 && !s.trim().is_empty() =>
            {
                Some(suggestion(s))
            }
            _ => None,
        });
        let r = ui.add(
            TextEdit::singleline(&mut f.query)
                .desired_width(f32::INFINITY)
                .hint_text("Find a tool by name or category"),
        );
        if std::mem::take(&mut f.focus) {
            r.request_focus();
        }
        if r.changed() {
            f.index = 0;
        }
        let query = f.query.to_lowercase();
        let entries = matches(&query, suggested);
        if entries.is_empty() {
            ui.weak("No tools match");
            return true;
        }
        let chosen = f.results(ui, &entries, r.changed(), suggested);
        if let Some(&(_, category, index, _, _)) = chosen.and_then(|i| entries.get(i)) {
            match category {
                Category::Art => self.art.select(index),
                Category::Networking => self.network.select(index),
                _ => {
                    self.selected.insert(category, index);
                }
            }
            self.finder.dismiss();
            *view = WorkbenchView::Tools(category);
            ui.ctx().request_repaint();
        }
        true
    }
}
impl Finder {
    fn results(
        &mut self,
        ui: &mut Ui,
        entries: &[Entry],
        changed: bool,
        suggested: Option<&str>,
    ) -> Option<usize> {
        let n = entries.len();
        let moved = ui.input_mut(|i| {
            if i.consume_key(Modifiers::NONE, Key::ArrowDown) {
                self.index = (self.index + 1) % n;
                true
            } else if i.consume_key(Modifiers::NONE, Key::ArrowUp) {
                self.index = (self.index + n - 1) % n;
                true
            } else {
                false
            }
        });
        let mut chosen = ui
            .input(|i| i.key_pressed(Key::Enter))
            .then_some(self.index);
        egui::ScrollArea::vertical()
            .id_salt("tool_finder")
            .show(ui, |ui| {
                for (k, &(_, _, _, title, name)) in entries.iter().enumerate() {
                    let row = ui
                        .horizontal(|ui| {
                            ui.add_sized(
                                [175., 28.],
                                egui::Label::new(egui::RichText::new(title).weak()),
                            );
                            let r = ui.selectable_label(self.index == k, name);
                            if suggested == Some(name) && self.query.is_empty() {
                                ui.weak("Suggested for left hand");
                            }
                            r
                        })
                        .inner;
                    if (moved || changed) && self.index == k {
                        row.scroll_to_me(None);
                    }
                    if row.clicked() {
                        chosen = Some(k);
                    }
                }
            });
        chosen
    }
}
#[test]
fn suggests_without_acting() {
    assert_eq!(suggestion("https://example.com/"), "URL");
    assert_eq!(suggestion("a,b\n1,2"), "Table");
}
