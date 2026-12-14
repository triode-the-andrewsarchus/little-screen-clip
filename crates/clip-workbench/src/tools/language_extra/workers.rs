//! Optional offline helpers run outside the UI and receive text over stdin.
use super::{Cache, Ui, editor};
use little_clip_core::{CommandRequest, process::resolve_bundled_script};
use serde::{Deserialize, de::DeserializeOwned};
use std::{path::PathBuf, sync::atomic::AtomicBool, time::Duration};

pub(super) fn helper<T: DeserializeOwned>(
    kind: &str,
    args: &[&str],
    text: &str,
    cancel: &AtomicBool,
) -> Result<T, String> {
    let key = format!("LITTLE_CLIP_{}_PYTHON", kind.to_ascii_uppercase());
    let python = std::env::var_os(&key)
        .map(PathBuf::from)
        .or_else(|| {
            let path = PathBuf::from(std::env::var_os("HOME")?)
                .join(".local/share/little-screen-clip")
                .join(kind)
                .join("bin/python");
            path.is_file().then_some(path)
        })
        .unwrap_or_else(|| PathBuf::from("python3"));
    let script = resolve_bundled_script(format!("clip_{kind}.py"));
    if !script.is_absolute() || !script.is_file() {
        return Err(format!("Cannot locate the bundled {kind} helper."));
    }
    let output = CommandRequest::new(python)
        .arg("-I")
        .arg(script)
        .args(args.iter().copied())
        .env("OPENBLAS_NUM_THREADS", "1")
        .env("OMP_NUM_THREADS", "1")
        .stdin_bytes(text.as_bytes())
        .timeout(Duration::from_secs(45))
        .resource_limit(rustix::process::Resource::As, 4 << 30)
        .max_output_bytes(512 * 1024)
        .max_stderr_bytes(16 * 1024)
        .own_process_group()
        .die_with_parent()
        .run_cancellable(cancel)
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        let error = output.stderr_lossy();
        let last = error
            .lines()
            .next_back()
            .unwrap_or("Helper stopped before returning a result.");
        return Err(format!(
            "{last}\nChoose an installed Python environment with {key}."
        ));
    }
    if output.stdout_truncated {
        return Err("Output limit reached. Try a shorter passage.".into());
    }
    serde_json::from_slice(&output.stdout).map_err(|e| format!("Invalid {kind} result ({e})."))
}

#[derive(Deserialize)]
struct Scan {
    line: String,
    scan: String,
    syllables: Vec<Syllable>,
    foot: String,
    score: f64,
}
fn scan((verse, lang): (String, usize), cancel: &AtomicBool) -> Result<Vec<Scan>, String> {
    helper("prosodic", &[["en", "fi"][lang]], &verse, cancel)
}

#[derive(Default)]
pub(super) struct Scansion {
    text: String,
    language: usize,
    requested: bool,
    result: Cache<(String, usize), Vec<Scan>>,
}

#[derive(Deserialize)]
struct Syllable {
    text: String,
    ipa: String,
    word: usize,
    strong: bool,
    stressed: bool,
}

impl Scansion {
    fn editor(&mut self, ui: &mut Ui, height: f32, hand: Option<&str>) {
        let previous = self.language;
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut self.language, 0, "English");
            ui.selectable_value(&mut self.language, 1, "Finnish");
            ui.separator();
            if super::view::left_hand(ui, hand, &mut self.text, 5200) {
                self.requested = false;
            }
            if ui
                .add_enabled(!self.text.is_empty(), egui::Button::new("Clear"))
                .clicked()
            {
                self.text.clear();
                self.requested = false;
            }
            ui.weak("Up to 32 lines, 22 syllables per line");
        });
        let changed = editor(
            ui,
            &mut self.text,
            "Write or paste verse, one line at a time…",
            (height * 0.18).clamp(82., 166.),
            5200,
        );
        if changed || previous != self.language {
            self.requested = false;
        }
    }
    fn start(&mut self, ui: &mut Ui, shortcut: bool) {
        let pending = self.requested && self.result.is_pending();
        let ready = !self.text.trim().is_empty();
        ui.horizontal_wrapped(|ui| {
            if pending {
                if ui.button("Cancel").clicked() {
                    self.requested = false;
                }
                ui.spinner();
                ui.weak("Scanning with Prosodic…");
            } else if super::view::primary(ui, "Scan verse", ready) || ready && shortcut {
                self.result = Cache::default();
                self.requested = true;
            }
            if self.requested
                && let Some(lines) = self.result.completed()
            {
                super::view::copy_action(ui, "Copy scansion", true, || {
                    lines
                        .iter()
                        .map(|s| s.scan.as_str())
                        .collect::<Vec<_>>()
                        .join("\n")
                });
                ui.weak("Filled marks show strong beats or stressed syllables.");
                ui.colored_label(ui.visuals().warn_fg_color, "Amber marks a mismatch.");
            } else if ready && !pending {
                ui.weak("Ctrl+Enter");
            }
        });
        if !ready {
            let samples: &[(&str, &str)] = if self.language == 0 {
                &[
                    (
                        "Shall I compare thee to a summer’s day?\nThou art more lovely and more temperate.",
                        "Shakespeare · Sonnet 18",
                    ),
                    (
                        "The curfew tolls the knell of parting day,\nThe lowing herd wind slowly o’er the lea,",
                        "Thomas Gray · Elegy",
                    ),
                ]
            } else {
                &[("Mieleni minun tekevi\naivoni ajattelevi", "Kalevala")]
            };
            if let Some(verse) = super::examples(ui, "Scan a sample with Prosodic", samples) {
                self.text = verse.into();
                self.result = Cache::default();
                self.requested = true;
            }
        }
    }
    pub(super) fn show(&mut self, ui: &mut Ui, height: f32, hand: Option<&str>) {
        let shortcut = ui.input_mut(|i| i.consume_key(egui::Modifiers::COMMAND, egui::Key::Enter));
        self.editor(ui, height, hand);
        self.start(ui, shortcut);
        if !self.requested {
            self.result.cancel();
            return;
        }
        let pending = self.result.is_pending();
        let Some(lines) = self
            .result
            .get(ui, false, (self.text.clone(), self.language), scan)
        else {
            return;
        };
        if pending {
            ui.ctx().request_repaint();
        }
        for (i, line) in lines.iter().enumerate() {
            ui.push_id(i, |ui| line.chart(ui, i + 1));
        }
    }
}

impl Scan {
    fn chart(&self, ui: &mut Ui, index: usize) {
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.weak(index.to_string());
            ui.strong(&self.line);
            ui.weak(format!("{}  ·  {} syllables",self.foot,self.syllables.len()))
                .on_hover_text(format!("Prosodic penalty {:.1} for this reading. Lower scores indicate a closer fit to the meter.",self.score));
        });
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            let (rect, _) = ui.allocate_exact_size(egui::vec2(75., 86.), egui::Sense::hover());
            for (label, dy, help) in [
                (
                    "Meter",
                    44.,
                    "The pattern of strong and weak positions inferred by Prosodic.",
                ),
                ("Stress", 70., "Pronunciation stress on the syllable."),
            ] {
                let bounds = ui.painter().text(
                    rect.left_top() + egui::vec2(3., dy),
                    egui::Align2::LEFT_CENTER,
                    label,
                    egui::TextStyle::Body.resolve(ui.style()),
                    ui.visuals().text_color(),
                );
                ui.interact(bounds, ui.scope_id().with(label), egui::Sense::hover())
                    .on_hover_text(help);
            }
            let gap = 9.;
            let groups = self.syllables.chunk_by(|a, b| a.word == b.word);
            let gaps = groups.count().saturating_sub(1);
            let width = ((ui.available_width() - gap * gaps as f32 - 4.)
                / self.syllables.len().max(1) as f32)
                .clamp(38., 104.);
            egui::ScrollArea::horizontal()
                .id_salt("feet")
                .auto_shrink([false, true])
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for word in self.syllables.chunk_by(|a, b| a.word == b.word) {
                            egui::Frame::NONE
                                .fill(ui.visuals().faint_bg_color)
                                .corner_radius(5.)
                                .show(ui, |ui| {
                                    ui.spacing_mut().item_spacing.x = 0.;
                                    for slot in word {
                                        slot.draw(ui, width);
                                    }
                                });
                        }
                    });
                });
        });
    }
}
impl Syllable {
    fn draw(&self, ui: &mut Ui, min_width: f32) {
        let mismatch = self.strong != self.stressed;
        let color = if mismatch {
            ui.visuals().warn_fg_color
        } else {
            ui.visuals().hyperlink_color
        };
        let galley = ui.painter().layout_no_wrap(
            self.text.clone(),
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().strong_text_color(),
        );
        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(min_width.max(galley.size().x + 14.), 86.),
            egui::Sense::hover(),
        );
        let shade = if mismatch {
            color.gamma_multiply(0.13)
        } else {
            egui::Color32::TRANSPARENT
        };
        let fill = if response.hovered() {
            ui.visuals().widgets.hovered.bg_fill
        } else {
            shade
        };
        ui.painter().rect_filled(rect, 4., fill);
        ui.painter().galley(
            rect.center_top() + egui::vec2(0., 16.) - galley.size() * 0.5,
            galley,
            color,
        );
        for (dy, strong) in [(44., self.strong), (70., self.stressed)] {
            let at = rect.center_top() + egui::vec2(0., dy);
            if strong {
                ui.painter().circle_filled(at, 6., color);
            } else {
                ui.painter().circle_stroke(
                    at,
                    4.,
                    egui::Stroke::new(1.4, ui.visuals().weak_text_color()),
                );
            }
        }
        response.on_hover_text(format!(
            "{}  /{}/\n{} position, {} syllable",
            self.text,
            self.ipa,
            if self.strong { "Strong" } else { "Weak" },
            if self.stressed {
                "stressed"
            } else {
                "unstressed"
            }
        ));
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires Prosodic and NLTK punkt_tab"]
    fn shakespeare() {
        let lines = scan(
            ("Shall I compare thee to a summer’s day?".into(), 0),
            &AtomicBool::new(false),
        )
        .unwrap();
        assert_eq!(lines[0].foot, "iambic");
        let slots = &lines[0].syllables;
        assert_eq!(slots.len(), 10);
        assert!(
            slots
                .iter()
                .enumerate()
                .all(|(i, s)| s.strong == (i % 2 == 1))
        );
        assert_eq!(slots[2].word, slots[3].word);
        assert_eq!(slots[7].word, slots[8].word);
        assert_ne!(slots[7].word, slots[6].word);
        assert_eq!(slots[5].text, "to");
        assert!(!slots[5].stressed);
    }

    #[test]
    #[ignore = "requires Prosodic and NLTK punkt_tab"]
    fn finnish() {
        let lines = scan(("Mieleni minun tekevi".into(), 1), &AtomicBool::new(false)).unwrap();
        assert_eq!(lines[0].syllables.len(), 8);
    }
}
