//! Batched HPGL strokes with hover hit testing independent of painting.

use super::*;
use egui::epaint::{Mesh, Tessellator};

#[derive(Default)]
pub(super) struct PlotCache(Option<Plot>);

#[derive(PartialEq)]
struct PlotKey {
    rect: Rect,
    clip: Rect,
    zoom: f32,
    pan: Vec2,
    dpr: f32,
    hidden_pens: BTreeSet<u16>,
    rapid: bool,
    selected: Option<usize>,
    focus: Color32,
}

struct Plot {
    key: PlotKey,
    mesh: Arc<Mesh>,
    hit_segments: Vec<(Pos2, Pos2, usize)>,
}

impl PlotCache {
    fn paint(
        &mut self,
        painter: &egui::Painter,
        key: PlotKey,
        hpgl: &HpglDocument,
        pointer: Option<Pos2>,
    ) -> Option<usize> {
        if self.0.as_ref().is_some_and(|plot| plot.key != key) {
            self.0 = None;
        }
        let plot = self
            .0
            .get_or_insert_with(|| Plot::new(painter.ctx(), key, hpgl));
        if !plot.mesh.indices.is_empty() {
            painter.add(egui::Shape::mesh(Arc::clone(&plot.mesh)));
        }
        pointer.and_then(|pointer| plot.hit(pointer))
    }
}

pub(super) fn paint_segments(
    painter: &egui::Painter,
    rect: Rect,
    hpgl: &HpglDocument,
    state: &mut ViewerState,
    pointer: Option<Pos2>,
    colors: WorkbenchColors,
) -> Option<usize> {
    let key = PlotKey {
        rect,
        clip: painter.clip_rect(),
        zoom: state.zoom,
        pan: state.pan,
        dpr: painter.ctx().pixels_per_point(),
        hidden_pens: state.hidden_pens.clone(),
        rapid: state.show_rapid_moves,
        selected: state.selected_line,
        focus: colors.focus,
    };
    state.hpgl.paint(painter, key, hpgl, pointer)
}

impl Plot {
    fn new(ctx: &egui::Context, key: PlotKey, hpgl: &HpglDocument) -> Self {
        let mut tessellator = Tessellator::new(
            key.dpr,
            ctx.tessellation_options(|options| *options),
            [1, 1],
            Vec::new(),
        );
        tessellator.set_clip_rect(key.clip);
        let mut mesh = Mesh::default();
        let mut hit_segments = Vec::new();
        let to_screen = |point| {
            crate::ui_ext::fit_cartesian_point(key.rect, hpgl.bounds_mm, point, key.zoom, key.pan)
        };
        let step = hpgl.segments.len().div_ceil(30_000).max(1);
        for segment in hpgl.segments.iter().step_by(step) {
            if segment.pen_down && key.hidden_pens.contains(&segment.pen)
                || !segment.pen_down && !key.rapid
            {
                continue;
            }
            let [from, to] = [to_screen(segment.from), to_screen(segment.to)];
            if !Rect::from_two_pos(from, to)
                .expand(8.0)
                .intersects(key.clip)
            {
                continue;
            }
            let stroke = if key.selected == Some(segment.line) {
                Stroke::new(2.6, key.focus)
            } else if segment.pen_down {
                let [r, g, b] = pen_rgb(segment.pen);
                Stroke::new(1.6, Color32::from_rgb(r, g, b))
            } else {
                Stroke::new(0.8, Color32::from_rgba_unmultiplied(128, 136, 148, 85))
            };
            tessellator.tessellate_line_segment([from, to], stroke, &mut mesh);
            hit_segments.push((from, to, segment.line));
        }
        Self {
            key,
            mesh: Arc::new(mesh),
            hit_segments,
        }
    }

    fn hit(&self, pointer: Pos2) -> Option<usize> {
        let mut nearest = 64.0;
        let mut line = None;
        for &(from, to, source_line) in &self.hit_segments {
            let (_, distance) = crate::ui_ext::segment_hit(pointer, from, to);
            if distance < nearest {
                nearest = distance;
                line = Some(source_line);
            }
        }
        line
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plot_reuses_the_mesh_until_the_camera_or_selection_changes() {
        let doc =
            HpglDocument::parse(b"IN;SP1;PU0,0;PD400,400;PU;", &AtomicBool::new(false)).unwrap();
        let mut cache = PlotCache::default();
        let ctx = egui::Context::default();
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(400.0, 300.0));
        let key = |pan, selected| PlotKey {
            rect,
            clip: rect,
            zoom: 1.0,
            pan,
            selected,
            dpr: 2.0,
            rapid: false,
            hidden_pens: BTreeSet::new(),
            focus: Color32::WHITE,
        };
        let pointer = rect.center();
        let output = clip_ui::test_support::run_frame(&ctx, egui::RawInput::default(), |ctx| {
            ctx.root_ui(|ui| {
                assert!(
                    cache
                        .paint(ui.painter(), key(Vec2::ZERO, None), &doc, None)
                        .is_none()
                );
                let first = Arc::clone(&cache.0.as_ref().unwrap().mesh);
                let selected =
                    cache.paint(ui.painter(), key(Vec2::ZERO, None), &doc, Some(pointer));
                assert!(selected.is_some());
                assert!(Arc::ptr_eq(&first, &cache.0.as_ref().unwrap().mesh));
                cache.paint(ui.painter(), key(vec2(5.0, 0.0), selected), &doc, None);
                assert!(!Arc::ptr_eq(&first, &cache.0.as_ref().unwrap().mesh));
            });
        });
        assert!(
            output
                .shapes
                .iter()
                .any(|shape| matches!(shape.shape, egui::Shape::Mesh(_)))
        );
    }
}
