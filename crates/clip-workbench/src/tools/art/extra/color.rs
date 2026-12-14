use super::*;
use little_clip_core::{
    Oklab,
    palette::{contrast_ratio, relative_luminance},
};
use palette::{LinSrgb, Srgb};

pub(super) const MIX: &[&str] = &["OKLab", "Linear light", "Paint", "sRGB"];

pub(super) fn linear([r, g, b]: Rgb) -> [f32; 3] {
    Srgb::new(r, g, b).into_format::<f32>().into_linear().into()
}
pub(super) fn encode([r, g, b]: [f32; 3]) -> [f32; 3] {
    let c: Srgb = Srgb::from_linear(LinSrgb::new(r, g, b));
    [c.red, c.green, c.blue].map(|v| v.clamp(0., 1.))
}
fn lab([r, g, b]: Rgb) -> Oklab {
    Oklab::from_rgb(r, g, b)
}
pub(super) fn mix(a: Rgb, b: Rgb, t: f32, mode: usize) -> [f32; 3] {
    let norm = |rgb: Rgb| rgb.map(|v| f32::from(v) / 255.);
    if t <= 0. || a == b {
        return norm(a);
    }
    if t >= 1. {
        return norm(b);
    }
    let lerp = |x: f32, y: f32| x + t * (y - x);
    match mode {
        0 => {
            let (a, b) = (lab(a), lab(b));
            let (r, g, b) = little_clip_ops::creative_fx::oklab_to_srgb(
                lerp(a.l, b.l),
                lerp(a.a, b.a),
                lerp(a.b, b.b),
            );
            [r, g, b]
        }
        1 | 2 => {
            let (a, b) = (linear(a), linear(b));
            // Three-band infinite-layer Kubelka–Munk approximation with equal scattering.
            // Floor reflectance to avoid infinite absorption for a zero channel.
            let ks = |r: f32| (1. - r).powi(2) / (2. * r.max(0.002));
            encode(std::array::from_fn(|i| {
                if mode == 1 {
                    lerp(a[i], b[i])
                } else {
                    let k = lerp(ks(a[i]), ks(b[i]));
                    1. / (1. + k + (k * (k + 2.)).sqrt())
                }
            }))
        }
        _ => std::array::from_fn(|i| lerp(f32::from(a[i]), f32::from(b[i])) / 255.),
    }
}
pub(super) fn bytes(values: [f32; 3]) -> Rgb {
    values.map(|v| (v * 255.).round() as u8)
}

pub(super) fn ink([r, g, b]: Rgb) -> Color32 {
    if relative_luminance(r, g, b) > 0.179 {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}
pub(super) fn swatch(ui: &mut Ui, c: Rgb, w: f32, h: f32) -> egui::Response {
    let label = hex(color(c));
    let response = ui.add_sized(
        [w, h],
        egui::Button::new(egui::RichText::new(&label).color(ink(c)).monospace()).fill(color(c)),
    );
    if response.clicked() {
        ui.ctx().copy_text(label);
    }
    response.on_hover_text("Copy hex")
}

#[derive(Default)]
pub(super) struct Editor {
    picker: Picker,
    text: String,
    previous: Option<Rgb>,
}
impl Editor {
    pub(super) fn show(&mut self, ui: &mut Ui, height: f32, c: &mut Rgb) {
        let changed = self.picker.show(ui, height, c);
        if changed || self.previous != Some(*c) {
            self.text = hex(color(*c));
        }
        ui.horizontal_wrapped(|ui| {
            let edit = ui.add(
                egui::TextEdit::singleline(&mut self.text)
                    .char_limit(7)
                    .desired_width(95.),
            );
            let raw = self.text.trim_start_matches('#');
            if edit.changed()
                && raw.len() == 6
                && let Ok(n) = u32::from_str_radix(raw, 16)
            {
                let [_, r, g, b] = n.to_be_bytes();
                *c = [r, g, b];
            }
            if edit.lost_focus() {
                self.text = hex(color(*c));
            }
            swatch(ui, *c, 88., 25.);
            let [r, g, b] = *c;
            let css = format!("rgb({r}, {g}, {b})");
            if ui.button(&css).on_hover_text("Copy CSS").clicked() {
                ui.ctx().copy_text(css);
            }
        });
        self.previous = Some(*c);
    }
}

#[derive(Clone, PartialEq)]
struct Pair {
    colors: [Rgb; 2],
    t: f32,
}
impl Default for Pair {
    fn default() -> Self {
        Self {
            colors: [[36, 93, 170], [251, 192, 54]],
            t: 0.5,
        }
    }
}
#[derive(Default)]
pub(super) struct Lab {
    pair: Pair,
    active: usize,
    editor: Editor,
    undo: Undoer<Pair>,
    harmony: usize,
}
impl Lab {
    pub(super) fn set_color(&mut self, index: usize, color: Rgb) {
        self.undo.add_undo(&self.pair);
        self.pair.colors[index] = color;
        self.active = index;
    }
    pub(super) fn show(&mut self, ui: &mut Ui, height: f32) {
        ui.horizontal_wrapped(|ui| {
            for (i, c) in self.pair.colors.into_iter().enumerate() {
                let name = if i == 0 { "A" } else { "B" };
                let label = egui::RichText::new(format!("{name}    {}", hex(color(c))))
                    .color(ink(c))
                    .monospace();
                let button = egui::Button::new(label).fill(color(c));
                let response = ui.add_sized([145., 36.], button);
                if response.clicked() {
                    self.active = i;
                }
                if self.active == i {
                    ui.painter().rect_stroke(
                        response.rect.expand(1.),
                        6.,
                        (2., ui.visuals().text_color()),
                        egui::StrokeKind::Outside,
                    );
                }
                response.on_hover_text(format!("Edit color {name}"));
            }
            if ui.button("Swap").clicked() {
                self.pair.colors.swap(0, 1);
                self.active = 1 - self.active;
            }
            history(ui, &mut self.undo, &mut self.pair);
            if ui.button("Reset").clicked() {
                self.pair = Pair::default();
            }
        });
        ui.separator();
        ui.columns(2, |cols| {
            self.editor.show(
                &mut cols[0],
                (height - 237.).clamp(160., 510.),
                &mut self.pair.colors[self.active],
            );
            self.blends(&mut cols[1]);
            cols[1].separator();
            self.harmonies(&mut cols[1]);
        });
    }
    fn blends(&mut self, ui: &mut Ui) {
        let [a, b] = self.pair.colors;
        ui.horizontal_wrapped(|ui| {
            ui.strong("Blend");
            ui.label("A");
            ui.add(egui::Slider::new(&mut self.pair.t, 0.0..=1.0).fixed_decimals(2));
            ui.label("B");
        });
        for (mode, name) in MIX.iter().enumerate() {
            ui.horizontal(|ui| {
                let label = ui.add_sized([86., 30.], egui::Label::new(*name));
                if mode == 2 {
                    label.on_hover_text(
                        "A three-band approximation with equal scattering. Actual pigments vary.",
                    );
                }
                let (rect, response) = ui.allocate_exact_size(
                    vec2((ui.available_width() - 108.).max(25.), 36.),
                    egui::Sense::click_and_drag(),
                );
                if (response.clicked() || response.dragged())
                    && let Some(pos) = response.interact_pointer_pos()
                {
                    self.pair.t = ((pos.x - rect.left()) / rect.width()).clamp(0., 1.);
                }
                let sample = |t| bytes(mix(a, b, t, mode));
                for i in 0..128 {
                    let x = |n| rect.left() + rect.width() * n as f32 / 128.;
                    ui.painter().rect_filled(
                        egui::Rect::from_x_y_ranges(x(i)..=x(i + 1) + 0.5, rect.y_range()),
                        0.,
                        color(sample(i as f32 / 127.)),
                    );
                }
                let p = rect.left_center() + vec2(rect.width() * self.pair.t, 0.);
                ui.painter().circle_stroke(p, 5., (3., Color32::BLACK));
                ui.painter().circle_stroke(p, 5., (1.5, Color32::WHITE));
                swatch(ui, sample(self.pair.t), 94., 36.);
            });
        }
        ui.separator();
        let ratio = contrast_ratio(a.into(), b.into());
        ui.horizontal_wrapped(|ui| {
            ui.heading(format!("Contrast   {ratio:.2}∶1"));
            ui.label(match ratio {
                r if r >= 7. => "AAA · body text",
                r if r >= 4.5 => "AA · body text",
                r if r >= 3. => "AA · large text only",
                _ => "Below AA for text",
            });
        });
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 65.), egui::Sense::hover());
        ui.painter().rect_filled(r, 5., color(b));
        ui.painter().text(
            r.center(),
            egui::Align2::CENTER_CENTER,
            "The quick brown fox   Aa 123",
            egui::FontId::proportional(20.),
            color(a),
        );
    }
    fn harmonies(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.strong(if self.active == 0 {
                "Harmony from A"
            } else {
                "Harmony from B"
            });
            let names = [
                "Complement",
                "Analogous",
                "Triad",
                "Square",
                "Split complement",
            ];
            egui::ComboBox::from_id_salt("harmony")
                .selected_text(names[self.harmony])
                .width(174.)
                .show_ui(ui, |ui| {
                    for (i, name) in names.iter().enumerate() {
                        ui.selectable_value(&mut self.harmony, i, *name);
                    }
                });
        });
        let base = lab(self.pair.colors[self.active]).to_oklch();
        let angles: &[f32] = match self.harmony {
            0 => &[0., 180.],
            1 => &[-60., -30., 0., 30., 60.],
            2 => &[0., 120., 240.],
            3 => &[0., 90., 180., 270.],
            _ => &[0., 150., 210.],
        };
        ui.horizontal_wrapped(|ui| {
            let w = (ui.available_width() + ui.spacing().item_spacing.x) / angles.len() as f32
                - ui.spacing().item_spacing.x;
            for &angle in angles {
                let c = base.rotate_hue(angle).to_rgb().into();
                swatch(ui, c, w.max(96.), 45.);
            }
        });
        ui.horizontal_wrapped(|ui| {
            let css = format!("oklch({:.4} {:.4} {:.1})", base.l, base.c, base.h);
            if ui.button(&css).on_hover_text("Copy CSS").clicked() {
                ui.ctx().copy_text(css);
            }
            ui.weak("Click a swatch to copy");
        });
    }
}

#[test]
fn mixes_preserve_endpoints_and_linear_light_is_brighter() {
    let a = [0; 3];
    let b = [255; 3];
    for mode in 0..4 {
        assert_eq!(bytes(mix(a, b, 0., mode)), a);
        assert_eq!(bytes(mix(a, b, 1., mode)), b);
    }
    assert_eq!(bytes(mix(a, b, 0.5, 1)), [188; 3]);
    assert_eq!(bytes(mix(a, b, 0.5, 3)), [128; 3]);
    assert!(bytes(mix(a, b, 0.5, 2))[0] < 128);
}
