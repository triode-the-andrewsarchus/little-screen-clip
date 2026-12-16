use super::{
    color::{Editor, MIX, bytes, mix},
    *,
};
use crate::tools::view::number_size;
use egui::{Pos2, Rect, Sense, StrokeKind, TextureHandle};
use image::{Rgba, RgbaImage};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, PartialEq)]
struct Ramp {
    stops: Vec<(f32, Rgb)>,
    mode: usize,
    bits: u8,
    dither: bool,
}
impl Default for Ramp {
    fn default() -> Self {
        Self {
            stops: vec![
                (0., [17, 30, 72]),
                (0.46, [141, 87, 177]),
                (0.76, [252, 139, 116]),
                (1., [255, 231, 162]),
            ],
            mode: 0,
            bits: 5,
            dither: true,
        }
    }
}
impl Ramp {
    fn sample(&self, t: f32) -> [f32; 3] {
        let i = self
            .stops
            .partition_point(|(v, _)| *v < t)
            .clamp(1, self.stops.len() - 1);
        let (a, x) = self.stops[i - 1];
        let (b, y) = self.stops[i];
        mix(x, y, (t - a) / (b - a), self.mode)
    }
    fn add(&mut self, t: f32) -> usize {
        let i = self.stops.partition_point(|(v, _)| *v < t);
        if let Some(j) = self.stops.iter().position(|(v, _)| (v - t).abs() < 0.002) {
            return j;
        }
        if self.stops.len() == 32 {
            return i.min(31);
        }
        self.stops.insert(i, (t, bytes(self.sample(t))));
        i
    }
    fn render(&self, w: u32, h: u32, cancel: &AtomicBool) -> Result<RgbaImage, String> {
        const MATRIX: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
        let levels = ((1u16 << self.bits) - 1) as f32;
        let row: Vec<_> = (0..w)
            .map(|x| self.sample(x as f32 / (w - 1) as f32))
            .collect();
        let mut result = RgbaImage::new(w, h);
        for (y, line) in result.rows_mut().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            for (x, pixel) in line.enumerate() {
                let threshold = if self.dither {
                    (f32::from(MATRIX[y % 4][x % 4]) + 0.5) / 16.
                } else {
                    0.5
                };
                let [r, g, b] = bytes(row[x].map(|v| (v * levels + threshold).floor() / levels));
                *pixel = Rgba([r, g, b, 255]);
            }
        }
        Ok(result)
    }
    fn css(&self) -> String {
        let space = match self.mode {
            0 => "oklab",
            1 => "srgb-linear",
            _ => "srgb",
        };
        let points = if self.mode == 2 {
            (0..=64)
                .map(|i| {
                    let t = i as f32 / 64.;
                    (t, bytes(self.sample(t)))
                })
                .collect()
        } else {
            self.stops.clone()
        };
        let stops: Vec<_> = points
            .into_iter()
            .map(|(t, c)| format!("{} {:.2}%", hex(color(c)), 100. * t))
            .collect();
        format!("linear-gradient(90deg in {space}, {})", stops.join(", "))
    }
}
pub(super) struct Studio {
    ramp: Ramp,
    selected: usize,
    editor: Editor,
    undo: Undoer<Ramp>,
    dimensions: [u32; 2],
    preview: Option<(Ramp, [u32; 2], TextureHandle)>,
}
impl Default for Studio {
    fn default() -> Self {
        Self {
            ramp: Ramp::default(),
            selected: 1,
            editor: Editor::default(),
            undo: Undoer::default(),
            dimensions: [1920, 256],
            preview: None,
        }
    }
}
impl Studio {
    pub(super) fn show(&mut self, ui: &mut Ui, height: f32, files: &mut Files) {
        ui.horizontal_wrapped(|ui| {
            choices(ui, &mut self.ramp.mode, MIX);
            ui.separator();
            ui.checkbox(&mut self.ramp.dither, "Ordered dither");
            ui.add(egui::Slider::new(&mut self.ramp.bits, 1..=8).text("bits/channel"));
            history(ui, &mut self.undo, &mut self.ramp);
            self.selected = self.selected.min(self.ramp.stops.len() - 1);
        });
        self.strip(ui, (height * 0.18).clamp(85., 170.));
        ui.horizontal_wrapped(|ui| {
            let n = self.ramp.stops.len();
            ui.strong(format!("Stop {} of {n}", self.selected + 1));
            let inner = self.selected > 0 && self.selected + 1 < n;
            if inner {
                let min = self.ramp.stops[self.selected - 1].0 + 0.001;
                let max = self.ramp.stops[self.selected + 1].0 - 0.001;
                let mut v = self.ramp.stops[self.selected].0 * 100.;
                if ui
                    .add(
                        egui::DragValue::new(&mut v)
                            .min_size(number_size(ui, "888.8%"))
                            .range((min * 100.)..=((max.max(min)) * 100.))
                            .speed(0.1)
                            .suffix("%"),
                    )
                    .changed()
                {
                    self.ramp.stops[self.selected].0 = v / 100.;
                }
            }
            let del = ui.add_enabled(inner, egui::Button::new("Remove")).clicked()
                || (!ui.ctx().text_edit_focused() && ui.input(|i| i.key_pressed(Key::Delete)));
            if inner && del {
                self.ramp.stops.remove(self.selected);
            }
            if ui.button("Reverse").clicked() {
                self.ramp.stops.reverse();
                for (t, _) in &mut self.ramp.stops {
                    *t = 1. - *t;
                }
                self.selected = self.ramp.stops.len() - 1 - self.selected;
            }
            if ui.button("Reset").clicked() {
                self.ramp = Ramp::default();
                self.selected = 1;
            }
            ui.weak("Click the ramp to add a stop · drag a handle to move it");
        });
        ui.separator();
        ui.columns(2, |cols| {
            cols[0].horizontal(|ui| self.editor.picker.layout_controls(ui));
            self.editor.field(
                &mut cols[0],
                (height - 305. - (height * 0.18).clamp(85., 170.)).clamp(155., 400.),
                &mut self.ramp.stops[self.selected].1,
            );
            let ui = &mut cols[1];
            ui.strong("Color stops");
            egui::ScrollArea::vertical()
                .id_salt("gradient_stops")
                .max_height((height * 0.17).clamp(76., 198.))
                .show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (i, &(v, c)) in self.ramp.stops.iter().enumerate() {
                            let text = egui::RichText::new(format!("{:.1}%", v * 100.))
                                .color(super::color::ink(c));
                            let button = egui::Button::new(text).fill(color(c));
                            let response = ui
                                .add_sized([80., 36.], button)
                                .on_hover_text(hex(color(c)));
                            if i == self.selected {
                                ui.painter().rect_stroke(
                                    response.rect.shrink(1.),
                                    5.,
                                    (2., super::color::ink(c)),
                                    StrokeKind::Inside,
                                );
                            }
                            if response.clicked() {
                                self.selected = i;
                            }
                        }
                    });
                });
            ui.separator();
            self.export(ui, files);
        });
    }

    fn export(&mut self, ui: &mut Ui, files: &mut Files) {
        ui.heading("Export");
        ui.horizontal_wrapped(|ui| {
            for (v, label) in self.dimensions.iter_mut().zip(["Width", "Height"]) {
                ui.label(label);
                ui.add(
                    egui::DragValue::new(v)
                        .min_size(number_size(ui, "8888 px"))
                        .range(2..=4096)
                        .suffix(" px"),
                );
            }
        });
        let [w, h] = self.dimensions;
        let ramp = self.ramp.clone();
        files.png_export(ui, "gradient.png", move |cancel| ramp.render(w, h, cancel));
        if ui.button("Copy CSS gradient").clicked() {
            ui.ctx().copy_text(self.ramp.css());
        }
        ui.weak(if self.ramp.mode==2 { "CSS approximates the paint blend with 65 samples. PNG includes dithering and bit depth." } else { "CSS uses smooth colors. PNG includes bit depth and dithering." });
    }
    fn strip(&mut self, ui: &mut Ui, height: f32) {
        let (bounds, response) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
        let rect = bounds.shrink2(vec2(10., 15.));
        let w = (rect.width() * ui.ctx().pixels_per_point()).clamp(2., 4096.) as u32;
        let h = (rect.height() * ui.ctx().pixels_per_point())
            .round()
            .clamp(2., 4096.) as u32;
        if self
            .preview
            .as_ref()
            .is_none_or(|(r, size, _)| *r != self.ramp || *size != [w, h])
            && let Ok(img) = self.ramp.render(w, h, &AtomicBool::new(false))
        {
            self.preview = Some((
                self.ramp.clone(),
                [w, h],
                super::super::palette::artwork::texture(ui.ctx(), &img),
            ));
        }
        if let Some((_, _, t)) = &self.preview {
            ui.painter().image(
                t.id(),
                rect,
                Rect::from_min_max(Pos2::ZERO, egui::pos2(1., 1.)),
                Color32::WHITE,
            );
        }
        if let Some(p) = response.interact_pointer_pos() {
            let x = |p: Pos2| ((p.x - rect.left()) / rect.width()).clamp(0., 1.);
            if response.clicked() || response.drag_started() {
                let t = x(ui.input(|i| i.pointer.press_origin()).unwrap_or(p));
                let nearest = self
                    .ramp
                    .stops
                    .iter()
                    .enumerate()
                    .min_by(|(_, a), (_, b)| (a.0 - t).abs().total_cmp(&(b.0 - t).abs()))
                    .map(|(i, _)| i)
                    .unwrap_or(0);
                self.selected = if (self.ramp.stops[nearest].0 - t).abs() * rect.width() < 10. {
                    nearest
                } else {
                    self.ramp.add(t)
                };
            }
            if response.dragged() && self.selected > 0 && self.selected + 1 < self.ramp.stops.len()
            {
                let min = self.ramp.stops[self.selected - 1].0 + 0.001;
                let max = self.ramp.stops[self.selected + 1].0 - 0.001;
                self.ramp.stops[self.selected].0 = x(p).clamp(min, max.max(min));
            }
        }
        for (i, &(t, c)) in self.ramp.stops.iter().enumerate() {
            let p = rect.left_bottom() + vec2(t * rect.width(), 0.);
            let handle = Rect::from_center_size(p, vec2(17., 26.));
            ui.painter().rect_filled(handle, 4., color(c));
            ui.painter()
                .rect_stroke(handle, 4., (2., Color32::BLACK), StrokeKind::Inside);
            if i == self.selected {
                ui.painter().rect_stroke(
                    handle.expand(1.),
                    4.,
                    (2., ui.visuals().text_color()),
                    StrokeKind::Outside,
                );
            }
        }
    }
}
#[test]
fn inserted_stop_and_dither_preserve_bounds() {
    let mut r = Ramp::default();
    let c = bytes(r.sample(0.3));
    let i = r.add(0.3);
    assert_eq!(r.stops[i], (0.3, c));
    assert_eq!(r.add(0.), 0);
    r.bits = 1;
    let img = r.render(128, 4, &AtomicBool::new(false)).unwrap();
    assert!(img.as_raw().iter().all(|v| matches!(v, 0 | 255)));
}
