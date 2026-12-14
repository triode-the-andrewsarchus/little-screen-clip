use super::{Cache, Ui, copy, editor, panel};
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
}
struct Report {
    words: usize,
    unique: usize,
    sentences: usize,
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
        syllables: syllable_count,
        graphemes: text.graphemes(true).count(),
        frequency: ranked(frequency, 1),
        phrases: ranked(phrases, 2),
        notes,
    })
}
impl Analysis {
    pub(super) fn show(&mut self, ui: &mut Ui, height: f32) {
        ui.horizontal_wrapped(|ui|{
            ui.strong("Writing desk");
            if ui.button("Example").clicked(){self.text="When the tide turns, the harbor wakes. When the tide turns, the the boats drift home.\nThe end result is a very unique sound.".into();}
            copy(ui,"Copy",&self.text);
            if ui.button("Clear").clicked(){self.text.clear();}
        });
        ui.columns(2,|cols|{
            editor(&mut cols[0],&mut self.text,"Write or paste a passage…",(height-56.).max(230.),65536);
            let ui=&mut cols[1];
            let Some(r)=self.data.get(ui,false,self.text.clone(),report)else{return;};
            panel(ui,"Counts",|ui|{
                ui.horizontal_wrapped(|ui|{
                    for (n,unit) in [(r.words,"words"),(r.unique,"distinct"),(r.sentences,"sentences"),(r.graphemes,"characters")]{
                        ui.strong(n.to_string());ui.label(unit);ui.add_space(6.);
                    }
                });
                if r.words>0{
                    let w=r.words as f64;
                    let avg=w/r.sentences as f64;
                    let syll=r.syllables as f64/w;
                    ui.label(format!("{avg:.1} words per sentence   ·   {:.0} s at 220 wpm",(w*60./220.).ceil()));
                    ui.label(format!("Reading ease {:.1}   ·   US grade {:.1}",206.835-1.015*avg-84.6*syll,0.39*avg+11.8*syll-15.59));
                    ui.weak("Flesch estimates use English vowel groups. Each line ends a sentence.");
                }
            });
            ui.horizontal_wrapped(|ui|{
                ui.selectable_value(&mut self.view,0,format!("Checks ({})",r.notes.len()));
                ui.selectable_value(&mut self.view,1,"Frequency");
                ui.selectable_value(&mut self.view,2,"Repeated phrases");
            });
            if self.view==0{
                if r.notes.is_empty(){ui.weak("Checks highlight doubles, spacing, long sentences and common redundancies.");}
                egui::ScrollArea::vertical().max_height((height-300.).max(150.)).show_rows(ui,ui.spacing().interact_size.y,r.notes.len(),|ui,range|{
                    for (line,note) in &r.notes[range]{
                        ui.horizontal(|ui|{ui.weak(format!("Line {line}"));ui.add(egui::Label::new(note).truncate());});
                    }
                });
            }else{
                let items=if self.view==1{&r.frequency}else{&r.phrases};
                let Some((_,peak))=items.first()else{ui.weak("No matches.");return;};
                egui::ScrollArea::vertical().max_height((height-300.).max(150.)).show_rows(ui,ui.spacing().interact_size.y,items.len(),|ui,range|{
                    for (word,n) in &items[range]{
                        ui.horizontal(|ui|{
                            ui.add(egui::ProgressBar::new(*n as f32/ *peak as f32).desired_width(112.).text(n.to_string()));
                            ui.add(egui::Label::new(word).truncate());
                        });
                    }
                });
            }
        });
    }
}
#[derive(Default)]
pub(super) struct Inspector {
    text: String,
    cache: Cache<String, Inspection>,
}
struct Inspection {
    forms: [String; 4],
    points: Vec<char>,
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
        _ => c.escape_debug().to_string(),
    }
}
impl Inspector {
    pub(super) fn show(&mut self, ui: &mut Ui, height: f32) {
        ui.horizontal_wrapped(|ui| {
            ui.strong("Inspect Unicode");
            if ui.button("Example").clicked() {
                self.text = "Cafe\u{301}  ﬁ  ①  👩‍💻".into();
            }
            copy(ui, "Copy text", &self.text);
            if ui.button("Clear").clicked() {
                self.text.clear();
            }
        });
        editor(
            ui,
            &mut self.text,
            "Paste text to compare normalization forms…",
            105.,
            16384,
        );
        let Some(data) = self.cache.get(ui, false, self.text.clone(), inspect) else {
            return;
        };
        ui.horizontal_wrapped(|ui| {
            ui.label(format!(
                "{} grapheme clusters   ·   {} code points   ·   {} UTF-8 bytes",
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
        ui.columns(2,|cols|{
            panel(&mut cols[0],"Normalization",|ui|{
                for (name,form) in ["NFC","NFD","NFKC","NFKD"].into_iter().zip(&data.forms){
                    ui.horizontal_wrapped(|ui|{
                        ui.strong(name);
                        ui.label(format!("{} bytes",form.len()));
                        if form==&self.text {ui.weak("Unchanged");}
                        else if ui.button("Apply").clicked(){self.text.clone_from(form);}
                        copy(ui,"Copy",form);
                    });
                    ui.add(egui::Label::new(form).truncate());
                }
                ui.weak("NFC composes and NFD decomposes. NFKC and NFKD also fold compatible forms such as ligatures.");
            });
            panel(&mut cols[1],"Code point   ·   Script   ·   UTF-8",|ui|{
                egui::ScrollArea::vertical().max_height((height-255.).max(170.)).show_rows(ui,ui.spacing().interact_size.y,data.points.len(),|ui,range|{
                    for &c in &data.points[range]{
                        ui.horizontal(|ui|{
                            copy(ui,&format!("U+{:04X}",c as u32),&c.to_string());
                            ui.label(c.script().full_name());
                            ui.monospace(format!("{:02X?}",c.encode_utf8(&mut [0;4]).as_bytes()));
                            ui.label(display(c));
                        });
                    }
                });
            });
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
    }
    #[test]
    fn combining_marks_and_compatibility() {
        let r = inspect("e\u{301}①".into(), &AtomicBool::new(false)).unwrap();
        assert_eq!(r.graphemes, 2);
        assert_eq!(r.forms[0], "é①");
        assert_eq!(r.forms[2], "é1");
    }
}
