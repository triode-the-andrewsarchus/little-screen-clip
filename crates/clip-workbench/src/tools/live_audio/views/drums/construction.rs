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
type Job = AsyncSlot<Arc<Request>, Option<(Arc<Solution>, egui::ColorImage)>>;

struct Ready {
    request: Arc<Request>,
    solution: Arc<Solution>,
    image: egui::TextureHandle,
}

enum Status {
    Waiting(f64),
    Ready(Arc<Solution>),
    Error(String),
}
struct Choice {
    request: Arc<Request>,
    status: Status,
}

#[derive(Default)]
pub(super) struct Builder {
    pub plates: Plates,
    cache: VecDeque<Ready>,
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

    pub fn status(&self, ui: &mut egui::Ui, id: usize) {
        if let Some(error) = self.error(id) {
            ui.colored_label(ui.visuals().error_fg_color, error)
                .on_hover_text("The previous sound is still in use.");
        } else if self.pending(id) {
            ui.weak("Solving modes…")
                .on_hover_text("Playing the previous sound until the new plate is ready.");
        }
    }

    /// Compare side B without switching sides or queuing speculative work.
    pub fn lookup(&self, id: usize, p: Piece, d: &metalwork::Design) -> Option<&Arc<Solution>> {
        self.cache
            .iter()
            .find(|v| v.request.matches(p, d) && v.request.hats == (p.role(id) == HAT))
            .map(|v| &v.solution)
    }
    pub fn thumbnail(&self, id: usize) -> Option<egui::TextureId> {
        let s = self.plates.get(id)?;
        self.cache
            .iter()
            .find(|v| v.solution.serial == s.serial)
            .map(|v| v.image.id())
    }

    fn choose(&mut self, id: usize, p: Piece, d: Option<&metalwork::Design>, now: f64) {
        let Some(d) = d else {
            self.choices[id] = None;
            self.plates.set(id, None);
            return;
        };
        if self.choices[id]
            .as_ref()
            .is_some_and(|a| a.request.matches(p, d) && a.request.hats == (p.role(id) == HAT))
        {
            return;
        }
        let key = Request::new(p.role(id), p, d.clone());
        if let Some(i) = self.cache.iter().position(|v| *v.request == key)
            && let Some(built) = self.cache.remove(i)
        {
            self.choices[id] = Some(Choice {
                request: built.request.clone(),
                status: Status::Ready(built.solution.clone()),
            });
            self.cache.push_front(built);
        } else {
            // Leave the last complete sound and its matching motion live
            // until the replacement has actually finished.
            self.choices[id] = Some(Choice {
                request: Arc::new(key),
                status: Status::Waiting(now + DEBOUNCE),
            });
        }
    }

    fn remember(&mut self, v: Ready) {
        // Sliding a control on one instrument must not evict the
        // thumbnail or reusable basis of another live cymbal.
        if self.cache.len() == LIMIT
            && let Some(old) = self
                .cache
                .iter()
                .rposition(|entry| (0..N).all(|id| self.plates.serial(id) != entry.solution.serial))
        {
            self.cache.remove(old);
        }
        self.cache.push_front(v);
    }

    fn collect(&mut self, ctx: &egui::Context, now: f64) {
        let wanted =
            |key: &Arc<Request>| self.choices.iter().flatten().any(|c| *c.request == **key);
        if self.job.as_ref().is_some_and(|j| !wanted(&j.key)) {
            self.job = None;
        }
        let Some((key, result)) = AsyncSlot::take_ready(&mut self.job) else {
            return;
        };
        let result = result.map(|opt| {
            opt.map(|(solution, raster)| {
                let image = ctx.load_texture("kit cymbal", raster, egui::TextureOptions::LINEAR);
                self.remember(Ready {
                    request: key.clone(),
                    solution: solution.clone(),
                    image,
                });
                solution
            })
        });
        for choice in &mut self.choices {
            let Some(c) = choice.as_mut().filter(|c| *c.request == *key) else {
                continue;
            };
            c.status = match &result {
                Ok(Some(s)) => Status::Ready(s.clone()),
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
        preview: bool,
    ) {
        let now = ctx.input(|i| i.time);
        for (id, &piece) in kit.pieces.iter().enumerate() {
            if !metal(piece.role(id)) {
                self.choose(id, piece, None, now);
                continue;
            }
            let study = preview && selected == id;
            let draft;
            let recipe = if study && !designs.contains_key(&id) {
                draft = metalwork::Design::preview(piece.role(id), piece);
                Some(&draft)
            } else {
                designs.get(&id).filter(|d| study || d.enabled)
            };
            self.choose(id, piece, recipe.filter(|_| kit.has(id)), now);
        }
        self.collect(ctx, now);
        self.publish(designs);
        if self.job.is_none() {
            self.start_next(kit, selected, now);
        }
        if (0..N).any(|i| self.pending(i)) {
            ctx.request_repaint_after(std::time::Duration::from_millis(28));
        }
    }

    fn publish(&mut self, designs: &BTreeMap<usize, metalwork::Design>) {
        for (id, choice) in self.choices.iter().enumerate() {
            let Some(choice) = choice else {
                continue;
            };
            if !designs.get(&id).is_some_and(|d| d.enabled) {
                self.plates.set(id, None);
            } else if let Status::Ready(solution) = &choice.status
                && self.plates.serial(id) != solution.serial
            {
                self.plates.set(id, Some(solution.clone()));
            }
        }
    }

    fn start_next(&mut self, kit: &Kit, selected: usize, now: f64) {
        let next = std::iter::once(selected).chain(0..N).find(|&id| {
            self.choices[id]
                .as_ref()
                .is_some_and(|c| matches!(c.status,Status::Waiting(due) if now>=due))
        });
        if let Some(id) = next
            && let Some(choice) = &self.choices[id]
        {
            let q = choice.request.clone();
            let alloy = kit.pieces[id].material;
            self.job = Some(AsyncSlot::new(
                q.clone(),
                Task::start_unbounded(BackgroundJobs::global(), move |stop| {
                    let cancel = || stop.load(Relaxed);
                    let s = q.solve(&cancel)?;
                    let image = super::design::render(
                        s.top.profile,
                        alloy,
                        &s.top.sheet,
                        256,
                        true,
                        &cancel,
                    )?;
                    Some((Arc::new(s), image))
                }),
            ));
        }
    }
}

#[cfg(test)]
mod tests;
