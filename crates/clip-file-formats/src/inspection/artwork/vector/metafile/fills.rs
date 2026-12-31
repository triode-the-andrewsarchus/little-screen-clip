//! The small common subset of Windows and binary CGM artwork that reduces
//! to opaque fills. Never publish a partially understood picture.
use super::{Drawing, Render};
use little_clip_core::ImageThumbnail;
use resvg::tiny_skia::{FillRule, Paint, Path, PathBuilder, Pixmap, Transform};

pub(super) type Rgb = [u8; 3];

pub(super) struct Picture {
    size: [u32; 2],
    scale: f32,
    layers: Vec<(Path, FillRule, Rgb)>,
    remaining_area: f32,
    remaining_edges: f32,
    remaining_points: usize,
}

impl Picture {
    /// Source dimensions in drawing units. The longest side occupies exactly
    /// the requested edge. Round up the other axis to preserve boundary pixels.
    pub(super) fn new(width: f32, height: f32, edge: u32) -> Option<Self> {
        if !(1.0..=1e6).contains(&width)
            || !(1.0..=1e6).contains(&height)
            || !(1..=1440).contains(&edge)
        {
            return None;
        }
        let scale = edge as f32 / width.max(height);
        let size = [width, height]
            .map(|v| (f64::from(v) * f64::from(edge) / f64::from(width.max(height))).ceil() as u32);
        Some(Self {
            size,
            scale,
            layers: Vec::new(),
            remaining_area: 12. * (edge * edge) as f32,
            remaining_edges: 1_000_000.,
            remaining_points: 16_384,
        })
    }

    pub(super) fn polygon(
        &mut self,
        points: impl ExactSizeIterator<Item = [f32; 2]>,
        rule: FillRule,
        color: Rgb,
    ) -> Option<()> {
        if !(3..=1024).contains(&points.len()) {
            return None;
        }
        let mut pen = PathBuilder::new();
        for (i, [x, y]) in points.enumerate() {
            if i == 0 {
                pen.move_to(x, y);
            } else {
                pen.line_to(x, y);
            }
        }
        pen.close();
        self.fill(pen, rule, color)
    }

    pub(super) fn fill(&mut self, pen: PathBuilder, rule: FillRule, color: Rgb) -> Option<()> {
        let path = pen.finish()?;
        self.remaining_points = self.remaining_points.checked_sub(path.points().len())?;
        if path.points().len() > 1024 || self.layers.len() >= 512 {
            return None;
        }
        let path = path.transform(Transform::from_scale(self.scale, self.scale))?;
        let bounds = path.bounds();
        self.remaining_area -= bounds.width() * bounds.height();
        // A thin, self-intersecting polygon can have a small area yet cross
        // each scanline many times. Bound both overdraw and edge work.
        self.remaining_edges -= path
            .points()
            .windows(2)
            .map(|p| (p[1].y - p[0].y).abs())
            .sum::<f32>();
        if self.remaining_area < 0.
            || self.remaining_edges < 0.
            || bounds.width() <= 0.
            || bounds.height() <= 0.
            || bounds.left() < -2.
            || bounds.top() < -2.
            || bounds.right() > self.size[0] as f32 + 2.
            || bounds.bottom() > self.size[1] as f32 + 2.
        {
            return None;
        }
        self.layers.push((path, rule, color));
        Some(())
    }

    pub(super) fn paint(self, doc: &mut Drawing, render: &Render<'_>) -> Option<()> {
        if self.layers.is_empty() {
            return None;
        }
        let [width, height] = self.size;
        let mut canvas = Pixmap::new(width, height)?;
        let mut ink = Paint::default();
        for (path, rule, [r, g, b]) in &self.layers {
            if render.cancel.load(std::sync::atomic::Ordering::Relaxed) {
                return None;
            }
            ink.set_color_rgba8(*r, *g, *b, 255);
            canvas.fill_path(path, &ink, *rule, Transform::identity(), None);
        }
        super::super::svg::palette(doc, self.layers.iter().map(|layer| layer.2));
        doc.bitmap(
            0,
            ImageThumbnail {
                width,
                height,
                premultiplied_rgba: canvas.take(),
            },
        );
        Some(())
    }
}
