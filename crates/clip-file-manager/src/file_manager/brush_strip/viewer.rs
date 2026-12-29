//! Inspect presets on demand. The strip and focused reader use the same stroke renderer.
use super::*;
use little_clip_core::{BackgroundJobs, ImageThumbnail, jobs::task::Task, palette::AppPalette};
use std::time::Duration;

pub(in crate::file_manager) struct Viewer {
    library: Arc<BrushLibrary>,
    index: usize,
    ink: [u8; 3],
    overlap: bool,
    request: Option<Task<Option<ImageThumbnail>>>,
    texture: Option<egui::TextureHandle>,
    error: Option<String>,
}

impl Viewer {
    pub fn load(path: &Path, token: &AtomicBool) -> Result<Self, String> {
        let library = little_clip_core::brushes::load_brush_library(path, 256, token)?;
        if library.brushes.is_empty() {
            return Err("No readable brush presets".into());
        }
        Ok(Self {
            library: Arc::new(library),
            index: 0,
            ink: [61, 131, 200],
            overlap: false,
            request: None,
            texture: None,
            error: None,
        })
    }

    fn request(&mut self) {
        let stroke = StrokeRequest {
            library: self.library.clone(),
            index: self.index,
            width: 1024,
            height: 384,
            fg_rgb: self.ink,
            overlap: self.overlap.then_some([self.ink, [218, 112, 76]]),
        };
        self.texture = None;
        self.error = None;
        self.request = Some(Task::start(
            BackgroundJobs::global(),
            Duration::from_secs(8),
            move |_| stroke.render().image,
        ));
    }

    fn poll(&mut self, ctx: &egui::Context) {
        let Some(task) = &self.request else { return };
        let Some(done) = task.poll() else {
            ctx.request_repaint_after(Duration::from_millis(20));
            return;
        };
        self.request = None;
        match done {
            Ok(Some(image)) => {
                self.texture = Some(super::super::shelf::preview::upload_texture(
                    ctx,
                    "brush-stroke",
                    &image,
                    egui::TextureOptions::LINEAR,
                ))
            }
            Ok(None) => self.error = Some("Cannot render brush".into()),
            Err(e) => self.error = Some(e.to_string()),
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, close: &mut bool, palette: &AppPalette) {
        let before = (self.index, self.ink, self.overlap);
        let lib = &self.library;
        crate::shell::StudioShell::new("Brush library", Icon::Brush, palette, close).render_header(
            ui,
            |ui| {
                ui.label(format!(
                    "{} · {} of {} presets",
                    lib.format.label(),
                    lib.brushes.len(),
                    lib.total_count
                ));
            },
        );
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(self.index > 0, egui::Button::new("Previous"))
                .clicked()
            {
                self.index -= 1;
            }
            egui::ComboBox::from_id_salt("preset")
                .selected_text(&lib.brushes[self.index].name)
                .show_ui(ui, |ui| {
                    for (i, brush) in lib.brushes.iter().enumerate() {
                        ui.selectable_value(
                            &mut self.index,
                            i,
                            format!("{}  {}", i + 1, brush.name),
                        );
                    }
                });
            if ui
                .add_enabled(
                    self.index + 1 < lib.brushes.len(),
                    egui::Button::new("Next"),
                )
                .clicked()
            {
                self.index += 1;
            }
            ui.color_edit_button_srgb(&mut self.ink);
            ui.toggle_value(&mut self.overlap, "Overlap");
        });
        ui.weak(&lib.brushes[self.index].detail);
        if before != (self.index, self.ink, self.overlap)
            || (self.texture.is_none() && self.error.is_none() && self.request.is_none())
        {
            self.request();
        }
        self.poll(ui.ctx());
        if let Some(texture) = &self.texture {
            ui.add(
                egui::Image::new(texture)
                    .fit_to_exact_size(ui.available_size())
                    .maintain_aspect_ratio(true),
            );
        } else if let Some(error) = &self.error {
            ui.label(error);
            if ui.button("Retry").clicked() {
                self.request();
            }
        } else {
            ui.spinner();
        }
    }
}

#[test]
fn preset_selection_renders_the_requested_tip() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("tips.gih");
    let mut hose = b"Hose\n2 ncells:2 dim:1 rank0:2 sel0:incremental\n".to_vec();
    for name in [b'A', b'B'] {
        for value in [30u32, 2, 4, 4, 1] {
            hose.extend(value.to_be_bytes());
        }
        hose.extend(b"GIMP");
        hose.extend(15u32.to_be_bytes());
        hose.extend([name, 0]);
        hose.extend([180; 16]);
    }
    std::fs::write(&path, hose).unwrap();
    let mut viewer = Viewer::load(&path, &AtomicBool::new(false)).unwrap();
    assert_eq!(viewer.library.brushes.len(), 2);
    viewer.index = 1;
    viewer.request();
    assert!(viewer.request.is_some());
}
