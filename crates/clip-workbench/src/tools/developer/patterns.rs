use super::*;
use egui::{Color32, RichText};
use regex::RegexBuilder;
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
        }
    }
}
struct Matches {
    ranges: Vec<std::ops::Range<usize>>,
    captures: Vec<String>,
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
        if input.replacement.len().saturating_mul(range.len().max(1)) > 4_000_000 {
            return Err("Replacement too large".into());
        }
        cap.expand(&input.replacement, &mut m.result);
        if m.result.len() > 4_000_000 {
            return Err("Result exceeds 4 MB".into());
        }
        if m.captures.len() < 100 {
            let labels = re
                .capture_names()
                .enumerate()
                .take(32)
                .filter_map(|(i, name)| {
                    cap.get(i).map(|s| {
                        format!(
                            "{} = {}",
                            name.map_or_else(|| i.to_string(), String::from),
                            s.as_str().chars().take(100).collect::<String>()
                        )
                    })
                })
                .collect::<Vec<_>>();
            m.captures.push(format!(
                "{}–{}   {}",
                range.start,
                range.end,
                labels.join("   ")
            ));
        }
        prev = range.end;
        m.ranges.push(range);
    }
    m.result.push_str(&input.text[prev..]);
    Ok(m)
}
impl Patterns {
    pub(super) fn show(&mut self, ui: &mut Ui) {
        let i = &mut self.input;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Pattern");
            ui.add(
                TextEdit::singleline(&mut i.pattern)
                    .code_editor()
                    .desired_width((ui.available_width() - 270.).max(180.))
                    .char_limit(2048),
            );
            ui.checkbox(&mut i.insensitive, "Ignore case");
            ui.checkbox(&mut i.lines, "Multiline");
        });
        ui.horizontal(|ui| {
            ui.label("Replace");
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
            let [left, right] = cols else {
                return;
            };
            left.strong("Test text");
            editor(
                left,
                &mut i.text,
                (left.available_height() * 0.44).max(80.),
                "Type or paste test text",
            );
            if i.pattern.is_empty() {
                return;
            }
            let Some(m) = self.cache.get(right, false, i.clone(), run) else {
                return;
            };
            left.strong(format!("{} matches", m.ranges.len()));
            let mut job = egui::text::LayoutJob::default();
            let mut at = 0;
            let plain = egui::TextFormat {
                font_id: egui::TextStyle::Monospace.resolve(left.style()),
                color: left.visuals().text_color(),
                ..Default::default()
            };
            for (j, r) in m.ranges.iter().enumerate() {
                job.append(&i.text[at..r.start], 0., plain.clone());
                let color = if j % 2 == 0 {
                    Color32::from_rgb(119, 209, 242)
                } else {
                    Color32::from_rgb(255, 193, 98)
                };
                job.append(
                    &i.text[r.clone()],
                    0.,
                    egui::TextFormat {
                        background: color,
                        color: Color32::BLACK,
                        ..plain.clone()
                    },
                );
                at = r.end;
            }
            job.append(&i.text[at..], 0., plain);
            ScrollArea::vertical()
                .id_salt("highlight")
                .show(left, |ui| {
                    ui.label(job);
                });
            right.strong("Captures · byte offsets");
            ScrollArea::both()
                .max_height(right.available_height() * 0.45)
                .id_salt("captures")
                .auto_shrink([false, false])
                .show(right, |ui| {
                    for s in &m.captures {
                        ui.label(RichText::new(s).monospace());
                    }
                });
            if m.ranges.len() > 100 {
                right.weak("First 100 matches");
            }
            output(right, "Replacement", &m.result);
        });
    }
}
#[test]
fn named_capture() {
    let p = Patterns::default();
    let m = run(p.input, &AtomicBool::new(false)).unwrap();
    assert_eq!(m.ranges.len(), 3);
    assert!(m.result.starts_with("width: 640"));
}
