//! Bounded, asynchronous imports for optical artifacts. Layouts carry
//! configuration only. Files are chosen explicitly in each session.
pub(super) mod media;
use crate::{BackgroundJobs, tools::file_input::choose_file};
use egui::{Context, Ui};
use little_clip_core::{file_source::read_file_snapshot, jobs::task::Task};
use std::{
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::Duration,
};

/// Map linear detector values to display bytes. Never change the samples
/// used for measurement or a subsequent optical calculation.
pub(super) fn display_rgb(
    source: &image::Rgb32FImage,
    encode: impl Fn(f32) -> u8 + Copy,
    cancel: &AtomicBool,
) -> Option<image::RgbaImage> {
    let mut rgba = image::RgbaImage::new(source.width(), source.height());
    for (input, output) in source.rows().zip(rgba.rows_mut()) {
        if cancel.load(std::sync::atomic::Ordering::Relaxed) {
            return None;
        }
        for (pixel, target) in input.zip(output) {
            let [r, g, b] = pixel.0.map(encode);
            *target = image::Rgba([r, g, b, 255]);
        }
    }
    Some(rgba)
}

pub(super) fn tiff(image: &image::Rgb32FImage) -> Result<Vec<u8>, String> {
    let mut cursor = std::io::Cursor::new(Vec::new());
    image
        .write_with_encoder(image::codecs::tiff::TiffEncoder::new(&mut cursor))
        .map_err(|e| e.to_string())?;
    Ok(cursor.into_inner())
}

pub(super) struct Import<T> {
    path: String,
    task: Option<Task<Result<Option<T>, String>>>,
    pub error: Option<String>,
}
impl<T> Default for Import<T> {
    fn default() -> Self {
        Self {
            path: String::new(),
            task: None,
            error: None,
        }
    }
}

impl<T: Send + 'static> Import<T> {
    pub fn busy(&self) -> bool {
        self.task.is_some()
    }
    pub fn generate(
        &mut self,
        make: impl FnOnce(&AtomicBool) -> Result<T, String> + Send + 'static,
    ) {
        self.select(move |cancel| make(cancel).map(Some));
    }

    pub fn select(
        &mut self,
        load: impl FnOnce(&AtomicBool) -> Result<Option<T>, String> + Send + 'static,
    ) {
        self.error = None;
        self.task = Some(Task::start_unbounded(BackgroundJobs::global(), load));
    }

    pub fn button(
        &mut self,
        ui: &mut Ui,
        title: &'static str,
        limit: usize,
        decode: impl FnOnce(&Path, &[u8], &AtomicBool) -> Result<T, String> + Send + 'static,
    ) {
        let chooser = clip_studios::ui_ext::is_zenity_available();
        if !chooser {
            ui.add(egui::TextEdit::singleline(&mut self.path).hint_text("Optical file path"));
        }
        if ui
            .add_enabled(
                self.task.is_none() && (chooser || !self.path.is_empty()),
                egui::Button::new(title),
            )
            .clicked()
        {
            let path = (!chooser).then(|| PathBuf::from(self.path.trim()));
            self.start(path, title, limit, decode);
        }
        if self.task.is_some() {
            ui.spinner();
        }
        if let Some(msg) = &self.error {
            ui.colored_label(ui.visuals().warn_fg_color, msg);
        }
    }
    pub fn start(
        &mut self,
        path: Option<PathBuf>,
        title: &'static str,
        limit: usize,
        decode: impl FnOnce(&Path, &[u8], &AtomicBool) -> Result<T, String> + Send + 'static,
    ) {
        self.select(move |cancel| {
            let selected = path.map_or_else(
                || choose_file(&[&format!("--title={title}")], cancel),
                |path| Ok(Some(path)),
            )?;
            selected
                .map(|path| {
                    let bytes = read_file_snapshot(&path, limit).map_err(|e| e.to_string())?;
                    decode(&path, &bytes, cancel)
                })
                .transpose()
        });
    }
    pub fn poll(&mut self, ctx: &Context) -> Option<T> {
        let Some(done) = self.task.as_ref()?.poll() else {
            ctx.request_repaint_after(Duration::from_millis(30));
            return None;
        };
        self.task = None;
        match done.map_err(|e| e.to_string()).and_then(|result| result) {
            Ok(v) => v,
            Err(msg) => {
                self.error = Some(msg);
                None
            }
        }
    }
}

/// Keep the key used by the worker and the delivery slot identical. Each
/// owner still decides when it may display a preview for an older gesture.
pub(super) fn preview<K, T>(
    ctx: &Context,
    key: K,
    render: impl FnOnce(&Context, K, &AtomicBool) -> Result<T, String> + Send + 'static,
) -> little_clip_core::jobs::task::AsyncSlot<K, Result<T, String>>
where
    K: Clone + Send + 'static,
    T: Send + 'static,
{
    use little_clip_core::jobs::task::AsyncSlot;
    let next = key.clone();
    let context = ctx.clone();
    let task = Task::start_unbounded(BackgroundJobs::global(), move |cancel| {
        let result = render(&context, next, cancel);
        context.request_repaint();
        result
    });
    AsyncSlot::new(key, task)
}
