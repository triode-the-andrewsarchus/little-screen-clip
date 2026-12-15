//! Cross-sections in baffle coordinates, shared by sizing, fit checks,
//! woodwork drawings and the solid model. Millimetres throughout.
use super::design::{Brace, Project, Shape};

pub type Point = [f64; 2];
pub type Polygon = Vec<Point>;
pub const COS30: f64 = 0.8660254037844386;
pub fn outline(shape: Shape, w: f64, h: f64, t: f64) -> Polygon {
    if shape == Shape::Hexagon && h > w {
        return outline(shape, h, w, t)
            .into_iter()
            .map(|[x, y]| [w - y, x])
            .collect();
    }
    if shape == Shape::Hexagon {
        let a = (h / 2. - t) / COS30;
        let x = w / 2.;
        vec![
            [x - a / 2., t],
            [x + a / 2., t],
            [x + a, h / 2.],
            [x + a / 2., h - t],
            [x - a / 2., h - t],
            [x - a, h / 2.],
        ]
    } else {
        vec![[t, t], [w - t, t], [w - t, h - t], [t, h - t]]
    }
}
pub fn area(path: &[Point]) -> f64 {
    path.iter()
        .zip(path.iter().cycle().skip(1))
        .map(|(a, b)| a[0] * b[1] - a[1] * b[0])
        .sum::<f64>()
        .abs()
        / 2.
}
impl Shape {
    pub fn slope(self, h: f64) -> (f64, f64) {
        match self {
            Self::Wedge => (h, 1. / 3.),
            Self::Wedge2 => (h / 2., 2. / 3.),
            _ => (0., 0.),
        }
    }
    // Back panel measured along Z at y, including the normal wall offset.
    pub fn inset(self, h: f64, y: f64, t: f64) -> f64 {
        let (k, s) = self.slope(h);
        (s * (k - y) + t * s.hypot(1.)).max(t)
    }
    pub fn mean_inset(self, h: f64, t: f64) -> f64 {
        let (k, s) = self.slope(h);
        if s == 0. {
            return t;
        }
        let end = (k + t * (s.hypot(1.) - 1.) / s).min(h - t);
        t + (end - t) * (self.inset(h, t, t) + self.inset(h, end, t) - 2. * t) / (2. * (h - 2. * t))
    }
}
impl Project {
    pub fn face_count(&self) -> usize {
        if self.opposed {
            self.count / 2
        } else {
            self.count
        }
    }
    pub fn hex_height(&self) -> f64 {
        if self.opposed {
            self.width / COS30
        } else {
            self.width * COS30
        }
    }
    pub fn set_shape(&mut self, shape: Shape) {
        self.shape = shape;
        if shape == Shape::Hexagon {
            self.width = self.width.max(58.);
            self.height = self.hex_height();
        }

        self.clear_offsets();
    }
    pub fn ribs(&self) -> Vec<Polygon> {
        if self.shape == Shape::Hexagon && self.opposed {
            let rotated = Self {
                width: self.height,
                height: self.width,
                opposed: false,
                ..*self
            };
            return rotated
                .ribs()
                .into_iter()
                .map(|r| r.into_iter().map(|[x, y]| [self.width - y, x]).collect())
                .collect();
        }
        let (x, y) = (self.width / 2., self.height / 2.);
        let (a, b) = (x - self.wall, y - self.wall);
        let inner = outline(self.shape, self.width, self.height, self.wall);
        match self.brace {
            Brace::None => Vec::new(),
            Brace::Window => {
                let shrink = |[u, v]: Point| [x + (u - x) * 0.76, y + (v - y) * 0.76];
                inner
                    .iter()
                    .zip(inner.iter().cycle().skip(1))
                    .map(|(&a, &b)| vec![a, b, shrink(b), shrink(a)])
                    .collect()
            }
            Brace::Cross | Brace::Shelf => {
                let dy = b * 0.16;
                let (ext, tip) = if self.shape == Shape::Hexagon {
                    ((b - 0.5 * dy) / COS30, b / COS30)
                } else {
                    (a, a)
                };
                let mut parts = vec![vec![
                    [x - ext, y - dy],
                    [x + ext, y - dy],
                    [x + tip, y],
                    [x + ext, y + dy],
                    [x - ext, y + dy],
                    [x - tip, y],
                ]];
                if self.brace == Brace::Cross {
                    let dx = tip * 0.16;
                    for (top, bot) in [(y - b, y - dy), (y + dy, y + b)] {
                        parts.push(vec![
                            [x - dx, top],
                            [x + dx, top],
                            [x + dx, bot],
                            [x - dx, bot],
                        ]);
                    }
                }
                parts
            }
        }
    }
}
