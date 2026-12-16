//! Physical ANSI/ISO keyboard tester with system layout auto-detection
//! and persistent manual layout override.
mod layouts;

use crate::tools::settings::{STORAGE, Writer};
use egui::{Align2, Context, FontId, Rect, Sense, StrokeKind, Ui, pos2, vec2};
use egui_winit::{key_test, winit::keyboard::PhysicalKey};
use layouts::{ALL_LAYOUTS, LayoutId, MAIN_ANSI, MAIN_ISO, Prefs};
use little_clip_core::jobs::task::Task;
use std::{
    collections::{BTreeMap, BTreeSet},
    time::Duration,
};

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

fn caption(layout: LayoutId, name: &str) -> &str {
    let mapped = layout.caption(name);
    if !mapped.is_empty() {
        return mapped;
    }
    name.trim_start_matches("Key")
        .trim_start_matches("Digit")
        .trim_start_matches("Numpad")
}

struct InitResult {
    prefs: Result<Prefs, String>,
    detected: Option<(LayoutId, String)>,
}

#[derive(Default)]
pub(super) struct Tester {
    capture: Option<Context>,
    down: BTreeSet<String>,
    hits: BTreeMap<String, usize>,
    peak: usize,
    last: String,
    prefs: Prefs,
    detected: Option<(LayoutId, String)>,
    init_started: bool,
    edited: bool,
    init_job: Option<Task<InitResult>>,
    detect_job: Option<Task<Option<(LayoutId, String)>>>,
    writer: Writer<()>,
    storage_error: Option<String>,
}

impl Tester {
    pub fn stop(&mut self) {
        if let Some(ctx) = self.capture.take() {
            key_test::stop(&ctx);
        }
        self.down.clear();
    }

    fn active_layout(&self) -> LayoutId {
        self.prefs
            .manual_layout
            .or(self.detected.as_ref().map(|(id, _)| *id))
            .unwrap_or(LayoutId::QwertyUs)
    }

    fn poll_state(&mut self, ctx: &Context) {
        if !self.init_started {
            self.init_started = true;
            let ctx = ctx.clone();
            self.init_job = Some(Task::start_unbounded(&STORAGE, move |_| {
                let res = InitResult {
                    prefs: layouts::load_prefs(),
                    detected: layouts::detect_system_layout(),
                };
                ctx.request_repaint();
                res
            }));
        }
        if let Some(job) = &self.init_job {
            if let Some(res) = job.poll() {
                self.init_job = None;
                match res {
                    Ok(InitResult { prefs, detected }) => {
                        if !self.edited {
                            match prefs {
                                Ok(p) => self.prefs = p,
                                Err(e) => self.storage_error = Some(e),
                            }
                        }
                        self.detected = detected;
                    }
                    Err(e) if !self.edited => self.storage_error = Some(e.to_string()),
                    Err(_) => {}
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(25));
            }
        }
        if let Some(job) = &self.detect_job {
            if let Some(res) = job.poll() {
                self.detect_job = None;
                if let Ok(detected) = res {
                    self.detected = detected;
                }
            } else {
                ctx.request_repaint_after(Duration::from_millis(25));
            }
        }
    }

    pub(super) fn poll_save(&mut self, ctx: &Context) -> bool {
        self.writer.poll(ctx);
        self.writer.busy()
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
        self.poll_state(ui.ctx());
        self.collect_keys();
        let height = ui.available_height();
        egui::ScrollArea::vertical()
            .id_salt("keyboard_test")
            .show(ui, |ui| self.controls(ui, height));
    }

    fn controls(&mut self, ui: &mut Ui, height: f32) {
        let layout = self.active_layout();
        let top = ui.cursor().top();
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
            ui.label("Layout");
            let selected_text = match self.prefs.manual_layout {
                Some(id) => id.label().to_owned(),
                None => match &self.detected {
                    Some((id, raw)) => format!("Auto ({} · {raw})", id.label()),
                    None => format!("Auto ({})", LayoutId::QwertyUs.label()),
                },
            };
            let mut next_manual = self.prefs.manual_layout;
            egui::ComboBox::from_id_salt("keyboard_layout")
                .selected_text(selected_text)
                .show_ui(ui, |ui| {
                    let auto_text = match &self.detected {
                        Some((id, raw)) => format!("Auto (detected: {} · {raw})", id.label()),
                        None => format!("Auto (fallback: {})", LayoutId::QwertyUs.label()),
                    };
                    ui.selectable_value(&mut next_manual, None, auto_text);
                    ui.separator();
                    for &id in ALL_LAYOUTS {
                        ui.selectable_value(&mut next_manual, Some(id), id.label());
                    }
                });
            if next_manual != self.prefs.manual_layout {
                self.edited = true;
                self.prefs.manual_layout = next_manual;
                self.storage_error = None;
                let prefs = self.prefs;
                self.writer
                    .start(ui.ctx(), move || layouts::save_prefs(prefs));
            }
            if self.prefs.manual_layout.is_none()
                && ui
                    .add_enabled(
                        self.init_job.is_none() && self.detect_job.is_none(),
                        egui::Button::new("Re-detect"),
                    )
                    .on_hover_text("Re-query OS / compositor active keyboard layout")
                    .clicked()
            {
                let ctx = ui.ctx().clone();
                self.detect_job = Some(Task::start_unbounded(&STORAGE, move |_| {
                    let res = layouts::detect_system_layout();
                    ctx.request_repaint();
                    res
                }));
            }
            ui.separator();
            ui.strong(format!("{} tested", self.hits.len()));
            ui.label(format!(
                "{} held    ·    {} simultaneous peak",
                self.down.len(),
                self.peak
            ));
            if !self.last.is_empty() {
                ui.monospace(format!(
                    "{} ({})   ×{}",
                    caption(layout, &self.last),
                    self.last,
                    self.hits[&self.last]
                ));
            }
        });
        if let Some(err) = self
            .storage_error
            .as_deref()
            .or(self.writer.error.as_deref())
        {
            ui.colored_label(
                ui.visuals().warn_fg_color,
                format!("Layout settings · {err}"),
            );
        }
        ui.add_space(10.);
        ui.weak(if self.capture.is_some() {
            "Testing physical keys, including Esc and F keys. Click Stop test or switch windows to finish."
        } else {
            "Start test, then press each key. System shortcuts may be intercepted by the desktop."
        });
        ui.add_space(16.);
        self.draw_map(ui, layout, height - (ui.cursor().top() - top) - 58.);
        ui.add_space(12.);
        ui.horizontal_wrapped(|ui| {
            ui.label("Held");
            if self.down.is_empty() {
                ui.weak("—");
            }
            for name in &self.down {
                ui.strong(format!("{} ({name})", caption(layout, name)));
            }
        });
        let main = if layout.is_iso() { MAIN_ISO } else { MAIN_ANSI };
        let extra = self
            .hits
            .keys()
            .filter(|name| {
                !main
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

    fn draw_map(&self, ui: &mut Ui, layout: LayoutId, height: f32) {
        let main = if layout.is_iso() { MAIN_ISO } else { MAIN_ANSI };
        let w = ui.available_width();
        let unit = (w / 23.).min((height / 6.5).clamp(28., 104.));
        let (r, _) = ui.allocate_exact_size(vec2(w, unit * 6.5), Sense::hover());
        for (offset, block) in [(0., main), (15.5, NAV), (19., PAD)] {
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
                        self.cap(ui, keycap, key, unit, layout);
                    }
                    x += width;
                }
            }
        }
    }

    fn cap(&self, ui: &mut Ui, r: Rect, key: &str, unit: f32, layout: LayoutId) {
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
        let label = caption(layout, key);
        let fs = (unit * 0.34)
            .min(21.)
            .min(r.width() * 1.48 / label.chars().count().max(1) as f32);
        let stroke = (
            1.,
            if hit > 0 {
                a
            } else {
                v.widgets.noninteractive.bg_stroke.color
            },
        );
        let r = if key == "Enter" && layout.is_iso() {
            // The two-row return key has a narrower lower stem on ISO boards.
            let mut stem = r.translate(vec2(0., unit));
            stem.min.x += unit * 0.25;
            stem.min.y = r.bottom();
            ui.painter().rect_filled(r, 0., fill);
            ui.painter().rect_filled(stem, 0., fill);
            ui.painter().add(egui::Shape::closed_line(
                vec![
                    r.left_top(),
                    r.right_top(),
                    stem.right_bottom(),
                    stem.left_bottom(),
                    stem.left_top(),
                    r.left_bottom(),
                ],
                stroke,
            ));
            r.union(stem)
        } else {
            ui.painter()
                .rect(r, unit * 0.11, fill, stroke, StrokeKind::Inside);
            r
        };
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
            .on_hover_text(format!("{label} ({key})   ×{hit}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rollover_counts_physical_presses_once() {
        let mut t = Tester::default();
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

    #[test]
    fn renders_ansi_and_iso_layouts_cleanly() {
        let ctx = Context::default();
        let mut tester = Tester {
            init_started: true,
            detected: Some((LayoutId::Dvorak, "English (Dvorak)".to_owned())),
            ..Default::default()
        };
        assert_eq!(tester.active_layout(), LayoutId::Dvorak);
        tester.prefs.manual_layout = Some(LayoutId::QwertzDe);
        assert_eq!(tester.active_layout(), LayoutId::QwertzDe);
        tester.record("IntlBackslash".to_owned(), true);
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0., 0.), vec2(1000., 600.))),
            ..Default::default()
        };
        let mut out = ctx.run_ui(raw.take(), |ui| tester.show(ui));
        out.textures_delta.clear();
    }
}
