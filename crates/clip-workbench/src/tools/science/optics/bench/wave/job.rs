//! Coalesce fast pointer edits. Only the latest key may publish. Keep the
//! previous result visible and labeled while the replacement is computed.
use super::{
    process::{self, ResultSet},
    *,
};
use crate::BackgroundJobs;
use little_clip_core::jobs::task::{AsyncSlot, Task};
use std::time::{Duration, Instant};

#[derive(Clone, PartialEq)]
struct Key {
    settings: Settings,
    nm: f64,
    photo: Option<TextureId>,
    mask: Option<TextureId>,
    complex: Option<FieldId>,
    scene: Arc<[super::super::Part]>,
}

#[derive(Default)]
pub(super) struct Preview {
    desired: Option<Key>,
    completed: Option<Key>,
    pending: Option<AsyncSlot<Key, Result<ResultSet, String>>>,
    pub result: Option<Arc<ResultSet>>,
    pub error: Option<String>,
    settle: Option<Instant>,
    pub paused: bool,
    pub busy: bool,
    pub draft: bool,
}

impl Preview {
    pub fn suspend(&mut self) {
        self.pending = None;
        self.busy = false;
    }

    fn retire(&mut self, ctx: &egui::Context, key: &Key) {
        let Some((done, out)) = AsyncSlot::take_ready(&mut self.pending) else {
            return;
        };
        if done != *key {
            return;
        }
        self.completed = Some(done);
        match out.map_err(|e| e.to_string()).and_then(|x| x) {
            Ok(result) => {
                self.result = Some(Arc::new(result));
                self.error = None;
            }
            Err(msg) => self.error = Some(msg),
        }
        ctx.request_repaint();
    }

    pub fn tick(&mut self, ctx: &egui::Context, project: &Project, assets: Assets) {
        let s = &project.wave;
        let mut key = Key {
            settings: s.clone(),
            scene: assets.scene.clone(),
            nm: project.nm,
            photo: assets.photo.as_ref().map(|p| p.0),
            mask: assets.mask.as_ref().map(|p| p.0),
            complex: assets.complex.as_ref().map(|a| FieldId(Arc::downgrade(a))),
        };
        let now = Instant::now();
        if self.desired.as_ref() != Some(&key) {
            self.desired = Some(key.clone());
            self.settle = Some(now + Duration::from_millis(170));
            if self.error.take().is_some() {
                self.completed = None;
            }
        }
        let max = 256 / s.padding;
        self.draft =
            s.samples > max && s.input != Input::Complex && self.settle.is_some_and(|t| now < t);
        if self.draft {
            key.settings.samples = max;
            ctx.request_repaint_after(Duration::from_millis(50));
        }
        self.retire(ctx, &key);
        self.busy = self.completed.as_ref() != Some(&key);
        if self.paused || !self.busy {
            self.pending = None;
            return;
        }
        ctx.request_repaint_after(Duration::from_millis(18));
        if let Some(job) = &self.pending {
            if job.key == key || job.task.started_at.elapsed() < Duration::from_millis(28) {
                return;
            }
            self.pending = None;
        }
        let context = ctx.clone();
        let cache = self
            .result
            .as_ref()
            .map(|p| p.cache.clone())
            .unwrap_or_default();
        let settings = key.settings.clone();
        let nm = key.nm;
        let task = Task::start_unbounded(BackgroundJobs::global(), move |cancel| {
            let image = process::render(&context, &settings, &assets, nm, cache, cancel);
            context.request_repaint();
            image
        });
        self.pending = Some(AsyncSlot::new(key, task));
    }
}
