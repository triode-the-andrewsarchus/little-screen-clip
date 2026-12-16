//! Coalesce interactive edits into a single cancellable background computation.
use crate::BackgroundJobs;
use little_clip_core::jobs::task::Task;
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

pub struct Cache<K, V> {
    pending: Option<(K, Task<Result<V, String>>)>,
    ready: Option<(K, Result<V, String>)>,
}
impl<K, V> Default for Cache<K, V> {
    fn default() -> Self {
        Self {
            pending: None,
            ready: None,
        }
    }
}
impl<K: PartialEq + Clone + Send + 'static, V: Send + 'static> Cache<K, V> {
    pub fn is_pending(&self) -> bool {
        self.pending.is_some()
    }
    pub fn cancel(&mut self) {
        self.pending = None;
    }
    /// Last successful value, only after work for the current request has settled.
    pub fn completed(&self) -> Option<&V> {
        if self.pending.is_some() {
            return None;
        }
        self.ready.as_ref()?.1.as_ref().ok()
    }
    pub fn updating(&self) -> Option<(&K, &V)> {
        self.pending.as_ref()?;
        let (key, result) = self.ready.as_ref()?;
        Some((key, result.as_ref().ok()?))
    }
    pub fn get(
        &mut self,
        ui: &mut egui::Ui,
        immediate: bool,
        key: K,
        run: fn(K, &AtomicBool) -> Result<V, String>,
    ) -> Option<&V> {
        if let Some((k, task)) = &self.pending
            && let Some(result) = task.poll()
        {
            if *k == key
                && !task.token.load(Ordering::Relaxed)
                && !matches!(result, Err(little_clip_core::JobError::QueueFull))
            {
                self.ready = Some((k.clone(), result.unwrap_or_else(|e| Err(e.to_string()))));
            }
            self.pending = None;
        }
        if let Some((k, task)) = &self.pending
            && *k != key
        {
            task.token.store(true, Ordering::Relaxed);
        }
        if immediate && self.ready.as_ref().is_none_or(|(k, _)| *k != key) {
            self.pending = None;
            self.ready = Some((key.clone(), run(key.clone(), &AtomicBool::new(false))));
        }
        if let Some((_, result)) = self.ready.as_ref().filter(|(k, _)| *k == key) {
            return match result {
                Ok(value) => Some(value),
                Err(error) => {
                    ui.colored_label(ui.visuals().error_fg_color, error);
                    None
                }
            };
        }
        if self.pending.is_none() {
            self.pending = Some((
                key.clone(),
                Task::start_unbounded(BackgroundJobs::global(), move |cancel| run(key, cancel)),
            ));
        }
        ui.ctx().request_repaint_after(Duration::from_millis(12));
        None
    }
}
