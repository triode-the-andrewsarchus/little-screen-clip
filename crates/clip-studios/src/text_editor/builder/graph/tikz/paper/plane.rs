//! Map SVG groups, TeX coordinates and pointer positions through the same
//! camera. The authored origin stays fixed when new content grows the page.
use super::*;
use clip_diagrams::diagram::tikz::Mark;
use clip_ui::vectors::svg::{Geometry, Trace};
use egui::emath::RectTransform;
use little_clip_render::diagram::DrawingLayout;

pub(super) struct Part<'a> {
    pub index: usize,
    pub rect: Rect,
    pub trace: Option<&'a Trace>,
}

pub(super) struct Plane<'a> {
    pub parts: Vec<Part<'a>>,
    pub image: Rect,
    pub map: RectTransform,
    pub unit: Vec2,
    pub origin: Pos2,
}

struct Index<'a> {
    parts: Vec<Part<'a>>,
    zero: Vec2,
    scale: f32,
}

impl<'a> Index<'a> {
    fn read(geo: &'a Geometry, items: &[Item]) -> Self {
        let mut index = Self {
            parts: vec![],
            zero: Vec2::ZERO,
            scale: 0.,
        };
        for (id, &rect) in &geo.groups {
            match Mark::read(id) {
                Some(Mark::Statement(span)) => {
                    if let Ok(i) = items.binary_search_by_key(&span.start, |item| item.range.start)
                        && items[i].range.end == span.end
                    {
                        index.parts.push(Part {
                            index: i,
                            rect,
                            trace: geo.traces.get(id),
                        });
                    }
                }
                Some(Mark::Plane { zero, width }) if width > 0. => {
                    let ratio = geo.size.x / width;
                    index.zero = Vec2::from(zero) * ratio;
                    index.scale = ratio * 72. / 2.54;
                }
                _ => {}
            }
        }
        index.parts.sort_by_key(|p| p.index);
        index
    }
}

impl<'a> Plane<'a> {
    pub fn prepare(
        frame: &'a NativeFrame,
        items: &[Item],
        view: &mut View,
        ui: &Ui,
        response: &egui::Response,
    ) -> Option<Self> {
        let geo = frame.geometry.as_deref()?;
        let mut index = Index::read(geo, items);
        // An empty figure contains no SVG groups. Use the renderer's
        // centered origin and PostScript conversion until the first mark.
        let blank = items.is_empty() && index.parts.is_empty() && index.scale == 0.;
        if blank {
            index.zero = geo.size * 0.5;
            index.scale = 96. / 2.54;
        }
        let ready =
            frame.fresh && index.zero.is_finite() && index.scale.is_finite() && index.scale > 0.;
        if !ready {
            return None;
        }
        let layout = DrawingLayout {
            origin: [-f64::from(index.zero.x), -f64::from(index.zero.y)],
            size: frame.layout.size,
        };
        view.update(ui, response, layout, if blank { 1.65 } else { 5. });
        let image = view.image(layout, response.rect);
        let map = RectTransform::from_to(Rect::from_min_size(Pos2::ZERO, geo.size), image);
        let origin = map * index.zero.to_pos2();
        let unit = map.scale() * vec2(index.scale, -index.scale);
        Some(Self {
            parts: index.parts,
            image,
            map,
            origin,
            unit,
        })
    }
    pub fn cm(&self, pos: Pos2, mapping: Mapping, snap: bool) -> Vec2 {
        let delta = ((pos - self.origin) / self.unit - mapping.offset) / mapping.scale;
        super::snap_cm(delta, snap)
    }
    pub fn screen(&self, p: Vec2, mapping: Mapping) -> Pos2 {
        self.origin + (mapping.offset + p * mapping.scale) * self.unit
    }
    pub fn item_rect(&self, index: usize) -> Option<Rect> {
        self.parts
            .iter()
            .filter(|p| p.index == index)
            .map(|part| self.map.transform_rect(part.rect))
            .reduce(Rect::union)
    }
    pub fn pick(&self, items: &[Item], pointer: Pos2) -> Option<usize> {
        let mut best = None;
        let mut tolerance = 6.0;
        let point = self.map.inverse() * pointer;
        for part in self.parts.iter().rev() {
            let rect = self.map.transform_rect(part.rect);
            if !rect.expand(tolerance).contains(pointer) {
                continue;
            }
            let kind = items[part.index].kind;
            let distance = match (kind, part.trace) {
                (Command::Node, _) | (_, None) => rect.distance_to_pos(pointer),
                (_, Some(trace)) => trace.distance(point) * self.map.scale().x,
            };
            if distance < tolerance {
                tolerance = distance;
                best = Some(part.index);
                if distance < 0.01 {
                    break;
                }
            }
        }
        best
    }

    pub fn handles(&self, item: &Item) -> Vec<Pos2> {
        let Some(mapping) = item.mapping else {
            return Vec::new();
        };
        if item.points.len() < 2 {
            return Vec::new();
        }
        item.points
            .iter()
            .map(|q| self.screen(q.cm(), mapping))
            .collect()
    }
}
