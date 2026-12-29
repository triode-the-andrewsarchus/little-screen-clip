//! Associative sketch. Each construction references earlier items only,
//! so dependency evaluation is linear and cannot introduce a cycle.
use super::Point;
const EPS: f64 = 1e-9;
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Shape {
    Point,
    Line,
    Circle,
}
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub(super) enum Constraint {
    #[default]
    Free,
    Horizontal,
    Vertical,
    Length(f64),
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum Joint {
    Handle(usize),
    Mid,
    Perpendicular,
    Tangent(usize),
    Intersection(usize, usize),
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Link {
    pub index: usize,
    pub joint: Joint,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Node {
    pub point: Point,
    pub link: Option<Link>,
}
impl Node {
    pub fn free(point: Point) -> Self {
        Self { point, link: None }
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) struct Item {
    pub kind: Shape,
    pub ends: [Node; 2],
    pub lock: Constraint,
}
impl Item {
    pub fn new(kind: Shape, a: Node, b: Node) -> Self {
        Self {
            kind,
            ends: [a, b],
            lock: Constraint::Free,
        }
    }
    pub fn coords(self) -> [Point; 2] {
        self.ends.map(|n| n.point)
    }
    pub fn count(self) -> usize {
        if self.kind == Shape::Point { 1 } else { 2 }
    }
    pub fn length(self) -> f64 {
        (self.ends[1].point - self.ends[0].point).norm()
    }
    pub fn distance(self, p: Point) -> f64 {
        let [a, b] = self.coords();
        match self.kind {
            Shape::Point => (a - p).norm(),
            Shape::Circle => ((a - p).norm() - self.length()).abs(),
            Shape::Line => {
                let t = (dot(p - a, b - a) / (b - a).norm_sqr().max(1e-24)).clamp(0., 1.);
                (p - a - t * (b - a)).norm()
            }
        }
    }
    pub fn solve(&mut self, earlier: &[Self]) -> bool {
        let mut ok = true;
        for i in 0..self.count() {
            if let Some(link) = self.ends[i].link {
                if let Some(p) = link.resolve(earlier, self.ends[0].point) {
                    self.ends[i].point = p;
                } else {
                    ok = false;
                }
            }
        }
        let [a, b] = self.coords();
        self.ends[1].point = match self.lock {
            Constraint::Free => b,
            Constraint::Horizontal => Point::new(b.re, a.im),
            Constraint::Vertical => Point::new(a.re, b.im),
            Constraint::Length(d) => a + Point::from_polar(d, (b - a).arg()),
        };
        ok
    }
}
fn dot(a: Point, b: Point) -> f64 {
    (a.conj() * b).re
}
fn cross(a: Point, b: Point) -> f64 {
    (a.conj() * b).im
}
fn projected(p: Point, a: Point, b: Point) -> Option<Point> {
    let d = b - a;
    let t = dot(p - a, d) / d.norm_sqr();
    ((-EPS..=1. + EPS).contains(&t)).then_some(a + t * d)
}
fn tangent(p: Point, c: Point, r: f64, i: usize) -> Option<Point> {
    let d = p - c;
    if d.norm() <= r || r < EPS {
        return None;
    }
    let u = d / d.norm();
    let x = r * r / d.norm();
    let y = (r * r - x * x).max(0.).sqrt();
    Some(c + u * Point::new(x, if i == 0 { y } else { -y }))
}
fn line_circle(a: Point, b: Point, c: Point, r: f64, i: usize) -> Option<Point> {
    let d = b - a;
    let u = d / d.norm();
    let mid = dot(c - a, u);
    let distance = cross(c - a, u).abs();
    if distance > r + EPS {
        return None;
    }
    let offset = ((r - distance).max(0.) * (r + distance)).sqrt();
    let t = mid + if i == 0 { offset } else { -offset };
    ((-EPS..=d.norm() + EPS).contains(&t)).then_some(a + t * u)
}
fn circle_circle(a: Point, r: f64, c: Point, s: f64, i: usize) -> Option<Point> {
    let d = (c - a).norm();
    if d < EPS || d > r + s + EPS || d < (r - s).abs() - EPS {
        return None;
    }
    let mid = (r * r - s * s + d * d) / (2. * d);
    let h = (r * r - mid * mid).max(0.).sqrt();
    Some(a + (c - a) / d * Point::new(mid, if i == 0 { h } else { -h }))
}
fn intersection(left: Item, right: Item, i: usize) -> Option<Point> {
    use Shape::{Circle, Line};
    let [a, b] = left.coords();
    let [c, d] = right.coords();
    match (left.kind, right.kind) {
        (Circle, Circle) => circle_circle(a, left.length(), c, right.length(), i),
        (Circle, Line) => line_circle(c, d, a, left.length(), i),
        (Line, Circle) => line_circle(a, b, c, right.length(), i),
        (Line, Line) if i == 0 => {
            let den = cross(b - a, d - c);
            let s = cross(c - a, d - c) / den;
            let t = cross(c - a, b - a) / den;
            let range = -EPS..=1. + EPS;
            (range.contains(&s) && range.contains(&t)).then_some(a + s * (b - a))
        }
        _ => None,
    }
}
impl Link {
    pub fn label(self) -> String {
        let n = self.index + 1;
        match self.joint {
            Joint::Handle(_) => format!("Point on #{n}"),
            Joint::Mid => format!("Midpoint of #{n}"),
            Joint::Perpendicular => format!("Perpendicular to #{n}"),
            Joint::Tangent(_) => format!("Tangent to #{n}"),
            Joint::Intersection(j, _) => format!("Intersection #{n} × #{}", j + 1),
        }
    }
    fn resolve(self, items: &[Item], origin: Point) -> Option<Point> {
        let item = *items.get(self.index)?;
        let [a, b] = item.coords();
        match self.joint {
            Joint::Handle(i) => Some(item.ends[i].point),
            Joint::Mid => Some((a + b) / 2.),
            Joint::Perpendicular => projected(origin, a, b),
            Joint::Tangent(i) => tangent(origin, a, item.length(), i),
            Joint::Intersection(j, i) => intersection(item, *items.get(j)?, i),
        }
    }
    fn after_removal(mut self, index: usize) -> Option<Self> {
        let fix = |i: usize| {
            if i == index {
                None
            } else {
                Some(i - usize::from(i > index))
            }
        };
        self.index = fix(self.index)?;
        if let Joint::Intersection(j, i) = self.joint {
            self.joint = Joint::Intersection(fix(j)?, i);
        }
        Some(self)
    }
}
pub(super) fn remove(items: &mut Vec<Item>, index: usize) {
    items.remove(index);
    for item in items {
        for end in &mut item.ends {
            end.link = end.link.and_then(|l| l.after_removal(index));
        }
    }
}
pub(super) fn guides(items: &[Item], origin: Point) -> impl Iterator<Item = Point> + '_ {
    items.iter().enumerate().flat_map(move |(index, item)| {
        guide_joints(item.kind).iter().filter_map(move |&joint| {
            Link { index, joint }
                .resolve(items, origin)
                .filter(|p| (*p - origin).norm() > EPS)
        })
    })
}
fn guide_joints(kind: Shape) -> &'static [Joint] {
    match kind {
        Shape::Line => &[Joint::Perpendicular],
        Shape::Circle => &[Joint::Tangent(0), Joint::Tangent(1)],
        Shape::Point => &[],
    }
}
pub(super) fn nearest(
    items: &[Item],
    p: Point,
    origin: Option<Point>,
    tolerance: f64,
) -> Option<Node> {
    let mut best = None;
    let mut distance = tolerance;
    // Every candidate is on one of its parents. Filter distant shapes
    // before testing pairs, including when dragging across dense drawings.
    let nearby: Vec<_> = items
        .iter()
        .enumerate()
        .filter(|(_, item)| item.distance(p) <= tolerance)
        .map(|(i, _)| i)
        .collect();
    for (index, item) in items.iter().enumerate() {
        let mut consider = |joint| {
            let link = Link { index, joint };
            if let Some(q) = link.resolve(items, origin.unwrap_or_default())
                && (q - p).norm() < distance
            {
                distance = (q - p).norm();
                best = Some(Node {
                    point: q,
                    link: Some(link),
                });
            }
        };
        for i in 0..item.count() {
            consider(Joint::Handle(i));
        }
        if item.kind == Shape::Line {
            consider(Joint::Mid);
        }
        if origin.is_some() {
            for &joint in guide_joints(item.kind) {
                consider(joint);
            }
        }
        if nearby.contains(&index) {
            for &j in nearby.iter().take_while(|&&j| j < index) {
                for i in 0..=1 {
                    consider(Joint::Intersection(j, i));
                }
            }
        }
    }
    best
}
#[cfg(test)]
mod tests {
    use super::*;
    fn item(kind: Shape, a: f64, b: f64) -> Item {
        Item::new(
            kind,
            Node::free(Point::new(a, 0.)),
            Node::free(Point::new(b, 0.)),
        )
    }
    #[test]
    fn tangent_is_perpendicular_and_projection_is_bounded() {
        let p = Point::new(3., 0.);
        let end = tangent(p, Point::ZERO, 2., 1).unwrap();
        assert!(dot(end, p - end).abs() < 1e-9);
        assert!(tangent(Point::ZERO, Point::ZERO, 1., 0).is_none());
        assert!(projected(p, Point::ZERO, Point::ONE).is_none());
    }
    #[test]
    fn crossing_branches_and_degenerate_segments() {
        let c = item(Shape::Circle, 0., 5.);
        let line = item(Shape::Line, -7., 7.);
        assert_eq!(intersection(c, line, 0).unwrap().re, 5.);
        assert_eq!(intersection(line, c, 1).unwrap().re, -5.);
        assert!(intersection(c, item(Shape::Line, 0., 0.), 0).is_none());
        let tiny = item(Shape::Circle, 0., 1e-6);
        let mut above = item(Shape::Line, -1., 1.);
        for end in &mut above.ends {
            end.point.im = 2e-6;
        }
        assert!(intersection(above, tiny, 0).is_none());
        let d = item(Shape::Circle, 6., 11.);
        assert_eq!(intersection(c, d, 0), Some(Point::new(3., 4.)));
        assert_eq!(intersection(c, d, 1), Some(Point::new(3., -4.)));
    }
    #[test]
    fn linked_intersections_fail_closed_then_recover() {
        let circle = item(Shape::Circle, 0., 5.);
        let mut second = item(Shape::Circle, 6., 11.);
        let intersection = nearest(&[circle, second], Point::new(3., 4.), None, 0.01).unwrap();
        let mut point = Item::new(Shape::Point, intersection, intersection);
        second.ends[0].point.re = 10.;
        assert!(!point.solve(&[circle, second]));
        second.ends[0].point.re = 6.;
        assert!(point.solve(&[circle, second]));
        assert_eq!(point.ends[0].point, Point::new(3., 4.));
    }
    #[test]
    fn linked_midpoints_move_and_unlink_after_deletion() {
        let mut items = vec![item(Shape::Line, 0., 4.)];
        let node = nearest(&items, Point::new(2.01, 0.), None, 0.1).unwrap();
        let mut line = Item::new(Shape::Line, node, Node::free(Point::I));
        items[0].ends[1].point.re = 8.;
        assert!(line.solve(&items));
        assert_eq!(line.ends[0].point.re, 4.);
        items.push(line);
        remove(&mut items, 0);
        assert!(items[0].ends[0].link.is_none());
    }
}
