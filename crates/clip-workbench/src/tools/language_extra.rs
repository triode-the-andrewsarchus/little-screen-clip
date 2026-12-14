//! Offline writing, pronunciation, text inspection and optional local language helpers.
mod analysis;
mod lexicon;
mod translation;
mod workers;
use super::{cache::Cache, view};
use egui::{TextEdit, Ui};

pub(super) const TABS: &[&str] = &[
    "Text analysis",
    "Word finder",
    "Scansion",
    "Unicode",
    "Translate",
];

#[derive(Default)]
pub(super) struct State {
    analysis: analysis::Analysis,
    finder: lexicon::Finder,
    scansion: workers::Scansion,
    unicode: analysis::Inspector,
    translation: translation::Translation,
}
impl State {
    pub(super) fn take_lookup(&mut self) -> Option<String> {
        self.finder.lookup.take()
    }
    pub(super) fn show(&mut self, ui: &mut Ui, index: usize, hand: Option<&str>) {
        ui.push_id(("language_extra", index), |ui| {
            let height = ui.available_height();
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| match index {
                    0 => self.analysis.show(ui, height, hand),
                    1 => self.finder.show(ui, height),
                    2 => self.scansion.show(ui, height, hand),
                    3 => self.unicode.show(ui, height, hand),
                    4 => self.translation.show(ui, height, hand),
                    _ => unreachable!("language tab index"),
                });
        });
    }
}
fn editor(ui: &mut Ui, text: &mut String, hint: &str, height: f32, limit: usize) -> bool {
    egui::ScrollArea::vertical()
        .id_salt(hint)
        .max_height(height)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.add(
                TextEdit::multiline(text)
                    .desired_width(f32::INFINITY)
                    .desired_rows(3)
                    .min_size(egui::vec2(0., height - 10.))
                    .hint_text(hint)
                    .char_limit(limit),
            )
            .changed()
        })
        .inner
}
fn text_actions(ui: &mut Ui, hand: Option<&str>, text: &mut String, limit: usize) {
    ui.horizontal_wrapped(|ui| {
        view::left_hand(ui, hand, text, limit);
        view::copy(ui, "Copy text", text);
        if ui
            .add_enabled(!text.is_empty(), egui::Button::new("Clear"))
            .clicked()
        {
            text.clear();
        }
    });
}

/// Keep sample text out of the editor until the reader chooses to use it.
fn examples<'a>(ui: &mut Ui, title: &str, choices: &[(&'a str, &str)]) -> Option<&'a str> {
    ui.add_space(12.);
    ui.strong(title);
    ui.add_space(4.);
    let mut picked = None;
    egui::Grid::new("sample_inputs")
        .spacing(egui::vec2(14., 9.))
        .show(ui, |ui| {
            for &(sample, description) in choices {
                if ui.button(sample).clicked() {
                    picked = Some(sample);
                }
                ui.weak(description);
                ui.end_row();
            }
        });
    picked
}
fn panel(ui: &mut Ui, title: &str, body: impl FnOnce(&mut Ui)) {
    egui::Frame::group(ui.style())
        .inner_margin(10)
        .show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.strong(title);
            ui.add_space(4.);
            body(ui);
        });
}
