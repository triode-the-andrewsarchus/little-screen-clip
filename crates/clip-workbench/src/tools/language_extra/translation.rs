//! Direct, local translation pairs. The input and copied output stay in
//! logical Unicode order even when the display reads right to left.
mod rtl;

use super::{Cache, Ui, panel, workers::helper};
use crate::tools::view;
use egui::{Align, Button, ComboBox, FontId, Key, Modifiers, ScrollArea, TextEdit};
use serde::Deserialize;
use std::sync::atomic::AtomicBool;

#[derive(Deserialize)]
struct Pack {
    id: String,
    source: String,
    target: String,
    size: u64,
}
fn list(_: (), cancel: &AtomicBool) -> Result<Vec<Pack>, String> {
    let mut packs: Vec<Pack> = helper("translate", &[], "", cancel)?;
    packs.sort_by(|a, b| (&a.source, &a.target).cmp(&(&b.source, &b.target)));
    Ok(packs)
}
fn translate((text, id): (String, String), cancel: &AtomicBool) -> Result<String, String> {
    helper("translate", &[&id], &text, cancel)
}
fn reverse(packs: &[Pack], p: &Pack) -> Option<usize> {
    packs
        .iter()
        .position(|other| other.source == p.target && other.target == p.source)
}

fn pair_for(packs: &[Pack], source: &str, target: &str) -> usize {
    packs
        .iter()
        .position(|p| p.source == source && p.target == target)
        .or_else(|| {
            packs
                .iter()
                .position(|p| p.source == source && p.target == "English")
        })
        .or_else(|| packs.iter().position(|p| p.source == source))
        .unwrap_or(0)
}

fn right_to_left(language: &str) -> bool {
    matches!(language, "Arabic" | "Urdu")
}

fn languages(ui: &mut Ui, packs: &[Pack], index: usize, from: bool) -> usize {
    let p = &packs[index];
    let mut selected = index;
    ComboBox::from_id_salt(("translation", from))
        .width(173.)
        .height(462.)
        .selected_text(if from { &p.source } else { &p.target })
        .show_ui(ui, |ui| {
            ui.spacing_mut().interact_size.y = 27.;
            ui.spacing_mut().item_spacing.y = 2.;
            if from {
                for same in packs.chunk_by(|a, b| a.source == b.source) {
                    let source = &same[0].source;
                    if ui.selectable_label(source == &p.source, source).clicked() {
                        selected = pair_for(packs, source, &p.target);
                    }
                }
            } else {
                for (i, pack) in packs
                    .iter()
                    .enumerate()
                    .filter(|(_, q)| q.source == p.source)
                {
                    ui.selectable_value(&mut selected, i, &pack.target);
                }
            }
        })
        .response
        .on_hover_text(if from {
            "Source language"
        } else {
            "Installed translations for this language"
        });
    selected
}

fn input(ui: &mut Ui, source: &mut String, height: f32, rtl: bool) -> bool {
    ScrollArea::vertical()
        .id_salt("translate_edit")
        .max_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            let font = if rtl && !source.is_empty() {
                rtl::arabic_font()
            } else {
                FontId::proportional(21.)
            };
            let mut shape = |ui: &Ui, text: &dyn egui::TextBuffer, width: f32| {
                rtl::layout(ui, text.as_str(), width)
            };
            let edit = TextEdit::multiline(source)
                .hint_text("Write or paste text…")
                .font(font)
                .margin(13)
                .desired_width(f32::INFINITY)
                .min_size(egui::vec2(0., height - 2.))
                .char_limit(8192);
            if rtl {
                rtl::edit(ui, edit.layouter(&mut shape))
            } else {
                ui.add(edit).changed()
            }
        })
        .inner
}

fn setup(ui: &mut Ui) {
    panel(ui, "Install a local language pair", |ui| {
        ui.label(
            "Set up the translation environment, then run the installer from the project folder.",
        );
        view::copy(
            ui,
            "Copy setup command",
            "python3 scripts/install_workbench_models.py translate --languages es",
        );
        ui.weak("This installs Spanish and English in both directions. Omit --languages es to install all pairs.");
        view::copy(
            ui,
            "Copy directory",
            "~/.local/share/little-screen-clip/translate/models",
        );
    });
}

#[derive(Default)]
pub(super) struct Translation {
    packs: Cache<(), Vec<Pack>>,
    selected: String,
    document: Document,
}

#[derive(Default)]
struct Document {
    source: String,
    // A query exists only between an explicit submission and the next edit.
    output: Option<Cache<(String, String), String>>,
}

impl Translation {
    pub(super) fn show(&mut self, ui: &mut Ui, height: f32, hand: Option<&str>) {
        let Some(packs) = self
            .packs
            .get(ui, false, (), list)
            .filter(|packs| !packs.is_empty())
        else {
            if self.packs.is_pending() {
                ui.spinner();
                return;
            }
            setup(ui);
            if ui.button("Refresh packs").clicked() {
                self.packs = Cache::default();
            }
            return;
        };
        let current = packs
            .iter()
            .position(|p| p.id == self.selected)
            .unwrap_or_else(|| pair_for(packs, "English", "Spanish"));
        let pair = self.document.show(ui, height, packs, current);
        self.selected = packs[pair].id.clone();
        if self.document.status(ui, &packs[pair], packs.len(), hand) {
            self.document.output = None;
            self.packs = Cache::default();
        }
    }
}

impl Document {
    fn status(&mut self, ui: &mut Ui, pack: &Pack, count: usize, hand: Option<&str>) -> bool {
        ui.add_space(4.);
        ui.horizontal_wrapped(|ui| {
            if super::view::left_hand(ui, hand, &mut self.source, 8192) {
                self.output = None;
            }
            ui.weak(format!("{} / 8192", self.source.chars().count()));
            ui.separator();
            ui.weak("Ctrl+Enter to translate");
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                let refresh = ui.button("Refresh packs").clicked();
                ui.weak(format!("Offline  ·  {count} directions"))
                    .on_hover_text(format!(
                        "{} → {}  ·  {:.0} MiB",
                        pack.source,
                        pack.target,
                        pack.size as f64 / 1048576.
                    ));
                refresh
            })
            .inner
        })
        .inner
    }

    fn submit(&mut self, ui: &mut Ui) {
        let shortcut = ui.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::Enter));
        let ready = !self.source.trim().is_empty();
        if self.output.as_ref().is_some_and(Cache::is_pending) {
            if ui.button("Cancel").clicked() {
                self.output = None;
            }
        } else if view::primary(ui, "Translate", ready) || ready && shortcut {
            self.output = Some(Cache::default());
        }
        if ui
            .add_enabled(!self.source.is_empty(), Button::new("Clear"))
            .clicked()
        {
            self.source.clear();
            self.output = None;
        }
    }

    fn show(&mut self, ui: &mut Ui, height: f32, packs: &[Pack], current: usize) -> usize {
        let pack = &packs[current];
        let back = reverse(packs, pack);
        let h = (height - 106.).max(130.);
        ui.columns(2, |cols| {
            let mut selection = current;
            let mut swap = false;
            let mut again = false;
            cols[0].horizontal_wrapped(|ui| {
                selection = languages(ui, packs, current, true);
                self.submit(ui);
                swap = ui
                    .add_enabled(back.is_some(), Button::new("⇄ Swap"))
                    .on_hover_text("Reverse the direction and use the translation as input")
                    .on_disabled_hover_text("The reverse pack is not installed")
                    .clicked();
            });
            cols[0].add_space(4.);
            if input(
                &mut cols[0],
                &mut self.source,
                h,
                right_to_left(&pack.source),
            ) {
                self.output = None;
            }
            let text = self.output.as_ref().and_then(Cache::completed);
            cols[1].horizontal_wrapped(|ui| {
                let to = languages(ui, packs, current, false);
                if to != current {
                    selection = to;
                }
                view::copy(ui, "Copy", text.map_or("", String::as_str));
                again = ui
                    .add_enabled(
                        text.is_some() && back.is_some(),
                        Button::new("Translate back"),
                    )
                    .clicked();
            });
            if (swap || again)
                && let Some(index) = back
            {
                selection = index;
                if let Some(value) = text {
                    self.source.clone_from(value);
                }
            }
            if selection != current {
                self.output = again.then(Cache::default);
            }
            if selection == current {
                self.output(&mut cols[1], pack, h);
            }
            selection
        })
    }

    fn output(&mut self, ui: &mut Ui, pack: &Pack, height: f32) {
        ui.add_space(4.);
        egui::Frame::new()
            .fill(ui.visuals().faint_bg_color)
            .inner_margin(13)
            .corner_radius(5)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.set_min_height(height - 26.);
                let Some(cache) = &mut self.output else {
                    return;
                };
                let key = (self.source.clone(), pack.id.clone());
                let was_pending = cache.is_pending();
                let Some(text) = cache.get(ui, false, key, translate) else {
                    if cache.is_pending() {
                        ui.horizontal(|ui| {
                            ui.spinner();
                            ui.weak("Translating locally…");
                        });
                    }
                    return;
                };
                if was_pending {
                    ui.ctx().request_repaint();
                }
                ScrollArea::vertical()
                    .id_salt("translated")
                    .max_height(height - 26.)
                    .show(ui, |ui| {
                        if right_to_left(&pack.target) {
                            rtl::display(ui, text);
                        } else {
                            ui.add(
                                egui::Label::new(egui::RichText::new(text).size(21.))
                                    .wrap()
                                    .selectable(true),
                            );
                        }
                    });
            });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direction_picker_handles_defaults_reverse_and_partial_sets() {
        let packs = [
            ("Arabic", "English"),
            ("English", "French"),
            ("English", "Spanish"),
            ("French", "English"),
            ("Spanish", "English"),
        ]
        .map(|(source, target)| Pack {
            id: format!("{source}-{target}"),
            source: source.into(),
            target: target.into(),
            size: 0,
        });
        assert_eq!(pair_for(&packs, "English", "Spanish"), 2);
        assert_eq!(reverse(&packs, &packs[2]), Some(4));
        assert_eq!(pair_for(&packs, "French", "Spanish"), 3);
        assert_eq!(reverse(&packs, &packs[0]), None);
        assert_eq!(pair_for(&packs[..2], "English", "Spanish"), 1);
    }
    #[test]
    #[ignore = "requires all eleven installed bidirectional translation packs"]
    fn installed_language_directions_translate_without_tokenizer_markers() {
        let cancel = AtomicBool::new(false);
        let packs = list((), &cancel).unwrap();
        for lang in [
            "Arabic",
            "Bengali",
            "Chinese",
            "French",
            "German",
            "Hindi",
            "Indonesian",
            "Portuguese",
            "Russian",
            "Spanish",
            "Urdu",
        ] {
            let p = &packs[pair_for(&packs, "English", lang)];
            assert_eq!(p.target, lang);
            let other = &packs[reverse(&packs, p).unwrap()];
            let text = translate(("I love music.".into(), p.id.clone()), &cancel).unwrap();
            assert!(!text.is_empty() && !text.contains('▁'), "{lang}: {text}");
            let back = translate((text, other.id.clone()), &cancel).unwrap();
            assert!(
                back.to_lowercase().contains("music") && !back.contains('▁'),
                "{lang}: {back}"
            );
        }
    }
    #[test]
    #[ignore = "requires local en_es model"]
    fn english_to_spanish() {
        let cancel = AtomicBool::new(false);
        let pack = list((), &cancel)
            .unwrap()
            .into_iter()
            .find(|p| p.source == "English" && p.target == "Spanish")
            .unwrap();
        let result = translate(("Hello world!".into(), pack.id), &cancel).unwrap();
        assert!(result.to_lowercase().contains("hola"));
    }
}
