use super::super::words::lookup::with_dictionary;
use super::{Cache, Ui};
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
    matches: Cache<Search, Matches>,
    length: Option<usize>,
    pub(super) lookup: Option<String>,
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
            lookup: None,
            length: None,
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
fn find(query: Search, cancel: &AtomicBool) -> Result<Matches, String> {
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
        Ok(Matches::new(found))
    })
}
struct Matches {
    words: Vec<String>,
    groups: Vec<(usize, std::ops::Range<usize>)>,
}
impl Matches {
    fn new(words: Vec<String>) -> Self {
        let mut offset = 0;
        let mut groups = Vec::new();
        for group in words.chunk_by(|a, b| a.len() == b.len()) {
            let end = offset + group.len();
            groups.push((group[0].len(), offset..end));
            offset = end;
        }
        Self { words, groups }
    }
    fn list(
        &self,
        ui: &mut Ui,
        height: f32,
        take: &mut Option<String>,
        length: &mut Option<usize>,
    ) {
        if self.words.is_empty() {
            ui.weak("No matches. Try a wider length range or add a ? for an unknown letter.");
            return;
        }
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(165.);
                ui.strong("Word length");
                egui::ScrollArea::vertical()
                    .id_salt("length")
                    .max_height(height)
                    .show(ui, |ui| {
                        if ui
                            .selectable_label(
                                length.is_none(),
                                format!("All   ·   {}", self.words.len()),
                            )
                            .clicked()
                        {
                            *length = None;
                        }
                        for (n, range) in &self.groups {
                            ui.selectable_value(
                                length,
                                Some(*n),
                                format!("{n} letters   ·   {}", range.len()),
                            );
                        }
                    });
            });
            ui.separator();
            ui.vertical(|ui| {
                let words = self
                    .groups
                    .iter()
                    .find(|(n, _)| Some(*n) == *length)
                    .map_or(self.words.as_slice(), |(_, range)| {
                        &self.words[range.clone()]
                    });
                ui.horizontal_wrapped(|ui| {
                    ui.strong(format!("{} matches", words.len()));
                    if ui.button("Copy list").clicked() {
                        ui.ctx().copy_text(words.join("\n"));
                    }
                    ui.weak("Click to look up  ·  Right-click to copy");
                });
                let columns = ((ui.available_width() / 164.) as usize).max(1);
                let width = ui.available_width() / columns as f32 - ui.spacing().item_spacing.x;
                ui.spacing_mut().interact_size.y = 29.;
                ui.spacing_mut().item_spacing.y = 5.;
                egui::ScrollArea::vertical()
                    .id_salt(*length)
                    .max_height(height)
                    .show_rows(ui, 29., words.len().div_ceil(columns), |ui, range| {
                        for i in range {
                            ui.horizontal(|ui| {
                                for word in words[i * columns..].iter().take(columns) {
                                    let response = ui
                                        .add_sized(
                                            [width, 29.],
                                            egui::Button::new(word)
                                                .stroke(egui::Stroke::NONE)
                                                .truncate(),
                                        )
                                        .on_hover_text(word);
                                    if response.clicked() {
                                        *take = Some(word.clone());
                                    }
                                    if response.secondary_clicked() {
                                        ui.ctx().copy_text(word.clone());
                                    }
                                }
                            });
                        }
                    });
            });
        });
    }
}
impl Finder {
    pub(super) fn show(&mut self, ui: &mut Ui, height: f32) {
        let prev = self.query.clone();
        ui.horizontal_wrapped(|ui| {
            for (i, label) in ["Pattern", "Anagrams", "Letter rack"]
                .into_iter()
                .enumerate()
            {
                ui.selectable_value(&mut self.query.mode, i, label);
            }
            ui.separator();
            ui.label("Length");
            ui.add(egui::DragValue::new(&mut self.query.min).range(1..=self.query.max));
            ui.label("to");
            ui.add(egui::DragValue::new(&mut self.query.max).range(self.query.min..=64));
        });
        ui.horizontal(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.query.pattern)
                    .hint_text(
                        [
                            "Known letters and wildcards",
                            "Letters to rearrange",
                            "Letters available",
                        ][self.query.mode],
                    )
                    .desired_width((ui.available_width() - 82.).max(120.))
                    .char_limit(64),
            );
            if ui.button("Clear").clicked() {
                self.query.pattern.clear();
            }
        });
        ui.weak(
            [
                "? matches one letter. * matches zero or more letters.",
                "Use all the letters once. Each ? stands for any letter.",
                "Use some or all of the letters. Each ? is one blank tile.",
            ][self.query.mode],
        );
        if prev != self.query {
            self.length = None;
        }
        if self.query.pattern.trim().is_empty() {
            self.matches.cancel();
            let samples: &[(&str, &str)] = match self.query.mode {
                0 => &[
                    ("?i*ght", "Second letter i, ending in ght"),
                    ("????y", "Five letters, ending in y"),
                    ("un*able", "Words between a prefix and a suffix"),
                ],
                1 => &[
                    ("listen", "Rearrange six letters"),
                    ("rescue", "Find other words with the same letters"),
                    ("plane?", "Rearrange with one unknown letter"),
                ],
                _ => &[
                    ("garden?", "Six letters and a blank"),
                    ("aabcrst", "Try a rack with two a’s"),
                ],
            };
            if let Some(pattern) = super::examples(ui, "Try a search", samples) {
                self.query.pattern = pattern.into();
                ui.ctx().request_repaint();
            }
            return;
        }
        ui.separator();
        if let Some(result) = self.matches.get(ui, false, self.query.clone(), find) {
            result.list(
                ui,
                (height - 195.).max(140.),
                &mut self.lookup,
                &mut self.length,
            );
        } else if self.matches.is_pending() {
            ui.spinner();
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn groups_keep_every_length_separate() {
        let entries = Matches::new(["treat", "dear", "deer", "do"].map(str::to_owned).to_vec());
        assert_eq!(entries.groups, [(5, 0..1), (4, 1..3), (2, 3..4)]);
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
            .words
        };
        assert!(run("li?ht", 0).contains(&"light".into()));
        assert!(run("lis?en", 1).contains(&"silent".into()));
        assert!(run("garden", 2).contains(&"red".into()));
        assert!(!run("garden", 2).contains(&"greed".into()));
    }
}
