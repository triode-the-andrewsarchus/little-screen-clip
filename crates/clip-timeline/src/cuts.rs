//! Audacity stores removed material as a wave clip inside the surviving
//! sequence. A splice is relative to the first sample, before any trims.
use crate::{Clip, MAX_TIME};
use serde::{Deserialize, Serialize};

/// Keep native save recursion comfortably inside the JSON depth limit.
pub(crate) const MAX_DEPTH: usize = 24;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CutLine {
    /// Splice position in the parent's original, unstretched recording.
    pub at: f64,
    parent_stretch: f64,
    /// Hidden regions have no active timeline identity or absolute position.
    pub(crate) region: Clip,
}

impl CutLine {
    pub(crate) fn new(at: f64, parent_stretch: f64, mut region: Clip) -> Self {
        region.id = 0;
        region.start = 0.;
        region.separate();
        Self {
            at,
            parent_stretch,
            region,
        }
    }
    pub fn name(&self) -> &str {
        &self.region.name
    }
    pub fn duration(&self, parent: &Clip) -> f64 {
        self.region.duration * (parent.stretch / self.parent_stretch)
    }
    /// Return a view in Audacity's coordinates. Relative offsets refer to
    /// the child's entire sequence even if its leading edge was trimmed.
    pub(crate) fn nested(&self, parent: &Clip) -> Result<Clip, String> {
        let mut clip = self.region.clone();
        let stretch = clip.stretch * (parent.stretch / self.parent_stretch);
        if !(0.125..=8.).contains(&stretch) {
            return Err(
                "Restoring the cut would exceed the stretch range. Undo the parent stretch first."
                    .into(),
            );
        }
        clip.set_stretch(stretch);
        clip.start = self.at * parent.stretch + clip.offset * stretch;
        Ok(clip)
    }
}

impl Clip {
    /// Depth-first traversal for media accounting. Most regions have no
    /// hidden children, so the stack stays empty for them.
    pub(crate) fn family(&self) -> impl Iterator<Item = &Clip> {
        let mut pending = Vec::new();
        let mut current = Some(self);
        std::iter::from_fn(move || {
            let clip = current.take()?;
            pending.extend(clip.cuts.iter().rev().map(|cut| &cut.region));
            current = pending.pop();
            Some(clip)
        })
    }

    pub(crate) fn validate_tree(
        &self,
        project: &crate::Project,
        depth: usize,
        remaining: &mut usize,
    ) -> Result<(), String> {
        if !project.allocated(self.source) {
            return Err("Invalid media reference".into());
        }
        self.validate()?;
        if self.cuts.is_empty() {
            return Ok(());
        }
        if depth >= MAX_DEPTH || self.cuts.len() > *remaining {
            return Err("Too many nested cut lines".into());
        }
        *remaining -= self.cuts.len();
        for cut in &*self.cuts {
            if !(0.0..=MAX_TIME).contains(&cut.at)
                || !(0.125..=8.).contains(&cut.parent_stretch)
                || cut.region.id != 0
                || cut.region.start != 0.
                || cut.region.link.is_some()
                || cut.region.group.is_some()
            {
                return Err("Invalid hidden cut line".into());
            }
            cut.region.validate_tree(project, depth + 1, remaining)?;
        }
        Ok(())
    }
    /// Range edits own each splice exactly once, even when reversed.
    /// Ordinary trimming keeps cut material for extending an edge later.
    pub(crate) fn retain_cuts(&mut self, span: impl std::ops::RangeBounds<f64>) {
        if self.cuts.is_empty() {
            return;
        }
        self.cuts = self
            .cuts
            .iter()
            .filter(|cut| span.contains(&self.timeline_time(cut.at)))
            .cloned()
            .collect();
    }
}

#[cfg(test)]
mod tests;
