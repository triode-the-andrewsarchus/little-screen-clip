//! Software rasterization for the small, depth-sorted model previews.
//!
//! A closed triangle needs at most three face edges, six outer stroke
//! edges (two per bevel) and three inner edges. Scan all three contours
//! together on a 4×4 sample grid, then composite once in painter's order.
//! The scratch row records changes in coverage, so a long edge only needs
//! two writes per sample row regardless of the width of the triangle.
#![forbid(unsafe_code)]

mod depth;
pub use depth::Visibility;

#[cfg(test)]
mod tests;

type Point = (f32, f32);
const RADIUS: f32 = 0.6;
const FACE: usize = 0;
const WIRE: usize = 1;

/// A row of signed differences for each of the two coverage counts.
/// Even 12 coincident edges contribute at most 12 × 16 per pixel.
type Coverage = [i16; 2];

#[derive(Default, Clone, Copy)]
struct Edge {
    next: usize,
    stop: usize,
    x: f32,
    slope: f32,
    channel: usize,
    sign: i16,
}

impl Edge {
    fn advance(&mut self, limit: usize, row: &mut [Coverage], span: &mut std::ops::Range<usize>) {
        let end = self.stop.min(limit);
        while self.next < end {
            let sample = ((self.x + 0.5) as usize).min((row.len() - 2) * 4);
            self.next += 1;
            self.x += self.slope;

            // A fractional crossing contributes partly on this pixel and
            // fully from the next pixel up to the opposite edge.
            let x = sample / 4;
            let fraction = (sample % 4) as i16;
            span.start = span.start.min(x);
            span.end = span.end.max(x + 2);
            row[x][self.channel] += self.sign * (4 - fraction);
            row[x + 1][self.channel] += self.sign * fraction;
        }
    }
}

#[derive(Default)]
struct Outline {
    edges: [Edge; 12],
    len: usize,
}

impl Outline {
    fn contour(&mut self, points: &[Point], channel: usize, sign: i16, height: usize) {
        let mut previous = points[points.len() - 1];
        for &point in points {
            let ((x0, y0), (x1, y1), sign) = if previous.1 < point.1 {
                (previous, point, -sign)
            } else {
                (point, previous, sign)
            };
            previous = point;
            // Half-open vertical spans give a shared vertex to just one edge.
            let next = ((y0 * 4.0 + 0.5) as usize).min(height * 4);
            let stop = ((y1 * 4.0 + 0.5) as usize).min(height * 4);
            if next >= stop {
                continue;
            }
            let slope = (x1 - x0) / (y1 - y0);
            let x = x0 * 4.0 + (next as f32 + 0.5 - y0 * 4.0) * slope;
            self.edges[self.len] = Edge {
                next,
                stop,
                x,
                slope,
                channel,
                sign,
            };
            self.len += 1;
        }
    }

    fn stroke(&mut self, points: [Point; 3], area2: f32, height: usize) {
        let mut lengths = [0.0; 3];
        let mut offsets = [(0.0, 0.0); 3];
        for (i, &(x, y)) in points.iter().enumerate() {
            let (u, v) = points[(i + 1) % 3];
            let (dx, dy) = (u - x, v - y);
            let length = (dx * dx + dy * dy).sqrt();
            lengths[i] = length;
            let k = RADIUS / length;
            offsets[i] = (dy * k, -dx * k);
        }
        let perimeter = lengths.iter().sum::<f32>();
        if !perimeter.is_finite() {
            return;
        }
        let mut outer = [(0.0, 0.0); 6];
        let mut count = 0;
        for (i, &(x, y)) in points.iter().enumerate() {
            let n = offsets[(i + 2) % 3];
            let m = offsets[i];
            let (nx, ny) = (n.0 + m.0, n.1 + m.1);
            let length2 = nx * nx + ny * ny;
            // Intersect the two parallel offsets. Bevel instead when their
            // intersection exceeds the default miter limit of four radii.
            if length2 < 0.25 * RADIUS * RADIUS {
                outer[count] = (x + n.0, y + n.1);
                outer[count + 1] = (x + m.0, y + m.1);
                count += 2;
            } else {
                let k = 2.0 * RADIUS * RADIUS / length2;
                outer[count] = (x + nx * k, y + ny * k);
                count += 1;
            }
        }
        self.contour(&outer[..count], WIRE, 1, height);

        // Inset about the incenter. When the stroke reaches it there
        // is no interior left to subtract, even for very thin facets.
        let inset = RADIUS * perimeter / area2;
        if inset < 1.0 {
            let [a, b, c] = points;
            let [s, t, u] = lengths;
            let cx = (a.0 * t + b.0 * u + c.0 * s) / perimeter;
            let cy = (a.1 * t + b.1 * u + c.1 * s) / perimeter;
            let inner = points.map(|(x, y)| (x + inset * (cx - x), y + inset * (cy - y)));
            self.contour(&inner, WIRE, -1, height);
        }
    }
}

/// Draw projected facets in order onto premultiplied RGBA8 pixels.
pub struct Raster<'a> {
    pixels: &'a mut [[u8; 4]],
    width: usize,
    changes: Vec<Coverage>,
}

impl<'a> Raster<'a> {
    /// Accept a nonempty rectangle. Two extra slots absorb crossings at
    /// the clipped right edge and the fractional part of its last sample.
    pub fn new(pixels: &'a mut [[u8; 4]], width: usize) -> Option<Self> {
        if width == 0 || pixels.is_empty() || !pixels.len().is_multiple_of(width) {
            return None;
        }
        Some(Self {
            pixels,
            width,
            changes: vec![[0; 2]; width + 2],
        })
    }

    /// Paint a shaded face followed by its centered 1.2-pixel outline.
    /// Both windings are visible. Subpixel slivers use the card renderer's
    /// existing area threshold.
    pub fn triangle(&mut self, [a, b, c]: [Point; 3], fill: [u8; 3], line: [u8; 3]) {
        let area2 = (b.0 - a.0) * (c.1 - a.1) - (b.1 - a.1) * (c.0 - a.0);
        if !area2.is_finite() || area2.abs() < 0.2 {
            return;
        }
        let points = if area2 > 0. { [a, b, c] } else { [a, c, b] };
        let height = self.pixels.len() / self.width;
        let mut outline = Outline::default();
        outline.contour(&points, FACE, 1, height);
        outline.stroke(points, area2.abs(), height);
        self.paint(outline, fill, line, 220);
    }

    /// Stroke an independent 1.2 px model edge with flat ends, using the
    /// triangle scan converter's sample grid and reusable row storage.
    pub fn segment(&mut self, (x, y): Point, (u, v): Point, color: [u8; 3]) {
        let (dx, dy) = (u - x, v - y);
        let length = (dx * dx + dy * dy).sqrt();
        if !length.is_finite() || length <= f32::EPSILON {
            return;
        }
        let scale = RADIUS / length;
        let (nx, ny) = (dy * scale, -dx * scale);
        let points = [
            (x + nx, y + ny),
            (u + nx, v + ny),
            (u - nx, v - ny),
            (x - nx, y - ny),
        ];
        let mut outline = Outline::default();
        outline.contour(&points, WIRE, 1, self.pixels.len() / self.width);
        self.paint(outline, color, color, 255);
    }

    fn paint(&mut self, mut outline: Outline, fill: [u8; 3], line: [u8; 3], opacity: u32) {
        let edges = &mut outline.edges[..outline.len];
        let Some(first) = edges.iter().map(|e| e.next).min() else {
            return;
        };
        let stop = edges.iter().map(|e| e.stop).max().unwrap_or(0);
        for y in first / 4..stop.div_ceil(4) {
            let mut span = self.width..0;
            for edge in &mut *edges {
                edge.advance((y + 1) * 4, &mut self.changes, &mut span);
            }
            if span.is_empty() {
                continue;
            }
            let start = y * self.width;
            let row = &mut self.pixels[start + span.start..start + span.end.min(self.width)];
            let changes = &mut self.changes[span];
            let mut area = [0_i16; 2];
            for (pixel, change) in row.iter_mut().zip(changes.iter()) {
                area[FACE] += change[FACE];
                area[WIRE] += change[WIRE];
                if area != [0, 0] {
                    composite(pixel, fill, line, area, opacity);
                }
            }
            changes.fill([0; 2]);
        }
    }
}

fn composite(pixel: &mut [u8; 4], fill: [u8; 3], line: [u8; 3], area: Coverage, opacity: u32) {
    // Apply the original paint opacities after coverage. Fold source-over twice into
    // three nonnegative weights summing to 255, including destination alpha.
    let wire = (area[WIRE].clamp(0, 16) as u32 * opacity + 8) / 16;
    let face = (area[FACE].clamp(0, 16) as u32 * 235 * (255 - wire) + 2040) / (16 * 255);
    let dst = 255 - wire - face;
    for i in 0..3 {
        pixel[i] = ((dst * u32::from(pixel[i])
            + wire * u32::from(line[i])
            + face * u32::from(fill[i])
            + 127)
            / 255) as u8;
    }
    pixel[3] = ((dst * u32::from(pixel[3]) + (255 - dst) * 255 + 127) / 255) as u8;
}
