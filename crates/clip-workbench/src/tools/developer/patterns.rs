use super::*;
use egui::{Color32, RichText};
use regex::RegexBuilder;
use std::ops::Range;
#[derive(Clone, PartialEq)]
struct Input {
    pattern: String,
    text: String,
    replacement: String,
    insensitive: bool,
    lines: bool,
}
pub(super) struct Patterns {
    input: Input,
    cache: Cache<Input, Matches>,
    swap: transform::Swap,
}
impl Default for Patterns {
    fn default() -> Self {
        Self {
            input: Input {
                pattern: r"(?P<key>\w+)=(\d+)".into(),
                text: "width=640 height=480\nchannels=3".into(),
                replacement: "$key: $2".into(),
                insensitive: false,
                lines: true,
            },
            cache: Default::default(),
            swap: Default::default(),
        }
    }
}
struct Matches {
    ranges: Vec<Range<usize>>,
    groups: Vec<String>,
    captures: Vec<Vec<Option<Range<usize>>>>,
    result: String,
}
fn run(input: Input, cancel: &AtomicBool) -> Result<Matches> {
    let re = RegexBuilder::new(&input.pattern)
        .case_insensitive(input.insensitive)
        .multi_line(input.lines)
        .size_limit(2_000_000)
        .build()
        .map_err(|e| e.to_string())?;
    let mut m = Matches {
        ranges: vec![],
        groups: re
            .capture_names()
            .enumerate()
            .skip(1)
            .take(32)
            .map(|(i, name)| name.map_or_else(|| format!("${i}"), String::from))
            .collect(),
        captures: vec![],
        result: String::new(),
    };
    let mut prev = 0;
    for cap in re.captures_iter(&input.text) {
        if m.ranges.len() >= 5000 || cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return Err("Narrow the expression to 5,000 matches or fewer".into());
        }
        let range = cap.get(0).unwrap().range();
        m.result.push_str(&input.text[prev..range.start]);
        // Check each capture before appending it. A short pattern such as
        // "$0$0" may expand to megabytes, while a long literal stays small.
        let mut overflow = false;
        regex_automata::util::interpolate::string(
            &input.replacement,
            |index, out| {
                if let Some(group) = cap.get(index) {
                    if out.len() + group.len() <= 4_000_000 {
                        out.push_str(group.as_str());
                    } else {
                        overflow = true;
                    }
                }
            },
            |name| re.capture_names().position(|n| n == Some(name)),
            &mut m.result,
        );
        if overflow || m.result.len() > 4_000_000 {
            return Err("Result exceeds 4 MB".into());
        }
        // Store offsets rather than duplicating potentially long or nested captures.
        m.captures.push(
            cap.iter()
                .skip(1)
                .take(m.groups.len())
                .map(|c| c.map(|matched| matched.range()))
                .collect(),
        );
        prev = range.end;
        m.ranges.push(range);
    }
    m.result.push_str(&input.text[prev..]);
    if m.result.len() > 4_000_000 {
        return Err("Result exceeds 4 MB".into());
    }
    Ok(m)
}

impl Matches {
    fn list(&self, ui: &mut Ui, text: &str) -> Option<Range<usize>> {
        let n = self.ranges.len();
        let count = if n == 1 {
            "1 match".into()
        } else {
            format!("{n} matches")
        };
        heading(ui, &count, |ui| {
            view::copy_action(ui, "Copy matches", n != 0, || {
                self.ranges
                    .iter()
                    .map(|r| &text[r.clone()])
                    .collect::<Vec<_>>()
                    .join("\n")
            });
            if ui.available_width() >= 132. {
                ui.weak("Byte offsets");
            }
        });
        let mut jump = None;
        let height = ui.available_height() * 0.43;
        ScrollArea::vertical()
            .id_salt("captures")
            .max_height(height)
            .auto_shrink([false, false])
            .show_rows(ui, 32., n, |ui, rows| {
                for row in rows {
                    let r = &self.ranges[row];
                    let groups = self
                        .groups
                        .iter()
                        .zip(&self.captures[row])
                        .filter_map(|(label, range)| {
                            range
                                .as_ref()
                                .map(|range| format!("{label} = {}", excerpt(&text[range.clone()])))
                        })
                        .collect::<Vec<_>>();
                    let label = format!(
                        "{}–{}    {}    {}",
                        r.start,
                        r.end,
                        excerpt(&text[r.clone()]),
                        groups.join("   ")
                    );
                    let response = ui.add_sized(
                        [ui.available_width(), 32.],
                        egui::Button::new(RichText::new(label).monospace())
                            .right_text("")
                            .truncate(),
                    );
                    if response.clicked() {
                        jump = Some(r.clone());
                    }
                    response.on_hover_ui(|ui| {
                        ui.strong("Click to select in test text");
                        ui.monospace(excerpt(&text[r.clone()]));
                        for group in groups {
                            ui.monospace(group);
                        }
                    });
                }
            });
        jump
    }
}

fn excerpt(s: &str) -> String {
    if s.is_empty() {
        return "∅".into();
    }
    let end = s.floor_char_boundary(120.min(s.len()));
    let mut value = s[..end]
        .replace('\n', "↵")
        .replace('\r', "")
        .replace('\t', "⇥");
    if end < s.len() {
        value.push('…');
    }
    value
}

impl Patterns {
    pub(super) fn show(&mut self, ui: &mut Ui, hand: Option<&str>) {
        let i = &mut self.input;
        ui.horizontal(|ui| {
            ui.add_sized([86., 30.], egui::Label::new("Pattern"));
            ui.add(
                TextEdit::singleline(&mut i.pattern)
                    .code_editor()
                    .desired_width((ui.available_width() - 270.).max(90.))
                    .char_limit(2048),
            );
            ui.checkbox(&mut i.insensitive, "Ignore case");
            ui.checkbox(&mut i.lines, "Multiline")
                .on_hover_text("Match ^ and $ at line boundaries");
        });
        ui.horizontal(|ui| {
            ui.add_sized([86., 30.], egui::Label::new("Replace"));
            ui.add(
                TextEdit::singleline(&mut i.replacement)
                    .code_editor()
                    .hint_text("$1, ${name}")
                    .char_limit(1024)
                    .desired_width(f32::INFINITY),
            );
        });
        ui.separator();
        ui.columns(2, |cols| {
            let [l, r] = cols else { return };
            heading(l, "Test text", |ui| {
                self.swap.restore(ui, &mut i.text);
                view::left_hand(ui, hand, &mut i.text, 1_000_000);
            });
            let matches = (!i.pattern.is_empty())
                .then(|| self.cache.get(r, false, i.clone(), run))
                .flatten();
            let Some(m) = matches else {
                highlight(l, &mut i.text, &[], None);
                return;
            };
            let jump = m.list(r, &i.text);
            highlight(l, &mut i.text, &m.ranges, jump);
            heading(r, "Replacement", |ui| {
                copy(ui, "Copy", &m.result);
                if primary(
                    ui,
                    "Apply",
                    m.result != i.text && m.result.chars().count() <= 1_000_000,
                ) {
                    self.swap.replace(&mut i.text, [0; 2], &m.result);
                }
            });
            code(r, &m.result, r.available_height());
        });
    }
}
fn highlight(ui: &mut Ui, text: &mut String, ranges: &[Range<usize>], jump: Option<Range<usize>>) {
    let old = text.clone();
    let mut layouter = |ui: &Ui, value: &dyn egui::TextBuffer, width: f32| {
        let mut job = egui::text::LayoutJob::default();
        job.wrap.max_width = width;
        let plain = egui::TextFormat {
            font_id: egui::TextStyle::Monospace.resolve(ui.style()),
            color: ui.visuals().text_color(),
            ..Default::default()
        };
        let mut at = 0;
        if value.as_str() == old {
            for (j, r) in ranges.iter().enumerate() {
                job.append(&old[at..r.start], 0., plain.clone());
                let background = if j % 2 == 0 {
                    Color32::from_rgb(119, 209, 242)
                } else {
                    Color32::from_rgb(255, 193, 98)
                };
                job.append(
                    &old[r.clone()],
                    0.,
                    egui::TextFormat {
                        background,
                        color: Color32::BLACK,
                        ..plain.clone()
                    },
                );
                at = r.end;
            }
        }
        job.append(&value.as_str()[at..], 0., plain);
        ui.fonts_mut(|fonts| fonts.layout_job(job))
    };
    let h = ui.available_height();
    ScrollArea::vertical()
        .id_salt(("editor", "Type or paste test text"))
        .max_height(h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let out = TextEdit::multiline(&mut *text)
                .code_editor()
                .desired_width(f32::INFINITY)
                .min_size(egui::vec2(0., h))
                .hint_text("Type or paste test text")
                .char_limit(1_000_000)
                .margin(9)
                .layouter(&mut layouter)
                .show(ui);
            if let Some(range) = jump
                && *text == old
            {
                let start = old[..range.start].chars().count();
                view::select_text(ui, out, start..start + old[range].chars().count());
            }
        });
}
#[test]
fn named_capture() {
    let p = Patterns::default();
    let m = run(p.input, &AtomicBool::new(false)).unwrap();
    assert_eq!(m.ranges.len(), 3);
    assert!(m.result.starts_with("width: 640"));
}

#[test]
fn capture_navigation_retains_offsets_past_the_first_hundred_matches() {
    let mut p = Patterns::default();
    p.input.text = "π=100\n".repeat(145);
    let text = p.input.text.clone();
    let m = run(p.input, &AtomicBool::new(false)).unwrap();
    assert_eq!(m.groups, ["key", "$2"]);
    assert_eq!(&text[m.ranges[144].clone()], "π=100");
    assert_eq!(&text[m.captures[144][0].clone().unwrap()], "π");
    assert_eq!(excerpt(""), "∅");
}

#[test]
fn replacement_limit_counts_actual_expansion() {
    let mut input = Patterns::default().input;
    input.text = "a".repeat(1_000_000);
    input.pattern = "(?P<all>.+)".into();
    input.replacement = "hello".into();
    let cancel = AtomicBool::new(false);
    assert_eq!(run(input.clone(), &cancel).unwrap().result, "hello");
    input.replacement = "$all$1$0${all}!".into();
    assert!(run(input, &cancel).is_err());
}
