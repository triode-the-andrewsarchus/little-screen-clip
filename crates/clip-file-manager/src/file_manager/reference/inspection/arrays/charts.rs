//! One colour scale and sampled value domain across all three views.
use super::*;
use clip_file_formats::inspection::arrays::color;
use egui::{Painter, Pos2, TextureHandle, TextureOptions};
use std::sync::{Arc, OnceLock};

pub(super) type Key<'a> = (u64, usize, &'a [usize]);
type Texture = Arc<OnceLock<TextureHandle>>;
#[derive(Default)]
struct Heatmap;
impl egui::cache::ComputerMut<Key<'_>, Texture> for Heatmap {
    fn compute(&mut self, _: Key<'_>) -> Texture {
        Texture::default()
    }
}

fn number(v: f64) -> String {
    if v != 0. && !(0.001..100000.).contains(&v.abs()) {
        format!("{v:.3e}")
    } else {
        format!("{v:.4}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_owned()
    }
}

pub(super) fn range(plane: &Plane, units: &str) -> String {
    match plane.limits {
        Some([lo, hi]) => format!("{} … {} {units}", number(lo), number(hi)),
        None => "No finite values".into(),
    }
}

fn coordinates(plane: &Plane, index: usize) -> Option<String> {
    let lat = plane.lat.get(index).copied().flatten()?;
    let lon = plane.lon.get(index).copied().flatten()?;
    Some(format!("{lat:.3}°  {lon:.3}°"))
}

pub(super) fn value(plane: &Plane, dataset: &Dataset, index: usize) -> String {
    let val = plane.values[index].map_or_else(|| "Missing".to_string(), number);
    let axis = dataset.slice_axes().len();
    let mut position = vec![];
    for i in axis..dataset.shape.len() {
        let offset = if i + 1 == dataset.shape.len() {
            index % plane.width
        } else {
            index / plane.width
        };
        position.push(format!(
            "{} {}",
            dataset.axis_name(i),
            offset * dataset.sample_stride(i)
        ));
    }
    if let Some(coords) = coordinates(plane, index) {
        position.push(format!("Lat / lon  {coords}"));
    }
    format!("{}\n{val} {}", position.join("  ·  "), dataset.units)
}

pub(super) struct Plot<'a> {
    p: Painter,
    rect: Rect,
    plane: &'a Plane,
    c: WorkbenchColors,
}

impl<'a> Plot<'a> {
    pub(super) fn new(ui: &Ui, rect: Rect, plane: &'a Plane, c: WorkbenchColors) -> Self {
        let p = ui.painter_at(rect);
        p.rect_filled(rect, 3., c.recessed);
        Self { p, rect, plane, c }
    }

    pub(super) fn hit(&self, mouse: Pos2) -> Option<usize> {
        if !self.rect.is_positive() || !self.rect.contains(mouse) {
            return None;
        }
        let axes = (mouse - self.rect.min) / self.rect.size();
        let x = ((axes.x * self.plane.width as f32) as usize).min(self.plane.width - 1);
        let y = ((axes.y * self.plane.height as f32) as usize).min(self.plane.height - 1);
        Some(y * self.plane.width + x)
    }

    pub(super) fn map(&mut self, ui: &Ui, key: Key<'_>, borders: bool) {
        // Match the lifetime of the visible strip or selected slice.
        let slot = ui.memory_mut(|m| {
            m.caches
                .cache::<egui::cache::FrameCache<Texture, Heatmap>>()
                .get(key)
                .clone()
        });
        let plane = self.plane;
        let texture = slot.get_or_init(|| {
            let image =
                egui::ColorImage::from_rgba_premultiplied([plane.width, plane.height], &plane.rgba);
            ui.ctx()
                .load_texture("Scientific sample", image, TextureOptions::NEAREST)
        });
        if self.rect.width() > 340. && self.rect.height() > 90. {
            self.legend();
            if !plane.lat.is_empty() {
                self.map_labels();
            }
        }
        let size = vec2(plane.width as f32, plane.height as f32);
        let fit = (self.rect.size() / size).min_elem();
        self.rect = Rect::from_center_size(
            self.rect.center(),
            (size * fit).max(self.rect.size() * 0.15),
        );
        self.p.image(
            texture.id(),
            self.rect,
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            Color32::WHITE,
        );
        if borders {
            let painter = self.p.with_clip_rect(self.rect);
            let stroke = egui::Stroke::new(1., Color32::from_black_alpha(160));
            for line in &plane.borders {
                painter.line_segment(line.map(|[u, v]| self.rect.lerp_inside(vec2(u, v))), stroke);
            }
        }
    }

    fn map_labels(&mut self) {
        let bottom = self.plane.values.len() - self.plane.width;
        for (row, y, align) in [
            (0, self.rect.top(), Align2::LEFT_TOP),
            (bottom, self.rect.bottom(), Align2::LEFT_BOTTOM),
        ] {
            for (col, x, align) in [
                (0, self.rect.left(), align),
                (
                    self.plane.width - 1,
                    self.rect.right(),
                    align.with_x(egui::Align::RIGHT),
                ),
            ] {
                if let Some(label) = coordinates(self.plane, row + col) {
                    self.p.text(
                        pos2(x, y),
                        align,
                        label,
                        FontId::proportional(11.),
                        self.c.text_secondary,
                    );
                }
            }
        }
        self.rect = self.rect.shrink2(vec2(0., 16.));
    }

    fn legend(&mut self) {
        let Some([lo, hi]) = self.plane.limits else {
            return;
        };
        let x = self.rect.right() - 84.;
        self.rect.max.x = x - 10.;
        let top = self.rect.top() + 6.;
        let bottom = self.rect.bottom() - 6.;
        let h = (bottom - top) / 48.;
        for i in 0..48 {
            let [r, g, b, _] = color(i as f32 / 47.);
            self.p.rect_filled(
                Rect::from_min_size(pos2(x, bottom - (i + 1) as f32 * h), vec2(10., h + 0.5)),
                0.,
                Color32::from_rgb(r, g, b),
            );
        }
        for (t, val) in [(0., hi), (0.5, hi * 0.5 + lo * 0.5), (1., lo)] {
            self.p.text(
                pos2(x + 15., egui::lerp(top..=bottom, t)),
                Align2::LEFT_CENTER,
                number(val),
                FontId::proportional(11.),
                self.c.text_primary,
            );
        }
    }

    pub(super) fn profile(&mut self, row: usize, hover: Option<Pos2>) -> Option<usize> {
        let plane = self.plane;
        if self.rect.width() > 300. && self.rect.height() > 78. {
            self.legend();
        }
        self.rect = self.rect.shrink(2.);
        if !self.rect.is_positive() {
            return None;
        }
        for f in [0.25, 0.5, 0.75] {
            let y = self.rect.top() + f * self.rect.height();
            self.p
                .hline(self.rect.x_range(), y, (1., self.c.border_subtle));
        }
        let mut previous = None;
        let (start, count) = if plane.width == 1 {
            (0, plane.height)
        } else {
            (row * plane.width, plane.width)
        };
        for (i, value) in plane.values[start..start + count].iter().enumerate() {
            let Some(value) = value else {
                previous = None;
                continue;
            };
            let x = self.rect.left() + (i as f32 + 0.5) * self.rect.width() / count as f32;
            let point = pos2(
                x,
                self.rect.bottom() - self.rect.height() * plane.normalized(*value),
            );
            if let Some(a) = previous {
                self.p.line_segment([a, point], (1.7, self.c.link));
            }
            self.p.circle_filled(point, 1.5, self.c.link);
            previous = Some(point);
        }
        let mouse = hover.filter(|p| self.rect.contains(*p))?;
        let x = (mouse.x - self.rect.left()) / self.rect.width();
        Some(start + ((x * count as f32) as usize).min(count - 1))
    }

    pub(super) fn histogram(&self, hover: Option<Pos2>) -> Option<String> {
        let bins = &self.plane.histogram;
        let peak = bins.iter().max().copied()?.max(1) as f32;
        let width = self.rect.width() / bins.len() as f32;
        if width <= 0. {
            return None;
        }
        let mut hint = None;
        for (i, &count) in bins.iter().enumerate() {
            let x = self.rect.left() + width * i as f32;
            let h = self.rect.height() * count as f32 / peak;
            let mut rect = Rect::from_min_size(
                pos2(x, self.rect.bottom() - h),
                vec2((width - 1.).max(0.5), h),
            );
            let [r, g, b, _] = color(i as f32 / (bins.len() - 1) as f32);
            self.p.rect_filled(rect, 0., Color32::from_rgb(r, g, b));
            if hover.is_some_and(|p| p.x >= x && p.x < x + width)
                && let Some([lo, hi]) = self.plane.limits
            {
                rect.min.y = self.rect.top();
                self.p.rect_stroke(
                    rect,
                    0.,
                    (1., self.c.text_primary),
                    egui::StrokeKind::Inside,
                );
                let edge = |n: usize| {
                    let f = n as f64 / bins.len() as f64;
                    number((1. - f) * lo + f * hi)
                };
                hint = Some(format!("{} … {}\n{count} samples", edge(i), edge(i + 1)));
            }
        }
        hint
    }
}
