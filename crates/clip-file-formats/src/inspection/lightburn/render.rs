use super::{AtomicBool, ImageThumbnail, Layer, Ordering, Project, Shape, Transform};
use tiny_skia::{Color, FillRule, Paint, PathBuilder, Pixmap, PixmapPaint, Stroke};

impl Project {
    pub(super) fn overview(
        &self,
        edge: u32,
        cancel: &AtomicBool,
    ) -> Result<ImageThumbnail, String> {
        let [w, h] = self.size();
        let scale = (edge - 8) as f32 / w.max(h).max(0.1);
        let size = [(w * scale).ceil() as u32 + 8, (h * scale).ceil() as u32 + 8];
        self.render(size, scale, [4., 4.], self.visible(), true, cancel)
    }

    /// Rerasterize the visible window in pixels. Offset places the top left
    /// corner of the drawing within the viewport, in the same units as size.
    pub fn render(
        &self,
        size: [u32; 2],
        scale: f32,
        offset: [f32; 2],
        layers: u32,
        fill: bool,
        cancel: &AtomicBool,
    ) -> Result<ImageThumbnail, String> {
        let [width, height] = size;
        if width.max(height) > 3072 || !scale.is_finite() || scale <= 0. {
            return Err("Invalid LightBurn viewport".into());
        }
        let mut pixmap = Pixmap::new(width, height).ok_or("Empty viewport")?;
        pixmap.fill(Color::from_rgba8(251, 250, 247, 255));
        let view = Transform::from_row(scale, 0., 0., -scale, offset[0], offset[1])
            .pre_translate(-self.bounds.left(), -self.bounds.bottom());
        let mut work = 0.;
        for layer in self.layers.iter().filter(|l| l.mask() & layers != 0) {
            layer.draw(&mut pixmap, view, fill, cancel, &mut work)?;
        }
        Ok(ImageThumbnail {
            width,
            height,
            premultiplied_rgba: pixmap.take(),
        })
    }
}

impl Layer {
    fn draw(
        &self,
        pixmap: &mut Pixmap,
        view: Transform,
        fill: bool,
        cancel: &AtomicBool,
        work: &mut f32,
    ) -> Result<(), String> {
        let mut paths = PathBuilder::new();
        for shape in &self.shapes {
            if cancel.load(Ordering::Relaxed) {
                return Err("Preview cancelled".into());
            }
            match shape {
                Shape::Outline(path) => paths.push_path(path),
                Shape::Bitmap(pixels, placed, bounds) => {
                    let area = bounds.width() * bounds.height() * view.sx * view.sx;
                    *work += area.min(pixmap.width() as f32 * pixmap.height() as f32);
                    if *work > 64e6 {
                        return Err("Too many overlapping images".into());
                    }
                    let paint = PixmapPaint {
                        quality: tiny_skia::FilterQuality::Bilinear,
                        ..Default::default()
                    };
                    pixmap.draw_pixmap(
                        0,
                        0,
                        pixels.as_ref(),
                        &paint,
                        view.pre_concat(*placed),
                        None,
                    );
                }
            }
        }
        if let Some(path) = paths.finish() {
            let [r, g, b] = self.rgb();
            let mut paint = Paint::default();
            if self.engrave && fill {
                paint.set_color_rgba8(r, g, b, 170);
                pixmap.fill_path(&path, &paint, FillRule::EvenOdd, view, None);
            }
            paint.set_color_rgba8(r, g, b, 255);
            // A cosmetic pen keeps even hairline cuts legible at overview scale.
            let stroke = Stroke {
                width: 0.,
                ..Default::default()
            };
            pixmap.stroke_path(&path, &paint, &stroke, view, None);
            if pixmap.width().max(pixmap.height()) <= 1024 {
                pixmap.stroke_path(&path, &paint, &stroke, view.post_translate(0.7, 0.7), None);
            }
        }
        Ok(())
    }
}
