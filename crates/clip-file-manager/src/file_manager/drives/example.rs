//! The guide renders the real Jobs window without polling or submitting IPC.
use super::*;
use clip_ui::buttons::ButtonRole;
use little_clip_core::palette::AppPalette;

impl Drives {
    pub(in crate::file_manager) fn reset_example(&mut self) {
        self.status.conflicts = vec![DriveConflict {
            id: "notes".into(),
            pair: "sample".into(),
            path: "notes.txt".into(),
            portable: "notes.portable.txt".into(),
            local: "notes.local.txt".into(),
            message: "Both copies changed. Review the saved variants before acknowledging.".into(),
            complete: true,
            resolved: false,
        }];
        self.notice = None;
        self.open_details();
    }

    pub(in crate::file_manager) fn example_ui(
        &mut self,
        ui: &mut Ui,
        path: &std::path::Path,
        palette: &AppPalette,
    ) {
        ui.horizontal(|ui| {
            if ui
                .add(ButtonRole::Secondary.button("Jobs…", palette))
                .clicked()
            {
                self.open_details();
            }
            if ui
                .add(ButtonRole::Secondary.button("Reset example", palette))
                .clicked()
            {
                self.reset_example();
            }
        });
        if let Some((message, _)) = &self.notice {
            ui.label(message);
        }
        self.windows(ui.ctx(), path, palette);
        for (_, request) in self.queue.drain(..) {
            let message = match request {
                DriveRequest::Resolve { conflict } => {
                    self.status.conflicts.retain(|item| item.id != conflict);
                    "Acknowledged. Both sample files are still available."
                }
                _ => "Storage measurement is unavailable in this example.",
            };
            self.notice = Some((message.into(), false));
        }
    }
}
