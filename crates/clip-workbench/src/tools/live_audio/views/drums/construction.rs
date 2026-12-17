//! Coalesce edits on the UI thread and solve one distinct blank at a
//! time. The mixer only receives immutable, finished modal banks.
use super::{
    model::*,
    surface::construction::{Plates, Request, Solution},
};
use crate::BackgroundJobs;
use little_clip_core::jobs::{
    JobError,
    task::{AsyncSlot, Task},
};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Arc, atomic::Ordering::Relaxed},
};

// Enough for both sides of a full kit, including the extra crash.
const LIMIT: usize = 12;
const DEBOUNCE: f64 = 0.18;
type Job = AsyncSlot<Arc<Request>, Option<Arc<Solution>>>;

enum Status {
    Waiting(f64),
    Playing,
    Error(String),
}
struct Choice {
    request: Arc<Request>,
    status: Status,
}

#[derive(Default)]
pub(super) struct Builder {
    pub plates: Plates,
    cache: VecDeque<(Arc<Request>, Arc<Solution>)>,
    choices: [Option<Choice>; N],
    job: Option<Job>,
}

impl Builder {
    pub fn stop(&mut self) {
        self.job = None;
    }

    pub fn pending(&self, slot: usize) -> bool {
        matches!(
            self.choices[slot].as_ref().map(|c| &c.status),
            Some(Status::Waiting(_))
        )
    }
    pub fn error(&self, slot: usize) -> Option<&str> {
        match &self.choices[slot].as_ref()?.status {
            Status::Error(e) => Some(e),
            _ => None,
        }
    }

    /// Compare side B without switching sides or queuing speculative work.
    pub fn lookup(&self, id: usize, p: Piece, d: &metalwork::Design) -> Option<&Arc<Solution>> {
        self.cache
            .iter()
            .find(|(q, _)| q.matches(p, d) && q.hats == (id == HAT))
            .map(|(_, s)| s)
    }

    fn choose(&mut self, id: usize, p: Piece, d: Option<&metalwork::Design>, now: f64) {
        let Some(d) = d.filter(|d| d.enabled) else {
            self.choices[id] = None;
            self.plates.set(id, None);
            return;
        };
        if self.choices[id]
            .as_ref()
            .is_some_and(|a| a.request.matches(p, d))
        {
            return;
        }
        let key = Request::new(id, p, d.clone());
        if let Some(i) = self.cache.iter().position(|(q, _)| **q == key)
            && let Some((request, solution)) = self.cache.remove(i)
        {
            self.plates.set(id, Some(solution.clone()));
            self.choices[id] = Some(Choice {
                request: request.clone(),
                status: Status::Playing,
            });
            self.cache.push_front((request, solution));
        } else {
            // Leave the last complete sound and its matching motion live
            // until the replacement has actually finished.
            self.choices[id] = Some(Choice {
                request: Arc::new(key),
                status: Status::Waiting(now + DEBOUNCE),
            });
        }
    }

    fn collect(&mut self, now: f64) {
        let wanted =
            |key: &Arc<Request>| self.choices.iter().flatten().any(|c| *c.request == **key);
        if self.job.as_ref().is_some_and(|j| !wanted(&j.key)) {
            self.job = None;
        }
        let Some((key, result)) = AsyncSlot::take_ready(&mut self.job) else {
            return;
        };
        if let Ok(Some(s)) = &result {
            self.cache.push_front((key.clone(), s.clone()));
            self.cache.truncate(LIMIT);
        }
        for (id, choice) in self.choices.iter_mut().enumerate() {
            let Some(c) = choice.as_mut().filter(|c| *c.request == *key) else {
                continue;
            };
            c.status = match &result {
                Ok(Some(s)) => {
                    self.plates.set(id, Some(s.clone()));
                    Status::Playing
                }
                Ok(None) => Status::Error("Unstable blank. Reduce cuts or hammer depth.".into()),
                Err(JobError::QueueFull) => Status::Waiting(now + 0.15),
                Err(e) => Status::Error(e.to_string()),
            };
        }
    }

    pub fn update(
        &mut self,
        ctx: &egui::Context,
        kit: &Kit,
        designs: &BTreeMap<usize, metalwork::Design>,
        selected: usize,
    ) {
        let now = ctx.input(|i| i.time);
        for (id, &piece) in kit.pieces.iter().enumerate().filter(|(id, _)| metal(*id)) {
            self.choose(id, piece, designs.get(&id).filter(|_| kit.has(id)), now);
        }
        self.collect(now);
        let next = std::iter::once(selected)
            .chain(0..N)
            .filter_map(|id| self.choices[id].as_ref())
            .find(|c| matches!(c.status,Status::Waiting(due) if now>=due));
        if let Some(choice) = next
            && self.job.is_none()
        {
            let q = choice.request.clone();
            self.job = Some(AsyncSlot::new(
                q.clone(),
                Task::start_unbounded(BackgroundJobs::global(), move |stop| {
                    q.solve(&|| stop.load(Relaxed)).map(Arc::new)
                }),
            ));
        }
        if (0..N).any(|i| self.pending(i)) {
            ctx.request_repaint_after(std::time::Duration::from_millis(28));
        }
    }
}

#[cfg(test)]
mod tests;
