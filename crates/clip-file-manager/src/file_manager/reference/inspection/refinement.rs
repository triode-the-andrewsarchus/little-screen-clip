//! Cancellable redraws for inspectors which keep an interactive view over
//! already-decoded data. A pending frame belongs to exactly one set of controls.
use egui::{ColorImage, TextureHandle, Ui};
use little_clip_core::{
    BackgroundJobs, ImageThumbnail,
    jobs::{
        JobError,
        task::{AsyncSlot, Task},
    },
};
use std::{
    sync::{LazyLock, atomic::AtomicBool},
    time::Duration,
};

static JOBS: LazyLock<BackgroundJobs> = LazyLock::new(|| BackgroundJobs::new(2, 6));

pub(super) struct Frame<K> {
    pub current: Option<K>,
    pub started: f64,
    delay: f64,
    pending: Option<AsyncSlot<K, Result<ColorImage, String>>>,
    pub shown: Option<(K, TextureHandle)>,
    pub error: Option<String>,
}

impl<K> Default for Frame<K> {
    fn default() -> Self {
        Self {
            current: None,
            started: 0.,
            delay: 0.045,
            pending: None,
            shown: None,
            error: None,
        }
    }
}

impl<K: Copy + PartialEq> Frame<K> {
    /// Interactive cuts through a resident volume need to follow the cursor
    /// while it moves. Expensive document redraws still wait for a pause.
    pub fn live() -> Self {
        Self {
            delay: 0.,
            ..Self::default()
        }
    }

    pub fn updating(&self) -> bool {
        self.current != self.shown.as_ref().map(|x| x.0) && self.error.is_none()
    }

    pub fn update(
        &mut self,
        ui: &Ui,
        view: K,
        options: egui::TextureOptions,
        render: impl FnOnce(&AtomicBool) -> Result<ImageThumbnail, String> + Send + 'static,
    ) {
        let now = ui.input(|i| i.time);
        if self.current != Some(view) {
            self.started = now;
            self.current = Some(view);
            self.pending = None;
            self.error = None;
        }
        if !self.updating() {
            return;
        }
        ui.ctx().request_repaint_after(Duration::from_millis(24));
        if now - self.started < self.delay {
            return;
        }
        self.pending.get_or_insert_with(|| {
            AsyncSlot::new(
                view,
                Task::start(&JOBS, Duration::from_secs(10), move |cancel| {
                    let image = render(cancel)?;
                    Ok(ColorImage::from_rgba_premultiplied(
                        [image.width as usize, image.height as usize],
                        &image.premultiplied_rgba,
                    ))
                }),
            )
        });
        if let Some((key, result)) = AsyncSlot::take_ready(&mut self.pending) {
            match result {
                Ok(Ok(image)) => {
                    self.shown = Some((
                        key,
                        ui.ctx().load_texture("Inspector frame", image, options),
                    ))
                }
                Err(JobError::QueueFull) => self.started = now,
                Ok(Err(e)) => self.error = Some(e),
                Err(e) => self.error = Some(e.to_string()),
            }
        }
    }
}
