use little_clip_core::audio::TrackerPreview;

/// Shows the passive arrangement excerpt for Audio Studio and focused Canvas audio.
pub fn show_tracker_preview(ui: &mut egui::Ui, preview: &TrackerPreview) {
    ui.collapsing("Tracker patterns and instruments", |ui| {
        if !preview.orders.is_empty() {
            let order = preview
                .orders
                .iter()
                .map(u16::to_string)
                .collect::<Vec<_>>()
                .join(" · ");
            ui.label(format!("Pattern order: {order}"));
        }
        let id = ui.make_persistent_id("tracker-pattern");
        let mut selected = ui.data(|data| data.get_temp::<usize>(id)).unwrap_or(0);
        if !preview.patterns.is_empty() {
            selected = selected.min(preview.patterns.len() - 1);
            egui::ComboBox::from_id_salt(id)
                .selected_text(format!("Pattern {}", preview.patterns[selected].index))
                .show_ui(ui, |ui| {
                    for (index, pattern) in preview.patterns.iter().enumerate() {
                        ui.selectable_value(
                            &mut selected,
                            index,
                            format!("Pattern {}", pattern.index),
                        );
                    }
                });
            ui.data_mut(|data| data.insert_temp(id, selected));
            let pattern = &preview.patterns[selected];
            ui.weak(format!(
                "Showing {} of {} rows",
                pattern.rows.len(),
                pattern.row_count
            ));
            egui::ScrollArea::horizontal()
                .id_salt("tracker-rows")
                .show(ui, |ui| {
                    ui.monospace(pattern.grid(pattern.rows.len(), pattern.channel_count));
                });
        }
        if !preview.voices.is_empty() {
            ui.separator();
            egui::ScrollArea::vertical()
                .id_salt("tracker-instruments")
                .max_height(130.0)
                .show(ui, |ui| {
                    for voice in &preview.voices {
                        let name = if voice.name.is_empty() {
                            "Unnamed"
                        } else {
                            &voice.name
                        };
                        ui.label(format!("{} {:02X} · {name}", voice.kind, voice.number));
                    }
                });
        }
    });
}
