pub(super) mod catalog;
use super::*;
use crate::WorkbenchView;
use catalog::{Entry, matches};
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
        let (r, new_window) = f.search_field(ui);
        if let Some(error) = &self.launch_error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
        let opening = std::mem::take(&mut f.focus);
        if opening {
            r.request_focus();
        }
        if r.changed() {
            f.index = 0;
        }
        let query = f.query.trim().to_lowercase();
        let entries = matches(&query, suggested);
        if entries.is_empty() {
            ui.weak("No tools match. Try a task like “rhymes”, “stress” or “time zones”.");
            return true;
        }
        if let Some((entry, independent)) =
            f.selection(ui, &r, opening, suggested, &entries, new_window)
        {
            if independent {
                self.launch_error = standalone::spawn(&entry.id, None).err();
                if self.launch_error.is_some() {
                    return true;
                }
            } else {
                self.select(entry);
                *view = WorkbenchView::Tools(entry.category);
            }
            self.finder.dismiss();
            ui.ctx().request_repaint();
        }
        true
    }
}
impl Finder {
    fn search_field(&mut self, ui: &mut Ui) -> (egui::Response, bool) {
        ui.horizontal(|ui| {
            let r = ui.add(
                TextEdit::singleline(&mut self.query)
                    .desired_width((ui.available_width() - 184.).max(150.))
                    .hint_text("Find a tool, task or category"),
            );
            let open = ui
                .button("New window ↗")
                .on_hover_text(
                    "Open the highlighted tool independently · Shift+Enter or Shift+click",
                )
                .clicked();
            (r, open)
        })
        .inner
    }

    fn selection<'a>(
        &mut self,
        ui: &mut Ui,
        r: &egui::Response,
        opening: bool,
        suggested: Option<&str>,
        entries: &[&'a Entry],
        new_window: bool,
    ) -> Option<(&'a Entry, bool)> {
        let modifiers = ui.input(|i| i.modifiers);
        let keys = (r.has_focus() || r.lost_focus())
            && !egui::Popup::is_any_open(ui.ctx())
            && (modifiers.is_none() || modifiers == Modifiers::SHIFT);
        let chosen = self
            .results(ui, entries, r.changed() || opening, suggested, keys)
            .or(new_window.then_some(self.index))?;
        Some((*entries.get(chosen)?, new_window || modifiers.shift))
    }

    fn results(
        &mut self,
        ui: &mut Ui,
        entries: &[&Entry],
        changed: bool,
        suggested: Option<&str>,
        keys: bool,
    ) -> Option<usize> {
        let n = entries.len();
        let moved = keys
            && ui.input_mut(|i| {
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
        let mut chosen = (keys && ui.input(|i| i.key_pressed(Key::Enter))).then_some(self.index);
        egui::ScrollArea::vertical()
            .id_salt("tool_finder")
            .show(ui, |ui| {
                let mut previous = None;
                for (k, entry) in entries.iter().enumerate() {
                    // Repeat the group heading when its original row scrolls away.
                    let visible = ui.cursor().top() + 17. >= ui.clip_rect().top();
                    let first = visible && previous.replace(entry.category) != Some(entry.category);
                    let row = entry.row(
                        ui,
                        first,
                        self.index == k,
                        self.query.is_empty() && suggested == Some(entry.name),
                    );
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
impl Entry {
    fn row(&self, ui: &mut Ui, first: bool, selected: bool, suggested: bool) -> egui::Response {
        let background = ui.painter().add(egui::Shape::Noop);
        let width = ui.available_width();
        let section = (width * 0.21).min(176.);
        let name = (width * 0.32).min(225.);
        let row = ui
            .allocate_ui_with_layout(
                egui::vec2(ui.available_width(), 34.),
                egui::Layout::left_to_right(egui::Align::Center),
                |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.add_space(10.);
                    let section_text = if first { self.section } else { "" };
                    view::aligned(
                        ui,
                        section,
                        28.,
                        egui::Label::new(egui::RichText::new(section_text).weak()).truncate(),
                    );
                    let label = egui::RichText::new(self.name);
                    view::aligned(
                        ui,
                        name,
                        28.,
                        egui::Label::new(if selected { label.strong() } else { label }).truncate(),
                    );
                    let available = ui.available_width();
                    let purpose = egui::RichText::new(self.purpose).weak();
                    if suggested {
                        if available > 320. {
                            view::aligned(
                                ui,
                                available - 208.,
                                28.,
                                egui::Label::new(purpose).truncate(),
                            );
                        }
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new("Suggested for left hand")
                                    .color(ui.visuals().hyperlink_color),
                            )
                            .truncate(),
                        )
                        .on_hover_text(self.purpose);
                    } else {
                        ui.add(egui::Label::new(purpose).truncate());
                    }
                },
            )
            .response
            .interact(egui::Sense::click())
            .on_hover_cursor(egui::CursorIcon::PointingHand);
        row.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::Role::ListBoxOption,
                row.enabled(),
                selected,
                format!("{} · {} · {}", self.section, self.name, self.purpose),
            )
        });
        if selected {
            let accent = ui.visuals().selection.bg_fill;
            ui.painter().set(
                background,
                egui::Shape::rect_filled(row.rect, 4., accent.gamma_multiply(0.18)),
            );
            ui.painter()
                .vline(row.rect.left() + 2., row.rect.y_range(), (3., accent));
        } else if row.hovered() {
            ui.painter().set(
                background,
                egui::Shape::rect_filled(
                    row.rect,
                    4.,
                    ui.visuals().weak_text_color().gamma_multiply(0.08),
                ),
            );
        }
        row
    }
}

#[test]
fn suggests_without_acting() {
    assert_eq!(suggestion("https://example.com/"), "URL");
    assert_eq!(suggestion("a,b\n1,2"), "Table");
}
