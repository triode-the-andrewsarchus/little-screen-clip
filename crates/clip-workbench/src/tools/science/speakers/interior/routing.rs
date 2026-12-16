use super::{Geometry, Opening, Segment, V};

/// The centerline runs from the outside front to the interior mouth.
/// Each bend is a square mitre. Offsets are measured to the axis intersection.
#[derive(Clone, Copy)]
pub struct Route {
    pub nodes: [V; 4],
    pub legs: usize,
}
impl Route {
    pub fn end(self) -> V {
        self.nodes[self.legs]
    }
    pub fn legs(&self) -> impl Iterator<Item = Segment> + '_ {
        self.nodes[..=self.legs]
            .windows(2)
            .map(|w| Segment { a: w[0], b: w[1] })
    }
    // At a mitre the tube extends a radius beyond the centerline.
    // The upright needs clearance at both ends for a return bend.
    fn fits_bends(self, wall: f64, radius: f64, bends: usize) -> bool {
        let [_, b, c, d] = self.nodes;
        self.legs == bends + 1
            && b.x >= wall + radius
            && b.y - c.y >= radius * bends as f64
            && (bends != 2 || c.x - d.x >= radius)
    }
    pub fn offset(self, i: usize) -> V {
        match (i, self.legs) {
            (0, _) | (_, 1) => V::y(),
            (1, _) => V::new(1., 1.),
            (2, 2) => V::x(),
            (2, 3) => V::new(1., -1.),
            _ => -V::y(),
        }
    }
    pub fn point(self, i: usize, offset: f64) -> V {
        self.nodes[i] + self.offset(i) * offset
    }
    pub fn contains(self, point: V, r: f64) -> bool {
        let [a, b, c, d] = self.nodes;
        if point.x <= b.x + r && (point.y - a.y).abs() <= r && (point.x <= b.x || self.legs > 1) {
            return true;
        }
        if self.legs == 1 {
            return false;
        }
        let floor = if self.legs == 3 { c.y - r } else { c.y };
        if (point.x - b.x).abs() <= r && point.y >= floor && point.y <= b.y + r {
            return true;
        }
        self.legs == 3 && point.x >= d.x && point.x <= c.x && (point.y - c.y).abs() <= r
    }
}
impl Segment {
    fn basket_gap(self, depth: f64, y: f64, half: f64) -> f64 {
        let top = y - half;
        let bottom = y + half;
        let inside = |v: V| (0.0..=depth).contains(&v.x) && (top..=bottom).contains(&v.y);
        if inside(self.a) || inside(self.b) {
            return 0.;
        }
        let corners = [
            V::new(0., top),
            V::new(depth, top),
            V::new(depth, bottom),
            V::new(0., bottom),
            V::new(0., top),
        ];
        corners
            .windows(2)
            .map(|w| self.separation(Segment { a: w[0], b: w[1] }))
            .fold(f64::INFINITY, f64::min)
    }
}
impl Geometry {
    pub fn folded(&self) -> bool {
        self.length > self.wall && self.interior.bends > 0
    }
    pub fn route(&self, o: Opening) -> Route {
        // A partial route stops where the available tube runs out. Never
        // reverse the last leg to compensate for an impossible bend.
        let length = if self.length > self.wall {
            self.length
        } else {
            0.
        };
        let turns = self.interior.bends;
        let first = if turns == 0 {
            length
        } else {
            self.interior.turn.min(length)
        };
        let remaining = length - first;
        let vertical = if turns == 2 {
            self.interior.rise.min(remaining)
        } else {
            remaining
        };
        let last = remaining - vertical;
        let a = V::new(0., o.center[1]);
        let b = V::new(first, a.y);
        let c = b - V::y() * vertical;
        let d = c - V::x() * last;
        Route {
            nodes: [a, b, c, d],
            legs: usize::from(first > 0.) + usize::from(vertical > 0.) + usize::from(last > 0.),
        }
    }

    // A side driver is a circle in the depth/height view, but only extends
    // one basket depth across the box. Full-width panels always reach it.
    pub(in crate::tools::science::speakers) fn beside_motors(&self, duct: Opening) -> bool {
        let x = duct.center[0];
        x.min(self.width - x) <= self.basket + duct.outer[0] / 2.
    }
    fn mouth_clearance(&self, duct: Opening, driver: Opening, end: V, up: bool) -> f64 {
        let [x, y] = driver.center;
        let r = duct.outer[1] * 0.5;
        if !self.opposed {
            let half = driver.cut[1] * 0.5;
            if up && end.x - r < self.basket && end.y >= y - half {
                return end.y - y - half;
            }
            if !up && (end.y - y).abs() < half + r {
                return end.x - self.basket;
            }
            return f64::INFINITY;
        }
        if !self.beside_motors(duct) {
            return f64::INFINITY;
        }
        let (axial, offset) = if up {
            (end.y - y, end.x - x)
        } else {
            (end.x - x, end.y - y)
        };
        let side = (offset.abs() - r).max(0.);
        let radius = driver.cut[0] / 2.;
        if side >= radius {
            return f64::INFINITY;
        }
        let reach = (radius * radius - side * side).sqrt();
        if axial < -reach {
            f64::INFINITY
        } else {
            axial - reach
        }
    }
    pub fn port_gap(&self, o: Opening) -> f64 {
        if !self.folded() {
            return self.limit(o) - self.length;
        }
        let path = self.route(o);
        let end = path.end();
        let up = path.legs == 2;
        let wall_gap = if up { end.y } else { end.x } - self.wall;
        self.openings
            .iter()
            .filter(|a| a.driver())
            .map(|a| self.mouth_clearance(o, *a, end, up))
            .fold(wall_gap, f64::min)
    }
    pub fn bend_error(&self, o: Opening) -> Option<&'static str> {
        let route = self.route(o);
        let radius = o.outer[1] * 0.5;
        if !route.fits_bends(self.wall, radius, self.interior.bends) {
            return Some("Bends need longer legs. Reduce the turn depth, rise or number of bends.");
        }
        if self.port_gap(o) <= 0. {
            return Some("Duct mouth is blocked. Shorten the last leg or move the turn.");
        }
        for i in 1..=route.legs {
            for dy in [-radius, radius] {
                let tip = route.point(i, dy);
                let half = self.panel_span(tip.y) / 2.;
                if tip.y < self.wall
                    || tip.x < self.wall
                    || tip.x > self.section().end(tip.y)
                    || (o.center[0] - self.width / 2.).abs() + o.outer[0] / 2. > half
                {
                    return Some("Bend hits a wall. Move the turn or increase cabinet depth.");
                }
            }
        }
        None
    }
    fn obstacles(&self, line: Segment, radius: f64, duct: Option<Opening>) -> Option<&'static str> {
        if !self.ribs.is_empty()
            && line.a.x.min(line.b.x) - radius < self.brace_z + self.wall
            && line.a.x.max(line.b.x) + radius > self.brace_z
        {
            return Some("Crosses the brace plane. Move it or choose Bracing → None.");
        }
        if self.opposed && duct.is_some_and(|o| !self.beside_motors(o)) {
            return None;
        }
        for driver in self.openings.iter().filter(|o| o.driver()) {
            let [x, y] = driver.center;
            let clearance = if self.opposed {
                line.distance(V::new(x, y)) - driver.cut[0] / 2.
            } else {
                line.basket_gap(self.basket, y, driver.cut[1] * 0.5)
            };
            if clearance < radius {
                return Some("Hits a woofer. Move it clear of the basket.");
            }
        }
        None
    }
    fn panel_issue(&self, s: Segment) -> Option<&'static str> {
        let r = self.wall * 0.5;
        if s.length() < self.wall {
            return Some("Too short. Extend the panel or reduce its opening.");
        }
        if let Some(issue) = self.obstacles(s, r, None) {
            return Some(issue);
        }
        for vent in self.openings.iter().filter(|o| !o.driver()) {
            if self
                .route(*vent)
                .legs()
                .any(|leg| leg.separation(s) < r + vent.outer[1] / 2.)
            {
                return Some("Hits the vent. Move the panel or change the duct path.");
            }
        }
        None
    }
    pub fn interior_faults(&self, errors: &mut Vec<String>) {
        let mut visited = Vec::new();
        for (index, board) in self.interior.panels[..self.interior.count]
            .iter()
            .enumerate()
        {
            for piece in board.parts(self.section()) {
                if let Some(issue) = self.panel_issue(piece) {
                    errors.push(format!("Panel {} · {issue}", index + 1));
                } else if visited.iter().any(|&s| piece.overlaps(s, self.wall)) {
                    errors.push(format!(
                        "Panel {} overlaps another panel. Separate their edges.",
                        index + 1
                    ));
                }
                visited.push(piece);
            }
        }
        if self.folded() {
            for &o in self.openings.iter().filter(|o| !o.driver()) {
                let path = self.route(o);
                let issue = self.bend_error(o).or_else(|| {
                    path.legs()
                        .find_map(|leg| self.obstacles(leg, o.outer[1] / 2., Some(o)))
                });
                if let Some(msg) = issue {
                    errors.push(format!("{} · {msg}", o.name()));
                }
            }
        }
    }
}

impl Geometry {
    pub fn in_duct(&self, x: f64, y: f64, z: f64) -> bool {
        self.openings.iter().filter(|o| !o.driver()).any(|&o| {
            if !self.folded() {
                return z < self.length && o.contains([x, y]);
            }
            let dx = (x - o.center[0]).abs();
            if dx > o.outer[0] / 2. {
                return false;
            }
            let radius = if o.slot {
                o.outer[1] / 2.
            } else {
                ((o.outer[0] / 2.).powi(2) - dx * dx).max(0.).sqrt()
            };
            self.route(o).contains(V::new(z, y), radius)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::Project;
    use super::*;
    #[test]
    fn basket_has_four_faces_even_when_both_endpoints_are_outside() {
        for dx in [0., 40.] {
            let line = Segment {
                a: V::new(10., 0.),
                b: V::new(10. + dx, 200.),
            };
            assert_eq!(line.basket_gap(100., 100., 40.), 0.);
        }
        let line = Segment {
            a: V::new(10., 58.),
            b: V::new(20., 58.),
        };
        assert_eq!(line.basket_gap(100., 100., 40.), 2.);
    }
    #[test]
    fn return_gap_uses_side_baskets_only_where_the_duct_reaches_them() {
        let p = Project {
            opposed: true,
            count: 2,
            width: 800.,
            fixed: true,
            depth: 600.,
            length: 510.,
            ..Default::default()
        };
        let mut g = Geometry::new(&p, p.size().unwrap());
        g.interior.bends = 2;
        g.interior.turn = 300.;
        g.interior.rise = 120.;
        let mut vent = *g.openings.last().unwrap();
        vent.center = [400., 320.];
        let end = g.route(vent).end();
        for d in g.openings.iter_mut().filter(|a| a.driver()) {
            d.center = [end.x, end.y];
        }
        assert_eq!(g.port_gap(vent), end.x - g.wall);
        vent.center[0] = g.basket;
        assert!(g.port_gap(vent) < 0.);
    }
    #[test]
    fn impossible_lengths_cannot_reverse_legs_or_generate_negative_stock() {
        let mut p = Project {
            fixed: true,
            length: 260.,
            ..Default::default()
        };
        p.interior.bends = 2;
        let g = Geometry::new(&p, p.size().unwrap());
        let vent = *g.openings.last().unwrap();
        assert!(g.bend_error(vent).is_some());
        let path = g.route(vent);
        assert_eq!(path.legs, 2);
        assert_eq!(path.legs().map(|l| l.length()).sum::<f64>(), p.length);
        p.fixed = false;
        p.fb = 300.;
        for slot in [false, true] {
            p.vent.slot = slot;
            let g = Geometry::new(&p, p.size().unwrap());
            assert!(g.length < 0.);
            assert_eq!(g.route(*g.openings.last().unwrap()).legs, 0);
            let stock = g.stock_csv();
            assert!(!stock.contains("Duct") && !stock.contains("tube leg"));
            assert!(!g.faults(&p).is_empty());
        }
    }
}
