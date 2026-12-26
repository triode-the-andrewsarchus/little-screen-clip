//! Drive actions for visible sidebar rows. Device discovery belongs to Mounts.
use super::*;
use crate::ui_appearance::WorkbenchColors;

impl Drives {
    pub(super) fn saved_catalog_menu(
        &mut self,
        ui: &mut Ui,
        catalog: &Catalog,
        open: &mut Option<PathBuf>,
    ) {
        ui.small(catalog_description(catalog));
        if let Some(path) = &catalog.mount {
            if ui.button("Open saved catalog").clicked() {
                *open = Some(path.clone());
                ui.close();
            }
            if ui.button("Unmount saved catalog").clicked() {
                self.send(DriveRequest::UnmountCatalog {
                    catalog: catalog.id.clone(),
                });
                ui.close();
            }
        } else if ui.button("Mount saved catalog").clicked() {
            self.send(DriveRequest::MountCatalog {
                catalog: catalog.id.clone(),
            });
            ui.close();
        }
    }
}
impl FileManager {
    pub(in crate::file_manager) fn drive_context_menu(&mut self, ui: &mut Ui, entry: &MountEntry) {
        let drive = self
            .drives
            .status
            .drives
            .iter()
            .find(|d| entry.device_path.as_ref() == Some(&d.device))
            .cloned();
        if let Some(drive) = drive
            && let Some(open) = self.drives.menu(ui, &drive)
        {
            self.navigate(open, Navigation::New);
        }
    }
    pub(in crate::file_manager) fn ram_mount_ui(
        &mut self,
        ui: &mut Ui,
        index: usize,
        colors: WorkbenchColors,
    ) -> Option<PathBuf> {
        let mut open = None;
        let session = self.drives.status.ram[index].clone();
        let label = self
            .drives
            .status
            .drives
            .iter()
            .find(|d| d.id == session.drive)
            .map_or(session.drive.as_str(), |d| d.label.as_str());
        let title = format!(
            "RAM: {label}{}",
            if session.connected { "" } else { " (offline)" }
        );
        let response = self.virtual_mount_row(
            ui,
            ("ram-session", &session.id),
            &title,
            Some(&ram_pending_label(&session)),
            Some(&session.path),
            colors,
        );
        if response.clicked() && session.browsable() {
            open = Some(session.path.clone());
        }

        response
            .on_hover_text(ram_description(&session))
            .context_menu(|ui| {
                ui.set_width((ui.ctx().content_rect().width() - 32.0).clamp(0.0, 400.0));
                ui.small(ram_description(&session));
                if let Some(error) = &self.drives.status.ram_pending_error {
                    ui.label(format!("Pending changes unavailable: {error}"));
                }
                if ui
                    .add_enabled(session.browsable(), egui::Button::new("Open"))
                    .clicked()
                {
                    open = Some(session.path.clone());
                    ui.close();
                }
                if ui
                    .add_enabled(
                        session.connected,
                        egui::Button::new("Flush pending changes to drive"),
                    )
                    .clicked()
                {
                    self.drives.send(DriveRequest::FlushRam {
                        session: session.id.clone(),
                    });
                    ui.close();
                }
                if ui.button("Save RAM copy elsewhere…").clicked() {
                    self.drives.dialog = Some(Dialog::Path {
                        error: None,
                        title: "Save RAM copy elsewhere".into(),
                        text: String::new(),
                        action: PathAction::SaveRam {
                            session: session.id.clone(),
                        },
                    });
                    ui.close();
                }
                if ui.button("Discard RAM copy…").clicked() {
                    self.drives.dialog = Some(Dialog::Discard(session.id.clone()));
                    ui.close();
                }
            });

        open
    }

    pub(in crate::file_manager) fn catalog_mount_ui(
        &mut self,
        ui: &mut Ui,
        index: usize,
        colors: WorkbenchColors,
    ) -> Option<PathBuf> {
        let mut open = None;
        let catalog = self.drives.status.catalogs[index].clone();
        let response = self.virtual_mount_row(
            ui,
            ("saved-catalog", &catalog.id),
            &format!("Catalog: {}", catalog.label),
            None,
            catalog.mount.as_deref(),
            colors,
        );
        if response.clicked() {
            if let Some(path) = &catalog.mount {
                open = Some(path.clone());
            } else {
                self.drives.send(DriveRequest::MountCatalog {
                    catalog: catalog.id.clone(),
                });
            }
        }
        response
            .on_hover_text(catalog_description(&catalog))
            .context_menu(|ui| {
                ui.set_width((ui.ctx().content_rect().width() - 32.0).clamp(0.0, 400.0));

                self.drives.saved_catalog_menu(ui, &catalog, &mut open);
            });
        open
    }
    pub(in crate::file_manager) fn eject_managed_drive(&mut self, entry: &MountEntry) -> bool {
        let Some(drive) = self
            .drives
            .status
            .drives
            .iter()
            .find(|d| Some(&d.device) == entry.device_path.as_ref())
        else {
            return false;
        };
        // Pairs are paginated. Only the daemon can determine what must be flushed.
        if drive.mount != entry.mount_point || drive.ambiguous {
            self.drives.notice = Some((
                "Drive identity or mount changed. Refresh before ejecting.".into(),
                true,
            ));
        } else {
            self.drives.send(DriveRequest::Eject {
                drive: drive.id.clone(),
            });
        }
        true
    }
}
