//! HSLuv editing keeps the unquantized coordinates while the node stores sRGB.
use super::graph::{Rgb, color};
use crate::tools::view::number_size;
use egui::{Color32, Mesh, Rect, Sense, Ui, Vec2, pos2, vec2};
use palette::{FromColor, Hsluv, Srgb};
use std::sync::Arc;

#[derive(Clone, Copy, Default, PartialEq)]
enum Layout {
    #[default]
    Wheel,
    Square,
}

#[derive(Default, Clone, Copy, Debug)]
struct Hsl {
    h: f32,
    s: f32,
    l: f32,
}
impl Hsl {
    fn read([r, g, b]: Rgb, previous: f32) -> Self {
        let c = Hsluv::from_color(Srgb::new(r, g, b).into_format::<f32>());
        let neutral = r == g && g == b;
        Self {
            h: if neutral {
                previous
            } else {
                c.hue.into_positive_degrees()
            },
            s: if neutral { 0. } else { c.saturation },
            l: c.l,
        }
    }
    fn rgb(self) -> Rgb {
        let c = Hsluv::new(self.h, self.s, self.l);
        let rgb = Srgb::from_color(c).into_format::<u8>();
        [rgb.red, rgb.green, rgb.blue]
    }
    fn bar(&mut self, layout: Layout) -> &mut f32 {
        match layout {
            Layout::Wheel => &mut self.l,
            Layout::Square => &mut self.s,
        }
    }
    fn position(self, layout: Layout) -> Vec2 {
        match layout {
            Layout::Wheel => {
                let dir = Vec2::angled(-self.h.to_radians());
                Vec2::splat(0.5) + dir * (self.s / 200.)
            }
            Layout::Square => vec2(self.h / 360., 1. - self.l / 100.),
        }
    }
    fn set_position(&mut self, layout: Layout, pos: Vec2) {
        match layout {
            Layout::Wheel => {
                let delta = pos - Vec2::splat(0.5);
                self.s = (delta.length() * 200.).min(100.);
                if self.s > 0.01 {
                    self.h = (-delta.angle().to_degrees()).rem_euclid(360.);
                }
            }
            Layout::Square => {
                self.h = pos.x.clamp(0., 1.) * 360.;
                self.l = (1. - pos.y.clamp(0., 1.)) * 100.;
            }
        }
    }
}

#[derive(PartialEq, Clone, Copy)]
struct Gradient {
    rect: Rect,
    layout: Layout,
    value: f32,
}
impl Gradient {
    // One polar mesh for the disk, or a rectangular mesh for the hue/lightness plane.
    fn build(self) -> Mesh {
        let mut mesh = Mesh::default();
        const COLUMNS: u32 = 144;
        let rows = if self.layout == Layout::Wheel { 20 } else { 48 };
        for y in 0..=rows {
            let t = y as f32 / rows as f32;
            for x in 0..=COLUMNS {
                let h = 360. * x as f32 / COLUMNS as f32;
                let c = match self.layout {
                    Layout::Wheel => Hsl {
                        h,
                        s: t * 100.,
                        l: self.value,
                    },
                    Layout::Square => Hsl {
                        h,
                        s: self.value,
                        l: t * 100.,
                    },
                };
                let pos = self.rect.min + c.position(self.layout) * self.rect.size();
                mesh.colored_vertex(pos, color(c.rgb()));
                if x != 0 && y != 0 {
                    let i = y * (COLUMNS + 1) + x;
                    let above = i - COLUMNS - 1;
                    mesh.add_triangle(above - 1, above, i);
                    mesh.add_triangle(above - 1, i, i - 1);
                }
            }
        }
        mesh
    }
}
#[derive(Default)]
pub struct Picker {
    layout: Layout,
    hsl: Hsl,
    last: Option<Rgb>,
    mesh: Option<(Gradient, Arc<Mesh>)>,
}
impl Picker {
    pub fn layout_controls(&mut self, ui: &mut Ui) {
        ui.strong("HSLuv");
        ui.separator();
        ui.selectable_value(&mut self.layout, Layout::Wheel, "Wheel");
        ui.selectable_value(&mut self.layout, Layout::Square, "Square");
    }

    pub fn field(&mut self, ui: &mut Ui, height: f32, c: &mut Rgb) -> bool {
        if self.last != Some(*c) {
            self.hsl = Hsl::read(*c, self.hsl.h);
            self.last = Some(*c);
        }
        let (bounds, _) =
            ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        let side = (bounds.width() - 62.).min(height - 18.).max(1.);
        let field = Rect::from_center_size(bounds.center() - vec2(21., 0.), Vec2::splat(side));
        let bar = Rect::from_min_size(field.right_top() + vec2(17., 0.), vec2(23., side));
        let mut changed = self.interact(ui, field, bar);
        ui.weak(match self.layout {
            Layout::Wheel => "Hue × saturation  ·  Lightness",
            Layout::Square => "Hue × lightness  ·  Saturation",
        });
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 5.;
            for (label, v, max, suffix) in [
                ("H", &mut self.hsl.h, 360., "°"),
                ("S", &mut self.hsl.s, 100., "%"),
                ("L", &mut self.hsl.l, 100., "%"),
            ] {
                ui.label(label);
                changed |= ui
                    .add(
                        egui::DragValue::new(v)
                            .min_size(number_size(ui, "888.8%"))
                            .range(0.0..=max)
                            .speed(0.25)
                            .max_decimals(1)
                            .suffix(suffix),
                    )
                    .changed();
            }
        });
        if changed {
            *c = self.hsl.rgb();
            self.last = Some(*c);
        }
        self.paint(ui, field, bar, *c);
        changed
    }
    fn interact(&mut self, ui: &mut Ui, field: Rect, bar: Rect) -> bool {
        let plane = ui
            .interact(field, ui.scope_id().with("plane"), Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::Crosshair);
        let slider = ui
            .interact(
                bar.expand(5.),
                ui.scope_id().with("channel"),
                Sense::click_and_drag(),
            )
            .on_hover_cursor(egui::CursorIcon::ResizeVertical);
        if (plane.is_pointer_button_down_on() || plane.clicked())
            && let Some(pos) = plane.interact_pointer_pos()
        {
            let pos = if self.layout == Layout::Wheel && pos.distance(field.center()) <= 2.0 {
                field.center()
            } else {
                pos
            };
            self.hsl
                .set_position(self.layout, (pos - field.min) / field.size());
            return true;
        }
        if (slider.is_pointer_button_down_on() || slider.clicked())
            && let Some(pos) = slider.interact_pointer_pos()
        {
            *self.hsl.bar(self.layout) =
                100. * ((bar.bottom() - pos.y) / bar.height()).clamp(0., 1.);
            return true;
        }
        false
    }
    fn paint(&mut self, ui: &Ui, rect: Rect, bar: Rect, rgb: Rgb) {
        let p = ui.painter();
        let value = *self.hsl.bar(self.layout);
        let key = Gradient {
            rect,
            layout: self.layout,
            value,
        };
        if self.mesh.as_ref().is_none_or(|(old, _)| *old != key) {
            self.mesh = Some((key, Arc::new(key.build())));
        }
        if let Some((_, mesh)) = &self.mesh {
            p.add(egui::Shape::Mesh(mesh.clone()));
        }
        let center = rect.min + self.hsl.position(self.layout) * rect.size();
        p.circle_filled(center, 8., Color32::BLACK);
        p.circle_filled(center, 6.5, Color32::WHITE);
        p.circle_filled(center, 5., color(rgb));
        let mut strip = Mesh::default();
        for i in 0..=64 {
            let t = i as f32 / 64.;
            let mut c = self.hsl;
            *c.bar(self.layout) = t * 100.;
            if self.layout == Layout::Wheel {
                c.s = 0.;
            }
            let y = bar.bottom() - t * bar.height();
            let tint = color(c.rgb());
            strip.colored_vertex(pos2(bar.left(), y), tint);
            strip.colored_vertex(pos2(bar.right(), y), tint);
            if i > 0 {
                let n = i * 2;
                strip.add_triangle(n - 2, n - 1, n);
                strip.add_triangle(n - 1, n + 1, n);
            }
        }
        p.add(strip);
        let y = bar.bottom() - value * bar.height() / 100.;
        let mark = Rect::from_center_size(pos2(bar.center().x, y), vec2(bar.width() + 9., 6.));
        p.rect_filled(mark, 2., Color32::BLACK);
        p.rect_filled(mark.shrink(1.5), 1., Color32::WHITE);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hsluv_roundtrip_and_red_reference() {
        let red = Hsl::read([255, 0, 0], 0.);
        assert!((red.h - 12.177).abs() < 0.01 && (red.l - 53.237).abs() < 0.01 && red.s > 99.98);
        for rgb in [
            [0; 3],
            [255; 3],
            [130; 3],
            [255, 0, 0],
            [0, 255, 0],
            [0, 0, 255],
            [18, 146, 231],
        ] {
            assert_eq!(Hsl::read(rgb, 90.).rgb(), rgb);
        }
    }
    #[test]
    fn views_track_same_color_and_keep_hue_at_center() {
        let mut c = Hsl::read([199, 54, 230], 0.);
        for layout in [Layout::Wheel, Layout::Square] {
            let mut other = Hsl::default();
            *other.bar(layout) = *c.bar(layout);
            other.set_position(layout, c.position(layout));
            assert_eq!(other.rgb(), c.rgb());
        }
        let mut gray = c;
        gray.set_position(Layout::Wheel, Vec2::splat(0.5));
        assert_eq!(gray.h, c.h);
        assert_eq!(gray.s, 0.);
    }
}
