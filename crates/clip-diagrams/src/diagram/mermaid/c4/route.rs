//! Rectilinear routes between the native C4 cards. Candidate elbows and
//! doglegs are bounded independently of the diagram's coordinate range.
use Point as P;
use tiny_skia::{Point, Rect};

#[derive(Clone, Copy)]
pub(super) struct Card {
    pub bounds: Rect,
    /// Vertical center of the body, below a person's head.
    pub side_y: f32,
}

#[derive(Clone, Copy)]
struct Port {
    at: Point,
    outward: Point,
}

impl Card {
    fn ports(self) -> impl Iterator<Item = Port> {
        let b = self.bounds;
        let cx = b.x() + b.width() / 2.;
        let dy = (b.bottom() - self.side_y).min(42.) * 0.46;
        let dx = b.width().min(210.) * 0.12;
        [0., -1., 1.].into_iter().flat_map(move |offset| {
            let x = cx + offset * dx;
            let y = self.side_y + offset * dy;
            [
                Port {
                    at: P::from_xy(x, b.top()),
                    outward: P::from_xy(0., -1.),
                },
                Port {
                    at: P::from_xy(x, b.bottom()),
                    outward: P::from_xy(0., 1.),
                },
                Port {
                    at: P::from_xy(b.left(), y),
                    outward: P::from_xy(-1., 0.),
                },
                Port {
                    at: P::from_xy(b.right(), y),
                    outward: P::from_xy(1., 0.),
                },
            ]
        })
    }
}

pub(super) struct Route {
    pub points: Vec<Point>,
    pub caption: Rect,
    score: f32,
}

impl Port {
    fn exit(self, frame: Rect) -> Point {
        let mut p = self.at;
        if self.outward.x != 0. {
            p.x = if self.outward.x > 0. {
                frame.right()
            } else {
                frame.left()
            };
        } else {
            p.y = if self.outward.y > 0. {
                frame.bottom()
            } else {
                frame.top()
            };
        }
        p
    }
}

// For perpendicular ports both the inner and the outer elbow
// follow directly from the side normals.
fn elbows(a: Port, b: Port, frame: Rect, mut emit: impl FnMut(&[Point])) {
    let (p, q) = (a.at, b.at);
    let horizontal = a.outward.x != 0.;
    let bend = if horizontal {
        P::from_xy(q.x, p.y)
    } else {
        P::from_xy(p.x, q.y)
    };
    if (bend - p).dot(a.outward) >= 20. && (bend - q).dot(b.outward) >= 20. {
        emit(&[p, bend, q]);
    }
    // A boundary title may close the only interior corridor. Try a
    // path around the two outside edges while keeping both ports.
    let (u, v) = (a.exit(frame), b.exit(frame));
    let corner = if horizontal {
        Point::from_xy(u.x, v.y)
    } else {
        Point::from_xy(v.x, u.y)
    };
    emit(&[p, u, corner, v, q]);
}

fn paths(a: Port, b: Port, frame: Rect, mut emit: impl FnMut(&[Point])) {
    let (p, q) = (a.at, b.at);
    let horizontal = a.outward.x != 0.;
    if a.outward.dot(b.outward) == 0. {
        elbows(a, b, frame, emit);
        return;
    }
    let d = (q - p).dot(a.outward);
    if d > 0. && (q - p).cross(a.outward).abs() < 0.01 && a.outward != b.outward {
        emit(&[p, q]);
        return;
    }
    let distance = if a.outward == b.outward {
        let limit = d.max(0.);
        [limit + 28., limit + 65., limit + 110., limit + 196.]
    } else {
        [d / 2., d * 0.28, d * 0.72, d * 0.42]
    };
    for span in distance {
        let corner = if horizontal {
            P::from_xy(p.x + a.outward.x * span, p.y)
        } else {
            P::from_xy(p.x, p.y + a.outward.y * span)
        };
        let other = if horizontal {
            P::from_xy(corner.x, q.y)
        } else {
            P::from_xy(q.x, corner.y)
        };
        if span >= 18. && (other - q).dot(b.outward) >= 18. && corner.distance(other) >= 16. {
            emit(&[p, corner, other, q]);
        }
    }
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.left() < b.right() && a.right() > b.left() && a.top() < b.bottom() && a.bottom() > b.top()
}

fn strip(a: Point, b: Point) -> Rect {
    Rect::from_ltrb(
        a.x.min(b.x) - 2.,
        a.y.min(b.y) - 2.,
        a.x.max(b.x) + 2.,
        a.y.max(b.y) + 2.,
    )
    .unwrap()
}

#[derive(Default)]
pub(super) struct Plan {
    /// Card bodies, boundary headings and already placed captions.
    pub obstacles: Vec<Rect>,
    /// Borders may be crossed but never obscured by a caption.
    pub borders: Vec<Rect>,
    lines: Vec<Rect>,
}

impl Plan {
    fn line_cost(&self, points: &[Point]) -> Option<f32> {
        let mut cost = 32. * (points.len() - 2) as f32;
        for pair in points.windows(2) {
            let line = strip(pair[0], pair[1]);
            if self.obstacles.iter().any(|r| overlaps(*r, line)) {
                return None;
            }
            cost += pair[0].distance(pair[1]);
            for lane in self.lines.iter().filter(|r| overlaps(**r, line)) {
                let parallel = (lane.width() > lane.height()) == (line.width() > line.height());
                if parallel {
                    return None;
                }
                cost += 110.;
            }
        }
        Some(cost)
    }

    fn label(&self, points: &[Point], size: Point) -> Option<(Rect, f32)> {
        let avoid = |rect| {
            self.obstacles
                .iter()
                .chain(&self.borders)
                .chain(&self.lines)
                .any(|r| overlaps(*r, rect))
        };
        let mut best = None;
        let mut penalty = f32::MAX;
        let total = points.windows(2).map(|w| w[0].distance(w[1])).sum::<f32>();
        let mut before = 0.;
        for seg in points.windows(2) {
            let (a, b) = (seg[0], seg[1]);
            let length = a.distance(b);
            let extent = if a.x == b.x { size.y } else { size.x };
            let inset = (extent / 2. + 12.) / length;
            for t in [0.5, inset, 1. - inset] {
                if t < inset || t > 1. - inset {
                    continue;
                }
                let cost = (total / 2. - (before + length * t)).abs();
                if cost >= penalty {
                    continue;
                }
                let rect = Rect::from_xywh(
                    a.x + (b.x - a.x) * t - size.x / 2.,
                    a.y + (b.y - a.y) * t - size.y / 2.,
                    size.x,
                    size.y,
                )?;
                if !avoid(rect.outset(4., 4.)?) {
                    best = Some(rect);
                    penalty = cost;
                }
            }
            before += length;
        }
        Some((best?, penalty * 0.35))
    }

    pub fn connect(&mut self, a: Card, b: Card, size: Point) -> Option<Route> {
        let bounds = self
            .obstacles
            .iter()
            .try_fold(a.bounds, |acc, r| acc.join(r))?;
        let frame = bounds.outset(size.x / 2. + 24., size.y / 2. + 24.)?;
        let mut best: Option<Route> = None;
        for (i, start) in a.ports().enumerate() {
            for (j, end) in b.ports().enumerate() {
                let off_center = ((i / 4).min(1) + (j / 4).min(1)) as f32;
                paths(start, end, frame, |points| {
                    let Some(cost) = self.line_cost(points) else {
                        return;
                    };
                    let cost = cost + off_center * 23.;
                    if best.as_ref().is_some_and(|r| r.score <= cost) {
                        return;
                    }
                    let Some((caption, extra)) = self.label(points, size) else {
                        return;
                    };
                    let score = cost + extra;
                    if best.as_ref().is_none_or(|r| r.score > score) {
                        best = Some(Route {
                            points: points.to_vec(),
                            caption,
                            score,
                        });
                    }
                });
            }
        }
        let route = best?;
        self.lines
            .extend(route.points.windows(2).map(|w| strip(w[0], w[1])));
        self.obstacles.push(route.caption.outset(3., 3.)?);
        Some(route)
    }
}
