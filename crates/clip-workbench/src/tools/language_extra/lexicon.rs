use super::super::words::lookup::{Page, with_dictionary};
use super::{Cache, Ui, copy, panel};
use regex::Regex;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, PartialEq)]
struct Search {
    pattern: String,
    mode: usize,
    min: usize,
    max: usize,
}
pub(super) struct Finder {
    query: Search,
    matches: Cache<Search, Vec<String>>,
}
impl Default for Finder {
    fn default() -> Self {
        Self {
            query: Search {
                pattern: String::new(),
                mode: 0,
                min: 2,
                max: 24,
            },
            matches: Cache::default(),
        }
    }
}
fn letters(s: &str) -> [usize; 26] {
    let mut counts = [0; 26];
    for c in s.bytes().filter(u8::is_ascii_lowercase) {
        counts[(c - b'a') as usize] += 1;
    }
    counts
}
fn find(query: Search, cancel: &AtomicBool) -> Result<Vec<String>, String> {
    let pattern = query.pattern.trim().to_ascii_lowercase();
    if !pattern
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b == b'?' || (query.mode == 0 && b == b'*'))
    {
        return Err(
            "Use letters a–z and ? for an unknown letter. * is available in Pattern mode.".into(),
        );
    }
    let regex = Regex::new(&format!(
        "^{}$",
        pattern.replace('*', ".*").replace('?', ".")
    ))
    .map_err(|e| e.to_string())?;
    let counts = letters(&pattern);
    let jokers = pattern.matches('?').count();
    with_dictionary(cancel, false, |dict| {
        let mut found = Vec::new();
        for word in dict.headwords() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            if word.len() < query.min
                || word.len() > query.max
                || !word.bytes().all(|c| c.is_ascii_lowercase())
            {
                continue;
            }
            let matched = if query.mode == 0 {
                regex.is_match(word)
            } else if (query.mode == 1 && word.len() != pattern.len()) || word.len() > pattern.len()
            {
                false
            } else {
                letters(word)
                    .into_iter()
                    .zip(counts)
                    .map(|(a, b)| a.saturating_sub(b))
                    .sum::<usize>()
                    <= jokers
            };
            if matched {
                found.push(word.clone());
            }
        }
        found.sort_unstable_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));
        Ok(found)
    })
}
impl Finder {
    pub(super) fn show(&mut self, ui: &mut Ui, height: f32) {
        ui.horizontal_wrapped(|ui| {
            for (i, label) in ["Pattern", "Anagrams", "Use available letters"]
                .into_iter()
                .enumerate()
            {
                ui.selectable_value(&mut self.query.mode, i, label);
            }
            ui.label("Length");
            ui.add(egui::DragValue::new(&mut self.query.min).range(1..=self.query.max));
            ui.label("to");
            ui.add(egui::DragValue::new(&mut self.query.max).range(self.query.min..=64));
        });
        let example = ["?i*ght", "listen", "garden?"][self.query.mode];
        ui.horizontal(|ui| {
            if ui.button(format!("Try {example}")).clicked() {
                self.query.pattern = example.into();
            }
            ui.add(
                egui::TextEdit::singleline(&mut self.query.pattern)
                    .hint_text("Letters or pattern…")
                    .desired_width(f32::INFINITY)
                    .char_limit(64),
            );
        });
        ui.weak(
            [
                "? matches a single letter. * matches zero or more letters.",
                "Use every letter exactly once. ? stands for any letter.",
                "Use some or all of the letters. Each ? supplies one extra letter.",
            ][self.query.mode],
        );
        if self.query.pattern.trim().is_empty() {
            self.matches.cancel();
            return;
        }
        if self.matches.is_pending() {
            ui.spinner();
        }
        let Some(words) = self.matches.get(ui, false, self.query.clone(), find) else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} matches", words.len()));
            if !words.is_empty() && ui.button("Copy list").clicked() {
                ui.ctx().copy_text(words.join("\n"));
            }
            ui.weak("Longest first  ·  click a word to copy");
        });
        let columns = ((ui.available_width() / 174.) as usize).max(1);
        let width = ui.available_width() / columns as f32 - ui.spacing().item_spacing.x;
        egui::ScrollArea::vertical()
            .max_height((height - 170.).max(160.))
            .show_rows(
                ui,
                ui.spacing().interact_size.y,
                words.len().div_ceil(columns),
                |ui, range| {
                    for i in range {
                        ui.horizontal(|ui| {
                            for word in words[i * columns..].iter().take(columns) {
                                if ui
                                    .add_sized(
                                        [width, ui.spacing().interact_size.y],
                                        egui::Button::new(word).truncate(),
                                    )
                                    .on_hover_text(word)
                                    .clicked()
                                {
                                    ui.ctx().copy_text(word.clone());
                                }
                            }
                        });
                    }
                },
            );
    }
}

struct ResultPage {
    entry: Page,
    sound: Option<(String, String, Vec<String>)>,
}
fn search((word, sounds): (String, bool), cancel: &AtomicBool) -> Result<ResultPage, String> {
    with_dictionary(cancel, false, |dict| {
        let entry = dict.search(&word).map_err(|e| e.to_string())?;
        let sound = if sounds {
            match dict.pronunciation(&word) {
                Ok(p) => Some(p),
                Err(rusqlite::Error::QueryReturnedNoRows) => None,
                Err(e) => return Err(e.to_string()),
            }
        } else {
            None
        };
        Ok(ResultPage { entry, sound })
    })
}
#[derive(Default)]
pub(super) struct Browser {
    query: String,
    word: String,
    history: Vec<String>,
    data: Cache<(String, bool), ResultPage>,
}
impl Browser {
    fn visit(&mut self, next: String) {
        let next = next.trim().to_lowercase().replace('’', "'");
        if next.is_empty() || next == self.word {
            return;
        }
        if !self.word.is_empty() {
            self.history.push(std::mem::take(&mut self.word));
        }
        self.word = next.clone();
        self.query = next;
    }
    pub(super) fn show(&mut self, ui: &mut Ui, sounds: bool) {
        let examples = if sounds {
            ["night", "write", "ocean"]
        } else {
            ["quick", "light", "shape"]
        };
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(!self.history.is_empty(), egui::Button::new("Back"))
                .clicked()
                && let Some(last) = self.history.pop()
            {
                self.word = last.clone();
                self.query = last;
            }
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text("English word…")
                    .desired_width(235.)
                    .char_limit(96),
            );
            if (edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                || ui.button("Explore").clicked()
            {
                self.visit(self.query.clone());
            }
            for word in examples {
                if ui.button(word).clicked() {
                    self.visit(word.into());
                }
            }
        });
        if self.word.is_empty() {
            ui.weak(if sounds{"Explore a word’s pronunciation, stressed ending, homophones and rhymes."}else{"Follow WordNet connections through meanings, synonyms, opposites and related words."});
            return;
        }
        if self.data.is_pending() {
            ui.spinner();
        }
        let Some(result) = self
            .data
            .get(ui, false, (self.word.clone(), sounds), search)
        else {
            return;
        };
        let page = &result.entry;
        let mut next = None;
        ui.horizontal_wrapped(|ui| {
            ui.heading(&page.word);
            if let Some((ipa, rime, _)) = &result.sound {
                copy(ui, &format!("/{ipa}/"), ipa);
                ui.label(format!("Rhyme from last stressed vowel   /{rime}/"));
                ui.label(if page.sounds.syllables == 1 {
                    "1 syllable".to_string()
                } else {
                    format!("{} syllables", page.sounds.syllables)
                });
            }
        });
        let mut links = |ui: &mut Ui, title: &str, words: &[String]| {
            if words.is_empty() {
                return;
            }
            panel(ui, title, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for word in words {
                        let button = ui.button(word);
                        if button.clicked() {
                            next = Some(word.clone());
                        }
                        if let Some(gloss) = page.contexts.get(&word.to_lowercase()) {
                            button.on_hover_text(gloss);
                        }
                    }
                });
            });
        };
        links(ui, "Suggested spellings", &page.suggestions);
        if sounds {
            if let Some((_, _, same)) = &result.sound {
                links(ui, "Same pronunciation", same);
            } else {
                ui.weak("No pronunciation in the bundled CMU dictionary.");
            }
            ui.columns(2, |cols| {
                links(&mut cols[0], "Perfect rhymes", &page.sounds.perfect);
                links(&mut cols[1], "Near rhymes", &page.sounds.near);
            });
        } else {
            ui.columns(2, |cols| {
                panel(&mut cols[0], "Meanings", |ui| {
                    if page.modern.is_empty() {
                        ui.weak("No WordNet entry.");
                    }
                    for entry in &page.modern {
                        ui.strong(&entry.pos);
                        for gloss in &entry.definitions {
                            ui.label(gloss);
                        }
                        ui.separator();
                    }
                });
                links(&mut cols[1], "Synonyms", &page.synonyms);
                links(&mut cols[1], "Opposites", &page.opposites);
                links(&mut cols[1], "Related words", &page.related);
            });
        }
        if let Some(word) = next {
            self.visit(word);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wordnet_and_cmu() {
        let token = AtomicBool::new(false);
        let p = search(("night".into(), true), &token).unwrap();
        assert!(p.sound.unwrap().2.contains(&"knight".into()));
        assert!(p.entry.sounds.perfect.contains(&"light".into()));
        let q = search(("quick".into(), false), &token).unwrap();
        assert!(q.entry.synonyms.contains(&"speedy".into()));
    }
    #[test]
    fn patterns_and_blanks() {
        let run = |s: &str, mode| {
            find(
                Search {
                    pattern: s.into(),
                    mode,
                    min: 2,
                    max: 10,
                },
                &AtomicBool::new(false),
            )
            .unwrap()
        };
        assert!(run("li?ht", 0).contains(&"light".into()));
        assert!(run("lis?en", 1).contains(&"silent".into()));
        assert!(run("garden", 2).contains(&"red".into()));
        assert!(!run("garden", 2).contains(&"greed".into()));
    }
}
