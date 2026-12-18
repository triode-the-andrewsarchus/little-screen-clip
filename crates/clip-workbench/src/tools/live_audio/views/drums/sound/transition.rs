//! Finish a two-position acoustic fade, then use just the last change
//! requested during it. The producer receives every superseded allocation
//! back through the same exchange that supplied the new configuration.

#[derive(Default)]
pub(super) struct Transition<T> {
    previous: Option<Box<T>>,
    pending: Option<Box<T>>,
    queued: bool,
    length: u16,
    remaining: u16,
}
impl<T> Transition<T> {
    pub fn moving(&self) -> bool {
        self.remaining != 0
    }

    pub fn offer(
        &mut self,
        current: &mut Box<T>,
        mut next: Box<T>,
        start: impl FnOnce(&T, &mut T) -> u16,
    ) -> Option<Box<T>> {
        if self.moving() {
            self.queued = true;
            return self.pending.replace(next);
        }
        self.length = start(current, &mut next);
        self.remaining = self.length;
        self.previous.replace(std::mem::replace(current, next))
    }

    pub fn previous(&mut self) -> Option<(&mut T, f32)> {
        if !self.moving() {
            return None;
        }
        let t = f32::from(self.remaining) / f32::from(self.length);
        Some((self.previous.as_deref_mut().unwrap(), t * t * (3. - 2. * t)))
    }

    pub fn advance(&mut self, current: &mut Box<T>, start: impl FnOnce(&T, &mut T) -> u16) {
        self.remaining -= 1;
        if self.remaining == 0 && self.queued {
            let next = self.pending.take().unwrap();
            self.pending = self.offer(current, next, start);
            self.queued = false;
        }
    }

    pub fn retire(&mut self, current: &mut Box<T>) {
        self.remaining = 0;
        if self.queued {
            std::mem::swap(current, self.pending.as_mut().unwrap());
            self.queued = false;
        }
    }
}
