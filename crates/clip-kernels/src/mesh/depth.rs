//! Bounded 2×2 multisample depth raster for small opaque mesh previews.
//! Retain the visible face at each sample and shade only after visibility is known.
#![forbid(unsafe_code)]

#[derive(Clone, Copy)]
struct Sample {
    depth: f32,
    face: u32,
}

const BACKGROUND: u32 = u32::MAX;
const EMPTY: Sample = Sample {
    depth: f32::NEG_INFINITY,
    face: BACKGROUND,
};

/// A depth buffer for an opaque preview. Face IDs are source-order indices.
/// Splitting adjacent ranges across buffers allows parallel rasterization.
pub struct Visibility {
    width: usize,
    height: usize,
    samples: Vec<Sample>,
    remaining: usize,
}

// Eight subpixels per sample keep edge tests exact, including shared edges.
// The largest allowed coordinate is 16,384, so two products and their
// differences fit i32. Depth is interpolated in unquantized camera space.
#[derive(Clone, Copy)]
struct Vertex {
    x: i32,
    y: i32,
    z: f32,
}

fn orient(a: Vertex, b: Vertex, x: i32, y: i32) -> i32 {
    (b.x - a.x) * (y - a.y) - (b.y - a.y) * (x - a.x)
}

impl Visibility {
    /// A high-DPI 16:9 hover can be wider than a square canvas tile.
    /// Cap each dimension for the fixed-point edge math and the area for
    /// the four depth/face pairs per pixel.
    pub fn supports_size(width: usize, height: usize) -> bool {
        (1..=1280).contains(&width) && (1..=1024).contains(&height) && width * height <= 1024 * 1024
    }

    /// Allocate up to 32 MiB. Charge the full sample rectangle of each
    /// triangle against the work limit, including uncovered samples.
    pub fn new(width: usize, height: usize, work: usize) -> Option<Self> {
        if !Self::supports_size(width, height) {
            return None;
        }
        Some(Self {
            width: width * 2,
            height: height * 2,
            samples: vec![EMPTY; width * height * 4],
            remaining: work,
        })
    }

    /// Rasterize a projected triangle in either winding with larger Z nearer
    /// the viewer. Supply in-frame coordinates and IDs below u32::MAX.
    /// Return false before drawing if the bounds exceed the remaining work.
    pub fn triangle(&mut self, points: [[f32; 3]; 3], face: u32) -> bool {
        let [a, mut b, mut c] = points.map(|[x, y, z]| Vertex {
            x: ((x * 16. + 0.5) as i32).clamp(0, self.width as i32 * 8),
            y: ((y * 16. + 0.5) as i32).clamp(0, self.height as i32 * 8),
            z,
        });
        let span = |a: i32, b: i32, c: i32| {
            let lo = (a.min(b).min(c) + 3) >> 3;
            let hi = (a.max(b).max(c) + 4) >> 3;
            lo as usize..hi as usize
        };
        let xs = span(a.x, b.x, c.x);
        if xs.is_empty() {
            return true;
        }
        let ys = span(a.y, b.y, c.y);
        if ys.is_empty() {
            return true;
        }
        let area = orient(a, b, c.x, c.y);
        if area == 0 {
            return true;
        }
        if area < 0 {
            std::mem::swap(&mut b, &mut c);
        }
        let area = area.abs();
        let work = xs.len() * ys.len();
        if work > self.remaining {
            return false;
        }
        self.remaining -= work;
        let inv = 1. / area as f32;
        let bz = (b.z - a.z) * inv;
        let cz = (c.z - a.z) * inv;
        let x = xs.start as i32 * 8 + 4;
        for y in ys {
            let row = y * self.width;
            let py = y as i32 * 8 + 4;
            let mut u = orient(c, a, x, py);
            let mut v = orient(a, b, x, py);
            for sample in &mut self.samples[row + xs.start..row + xs.end] {
                if (u | v | (area - u - v)) >= 0 {
                    let depth = a.z + (u as f32 * bz + v as f32 * cz);
                    if depth >= sample.depth {
                        *sample = Sample { depth, face };
                    }
                }
                u += (c.y - a.y) * 8;
                v += (a.y - b.y) * 8;
            }
        }
        true
    }

    /// Combine equally sized buffers. A later source face wins a depth
    /// tie, even when a parallel reduction joins the buffers out of order.
    pub fn merge(&mut self, other: &Self) {
        debug_assert_eq!((self.width, self.height), (other.width, other.height));
        for (a, b) in self.samples.iter_mut().zip(&other.samples) {
            if b.depth > a.depth || (b.depth == a.depth && b.face > a.face) {
                *a = *b;
            }
        }
    }
    /// Blend the four samples over an opaque RGBA background. The shader
    /// only sees visible faces and can reuse the previous sample's color.
    pub fn resolve(&self, dst: &mut [[u8; 4]], shade: impl Fn(u32) -> [u8; 3]) {
        debug_assert_eq!(dst.len(), self.width * self.height / 4);
        let mut previous = BACKGROUND;
        let mut paint = [0; 3];
        for (row, target) in self
            .samples
            .chunks_exact(2 * self.width)
            .zip(dst.chunks_exact_mut(self.width / 2))
        {
            let (top, bottom) = row.split_at(self.width);
            for (i, pixel) in target.iter_mut().enumerate() {
                let j = 2 * i;
                let ids = [
                    top[j].face,
                    top[j + 1].face,
                    bottom[j].face,
                    bottom[j + 1].face,
                ];
                if ids == [BACKGROUND; 4] {
                    continue;
                }
                let mut sum = [2_u16; 3];
                for id in ids {
                    let rgb = if id == BACKGROUND {
                        [pixel[0], pixel[1], pixel[2]]
                    } else {
                        if id != previous {
                            paint = shade(id);
                            previous = id;
                        }
                        paint
                    };
                    for k in 0..3 {
                        sum[k] += rgb[k] as u16;
                    }
                }
                *pixel = [
                    (sum[0] >> 2) as u8,
                    (sum[1] >> 2) as u8,
                    (sum[2] >> 2) as u8,
                    255,
                ];
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nearer_face_changes_across_intersecting_triangles() {
        let mut layer = Visibility::new(4, 4, 128).unwrap();
        let left = [[0., 0., 2.], [4., 0., -2.], [0., 4., 2.]];
        let right = left.map(|[x, y, _]| [x, y, 0.]);
        assert!(layer.triangle(left, 0));
        assert!(layer.triangle(right, 1));
        let mut pixels = [[0, 0, 0, 255]; 16];
        layer.resolve(
            &mut pixels,
            |id| if id == 0 { [255, 0, 0] } else { [0, 255, 0] },
        );
        assert_eq!(pixels[0], [255, 0, 0, 255]);
        assert_eq!(pixels[2], [0, 255, 0, 255]);
        assert_eq!(pixels[3], [0, 191, 0, 255]);
        assert_eq!(pixels[15], [0, 0, 0, 255]);
    }

    #[test]
    fn both_windings_cover_a_quad_and_merge_like_source_order() {
        let a = [[0., 0., 1.], [3., 0., 1.], [0., 3., 1.]];
        let b = [[0., 3., 1.], [3., 3., 1.], [3., 0., 1.]];
        let mut first = Visibility::new(3, 3, 72).unwrap();
        let mut second = Visibility::new(3, 3, 36).unwrap();
        assert!(first.triangle(a, 0));
        assert!(second.triangle(b, 1));
        second.merge(&first);
        assert!(first.triangle(b, 1));
        for (serial, split) in first.samples.iter().zip(second.samples) {
            assert_ne!(serial.face, BACKGROUND);
            assert_eq!(serial.face, split.face);
        }
        assert_eq!(first.samples[5].face, 1);
    }

    #[test]
    fn limits_bound_memory_and_overdraw_before_pixel_work() {
        assert!(Visibility::new(0, 1, 0).is_none());
        assert!(Visibility::new(1, 1025, 0).is_none());
        assert!(Visibility::supports_size(1280, 720));
        assert!(!Visibility::supports_size(1280, 820));
        assert!(!Visibility::supports_size(1281, 1));
        let mut layer = Visibility::new(1024, 1, 4095).unwrap();
        assert!(layer.triangle([[0., 0., 0.]; 3], 0));
        assert!(!layer.triangle([[0., 0., 0.], [f32::MAX, 1., 1.], [0., 1., 0.]], 1));
        assert!(layer.samples.iter().all(|s| s.face == BACKGROUND));
        assert!(layer.triangle([[0., 0., 1.], [0.5, 0., 1.], [0., 0.5, 1.]], 2));
        assert_eq!(layer.samples[0].face, 2);
    }
}
