//! Separate ray quadrature, propagation to a given focus, and display.
//! Only the affected stages are recomputed when a parameter changes.
use super::{
    Display, Photo,
    maps::Gallery,
    measure::{Bundle, Focus, OpticalKey},
};
use crate::BackgroundJobs;
use egui::{Context, TextureId};
use little_clip_core::jobs::task::{AsyncSlot, Task};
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
    pub gallery: Gallery,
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
        )?;
        Ok(Self {
            bundle,
            focus,
            gallery,
            display: key.display,
        })
    }
}

#[derive(Default)]
pub(super) struct Job {
    pending: Option<AsyncSlot<Key, Result<Report, String>>>,
    completed: Option<Key>,
    pub result: Option<Arc<Report>>,
    pub error: Option<String>,
}

impl Job {
    pub fn suspend(&mut self) {
        self.pending = None;
    }

    pub fn tick(&mut self, ctx: &Context, key: Key, photo: Option<Photo>) -> bool {
        if let Some((done, out)) = AsyncSlot::take_ready(&mut self.pending)
            && done == key
        {
            self.completed = Some(done);
            match out.map_err(|e| e.to_string()).and_then(|inner| inner) {
                Ok(report) => {
                    self.result = Some(Arc::new(report));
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
        let next = key.clone();
        let cache = self
            .result
            .as_ref()
            .map(|r| (r.bundle.clone(), r.focus.clone()));
        let ctx = ctx.clone();
        let task = Task::start_unbounded(BackgroundJobs::global(), move |cancel| {
            let report = Report::prepare(&ctx, next, photo, cache, cancel);
            ctx.request_repaint();
            report
        });
        self.pending = Some(AsyncSlot::new(key, task));
        false
    }
}
