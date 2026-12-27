//! Map SVG groups, figure coordinates and pointer positions through the same
//! camera. The authored origin stays fixed when new content grows the page.
use super::*;
use clip_diagrams::diagram::figure::Mark;
use clip_ui::vectors::svg::{Geometry, Trace};
use egui::emath::RectTransform;
use little_clip_render::diagram::DrawingLayout;

use crate::diagram_preview::NativeFrame;
use egui::{Color32, Painter, Pos2, Response};

/// Tool gestures last for one source revision. A proposal may carry only
/// a focus index to the new revision.
pub(crate) struct Interaction<T, D> {
    pub tool: T,
    pub drag: Option<D>,
    pub start: Option<usize>,
    pub ink: Color32,
    pub note: Option<&'static str>,
}
impl<T: Default, D> Default for Interaction<T, D> {
    fn default() -> Self {
        Self {
            tool: T::default(),
            drag: None,
            start: None,
            ink: Color32::BLACK,
            note: None,
        }
    }
}
impl<T: Default, D> Interaction<T, D> {
    pub fn cancel(&mut self) {
        self.drag = None;
        self.start = None;
        self.note = None;
    }
}

/// The frame and the editable source share a revision. A stale preview is
/// paint-only until the matching geometry arrives.
pub(crate) struct Page<'a> {
    pub source: &'a str,
    pub palette: &'a AppPalette,
    pub frame: Option<&'a NativeFrame>,
}
impl<'a> Page<'a> {
    pub fn open<T: Default, D, E: Element>(
        &self,
        ui: &mut Ui,
        view: &mut View,
        input: &mut Interaction<T, D>,
        items: &[E],
    ) -> Option<Sheet<'a>> {
        let p = self.palette;
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            input.cancel();
            input.tool = T::default();
        }
        input.ink =
            clip_ui::ui_ext::trace_ink(Color32::WHITE, crate::hex_to_c32(&p.harmonies.base));
        let sheet = Sheet::prepare(ui, view, p, items, self.frame);
        if sheet.is_none() {
            input.cancel();
        }
        sheet
    }
}

pub(crate) trait Element {
    const UNITS: f32;
    const GRID: f32;
    fn span(&self) -> &Range<usize>;
    fn trace(&self) -> bool;
}
pub(crate) struct Part<'a> {
    pub index: usize,
    pub id: &'a str,
    pub rect: Rect,
    pub bounds: Option<Rect>,
    order: usize,
    pub trace: Option<&'a Trace>,
}

pub(crate) struct Plane<'a> {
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
    fn read<E: Element>(geo: &'a Geometry, items: &[E]) -> Self {
        let mut index = Self {
            parts: vec![],
            zero: Vec2::ZERO,
            scale: 0.,
        };
        for (id, &rect) in &geo.groups {
            let (span, bounds, order) = match Mark::read(id) {
                Some(Mark::Plane { zero, width }) if width > 0. => {
                    let ratio = geo.size.x / width;
                    index.zero = Vec2::from(zero) * ratio;
                    index.scale = ratio * E::UNITS;
                    continue;
                }
                Some(Mark::Statement(span)) => (span, None, None),
                Some(Mark::Object {
                    span,
                    center,
                    size,
                    order,
                }) => {
                    let rect = Rect::from_center_size(center.into(), size.into());
                    (span, rect.is_finite().then_some(rect), Some(order))
                }
                _ => continue,
            };
            if let Ok(i) = items.binary_search_by_key(&span.start, |item| item.span().start)
                && *items[i].span() == span
            {
                index.parts.push(Part {
                    id,
                    index: i,
                    rect,
                    bounds,
                    order: order.unwrap_or(i),
                    trace: geo.traces.get(id).filter(|_| items[i].trace()),
                });
            }
        }
        index.parts.sort_by_key(|p| p.order);
        index
    }
}

impl<'a> Plane<'a> {
    fn prepare<E: Element>(
        frame: &'a NativeFrame,
        items: &[E],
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
            index.scale = E::UNITS * 96. / 72.;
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
    pub fn item_rect(&self, index: usize) -> Option<Rect> {
        self.parts
            .iter()
            .filter(|p| p.index == index)
            .map(|part| self.map.transform_rect(part.rect))
            .reduce(Rect::union)
    }
    pub fn pick(&self, pointer: Pos2) -> Option<usize> {
        let mut best = None;
        let mut tolerance = 6.0;
        let point = self.map.inverse() * pointer;
        for part in self.parts.iter().rev() {
            let rect = self.map.transform_rect(part.rect);
            if !rect.expand(tolerance).contains(pointer) {
                continue;
            }
            let distance = match part.trace {
                None => rect.distance_to_pos(pointer),
                Some(trace) => trace.distance(point) * self.map.scale().x,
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

    pub fn grid(&self, paint: &Painter, r: Rect, step: f32) {
        let spacing = self.unit.x * step;
        if !(10.0..=320.).contains(&spacing) {
            return;
        }
        let d = self.origin - r.min;
        let mut y = r.top() + d.y.rem_euclid(spacing);
        while y < r.bottom() {
            let mut x = r.left() + d.x.rem_euclid(spacing);
            while x < r.right() {
                paint.circle_filled(pos2(x, y), 1., Color32::from_gray(215));
                x += spacing;
            }
            y += spacing;
        }
    }
    pub fn mark(&self, paint: &Painter, index: usize, stroke: Stroke) {
        for part in self.parts.iter().filter(|p| p.index == index) {
            if let Some(trace) = part.trace
                && !trace.strokes.is_empty()
            {
                for path in &trace.strokes {
                    let points = path.iter().map(|&p| self.map * p).collect();
                    paint.add(egui::Shape::line(
                        points,
                        Stroke::new(stroke.width + 2., stroke.color.gamma_multiply(0.68)),
                    ));
                }
            } else {
                paint.rect_stroke(
                    self.map.transform_rect(part.rect).expand(4.),
                    5.,
                    stroke,
                    StrokeKind::Outside,
                );
            }
        }
    }
}

pub(crate) struct Sheet<'a> {
    pub plane: Plane<'a>,
    pub response: Response,
    pub paint: Painter,
    frame: &'a NativeFrame,
    pub pointer: Option<Pos2>,
    pub snap: bool,
}

pub(in crate::text_editor::builder) fn sheet_area<'a>(
    ui: &mut Ui,
    view: &View,
    frame: Option<&'a NativeFrame>,
) -> Option<(Response, Painter, &'a NativeFrame)> {
    let height = height(ui, view);
    let (r, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click_and_drag());
    let paint = ui.painter_at(r);
    paint.rect_filled(r, 4., Color32::WHITE);
    let Some(frame) = frame else {
        paint.text(
            r.center(),
            Align2::CENTER_CENTER,
            "Preparing figure…",
            FontId::proportional(15.),
            Color32::DARK_GRAY,
        );
        return None;
    };

    Some((response, paint, frame))
}

impl<'a> Sheet<'a> {
    pub fn render(&self, ui: &mut Ui, changes: clip_ui::vectors::svg::Changes) {
        if let Some(error) = self.frame.paint(
            ui,
            self.response.rect,
            self.plane.image,
            changes,
            Color32::WHITE,
        ) {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }
    }

    fn prepare<E: Element>(
        ui: &mut Ui,
        view: &mut View,
        p: &AppPalette,
        items: &[E],
        frame: Option<&'a NativeFrame>,
    ) -> Option<Self> {
        let (response, paint, frame) = sheet_area(ui, view, frame)?;
        let r = response.rect;
        let Some(plane) = Plane::prepare(frame, items, view, ui, &response) else {
            let image = frame.layout;
            view.update(ui, &response, image, 5.);
            let _ = frame.paint(
                ui,
                r,
                view.image(image, r),
                Default::default(),
                Color32::WHITE,
            );
            crate::diagram_preview::paint_updating_badge(
                &paint,
                ui,
                r,
                !frame.fresh,
                "Updating figure…",
                "figure_updating",
                p,
            );
            if frame.fresh {
                ui.small("No selectable objects found. Use Source for this picture.");
            }
            return None;
        };
        if view.snap || items.is_empty() {
            plane.grid(&paint, r, E::GRID);
        }
        let pointer = response
            .interact_pointer_pos()
            .or_else(|| response.hover_pos())
            .filter(|pt| r.contains(*pt));
        let snap = view.snap ^ ui.input(|i| i.modifiers.shift);
        Some(Self {
            plane,
            response,
            paint,
            frame,
            pointer,
            snap,
        })
    }
}

pub(crate) fn decimal(n: f32) -> String {
    if n.abs() < 0.00005 {
        return "0".into();
    }
    format!("{n:.4}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}
pub(crate) fn coord(p: Vec2) -> String {
    format!("({},{})", decimal(p.x), decimal(p.y))
}
