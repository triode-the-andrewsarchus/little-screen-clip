//! Array edits move immutable frame handles. Unlike small design settings,
//! several unrelated revisions can hold gigabytes of distinct pixels.
//! Bound both the number of edits and the extra image storage.
use super::*;
use std::collections::{HashSet, VecDeque};

pub(super) struct Snapshot {
    views: Views,
    selected: usize,
    focus: Focus,
}

#[derive(Default)]
pub(super) struct History {
    past: VecDeque<Snapshot>,
    future: Vec<Snapshot>,
    gesture: Option<egui::Id>,
}

impl History {
    fn trim(&mut self, active: &Views, bytes: usize) {
        let mut known: HashSet<_> = active.slots.iter().flatten().map(Arc::as_ptr).collect();
        let mut total = 0;
        let mut keep = 0;
        for step in self.past.iter().rev().take(32) {
            for f in step.views.slots.iter().flatten() {
                if known.insert(Arc::as_ptr(f)) {
                    let [w, h] = f.size();
                    total += w as usize * h as usize * f.samples().stride();
                }
            }
            if total > bytes {
                break;
            }
            keep += 1;
        }
        self.past.drain(..self.past.len() - keep);
    }

    pub fn end_gesture(&mut self, ctx: &Context) {
        if ctx.dragged_id() != self.gesture {
            self.gesture = None;
        }
    }
}

impl Lab {
    pub(super) fn snapshot(&self) -> Snapshot {
        Snapshot {
            views: self.views.clone(),
            selected: self.selected,
            focus: self.focus,
        }
    }

    pub(super) fn remember(&mut self, previous: Snapshot, gesture: Option<egui::Id>) {
        self.pending = None;
        self.pipeline = Default::default();
        if gesture.is_none() || self.history.gesture != gesture {
            self.history.gesture = gesture;
            self.history.future.clear();
            self.history.past.push_back(previous);
        }
        self.history.trim(&self.views, lightfield::MAX_BYTES);
    }

    pub(super) fn recalibrate(&mut self, array: Array, pitch: f64, drag: Option<egui::Id>) {
        if array == self.views.array && pitch == self.views.pitch {
            return;
        }
        let previous = self.snapshot();
        if self.views.array.count != array.count {
            // Always reshape the input to this gesture. A drag that briefly
            // leaves a row out of bounds can bring the whole row back.
            let start = self
                .history
                .past
                .back()
                .filter(|_| drag.is_some() && drag == self.history.gesture)
                .unwrap_or(&previous);
            let [cols, rows] = array.count;
            let [w, h] = start.views.array.count;
            self.views.slots = (0..array.views())
                .map(|k| {
                    let (x, y) = (k % cols, k / cols);
                    if x < w && y < h {
                        start.views.slots[y * w + x].clone()
                    } else {
                        None
                    }
                })
                .collect();
            self.selected =
                (start.selected / w).min(rows - 1) * cols + (start.selected % w).min(cols - 1);
        }
        self.views.array = array;
        self.views.pitch = pitch;
        self.changed(previous, drag);
    }

    fn restore(&mut self, redo: bool) {
        let current = self.snapshot();
        let past = if redo {
            self.history.future.pop()
        } else {
            self.history.past.pop_back()
        };
        let Some(mut saved) = past else {
            return;
        };
        self.history.gesture = None;
        saved.views.revision = self.views.revision.wrapping_add(1);
        if redo {
            self.history.past.push_back(current);
        } else {
            self.history.future.push(current);
        }
        self.views = saved.views;
        self.selected = saved.selected;
        self.focus = saved.focus;
        self.loader.error = None;
        self.pipeline = Default::default();
        self.sheet_view = Default::default();
        self.canvas = Default::default();
        self.viewport.fit();
        self.pending = None;
    }

    pub(super) fn history_controls(&mut self, ui: &mut Ui) {
        ui.horizontal_wrapped(|ui| {
            for (redo, label, available) in [
                (false, "Undo views", !self.history.past.is_empty()),
                (true, "Redo views", !self.history.future.is_empty()),
            ] {
                if ui
                    .add_enabled(available, egui::Button::new(label).small())
                    .clicked()
                {
                    self.restore(redo);
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(v: f32) -> Arc<Frame> {
        Arc::new(Frame::rgb([4, 3], &false.into(), |_| [v; 3]).unwrap())
    }

    fn fixture(demo: bool) -> Lab {
        let mut lab = Lab::default();
        let a = Array {
            count: [3, 2],
            ..Default::default()
        };
        let frames = (0..6).map(|k| frame(k as f32)).collect();
        let stack = Stack::new(a, 0.24, frames).unwrap();
        lab.selected = lab.views.install(Load::Stack(stack, demo)).unwrap();
        lab
    }

    #[test]
    fn grid_resize_preserves_coordinates_and_commits_one_step_per_drag() {
        let mut lab = fixture(false);
        let orig = lab.views.array;
        let gesture = Some(egui::Id::unique("columns"));
        let resize = |n| Array {
            count: [n, 2],
            ..orig
        };
        lab.selected = 4;
        lab.pending = Some((lab.views.revision, lab.focus, Action::Camera));
        lab.recalibrate(resize(1), 0.24, gesture);
        assert_eq!(lab.selected, 1);
        assert!(lab.pending.is_none());
        assert_eq!(lab.views.slots[1].as_ref().unwrap().at(0)[0], [3.; 3]);
        lab.recalibrate(resize(4), 0.24, gesture);
        assert_eq!(lab.history.past.len(), 1);
        assert_eq!(lab.selected, 5);
        for i in 0..6 {
            let k = i / 3 * 4 + i % 3;
            assert_eq!(lab.views.slots[k].as_ref().unwrap().at(0)[0], [i as f32; 3]);
        }
        assert!(lab.views.slots[3].is_none() && lab.views.slots[7].is_none());
        let before = lab.views.revision;
        lab.restore(false);
        assert_ne!(lab.views.revision, before);
        assert_eq!(lab.selected, 4);
        assert_eq!(lab.views.complete.as_ref().unwrap().array(), orig);
        lab.restore(true);
        assert!(lab.views.complete.is_err());
        lab.restore(false);
        lab.recalibrate(orig, 0.25, None);
        assert!(lab.history.future.is_empty());
        assert_eq!(lab.views.complete.as_ref().unwrap().pitch_mm(), 0.25);
    }

    #[test]
    fn demo_replacement_is_atomic_after_recalibration_and_uses_the_chosen_slot() {
        let mut lab = fixture(true);
        assert_eq!(lab.selected, 0);
        lab.recalibrate(lab.views.array, 0.2, None);
        let load = |index| Load::One {
            index,
            frame: frame(11.),
            pitch: Some(0.25),
        };
        assert!(lab.views.install(load(9)).is_err());
        assert!(lab.views.slots.iter().all(Option::is_some));
        let before = lab.snapshot();
        lab.views.install(load(2)).unwrap();
        lab.remember(before, None);
        assert_eq!(lab.views.slots.iter().flatten().count(), 1);
        assert_eq!(lab.views.slots[2].as_ref().unwrap().at(1)[0], [11.; 3]);
        assert_eq!(lab.views.pitch, 0.25);
        lab.restore(false);
        assert_eq!(lab.views.pitch, 0.2);
        assert_eq!(lab.views.slots.iter().flatten().count(), 6);
    }

    #[test]
    fn storage_limit_counts_each_displaced_frame_once_and_skips_shared_calibrations() {
        let mut lab = fixture(false);
        let bytes = 4 * 3 * 12;
        for i in 1..=4 {
            let before = lab.snapshot();
            lab.views.slots[0] = Some(frame(i as f32));
            lab.changed(before, None);
            lab.recalibrate(lab.views.array, 0.2 * i as f64, None);
        }
        let mut history = std::mem::take(&mut lab.history);
        history.trim(&lab.views, 2 * bytes);
        assert_eq!(history.past.len(), 5);
        history.trim(&lab.views, 0);
        assert_eq!(history.past.len(), 1);
    }
}
