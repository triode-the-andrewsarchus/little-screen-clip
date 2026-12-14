//! Offline writing, pronunciation, text inspection and optional local language helpers.
mod analysis;
mod lexicon;
mod workers;
use super::cache::Cache;
use egui::{TextEdit, Ui};

pub(super) const TABS: &[&str] = &[
    "Text analysis",
    "Word finder",
    "Sounds",
    "Scansion",
    "Unicode",
    "Word explorer",
    "Translate",
];

#[derive(Default)]
pub(super) struct State {
    analysis: analysis::Analysis,
    finder: lexicon::Finder,
    sounds: lexicon::Browser,
    explorer: lexicon::Browser,
    scansion: workers::Scansion,
    unicode: analysis::Inspector,
    translation: workers::Translation,
}
impl State {
    pub(super) fn show(&mut self, ui: &mut Ui, index: usize) {
        ui.push_id(("language_extra", index), |ui| {
            let height = ui.available_height();
            egui::ScrollArea::vertical()
                .auto_shrink([false, false])
                .show(ui, |ui| match index {
                    0 => self.analysis.show(ui, height),
                    1 => self.finder.show(ui, height),
                    2 => self.sounds.show(ui, true),
                    3 => self.scansion.show(ui),
                    4 => self.unicode.show(ui, height),
                    5 => self.explorer.show(ui, false),
                    6 => self.translation.show(ui, height),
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
fn copy(ui: &mut Ui, title: &str, text: &str) {
    if ui
        .add_enabled(!text.is_empty(), egui::Button::new(title))
        .clicked()
    {
        ui.ctx().copy_text(text.to_owned());
    }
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
