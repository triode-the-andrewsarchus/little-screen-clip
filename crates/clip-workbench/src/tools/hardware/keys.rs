//! Physical US reference layout. Extended keys still register outside the map.
use egui::{Align2, Context, FontId, Rect, Sense, StrokeKind, Ui, pos2, vec2};
use egui_winit::{key_test, winit::keyboard::PhysicalKey};
use std::collections::{BTreeMap, BTreeSet};

const MAIN: &[&str] = &[
    "Escape _:1 F1 F2 F3 F4 _:0.5 F5 F6 F7 F8 _:0.5 F9 F10 F11 F12",
    "Backquote Digit1 Digit2 Digit3 Digit4 Digit5 Digit6 Digit7 Digit8 Digit9 Digit0 Minus Equal Backspace:2",
    "Tab:1.5 KeyQ KeyW KeyE KeyR KeyT KeyY KeyU KeyI KeyO KeyP BracketLeft BracketRight Backslash:1.5",
    "CapsLock:1.75 KeyA KeyS KeyD KeyF KeyG KeyH KeyJ KeyK KeyL Semicolon Quote Enter:2.25",
    "ShiftLeft:2.25 KeyZ KeyX KeyC KeyV KeyB KeyN KeyM Comma Period Slash ShiftRight:2.75",
    "ControlLeft:1.25 SuperLeft:1.25 AltLeft:1.25 Space:6.25 AltRight:1.25 SuperRight:1.25 ContextMenu:1.25 ControlRight:1.25",
];
const NAV: &[&str] = &[
    "PrintScreen ScrollLock Pause",
    "Insert Home PageUp",
    "Delete End PageDown",
    "",
    "_ ArrowUp",
    "ArrowLeft ArrowDown ArrowRight",
];
const PAD: &[&str] = &[
    "",
    "NumLock NumpadDivide NumpadMultiply NumpadSubtract",
    "Numpad7 Numpad8 Numpad9 NumpadAdd",
    "Numpad4 Numpad5 Numpad6",
    "Numpad1 Numpad2 Numpad3 NumpadEnter",
    "Numpad0:2 NumpadDecimal",
];

fn caption(name: &str) -> &str {
    let short = name
        .trim_start_matches("Key")
        .trim_start_matches("Digit")
        .trim_start_matches("Numpad");
    match short {
        "Escape" => "Esc",
        "Backquote" => "`",
        "Minus" | "Subtract" => "−",
        "Equal" => "=",
        "Add" => "+",
        "Divide" | "Slash" => "/",
        "Multiply" => "×",
        "BracketLeft" => "[",
        "BracketRight" => "]",
        "Backslash" => "\\",
        "Semicolon" => ";",
        "Quote" => "'",
        "Comma" => ",",
        "Period" | "Decimal" => ".",
        "Backspace" => "Backspace",
        "CapsLock" => "Caps",
        "ControlLeft" | "ControlRight" => "Ctrl",
        "AltLeft" | "AltRight" => "Alt",
        "SuperLeft" | "SuperRight" => "Super",
        "ShiftLeft" | "ShiftRight" => "Shift",
        "ContextMenu" => "Menu",
        "ArrowLeft" => "←",
        "ArrowRight" => "→",
        "ArrowUp" => "↑",
        "ArrowDown" => "↓",
        "PrintScreen" => "Prt",
        "ScrollLock" => "Scr",
        "NumLock" => "Num",
        "PageUp" => "PgUp",
        "PageDown" => "PgDn",
        "Insert" => "Ins",
        "Delete" => "Del",
        _ => short,
    }
}

#[derive(Default)]
pub(super) struct Tester {
    capture: Option<Context>,
    down: BTreeSet<String>,
    hits: BTreeMap<String, usize>,
    peak: usize,
    last: String,
}

impl Tester {
    pub fn stop(&mut self) {
        if let Some(ctx) = self.capture.take() {
            key_test::stop(&ctx);
        }
        self.down.clear();
    }

    fn record(&mut self, key: String, pressed: bool) {
        if !pressed {
            self.down.remove(&key);
            return;
        }
        if self.down.insert(key.clone()) {
            self.peak = self.peak.max(self.down.len());
            self.last.clone_from(&key);
            *self.hits.entry(key).or_default() += 1;
        }
    }

    fn collect_keys(&mut self) {
        if let Some(ctx) = &self.capture {
            if let Some(events) = key_test::drain(ctx) {
                for (key, pressed) in events {
                    let name = match key {
                        PhysicalKey::Code(code) => format!("{code:?}"),
                        PhysicalKey::Unidentified(native) => format!("{native:?}"),
                    };
                    self.record(name, pressed);
                }
            } else {
                self.stop();
            }
        }
    }
    pub fn show(&mut self, ui: &mut Ui) {
        self.collect_keys();
        ui.horizontal_wrapped(|ui| {
            let testing = self.capture.is_some();
            if ui
                .button(if testing { "Stop test" } else { "Start test" })
                .clicked()
            {
                if testing {
                    self.stop()
                } else {
                    key_test::start(ui.ctx());
                    self.capture = Some(ui.ctx().clone());
                }
            }
            if ui.button("Clear").clicked() {
                self.hits.clear();
                self.last.clear();
                self.peak = self.down.len();
            }
            ui.separator();
            ui.strong(format!("{} tested", self.hits.len()));
            ui.label(format!(
                "{} held    ·    {} simultaneous peak",
                self.down.len(),
                self.peak
            ));
            if !self.last.is_empty() {
                ui.monospace(format!("{}   ×{}", self.last, self.hits[&self.last]));
            }
        });
        ui.add_space(10.);
        ui.weak(if self.capture.is_some() {"Testing physical keys, including Esc and F keys. Click Stop test or switch windows to finish."} else {"Start test, then press each key. System shortcuts may be intercepted by the desktop."});
        ui.add_space(16.);
        self.draw_map(ui);
        ui.add_space(12.);
        ui.horizontal_wrapped(|ui| {
            ui.label("Held");
            if self.down.is_empty() {
                ui.weak("—");
            }
            for name in &self.down {
                ui.strong(name);
            }
        });
        let extra = self
            .hits
            .keys()
            .filter(|name| {
                !MAIN
                    .iter()
                    .chain(NAV)
                    .chain(PAD)
                    .flat_map(|s| s.split_ascii_whitespace())
                    .any(|s| s.split(':').next() == Some(name.as_str()))
            })
            .cloned()
            .collect::<Vec<_>>();
        if !extra.is_empty() {
            ui.label(format!("Other keys   {}", extra.join("   ")));
        }
    }

    fn draw_map(&self, ui: &mut Ui) {
        let w = ui.available_width();
        let unit = (w / 23.).min(104.);
        let (r, _) = ui.allocate_exact_size(vec2(w, unit * 6.5), Sense::hover());
        for (offset, block) in [(0., MAIN), (15.5, NAV), (19., PAD)] {
            for (i, row) in block.iter().enumerate() {
                let mut x = offset;
                for code in row.split_ascii_whitespace() {
                    let (key, width) = code
                        .split_once(':')
                        .map_or((code, 1.), |(k, n)| (k, n.parse::<f32>().unwrap()));
                    let h = if matches!(key, "NumpadAdd" | "NumpadEnter") {
                        2.
                    } else {
                        1.
                    };
                    let y = if i == 0 { 0. } else { i as f32 + 0.5 };
                    let corner = pos2(r.center().x + (x - 11.5) * unit, r.top() + y * unit);
                    let keycap =
                        Rect::from_min_size(corner, vec2(width, h) * unit).shrink(unit * 0.045);
                    if key != "_" {
                        self.cap(ui, keycap, key, unit);
                    }
                    x += width;
                }
            }
        }
    }
    fn cap(&self, ui: &mut Ui, r: Rect, key: &str, unit: f32) {
        let v = ui.visuals();
        let a = v.selection.bg_fill;
        let bg = v.widgets.inactive.bg_fill;
        let held = self.down.contains(key);
        let hit = self.hits.get(key).copied().unwrap_or(0);
        let fill = if held {
            a
        } else if hit > 0 {
            bg.lerp_to_gamma(a, 0.38)
        } else {
            bg
        };
        let ink = if held {
            v.selection.stroke.color
        } else {
            v.text_color()
        };
        let label = caption(key);
        let fs = (unit * 0.34)
            .min(21.)
            .min(r.width() * 1.48 / label.chars().count() as f32);
        ui.painter().rect(
            r,
            unit * 0.11,
            fill,
            (
                1.,
                if hit > 0 {
                    a
                } else {
                    v.widgets.noninteractive.bg_stroke.color
                },
            ),
            StrokeKind::Inside,
        );
        ui.painter().text(
            r.center(),
            Align2::CENTER_CENTER,
            label,
            FontId::proportional(fs),
            ink,
        );
        if hit > 0 && !held {
            ui.painter()
                .circle_filled(r.center_bottom() - vec2(0., unit * 0.1), unit * 0.034, a);
        }
        ui.interact(r, ui.scope_id().with(key), Sense::hover())
            .on_hover_text(format!("{key}   ×{hit}"));
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn rollover_counts_physical_presses_once() {
        let mut t = super::Tester::default();
        for key in ["ShiftLeft", "KeyA", "KeyA", "ShiftRight"] {
            t.record(key.into(), true);
        }
        assert_eq!(t.peak, 3);
        assert_eq!(t.hits["KeyA"], 1);
        t.record("KeyA".into(), false);
        assert_eq!(t.down.len(), 2);
        t.stop();
        assert!(t.down.is_empty());
    }
}
