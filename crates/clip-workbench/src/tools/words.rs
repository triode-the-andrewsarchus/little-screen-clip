//! Offline dictionary, thesaurus and rhyme browser.
pub(super) mod lookup;
mod rhymes;

use crate::{AppPalette, BackgroundJobs, hex_to_c32};
use egui::{Button, Key, RichText, ScrollArea, Ui};
use little_clip_core::jobs::task::Task;
use lookup::{Entry, Page};
use std::time::Duration;

#[derive(Default)]
pub(super) struct Words {
    pending: Option<Task<Result<Page, String>>>,
    page: Option<Page>,
    error: Option<String>,
    initialized: bool,
    focused_once: bool,
    sources: bool,
    query: String,
    history: Vec<String>,
    cursor: usize,
}

const QUERY_LIMIT: usize = 96;

fn first_word(payload: &crate::ClipPayload) -> Option<&str> {
    use crate::ClipPayload;
    use unicode_segmentation::UnicodeSegmentation;
    let (ClipPayload::Text(text) | ClipPayload::Markdown(text)) = payload else {
        return None;
    };
    text.unicode_words()
        .find(|word| word.chars().any(char::is_alphabetic))
        .filter(|word| word.chars().nth(QUERY_LIMIT).is_none())
}

impl Words {
    pub(super) fn visit(&mut self, word: &str) {
        self.initialized = true;
        let word = word.trim().to_lowercase().replace('’', "'");
        if word.is_empty() {
            return;
        }
        if self.history.get(self.cursor) != Some(&word) {
            self.history.truncate(self.cursor + 1);
            self.history.push(word);
            self.cursor = self.history.len() - 1;
        }
        self.load(false);
    }

    fn load(&mut self, refresh: bool) {
        let Some(current) = self.history.get(self.cursor) else {
            return;
        };
        self.query.clone_from(current);
        let word = self.query.clone();

        self.error = None;
        self.pending = Some(Task::start_unbounded(
            BackgroundJobs::global(),
            move |cancel| {
                lookup::with_dictionary(cancel, refresh, |dict| {
                    dict.search(&word).map_err(|e| e.to_string())
                })
            },
        ));
    }

    pub(super) fn show(
        &mut self,
        ui: &mut Ui,
        palette: &AppPalette,
        slots: Option<&crate::SlotManager>,
    ) {
        // Wait for the first clipboard snapshot, but never replace a user edit.
        let first = !self.initialized;
        if first && let Some(slots) = slots {
            self.initialized = true;
            if let Some(word) = slots.left_hand().and_then(|item| first_word(&item.payload)) {
                self.visit(&word.replace('’', "'"));
            }
        }
        if let Some(result) = self.pending.as_ref().and_then(Task::poll) {
            self.pending = None;
            match result.map_err(|e| e.to_string()).and_then(|r| r) {
                Ok(page) => self.page = Some(page),
                Err(error) => self.error = Some(error),
            }
        }
        self.toolbar(ui, palette, !self.focused_once);
        self.focused_once = true;
        ui.separator();
        if self.pending.is_some() {
            ui.ctx().request_repaint_after(Duration::from_millis(25));
        }
        if let Some(error) = &self.error {
            ui.label(format!("Could not look up this word ({error})"));
            return;
        }
        if self.page.is_none() && self.pending.is_none() {
            ui.horizontal_wrapped(|ui| {
                ui.weak("Try");
                for (word, topic) in [
                    ("night", "Homophones"),
                    ("quick", "Synonyms"),
                    ("ocean", "Near rhymes"),
                    ("light", "Definitions"),
                ] {
                    if ui.button(format!("{word}  ·  {topic}")).clicked() {
                        self.visit(word);
                    }
                }
            });
        }
        if let Some(page) = &self.page {
            let mut next = None;
            ui.push_id(&page.word, |ui| {
                pronunciation(ui, page, palette);
                ui.separator();
                columns(ui, page, &mut next);
            });
            if let Some(word) = next {
                self.visit(&word);
            }
        }
    }

    fn toolbar(&mut self, ui: &mut Ui, palette: &AppPalette, first: bool) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.cursor > 0, Button::new("Back"))
                .clicked()
            {
                self.cursor -= 1;
                self.load(false);
            }
            if ui
                .add_enabled(self.cursor + 1 < self.history.len(), Button::new("Forward"))
                .clicked()
            {
                self.cursor += 1;
                self.load(false);
            }
            let field = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("Word or phrase")
                    .char_limit(QUERY_LIMIT)
                    .desired_width((ui.available_size_before_wrap().x - 240.).max(150.)),
            );
            if field.changed() {
                self.initialized = true;
            }
            if first || ui.input(|i| i.modifiers.command && i.key_pressed(Key::F)) {
                field.request_focus();
            }
            let submit = field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
            if ui
                .add_enabled(
                    !self.query.trim().is_empty(),
                    clip_ui::buttons::ButtonRole::Primary.button("Look up", palette),
                )
                .clicked()
                || submit
            {
                self.visit(&self.query.clone());
            }
            ui.toggle_value(&mut self.sources, "Sources");
            if self.pending.is_some() {
                ui.spinner();
            }
        });
        if self.sources {
            egui::Frame::group(ui.style()).show(ui, |ui| {
                ui.set_max_width(400.);
                if let Some(warning) = self.page.as_ref().and_then(|p| p.warning.as_ref()) {
                    ui.label(warning);
                } else {
                    ui.label("Webster 1913 · GCIDE and Prosodic from the local good-dict index");
                }
                ui.label("WordNet 3.0 · definitions and related words");
                ui.label("CMUdict · US pronunciation and fallback rhymes");
                ui.collapsing("Licenses", |ui| {
                    ScrollArea::vertical().max_height(180.).show(ui, |ui| {
                        ui.small(include_str!("../../assets/words/WordNet-LICENSE"));
                        ui.small(include_str!("../../assets/words/CMUdict-LICENSE"));
                    });
                });
                if ui
                    .add_enabled(!self.history.is_empty(), Button::new("Reload dictionaries"))
                    .clicked()
                {
                    self.load(true);
                    self.sources = false;
                }
            });
        }
    }
}

fn pronunciation(ui: &mut Ui, page: &Page, palette: &AppPalette) {
    ui.horizontal_wrapped(|ui| {
        ui.label(
            RichText::new(&page.word)
                .size(25.)
                .strong()
                .color(hex_to_c32(&palette.harmonies.base)),
        );
        let sounds = &page.sounds;
        if !sounds.ipa.is_empty()
            && ui
                .link(
                    RichText::new(format!("/{}/", sounds.ipa))
                        .size(19.)
                        .color(ui.visuals().hyperlink_color),
                )
                .on_hover_text("Copy IPA pronunciation")
                .clicked()
        {
            ui.ctx().copy_text(sounds.ipa.clone());
        }
        match sounds.syllables {
            0 => {}
            1 => {
                ui.weak("1 syllable");
            }
            n => {
                ui.weak(format!("{n} syllables"));
            }
        }
    });
}

fn definitions(ui: &mut Ui, page: &Page, next: &mut Option<String>) {
    if page.webster.is_empty() && page.modern.is_empty() {
        ui.label("No definition found.");
        if !page.suggestions.is_empty() {
            group(ui, "Did you mean?", &page.suggestions, None, next);
        }
        return;
    }
    for (source, entries) in [("WordNet", &page.modern), ("Webster 1913", &page.webster)] {
        if entries.is_empty() {
            continue;
        }
        ui.horizontal(|ui| {
            ui.strong("Definitions");
            ui.weak(source);
        });
        for (i, entry) in entries.iter().enumerate() {
            ui.push_id((source, i), |ui| entry_ui(ui, entry));
            ui.separator();
        }
    }
}

fn entry_ui(ui: &mut Ui, entry: &Entry) {
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(&entry.pos).italics().strong());
        if !entry.pronunciation.contains('?') {
            ui.weak(&entry.pronunciation);
        }
    });
    for (i, definition) in entry.definitions.iter().enumerate() {
        ui.horizontal_top(|ui| {
            ui.weak(format!("{}.", i + 1));
            ui.add(egui::Label::new(definition).wrap());
        });
    }
    if !entry.origin.is_empty() {
        egui::CollapsingHeader::new("Etymology")
            .default_open(false)
            .show(ui, |ui| {
                ui.label(&entry.origin);
            });
    }
    if !entry.quotes.is_empty() {
        egui::CollapsingHeader::new(format!("Quotations ({})", entry.quotes.len()))
            .default_open(true)
            .show(ui, |ui| {
                for quote in &entry.quotes {
                    ui.label(RichText::new(quote).italics());
                }
            });
    }
    if !entry.notes.is_empty() {
        egui::CollapsingHeader::new("Usage notes")
            .default_open(true)
            .show(ui, |ui| {
                for note in &entry.notes {
                    ui.label(note);
                }
            });
    }
}

fn columns(ui: &mut Ui, page: &Page, next: &mut Option<String>) {
    let relations = page.synonyms.len() + page.opposites.len() + page.related.len();
    let wide = ui.available_width() >= 960. && relations > 0 && page.sounds.syllables > 0;
    let width = ui.available_width() * if wide { 0.41 } else { 0.51 };
    egui::Panel::left(ui.scope_id().with("dictionary"))
        .exact_size(width)
        .resizable(false)
        .show(ui, |ui| {
            ScrollArea::vertical()
                .id_salt("definitions")
                .show(ui, |ui| definitions(ui, page, next));
        });
    egui::Frame::NONE
        .inner_margin(egui::Margin {
            left: 10,
            ..Default::default()
        })
        .show(ui, |ui| {
            if wide {
                ui.columns(2, |cols| {
                    ScrollArea::vertical()
                        .id_salt("thesaurus")
                        .show(&mut cols[0], |ui| thesaurus(ui, page, next));
                    ScrollArea::vertical()
                        .id_salt("rhymes")
                        .show(&mut cols[1], |ui| rhyme_list(ui, page, next));
                });
            } else {
                ScrollArea::vertical().id_salt("words").show(ui, |ui| {
                    thesaurus(ui, page, next);
                    ui.separator();
                    rhyme_list(ui, page, next);
                });
            }
        });
}

fn thesaurus(ui: &mut Ui, p: &Page, next: &mut Option<String>) {
    if p.synonyms.is_empty() && p.related.is_empty() && p.opposites.is_empty() {
        ui.weak("No related words found.");
    }
    for (title, words) in [
        ("Synonyms", &p.synonyms),
        ("Antonyms", &p.opposites),
        ("Related", &p.related),
    ] {
        if !words.is_empty() {
            group(ui, title, words, Some(p), next);
        }
    }
}

fn rhyme_list(ui: &mut Ui, p: &Page, next: &mut Option<String>) {
    if p.sounds.syllables == 0 {
        ui.weak("No pronunciation found for this spelling.");
        return;
    }
    if !p.sounds.homophones.is_empty() {
        group(ui, "Homophones", &p.sounds.homophones, None, next);
    }
    let title = if p.sounds.rime.is_empty() {
        "Perfect rhymes".into()
    } else {
        format!("Perfect rhymes   /{}/", p.sounds.rime)
    };
    group(ui, &title, &p.sounds.perfect, None, next);
    group(ui, "Near rhymes", &p.sounds.near, None, next);
}

fn group(
    ui: &mut Ui,
    title: &str,
    words: &[String],
    context: Option<&Page>,
    next: &mut Option<String>,
) {
    ui.push_id(title, |ui| {
        ui.horizontal(|ui| {
            ui.strong(title);
            ui.weak(words.len().to_string());
        });
        // Reserve every row in the existing scroll area. Only construct the
        // buttons that intersect the viewport, without a nested scrollbar.
        if words.len() > 96 {
            let width = ui.available_width();
            let columns = ((width / 126.) as usize).max(1);
            let step = (width + 5.) / columns as f32;
            let rows = words.len().div_ceil(columns);
            let (rect, _) =
                ui.allocate_exact_size(egui::vec2(width, rows as f32 * 32.), egui::Sense::hover());
            let first = ((ui.clip_rect().top() - rect.top()) / 32.).floor() as usize;
            let end = ((ui.clip_rect().bottom() - rect.top()) / 32.).ceil() as usize;
            for row in first..end.min(rows) {
                let start = row * columns;
                for (col, word) in words[start..(start + columns).min(words.len())]
                    .iter()
                    .enumerate()
                {
                    let pos = rect.min + egui::vec2(col as f32 * step, row as f32 * 32.);
                    let cell = egui::Rect::from_min_size(pos, egui::vec2((step - 5.).max(1.), 27.));
                    let response = ui
                        .new_child(egui::UiBuilder::new().id_salt(start + col).max_rect(cell))
                        .place(cell, Button::new(word).truncate());
                    word_action(response, word, context, next);
                }
            }
            return;
        }
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(5., 5.);
            ui.spacing_mut().button_padding = egui::vec2(6., 3.);
            ui.spacing_mut().interact_size.y = 26.;
            for word in words {
                let response = ui.add(Button::new(word).stroke(egui::Stroke::NONE));
                word_action(response, word, context, next);
            }
        });
        ui.add_space(5.);
    });
}

fn word_action(
    response: egui::Response,
    word: &str,
    context: Option<&Page>,
    next: &mut Option<String>,
) {
    let response = response.on_hover_ui(|ui| {
        ui.strong(word);
        if let Some(meaning) = context.and_then(|p| p.contexts.get(&word.to_lowercase())) {
            ui.label(meaning);
        }
        ui.weak("Click to look up · Right-click to copy");
    });
    if response.clicked() {
        *next = Some(word.to_owned());
    }
    if response.secondary_clicked() {
        response.ctx.copy_text(word.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::first_word;
    use crate::ClipPayload;

    #[test]
    fn lookup_includes_pronunciation_homophones_and_relations() {
        let mut dict = super::lookup::Dictionary::open().unwrap();
        let night = dict.search("night").unwrap();
        assert!(night.sounds.homophones.contains(&"knight".into()));
        assert!(!night.sounds.perfect.contains(&"knight".into()));
        assert!(night.sounds.perfect.contains(&"light".into()));
        assert!(!night.sounds.rime.is_empty());
        for word in ["day", "sky", "blue", "see", "go"] {
            let result = dict.search(word).unwrap();
            assert!(!result.sounds.near.is_empty(), "{word}");
            assert!(
                !result
                    .sounds
                    .near
                    .iter()
                    .any(|near| result.sounds.perfect.contains(near))
            );
        }
        assert!(
            dict.search("quick")
                .unwrap()
                .synonyms
                .contains(&"speedy".into())
        );
    }

    #[test]
    fn clipboard_lookup_uses_the_first_word_of_text_or_markdown() {
        assert_eq!(
            first_word(&ClipPayload::Markdown("  # **Hello**, world".into())),
            Some("Hello")
        );
        assert_eq!(
            first_word(&ClipPayload::Text("1. ‘don't’ stop".into())),
            Some("don't")
        );
        assert_eq!(first_word(&ClipPayload::Text("  … 123 !".into())), None);
        assert_eq!(
            first_word(&ClipPayload::FileBatch(vec!["sample.txt".into()])),
            None
        );
    }
}
