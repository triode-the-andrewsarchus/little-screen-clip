//! Pointer coordinates always refer to the last frame actually shown. A
//! fixed-size X11 editor may have been scaled to a fraction of that size.
use egui::{Event, Key, Pos2, Rect, Response};
use std::collections::BTreeSet;

#[derive(Default)]
pub(super) struct Input {
    pub events: Vec<[u32; 3]>,
    buttons: u32,
    keys: BTreeSet<u32>,
    pub edited: bool,
}

fn pixel(rect: Rect, p: Pos2, size: [usize; 2]) -> [u32; 3] {
    let uv = (p - rect.min) / rect.size();
    let coord = |f: f32, n: usize| ((f * n as f32) as u32).min(n.saturating_sub(1) as u32);
    [0, coord(uv.x, size[0]), coord(uv.y, size[1])]
}

fn keysym(key: Key) -> Option<u32> {
    Some(match key {
        Key::Backspace => 0xff08,
        Key::Tab => 0xff09,
        Key::Enter => 0xff0d,
        Key::Escape => 0xff1b,
        Key::Home => 0xff50,
        Key::ArrowLeft => 0xff51,
        Key::ArrowUp => 0xff52,
        Key::ArrowRight => 0xff53,
        Key::ArrowDown => 0xff54,
        Key::PageUp => 0xff55,
        Key::PageDown => 0xff56,
        Key::End => 0xff57,
        Key::Insert => 0xff63,
        Key::Delete => 0xffff,
        Key::Space => 0x20,
        k => {
            let s = k.symbol_or_name();
            let [b] = s.as_bytes() else { return None };
            b.to_ascii_lowercase() as u32
        }
    })
}

struct Target {
    rect: Rect,
    size: [usize; 2],
    hover: bool,
    focus: bool,
    wheel: bool,
}
impl Input {
    fn motion(&mut self, point: [u32; 3]) {
        if let Some(last) = self.events.last_mut().filter(|e| e[0] == 0) {
            *last = point;
        } else {
            self.events.push(point);
        }
    }
    fn key(&mut self, sym: u32, down: bool) {
        if down {
            if self.keys.insert(sym) {
                self.events.push([3, sym, 0]);
            }
        } else if self.keys.remove(&sym) {
            self.events.push([4, sym, 0]);
        }
    }
    fn button(&mut self, b: u32, down: bool) {
        let mask = 1 << b;
        if down {
            self.buttons |= mask;
        } else if self.buttons & mask != 0 {
            self.buttons &= !mask;
        } else {
            return;
        }
        self.edited = true;
        self.events.push([if down { 1 } else { 2 }, b, 0]);
    }
    pub fn release(&mut self) {
        for sym in std::mem::take(&mut self.keys) {
            self.events.push([4, sym, 0]);
        }
        for b in [1, 2, 3, 8, 9] {
            self.button(b, false);
        }
    }
    pub fn held(&self) -> bool {
        self.buttons != 0
            || self
                .keys
                .iter()
                .any(|key| !matches!(*key, 0xffe1 | 0xffe3 | 0xffe9))
    }
    fn event(&mut self, e: &Event, target: &Target) {
        let Target {
            rect,
            size,
            hover,
            focus,
            wheel,
        } = *target;
        match *e {
            Event::PointerMoved(pos) if hover || self.buttons != 0 => {
                self.motion(pixel(rect, pos, size))
            }
            Event::PointerButton {
                pos,
                button,
                pressed,
                ..
            } if (hover && rect.contains(pos)) || (!pressed && self.buttons != 0) => {
                self.motion(pixel(rect, pos, size));
                self.button([1, 3, 2, 8, 9][button as usize], pressed);
            }
            Event::MouseWheel { delta, .. } if wheel && delta.y != 0. => {
                let b = if delta.y > 0. { 4 } else { 5 };
                self.events.extend([[1, b, 0], [2, b, 0]]);
                self.edited = true;
            }
            Event::Key { key, pressed, .. } if focus => {
                if let Some(sym) = keysym(key) {
                    self.key(sym, pressed);
                    self.edited = true;
                }
            }
            _ => (),
        }
    }
    pub fn read(&mut self, r: &Response, size: [usize; 2], floating: bool) {
        if r.contains_pointer() && r.ctx.input(|i| i.pointer.any_pressed()) {
            r.request_focus();
        }
        let focus = r.has_focus();
        let hover = r.contains_pointer();
        let rect = r.rect;
        r.ctx.input_mut(|i| {
            let target = Target {
                rect,
                size,
                hover,
                focus,
                wheel: hover && (floating || i.modifiers.alt),
            };
            if !i.focused {
                self.release();
                return;
            }
            if focus || self.buttons != 0 {
                self.key(0xffe1, i.modifiers.shift);
                self.key(0xffe3, i.modifiers.ctrl);
                self.key(0xffe9, i.modifiers.alt);
            } else if !self.keys.is_empty() {
                self.release();
            }
            for e in &i.events {
                // Reserve key-up and button-up for everything we accepted, even
                // when a burst fills a packet before the next editor tick.
                if self.events.len() + self.keys.len() + self.buttons.count_ones() as usize > 1014 {
                    self.release();
                    break;
                }
                self.event(e, &target);
            }
            if target.wheel {
                i.smooth_scroll_delta.y = 0.;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fine_drag_can_commit_before_shift_is_released() {
        let mut input = Input::default();
        input.key(0xffe1, true);
        input.button(1, true);
        assert!(input.held());
        input.button(1, false);
        assert!(!input.held());
        input.key(0x20, true);
        assert!(input.held());
        input.release();
        assert_eq!(&input.events[4..], &[[4, 0x20, 0], [4, 0xffe1, 0]]);
    }
    #[test]
    fn pointer_scale_clamping_coalescing_and_release() {
        let rect = Rect::from_min_size(egui::pos2(30., 20.), egui::vec2(444., 200.));
        let mut stream = Input::default();
        stream.motion(pixel(rect, rect.min, [222, 100]));
        stream.motion(pixel(rect, rect.center(), [222, 100]));
        stream.button(1, true);
        stream.motion(pixel(rect, rect.max + egui::vec2(30., 1.), [222, 100]));
        stream.release();
        assert_eq!(
            stream.events,
            [[0, 111, 50], [1, 1, 0], [0, 221, 99], [2, 1, 0]]
        );
        assert!(stream.edited && !stream.held());
    }
}
