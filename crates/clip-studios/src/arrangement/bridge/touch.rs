//! A panel and its audio processors can run in separate sandboxes. Playback
//! and monitoring each see the latest gesture without waiting for a paint or
//! a plug-in state snapshot. Only the release is a document edit.
use super::{Authorized, Id, Slot};
use clip_timeline::performance::Schedule;
use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
};

type Values = BTreeMap<u32, f64>;

#[derive(Debug, Default)]
pub(super) struct Surface {
    revision: AtomicU64,
    current: Mutex<Option<(Id, Arc<Values>)>>,
}

impl Surface {
    fn publish(&self, slot: Id, values: &Values) {
        let sample = (!values.is_empty()).then(|| (slot, Arc::new(values.clone())));
        if let Ok(mut current) = self.current.lock() {
            *current = sample;
            self.revision.fetch_add(1, Ordering::Release);
        }
    }

    fn read(&self, id: Id, seen: &mut u64) -> Option<Option<Arc<Values>>> {
        let revision = self.revision.load(Ordering::Acquire);
        if revision == *seen {
            return None;
        }
        // A render worker retries at the next packet if the panel is busy.
        let current = self.current.try_lock().ok()?;
        *seen = revision;
        Some(
            current
                .as_ref()
                .filter(|(slot, _)| *slot == id)
                .map(|(_, v)| v.clone()),
        )
    }
}

impl Authorized {
    pub fn gesture(&self, id: Id) -> Gesture {
        Gesture {
            surface: self.touch.clone(),
            id,
            last: Values::new(),
            changed: Values::new(),
        }
    }

    pub fn apply_gesture(
        &self,
        slot: &Slot,
        seen: &mut u64,
        schedule: &mut Schedule,
    ) -> Result<(), String> {
        if let Some(update) = self.touch.read(slot.id, seen) {
            schedule.touch(slot, update.as_deref().unwrap_or(&Values::new()))?;
        }
        Ok(())
    }
}

pub(in crate::arrangement) struct Gesture {
    surface: Arc<Surface>,
    id: Id,
    last: Values,
    changed: Values,
}
impl Gesture {
    /// Ignore normalized defaults, readback drift and timer updates while
    /// idle. Only touched parameters take precedence over lanes and locks.
    pub fn sample(&mut self, values: &[(u32, f64)], editing: bool) {
        let mut dirty = false;
        for &(param, value) in values {
            let old = self.last.insert(param, value);
            if editing && old.is_some_and(|v| v != value) {
                self.changed.insert(param, value);
                dirty = true;
            }
        }
        if dirty {
            self.surface.publish(self.id, &self.changed);
        }
        if !editing {
            self.release();
        }
    }
    fn release(&mut self) {
        if !self.changed.is_empty() {
            self.changed.clear();
            self.surface.publish(self.id, &self.changed);
        }
    }
}
impl Drop for Gesture {
    fn drop(&mut self) {
        self.release();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn one_touch_reaches_each_listener_and_cancels_on_window_close() {
        let surface = Arc::<Surface>::default();
        let mut panel = Gesture {
            surface: surface.clone(),
            id: 3,
            last: Values::new(),
            changed: Values::new(),
        };
        let (mut a, mut b) = (0, 0);
        panel.sample(&[(1, 0.), (2, 1.)], false);
        panel.sample(&[(1, 0.), (2, 0.9)], false);
        assert!(surface.read(3, &mut a).is_none());
        panel.sample(&[(1, 0.6), (2, 0.9)], true);
        assert_eq!(
            surface.read(3, &mut a).unwrap().unwrap().as_ref(),
            &Values::from([(1, 0.6)])
        );
        assert!(surface.read(3, &mut a).is_none());
        panel.sample(&[(1, 0.8), (2, 0.9)], true);
        assert_eq!(surface.read(3, &mut b).unwrap().unwrap()[&1], 0.8);
        assert!(surface.read(9, &mut 0).unwrap().is_none());
        let guard = surface.current.lock().unwrap();
        assert!(surface.read(3, &mut a).is_none());
        drop(guard);
        assert!(surface.read(3, &mut a).unwrap().is_some());
        drop(panel);
        assert!(surface.read(3, &mut a).unwrap().is_none());
        assert!(surface.read(3, &mut b).unwrap().is_none());
    }
}
