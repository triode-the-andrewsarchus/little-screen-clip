use super::{Layer, Node, Ordering, Path, Rect, Shape, Transform, child, layer, num, path};
use base64::{Engine, engine::general_purpose::STANDARD};
use little_clip_core::ImageThumbnail;
use std::sync::atomic::AtomicBool;
use tiny_skia::{PathBuilder, Pixmap};

#[derive(Default)]
pub(super) struct Reader {
    pub(super) layers: Vec<Layer>,
    pub(super) skipped: usize,
    pub(super) substituted: usize,
    pub(super) bounds: Option<Rect>,
    pub(super) device: Transform,
    library: path::Library,
    points: usize,
    bitmaps: usize,
    chars: usize,
}

impl Reader {
    pub(super) fn visit(
        &mut self,
        group: Node<'_, '_>,
        parent: Transform,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        for node in group.children().filter(|c| c.has_tag_name("Shape")) {
            if cancel.load(Ordering::Relaxed) {
                return Err("Preview cancelled".into());
            }
            if let Some((children, t)) = group_transform(node, parent) {
                self.visit(children, t, cancel)?;
            } else if let Some((index, item)) = self.shape(node, parent) {
                self.add(node, index, item)?;
            } else {
                self.skipped += 1;
            }
        }
        Ok(())
    }

    fn add(&mut self, node: Node<'_, '_>, index: u8, item: Shape) -> Result<(), String> {
        let b = match &item {
            Shape::Outline(path) => {
                self.points += path.points().len();
                if self.points > 2_000_000 {
                    return Err("Too many outline points".into());
                }
                path.compute_tight_bounds().ok_or("Invalid path bounds")?
            }
            Shape::Bitmap(_, _, bounds) => *bounds,
        };
        if [b.left(), b.top(), b.right(), b.bottom()]
            .iter()
            .any(|v| v.abs() > 1e7)
        {
            return Err("Drawing outside the supported coordinate range".into());
        }
        self.bounds = Some(match self.bounds {
            None => b,
            Some(a) => Rect::from_ltrb(
                a.left().min(b.left()),
                a.top().min(b.top()),
                a.right().max(b.right()),
                a.bottom().max(b.bottom()),
            )
            .ok_or("Invalid drawing size")?,
        });
        if let Some(existing) = self.layers.iter_mut().find(|s| s.index == index) {
            existing.shapes.push(item);
        } else {
            let mut inferred = layer(node, index);
            inferred.shapes.push(item);
            self.layers.push(inferred);
        }
        Ok(())
    }

    fn shape(&mut self, node: Node<'_, '_>, parent: Transform) -> Option<(u8, Shape)> {
        let index = node.attribute("CutIndex").unwrap_or("0").parse().ok()?;
        if index >= 32 {
            return None;
        }
        let node = node
            .children()
            .find(|n| n.has_tag_name("BackupPath"))
            .unwrap_or(node);
        let transform = transform(node, parent)?;
        let kind = node.attribute("Type").unwrap_or("Path");
        let shape = if kind == "Bitmap" {
            self.bitmap(node, transform)?
        } else {
            Shape::Outline(self.outline(node, kind)?.transform(transform)?)
        };
        Some((index, shape))
    }

    fn outline(&mut self, node: Node<'_, '_>, kind: &str) -> Option<Path> {
        match kind {
            "Rect" => rectangle(node),
            "Ellipse" => {
                PathBuilder::from_oval(centered(num(node, "Rx")? * 2., num(node, "Ry")? * 2.)?)
            }
            "Polygon" => polygon(node),
            "Path" => self.library.path(node),
            "Text" => {
                self.chars += node.attribute("Str")?.len();
                if self.chars > 8192 {
                    return None;
                }
                let glyphs = label(node)?.transform(self.device)?;
                self.substituted += 1;
                Some(glyphs)
            }
            _ => None,
        }
    }

    fn bitmap(&mut self, node: Node<'_, '_>, transform: Transform) -> Option<Shape> {
        let pixels = self.embedded_picture(node.attribute("Data")?)?;
        let (w, h) = (num(node, "W")?, num(node, "H")?);
        let rect = centered(w, h)?.transform(transform)?;
        let placed = transform
            .pre_translate(-w / 2., -h / 2.)
            .pre_scale(w / pixels.width() as f32, h / pixels.height() as f32);
        Some(Shape::Bitmap(pixels, placed, rect))
    }

    fn embedded_picture(&mut self, data: &str) -> Option<Pixmap> {
        // Never resolve File, Font or external paths from the project.
        let bytes = STANDARD.decode(data).ok()?;
        let format = image::guess_format(&bytes).ok()?;
        if !matches!(format, image::ImageFormat::Png | image::ImageFormat::Jpeg) {
            return None;
        }
        let mut reader = image::ImageReader::with_format(std::io::Cursor::new(&bytes), format);
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(16384);
        limits.max_image_height = Some(16384);
        limits.max_alloc = Some(96 << 20);
        reader.limits(limits);
        let decoder = reader.into_decoder().ok()?;
        self.bitmaps = self
            .bitmaps
            .saturating_add(image::ImageDecoder::total_bytes(&decoder) as usize);
        if self.bitmaps > 96 << 20 {
            return None;
        }
        let image = image::DynamicImage::from_decoder(decoder).ok()?;
        let image = if image.width().max(image.height()) > 1536 {
            image.thumbnail(1536, 1536)
        } else {
            image
        };
        let thumb = ImageThumbnail::from_rgba(image.into_rgba8());
        Pixmap::from_vec(
            thumb.premultiplied_rgba,
            tiny_skia::IntSize::from_wh(thumb.width, thumb.height)?,
        )
    }
}

fn group_transform<'a, 'input>(
    node: Node<'a, 'input>,
    parent: Transform,
) -> Option<(Node<'a, 'input>, Transform)> {
    if node.attribute("Type") != Some("Group") {
        return None;
    }
    let children = node
        .children()
        .find(|n| n.has_tag_name("Children"))
        .unwrap_or(node);
    Some((children, transform(node, parent)?))
}

fn transform(node: Node<'_, '_>, parent: Transform) -> Option<Transform> {
    let Some(data) = child(node, "XForm") else {
        return Some(parent);
    };
    let mut values = data.split_whitespace();
    let mut entries = [0.; 6];
    for v in &mut entries {
        *v = values.next()?.parse().ok()?;
    }
    let [a, b, c, d, e, f] = entries;
    let result = parent.pre_concat(Transform::from_row(a, b, c, d, e, f));
    (values.next().is_none() && result.is_valid()).then_some(result)
}

fn centered(w: f32, h: f32) -> Option<Rect> {
    Rect::from_xywh(-w / 2., -h / 2., w, h)
}

fn rectangle(node: Node<'_, '_>) -> Option<Path> {
    let (w, h) = (num(node, "W")?, num(node, "H")?);
    let rect = centered(w, h)?;
    let radius = num(node, "Cr").unwrap_or(0.).min(w.min(h) / 2.);
    if radius <= 0. {
        return Some(PathBuilder::from_rect(rect));
    }
    let (x, y) = (w / 2., h / 2.);
    let (a, b) = (x - radius, y - radius);
    let c = radius * 0.5522848;
    let mut p = PathBuilder::new();
    p.move_to(-a, -y);
    p.line_to(a, -y);
    p.cubic_to(a + c, -y, x, -b - c, x, -b);
    p.line_to(x, b);
    p.cubic_to(x, b + c, a + c, y, a, y);
    p.line_to(-a, y);
    p.cubic_to(-a - c, y, -x, b + c, -x, b);
    p.line_to(-x, -b);
    p.cubic_to(-x, -b - c, -a - c, -y, -a, -y);
    p.close();
    p.finish()
}

fn polygon(node: Node<'_, '_>) -> Option<Path> {
    let sides = node.attribute("N")?.parse::<usize>().ok()?;
    if !(3..=2048).contains(&sides) {
        return None;
    }
    let (rx, ry) = (num(node, "Rx")?, num(node, "Ry")?);
    let mut path = PathBuilder::new();
    path.move_to(rx, 0.);
    for i in 1..sides {
        let (s, c) = (std::f32::consts::TAU * i as f32 / sides as f32).sin_cos();
        path.line_to(rx * c, ry * s);
    }
    path.close();
    path.finish()
}

fn label(node: Node<'_, '_>) -> Option<Path> {
    let face = ttf_parser::Face::parse(clip_font_assets::GRAPHVIZ_FONT_BYTES[1], 0).ok()?;
    let mut path = PathBuilder::new();
    let mut x = 0.;
    for ch in node.attribute("Str")?.chars() {
        let id = face.glyph_index(ch).unwrap_or(ttf_parser::GlyphId(0));
        if let Some(glyph) = super::super::outline::glyph_path(&face, id) {
            path.push_path(&glyph.transform(Transform::from_translate(x, 0.))?);
        }
        x += f32::from(face.glyph_hor_advance(id)?);
    }
    let scale = num(node, "H")? / f32::from(face.capital_height().unwrap_or(face.ascender()));
    let aligned = |key, d: f32| match node.attribute(key) {
        Some("1") => -d / 2.,
        Some("2") => -d,
        _ => 0.,
    };
    path.finish()?.transform(
        Transform::from_scale(scale, scale)
            .post_translate(aligned("Ah", scale * x), aligned("Av", num(node, "H")?)),
    )
}
