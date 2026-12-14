use super::*;

/// Keeps one reversible transformation separate from the text widget's typing
/// history. Reversing also restores the data format and direction.
#[derive(Default)]
pub(super) struct Swap(Option<(String, usize, usize)>);
impl Swap {
    pub(super) fn source(
        &mut self,
        ui: &mut Ui,
        label: &str,
        hint: &str,
        text: &mut String,
        modes: [usize; 2],
        hand: Option<&str>,
    ) -> Option<(usize, usize)> {
        let mut restored = None;
        heading(ui, label, |ui| {
            if ui
                .add_enabled(!text.is_empty(), egui::Button::new("Clear"))
                .clicked()
            {
                self.replace(text, modes, "");
            }
            restored = self.restore(ui, text);
            view::left_hand(ui, hand, text, 1_000_000);
            if !text.is_empty() && ui.available_width() > 110. {
                ui.weak(format!("{} bytes", text.len()));
            }
        });
        editor(ui, text, ui.available_height(), hint);
        restored
    }

    pub(super) fn replace(&mut self, text: &mut String, modes: [usize; 2], new: &str) {
        self.0 = Some((std::mem::replace(text, new.into()), modes[0], modes[1]));
    }
    pub(super) fn restore(&mut self, ui: &mut Ui, text: &mut String) -> Option<(usize, usize)> {
        if self.0.is_some() && ui.button("Restore input").clicked() {
            let (last, from, to) = self.0.take()?;
            *text = last;
            return Some((from, to));
        }
        None
    }
}

pub(super) fn example(ui: &mut Ui, title: &str, before: &str, after: &str) -> bool {
    let mut load = false;
    panel(ui, |ui| {
        heading(ui, &format!("Example · {title}"), |ui| {
            load = primary(ui, "Try example", true);
        });
        ui.add_space(4.);
        ui.monospace(before);
        ui.separator();
        ui.label(
            egui::RichText::new(after)
                .monospace()
                .color(ui.visuals().hyperlink_color),
        );
    });
    load
}
