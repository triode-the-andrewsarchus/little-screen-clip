//! Saved CGPath commands use lower-left coordinates, unlike the texture.
use super::{Entry, ImageThumbnail, bitmap::Budget};
use base64::{Engine, engine::general_purpose::STANDARD};
use resvg::tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, PathBuilder, Pixmap, Point, Shader,
    SpreadMode, Transform,
};
use serde::Deserialize;

#[derive(Deserialize)]
pub(super) struct Fill {
    color: [f32; 4],
    start: Option<[f32; 2]>,
    end: Option<[f32; 2]>,
    #[serde(default)]
    stops: Vec<([f32; 4], f32)>,
}

fn color([r, g, b, a]: [f32; 4]) -> Option<Color> {
    Color::from_rgba(r, g, b, a)
}

impl Fill {
    fn shader(&self, w: f32, h: f32) -> Option<Shader<'static>> {
        let point = |[x, y]: [f32; 2]| Point::from_xy(w * x, h * y);
        if let (Some(start), Some(end)) = (self.start, self.end) {
            let stops = self
                .stops
                .iter()
                .filter_map(|&(c, pos)| Some(GradientStop::new(pos, color(c)?)))
                .collect();
            return LinearGradient::new(
                point(start),
                point(end),
                stops,
                SpreadMode::Pad,
                Transform::identity(),
            );
        }
        Some(Shader::SolidColor(color(self.color)?))
    }
}

// Consume all coordinates for one command before modifying the path.
fn coordinates<const N: usize>(raw: &mut &[u8]) -> Option<[f32; N]> {
    let (bytes, rest) = raw.split_at_checked(N * 8)?;
    let mut coords = [0.; N];
    for (slot, bytes) in coords.iter_mut().zip(bytes.as_chunks::<8>().0) {
        let value = f64::from_be_bytes(*bytes);
        if !value.is_finite() || value.abs() > 1e7 {
            return None;
        }
        *slot = value as f32;
    }
    *raw = rest;
    Some(coords)
}

fn commands(pen: &mut PathBuilder, raw: &[u8], remaining: &mut usize) -> Option<()> {
    let mut data = raw
        .strip_prefix(b"3\0.\0\x32\0.\0\x30\0")?
        .strip_suffix(b"E")?;
    if !data.starts_with(b"M") {
        return None;
    }
    *remaining = remaining.checked_sub(1)?; // End marker
    while let Some((&cmd, tail)) = data.split_first() {
        data = tail;
        *remaining = remaining.checked_sub(1)?;
        segment(pen, cmd, &mut data)?;
    }
    Some(())
}

fn segment(pen: &mut PathBuilder, cmd: u8, data: &mut &[u8]) -> Option<()> {
    match cmd {
        b'M' => {
            let [x, y] = coordinates(data)?;
            pen.move_to(x, y);
        }
        b'L' => {
            let [x, y] = coordinates(data)?;
            pen.line_to(x, y);
        }
        b'Q' => {
            let [a, b, x, y] = coordinates(data)?;
            pen.quad_to(a, b, x, y);
        }
        b'C' => {
            let [a, b, c, d, x, y] = coordinates(data)?;
            pen.cubic_to(a, b, c, d, x, y);
        }
        b'Z' => pen.close(),
        _ => return None,
    }
    Some(())
}

pub(super) fn draw(entry: &Entry, bounds: [f32; 4], budget: &mut Budget) -> Option<ImageThumbnail> {
    let mut pen = PathBuilder::new();
    let mut remaining = 2048;
    let fill = entry.fill.as_ref()?;
    for path in &entry.paths {
        commands(&mut pen, &STANDARD.decode(path).ok()?, &mut remaining)?;
    }
    let path = pen.finish()?;
    let [w, h] = entry.size?.map(|x| x * entry.backing);
    let scale = (1440. / bounds[2].max(bounds[3])).min(1.);
    let width = (bounds[2] * scale).ceil() as u32;
    let height = (bounds[3] * scale).ceil() as u32;
    budget.claim(width as usize * height as usize)?;
    let mut target = Pixmap::new(width, height)?;
    let paint = Paint {
        shader: fill.shader(w, h)?,
        ..Paint::default()
    };
    let sx = width as f32 / w;
    let sy = height as f32 / h;
    let transform = Transform::from_row(sx, 0., 0., -sy, 0., height as f32);
    target.fill_path(&path, &paint, FillRule::Winding, transform, None);
    Some(ImageThumbnail {
        width,
        height,
        premultiplied_rgba: target.take(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn path_is_bounded_and_flipped_into_the_pixel_canvas() {
        let mut path = b"3\0.\0\x32\0.\0\x30\0".to_vec();
        for (op, x, y) in [(b'M', 0f64, 0f64), (b'L', 10., 0.), (b'L', 0., 10.)] {
            path.push(op);
            path.extend(x.to_be_bytes());
            path.extend(y.to_be_bytes());
        }
        path.push(b'E');
        assert!(commands(&mut PathBuilder::new(), &path, &mut 3).is_none());
        assert!(commands(&mut PathBuilder::new(), &path[..path.len() - 1], &mut 8).is_none());
        let entry: Entry = serde_json::from_value(serde_json::json!({
            "id":"1","visible":true,"size":[10,10],"center":[5,5],
            "paths":[STANDARD.encode(path)],"fill":{"color":[1,0,0,1]}
        }))
        .unwrap();
        let img = draw(&entry, [0., 0., 10., 10.], &mut Budget::default()).unwrap();
        assert_eq!(img.premultiplied_rgba[4 * 7 + 3], 0);
        assert_eq!(&img.premultiplied_rgba[360..364], &[255, 0, 0, 255]);
    }
}
