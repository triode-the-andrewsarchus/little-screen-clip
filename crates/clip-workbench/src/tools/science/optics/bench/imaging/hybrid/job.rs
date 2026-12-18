//! Separate ray quadrature, propagation to a given focus, and display.
//! Only the affected stages are recomputed when a parameter changes.
use super::super::super::plate::Progress;
use super::{
    Display, Photo,
    maps::Gallery,
    measure::{Bundle, Focus, OpticalKey},
};
use egui::{Context, TextureId};
use little_clip_core::jobs::task::AsyncSlot;
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

#[derive(PartialEq, Clone)]
pub(super) struct Key {
    pub optics: OpticalKey,
    pub z_mm: f64,
    pub display: Display,
    pub photo: Option<TextureId>,
}

pub(super) struct Report {
    pub bundle: Arc<Bundle>,
    pub focus: Arc<Focus>,
    // A cropped image comparison may fail even though the focus,
    // wavefront, and retrievable ray family are all valid.
    pub gallery: Result<Gallery, String>,
    pub display: Display,
}
impl Report {
    fn prepare(
        ctx: &Context,
        key: Key,
        photo: Option<Photo>,
        cache: Option<(Arc<Bundle>, Arc<Focus>)>,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let (bundle, focus) = match cache {
            Some((b, f)) if b.key == key.optics => (b, Some(f)),
            _ => (Arc::new(Bundle::acquire(key.optics, cancel)?), None),
        };
        let focus = match focus {
            Some(f) if f.z_mm == key.z_mm => f,
            _ => Arc::new(Focus::new(&bundle.pupil, key.z_mm)?),
        };
        if cancel.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let gallery = Gallery::prepare(
            ctx,
            key.display,
            &bundle,
            &focus,
            photo.as_ref().map(|p| p.1.as_ref()),
            cancel,
        );
        Ok(Self {
            bundle,
            focus,
            gallery,
            display: key.display,
        })
    }
}

pub(super) type Job = Delivery<Key, Arc<Report>>;

pub(super) struct Delivery<K, T> {
    pending: Option<AsyncSlot<K, Result<T, String>>>,
    completed: Option<K>,
    pub progress: Arc<Progress>,
    pub result: Option<T>,
    pub error: Option<String>,
}

impl<K, T> Default for Delivery<K, T> {
    fn default() -> Self {
        Self {
            pending: None,
            completed: None,
            progress: Arc::default(),
            result: None,
            error: None,
        }
    }
}

impl<K: Clone + PartialEq + Send + 'static, T: Send + 'static> Delivery<K, T> {
    pub fn suspend(&mut self) {
        self.pending = None;
    }

    pub fn update(
        &mut self,
        ctx: &Context,
        key: K,
        render: impl FnOnce(&Context, K, &Progress, &AtomicBool) -> Result<T, String> + Send + 'static,
    ) -> bool {
        if let Some((done, out)) = AsyncSlot::take_ready(&mut self.pending)
            && done == key
        {
            self.completed = Some(done);
            match out.map_err(|e| e.to_string()).and_then(|inner| inner) {
                Ok(report) => {
                    self.result = Some(report);
                    self.error = None;
                }
                Err(e) => self.error = Some(e),
            }
        }
        if self.completed.as_ref() == Some(&key) {
            self.pending = None;
            return true;
        }
        ctx.request_repaint_after(Duration::from_millis(25));
        if let Some(job) = &self.pending
            && (job.key == key || job.task.started_at.elapsed() < Duration::from_millis(60))
        {
            return false;
        }
        self.pending = None;
        self.progress = Arc::default();
        let progress = self.progress.clone();
        self.pending = Some(super::super::super::data::preview(
            ctx,
            key,
            move |ctx, key, cancel| render(ctx, key, &progress, cancel),
        ));
        false
    }
}

impl Job {
    pub fn tick(&mut self, ctx: &Context, key: Key, photo: Option<Photo>) -> bool {
        let cache = self
            .result
            .as_ref()
            .map(|r| (r.bundle.clone(), r.focus.clone()));
        self.update(ctx, key, move |ctx, next, _, cancel| {
            Report::prepare(ctx, next, photo, cache, cancel).map(Arc::new)
        })
    }
}
