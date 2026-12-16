use super::{Cache, Ui, editor, view};
use std::{
    collections::HashMap,
    sync::atomic::{AtomicBool, Ordering},
};
use unicode_normalization::UnicodeNormalization;
use unicode_script::UnicodeScript;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default)]
pub(super) struct Analysis {
    text: String,
    data: Cache<String, Report>,
    view: usize,
    select: Option<usize>,
}
struct Report {
    words: usize,
    unique: usize,
    sentences: usize,
    lengths: Vec<(usize, usize)>,
    syllables: usize,
    graphemes: usize,
    frequency: Vec<(String, usize)>,
    phrases: Vec<(String, usize)>,
    notes: Vec<(usize, String)>,
}
fn syllables(word: &str) -> usize {
    let vowels = |c| matches!(c, 'a' | 'e' | 'i' | 'o' | 'u' | 'y');
    let mut in_group = false;
    let mut groups = 0usize;
    for c in word.chars() {
        if vowels(c) && !in_group {
            groups += 1;
        }
        in_group = vowels(c);
    }
    if word.ends_with('e') && !word.ends_with("le") {
        groups = groups.saturating_sub(1);
    }
    groups.max(1)
}
fn ranked(map: HashMap<String, usize>, minimum: usize) -> Vec<(String, usize)> {
    let mut items = map
        .into_iter()
        .filter(|(_, n)| *n >= minimum)
        .collect::<Vec<_>>();
    items.sort_unstable_by(|(a, m), (b, n)| n.cmp(m).then(a.cmp(b)));
    items
}
fn report(text: String, cancel: &AtomicBool) -> Result<Report, String> {
    let mut frequency = HashMap::new();
    let mut phrases = HashMap::new();
    let (mut words, mut syllable_count, mut sentences) = (0, 0, 0);
    let mut lengths = Vec::new();
    let mut notes = Vec::new();
    for (line, s) in text.lines().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let mut note = |message: String| notes.push((line + 1, message));
        if s.contains("  ") {
            note("Multiple spaces".into());
        }
        if s.ends_with([' ', '\t']) {
            note("Trailing whitespace".into());
        }
        for sentence in s.unicode_sentences() {
            let tokens = sentence
                .unicode_words()
                .map(str::to_lowercase)
                .collect::<Vec<_>>();
            if tokens.is_empty() {
                continue;
            }
            words += tokens.len();
            sentences += 1;
            lengths.push((line + 1, tokens.len()));
            if tokens.len() > 30 {
                note(format!("{} words in one sentence", tokens.len()));
            }
            for w in &tokens {
                syllable_count += syllables(w);
                *frequency.entry(w.clone()).or_default() += 1;
            }
            for pair in tokens.windows(2) {
                if pair[0] == pair[1] {
                    note(format!("Repeated word “{}”", pair[0]));
                }
                let phrase = pair.join(" ");
                if matches!(
                    phrase.as_str(),
                    "very unique"
                        | "completely unanimous"
                        | "advance planning"
                        | "past history"
                        | "end result"
                ) {
                    note(format!("Possible redundancy “{phrase}”"));
                }
                *phrases.entry(phrase).or_default() += 1;
            }
            for triple in tokens.windows(3) {
                *phrases.entry(triple.join(" ")).or_default() += 1;
            }
        }
    }
    Ok(Report {
        words,
        unique: frequency.len(),
        sentences,
        lengths,
        syllables: syllable_count,
        graphemes: text.graphemes(true).count(),
        frequency: ranked(frequency, 1),
        phrases: ranked(phrases, 2),
        notes,
    })
}
impl Analysis {
    pub(super) fn show(&mut self, ui: &mut Ui, height: f32, hand: Option<&str>) {
        super::text_actions(ui, hand, &mut self.text, 65_536);
        ui.columns(2, |cols| {
            self.edit(&mut cols[0], (height - 48.).max(200.));
            let ui = &mut cols[1];
            if self.text.is_empty() {
                self.data.cancel();
                ui.add_space(12.);
                ui.strong("Review your writing");
                ui.label("Check sentence length, repeated phrases and word frequency as you edit.");
                view::syntax_guide(
                    ui,
                    "What gets flagged",
                    &[
                        ("the the", "Accidental repetition"),
                        ("end result", "Redundant wording"),
                        ("very unique", "Unnecessary qualifiers"),
                    ],
                );
                return;
            }
            let Some(report) = self.data.get(ui, false, self.text.clone(), report) else {
                return;
            };
            if report.words == 0 {
                ui.weak("Check for repeated words, long sentences and redundancies.");
                return;
            }
            report.summary(ui);
            report.rhythm(ui, &self.text, &mut self.select);
            ui.horizontal_wrapped(|ui| {
                ui.selectable_value(&mut self.view, 0, format!("Checks  {}", report.notes.len()));
                ui.selectable_value(&mut self.view, 1, "Frequency");
                ui.selectable_value(&mut self.view, 2, "Repeated phrases");
            });
            report.list(ui, self.view, (height - 338.).max(110.), &mut self.select);
        });
    }

    fn edit(&mut self, ui: &mut Ui, height: f32) {
        egui::ScrollArea::vertical()
            .id_salt("passage")
            .max_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let out = egui::TextEdit::multiline(&mut self.text)
                    .desired_width(f32::INFINITY)
                    .min_size(egui::vec2(0., height - 10.))
                    .hint_text("Write or paste a passage…")
                    .char_limit(65536)
                    .show(ui);
                if let Some(line) = self.select.take() {
                    let mut lines = self.text.split_inclusive('\n');
                    let start: usize = lines
                        .by_ref()
                        .take(line - 1)
                        .map(|s| s.chars().count())
                        .sum();
                    if let Some(s) = lines.next() {
                        let end = start + s.trim_end_matches(['\r', '\n']).chars().count();
                        view::select_text(ui, out, start..end);
                    }
                }
            });
    }
}
impl Report {
    fn summary(&self, ui: &mut Ui) {
        let w = self.words as f64;
        let avg = w / self.sentences as f64;
        let syll = self.syllables as f64 / w;
        let seconds = (w * 60. / 220.).ceil() as usize;
        ui.columns(4, |cols| {
            for (col, (n, label)) in cols.iter_mut().zip([
                (self.words.to_string(), "Words"),
                (self.unique.to_string(), "Distinct"),
                (self.graphemes.to_string(), "Characters"),
                (
                    format!("{}:{:02}", seconds / 60, seconds % 60),
                    "Reading time",
                ),
            ]) {
                col.label(egui::RichText::new(n).size(22.).strong());
                col.weak(label).on_hover_text(if label == "Reading time" {
                    "At 220 words per minute"
                } else if label == "Characters" {
                    "Extended grapheme clusters"
                } else {
                    "Case-insensitive word count"
                });
            }
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            let ease = 206.835 - 1.015 * avg - 84.6 * syll;
            let grade = 0.39 * avg + 11.8 * syll - 15.59;
            ui.label(format!(
                "Reading ease  {ease:.1}     ·     US grade  {grade:.1}"
            ))
            .on_hover_text(concat!(
                "English Flesch and Flesch–Kincaid estimates using vowel groups. ",
                "Higher ease scores mean simpler prose. Each line ends a sentence."
            ));
            ui.weak("English estimate");
        });
    }
    fn rhythm(&self, ui: &mut Ui, text: &str, select: &mut Option<usize>) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Sentence length");
            ui.weak(format!(
                "{} sentences   ·   {:.1} words on average",
                self.sentences,
                self.words as f64 / self.sentences as f64
            ));
        });
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 72.), egui::Sense::click());
        let peak = self.lengths.iter().map(|(_, len)| *len).max().unwrap_or(1);
        let group = self
            .lengths
            .len()
            .div_ceil((rect.width() / 5.).max(1.) as usize)
            .max(1);
        let step = rect.width() / self.lengths.len().div_ceil(group) as f32;
        ui.painter()
            .rect_filled(rect, 4., ui.visuals().faint_bg_color);
        for (i, chunk) in self.lengths.chunks(group).enumerate() {
            let &(line, n) = chunk.iter().max_by_key(|(_, n)| n).unwrap();
            let left = rect.left() + step * i as f32;
            let bounds = egui::Rect::from_min_size(
                egui::pos2(left, rect.top()),
                egui::vec2(step, rect.height()),
            );
            let hovered = response.hover_pos().is_some_and(|p| bounds.contains(p));
            let color = if n > 30 {
                ui.visuals().warn_fg_color
            } else {
                ui.visuals().hyperlink_color
            };
            let bar = egui::Rect::from_center_size(
                bounds.center_bottom() - egui::vec2(0., 1. + 24. * n as f32 / peak as f32),
                egui::vec2((step - 2.).min(68.), 48. * n as f32 / peak as f32),
            );
            ui.painter().rect_filled(
                bar,
                2.,
                if hovered {
                    color
                } else {
                    color.gamma_multiply(0.7)
                },
            );
            if step > 30. {
                ui.painter().text(
                    bar.center_top(),
                    egui::Align2::CENTER_BOTTOM,
                    n,
                    egui::TextStyle::Small.resolve(ui.style()),
                    ui.visuals().text_color(),
                );
            }
            if hovered {
                response
                    .clone()
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .on_hover_text(format!(
                        "Line {line}  ·  {n} words{}\n{}",
                        if group > 1 {
                            " in the longest sentence in this group"
                        } else {
                            ""
                        },
                        text.lines()
                            .nth(line - 1)
                            .unwrap_or_default()
                            .chars()
                            .take(200)
                            .collect::<String>()
                    ));
                if response.clicked() {
                    *select = Some(line);
                }
            }
        }
    }
    fn list(&self, ui: &mut Ui, view: usize, height: f32, select: &mut Option<usize>) {
        let items = if view == 1 {
            &self.frequency
        } else {
            &self.phrases
        };
        let len = if view == 0 {
            self.notes.len()
        } else {
            items.len()
        };
        if len == 0 {
            ui.weak(if view == 0 {
                "No writing issues flagged."
            } else {
                "No repeated phrases."
            });
            return;
        }
        ui.spacing_mut().interact_size.y = 27.;
        egui::ScrollArea::vertical()
            .id_salt(view)
            .max_height(height)
            .show_rows(ui, 27., len, |ui, range| {
                for i in range {
                    if view == 0 {
                        let (line, note) = &self.notes[i];
                        ui.horizontal(|ui| {
                            ui.set_height(27.);
                            let link = ui
                                .link(format!("Line {line}"))
                                .on_hover_text("Select this line");
                            let note = ui.add(
                                egui::Label::new(note)
                                    .truncate()
                                    .sense(egui::Sense::click()),
                            );
                            if link.clicked() || note.clicked() {
                                *select = Some(*line);
                            }
                        });
                    } else {
                        let (word, n) = &items[i];
                        ui.horizontal(|ui| {
                            ui.add(
                                egui::ProgressBar::new(*n as f32 / items[0].1 as f32)
                                    .desired_width(108.)
                                    .desired_height(8.),
                            );
                            ui.monospace(format!("{n:>4}"));
                            if ui
                                .add(
                                    egui::Label::new(word)
                                        .truncate()
                                        .sense(egui::Sense::click()),
                                )
                                .on_hover_text("Copy")
                                .clicked()
                            {
                                ui.ctx().copy_text(word.clone());
                            }
                        });
                    }
                }
            });
    }
}

#[derive(Default)]
pub(super) struct Inspector {
    undo: egui::util::undoer::Undoer<String>,
    text: String,
    cache: Cache<String, Inspection>,
    hide_spaces: bool,
}
struct Inspection {
    forms: [String; 4],
    points: Vec<char>,
    non_space: Vec<usize>,
    all: Vec<usize>,
    graphemes: usize,
}
fn inspect(text: String, _: &AtomicBool) -> Result<Inspection, String> {
    Ok(Inspection {
        forms: [
            text.nfc().collect(),
            text.nfd().collect(),
            text.nfkc().collect(),
            text.nfkd().collect(),
        ],
        points: text.chars().collect(),
        non_space: text
            .chars()
            .enumerate()
            .filter_map(|(i, c)| (c != ' ').then_some(i))
            .collect(),
        all: (0..text.chars().count()).collect(),
        graphemes: text.graphemes(true).count(),
    })
}
fn display(c: char) -> String {
    match c {
        ' ' => "space".into(),
        '\n' => "line feed".into(),
        '\r' => "return".into(),
        '\t' => "tab".into(),
        '\u{a0}' => "nonbreaking space".into(),
        '\u{200b}' => "zero-width space".into(),
        '\u{200d}' => "ZWJ".into(),
        '\u{200c}' => "ZWNJ".into(),
        '\u{feff}' => "BOM".into(),
        c if unicode_normalization::char::is_combining_mark(c) => format!("◌{c}"),
        _ => c.escape_debug().to_string(),
    }
}
impl Inspector {
    pub(super) fn show(&mut self, ui: &mut Ui, height: f32, hand: Option<&str>) {
        ui.horizontal_wrapped(|ui| {
            crate::tools::history(ui, &mut self.undo, &mut self.text);
            super::text_actions(ui, hand, &mut self.text, 16_384);
        });
        editor(
            ui,
            &mut self.text,
            "Type or paste text to inspect its characters and compare normalization forms…",
            82.,
            16384,
        );
        if self.text.is_empty() {
            self.cache.cancel();
            view::syntax_guide(
                ui,
                "What to look for",
                &[
                    (
                        "Cafe\u{301}  ﬁ  ①  Å",
                        "Combining marks and compatibility characters",
                    ),
                    (
                        "one\u{200b}two\u{a0}three",
                        "Zero-width and non-breaking spaces",
                    ),
                    (
                        "🧑‍🎨  🇫🇮  👍🏽",
                        "Joined emoji, regional indicators and skin tones",
                    ),
                ],
            );
            return;
        }
        let Some(data) = self.cache.get(ui, false, self.text.clone(), inspect) else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "{} grapheme clusters    ·    {} code points    ·    {} UTF-8 bytes",
                data.graphemes,
                data.points.len(),
                self.text.len()
            ));
            if ui.button("Copy U+ codes").clicked() {
                ui.ctx().copy_text(
                    data.points
                        .iter()
                        .map(|&c| format!("U+{:04X}", c as u32))
                        .collect::<Vec<_>>()
                        .join(" "),
                );
            }
        });
        ui.separator();
        let columns = if ui.available_width() < 980. { 1 } else { 2 };
        ui.columns(columns, |cols| {
            if let Some(form) = data.forms(&mut cols[0], &self.text) {
                self.undo.add_undo(&self.text);
                self.text.clone_from(form);
            }
            data.table(
                &mut cols[columns - 1],
                &mut self.hide_spaces,
                (height - 282.).max(160.),
            );
        });
    }
}
impl Inspection {
    fn forms(&self, ui: &mut Ui, text: &str) -> Option<&String> {
        ui.strong("Normalization");
        let mut choice = None;
        for ((name, detail), form) in [
            ("NFC", "Compose"),
            ("NFD", "Decompose"),
            ("NFKC", "Compatibility · compose"),
            ("NFKD", "Compatibility · decompose"),
        ]
        .into_iter()
        .zip(&self.forms)
        {
            let changed = form != text;
            let fits = form.chars().count() <= 16_384;
            ui.horizontal_wrapped(|ui| {
                ui.label(egui::RichText::new(name).strong().color(if changed {
                    ui.visuals().hyperlink_color
                } else {
                    ui.visuals().text_color()
                }));
                ui.label(detail);
                ui.weak(format!("{} B", form.len()));
                view::copy(ui, "Copy", form);
                if ui
                    .add_enabled(changed && fits, egui::Button::new("Apply"))
                    .on_disabled_hover_text(if fits {
                        "Already in this normalization form"
                    } else {
                        "Exceeds the 16,384 character editor limit. Copy to keep the full result."
                    })
                    .clicked()
                {
                    choice = Some(form);
                }
            });
            ui.add(egui::Label::new(form).truncate())
                .on_hover_text(format!("{} code points", form.chars().count()));
        }
        choice
    }

    fn table(&self, ui: &mut Ui, hide_spaces: &mut bool, height: f32) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Code points");
            ui.checkbox(hide_spaces, "Hide spaces");
        });
        let index = if *hide_spaces {
            &self.non_space
        } else {
            &self.all
        };
        let widths = [0.23, 0.23, 0.30, 0.24];
        let width = ui.available_width() - ui.spacing().item_spacing.x * 4.;
        ui.horizontal(|ui| {
            for (name, w) in ["Character", "Code", "UTF-8 (hex)", "Script"]
                .into_iter()
                .zip(widths)
            {
                ui.add_sized(
                    [width * w, 24.],
                    egui::Label::new(egui::RichText::new(name).weak()).truncate(),
                );
            }
        });
        ui.spacing_mut().interact_size.y = 27.;
        egui::ScrollArea::vertical()
            .id_salt(*hide_spaces)
            .max_height(height)
            .show_rows(ui, 27., index.len(), |ui, range| {
                for &i in &index[range] {
                    let c = self.points[i];
                    let bytes = c
                        .encode_utf8(&mut [0; 4])
                        .as_bytes()
                        .iter()
                        .map(|b| format!("{b:02X}"))
                        .collect::<Vec<_>>()
                        .join(" ");
                    ui.horizontal(|ui| {
                        let fields = [
                            display(c),
                            format!("U+{:04X}", c as u32),
                            bytes,
                            c.script().full_name().to_owned(),
                        ];
                        for (j, (mut value, w)) in fields.into_iter().zip(widths).enumerate() {
                            let mut label = egui::RichText::new(&value);
                            if j == 1 || j == 2 {
                                label = label.monospace();
                            }
                            if j == 1 {
                                label = label.color(ui.visuals().hyperlink_color);
                            }
                            if j == 0 {
                                value = c.to_string();
                            }
                            if ui
                                .add_sized(
                                    [w * width, 27.],
                                    egui::Label::new(label)
                                        .sense(egui::Sense::click())
                                        .truncate()
                                        .halign(egui::Align::Min),
                                )
                                .on_hover_text(format!("Copy {value}"))
                                .clicked()
                            {
                                ui.ctx().copy_text(value);
                            }
                        }
                    });
                }
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn counts_and_phrases() {
        let r = report(
            "The quick fox. The quick quick fox.".into(),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!((r.words, r.unique, r.sentences), (7, 3, 2));
        assert!(r.phrases.contains(&("the quick".into(), 2)));
        assert_eq!(r.notes.len(), 1);
        assert_eq!(r.lengths, [(1, 3), (1, 4)]);
    }
    #[test]
    fn skip_plain_spaces_and_keep_invisible_characters() {
        let data = inspect("A  \u{200d}\t".to_owned(), &AtomicBool::new(false)).unwrap();
        assert_eq!(data.non_space, [0, 3, 4]);
        assert_eq!(display(data.points[3]), "ZWJ");
    }
    #[test]
    fn combining_marks_and_compatibility() {
        let r = inspect("e\u{301}①".into(), &AtomicBool::new(false)).unwrap();
        assert_eq!(r.graphemes, 2);
        assert_eq!(r.forms[0], "é①");
        assert_eq!(r.forms[2], "é1");
    }
}
