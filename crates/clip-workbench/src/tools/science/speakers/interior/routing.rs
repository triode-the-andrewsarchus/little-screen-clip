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
impl Geometry {
    pub fn folded(&self) -> bool {
        self.length > 0. && self.interior.bends > 0
    }
    pub fn route(&self, o: Opening) -> Route {
        let turns = self.interior.bends;
        let first = if turns == 0 {
            self.length
        } else {
            self.interior.turn
        };
        let vertical = if turns == 2 {
            self.interior.rise
        } else {
            self.length - first
        };
        let a = V::new(0., o.center[1]);
        let b = V::new(first, a.y);
        let c = b - V::y() * vertical;
        let d = c - V::x() * (self.length - first - vertical);
        Route {
            nodes: [a, b, c, d],
            legs: turns + 1,
        }
    }
    pub fn port_gap(&self, o: Opening) -> f64 {
        if !self.folded() {
            return self.limit(o) - self.length;
        }
        let path = self.route(o);
        let end = path.end();
        let r = o.outer[1] / 2.;
        if path.legs == 2 {
            end.y - self.wall
        } else {
            end.x - self.wall
        }
        .min(
            self.openings
                .iter()
                .filter(|a| a.driver())
                .map(|a| {
                    let y = a.center[1] + a.cut[1] / 2.;
                    if path.legs == 2 && end.x - r < self.basket {
                        end.y - y
                    } else if path.legs == 3
                        && end.y - r < y
                        && end.y + r > a.center[1] - a.cut[1] / 2.
                    {
                        end.x - self.basket
                    } else {
                        f64::INFINITY
                    }
                })
                .fold(f64::INFINITY, f64::min),
        )
    }
    pub fn bend_error(&self, o: Opening) -> Option<&'static str> {
        let route = self.route(o);
        let [_, b, c, d] = route.nodes;
        let radius = o.outer[1] * 0.5;
        if b.x < self.wall + radius
            || b.y - c.y < radius * (route.legs - 1) as f64
            || (route.legs == 3 && c.x - d.x < radius)
        {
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
    fn obstacles(&self, line: Segment, radius: f64) -> Option<&'static str> {
        if !self.ribs.is_empty()
            && line.a.x.min(line.b.x) - radius < self.brace_z + self.wall
            && line.a.x.max(line.b.x) + radius > self.brace_z
        {
            return Some("Crosses the brace plane. Move it or choose Bracing → None.");
        }
        for driver in self.openings.iter().filter(|o| o.driver()) {
            let [x, y] = driver.center;
            let clearance = if self.opposed {
                line.distance(V::new(x, y)) - driver.cut[0] / 2.
            } else {
                let top = y - driver.cut[1] / 2.;
                let bottom = y + driver.cut[1] / 2.;
                let edge = Segment {
                    a: V::new(self.basket, top),
                    b: V::new(self.basket, bottom),
                };
                let inside = |v: V| v.x < self.basket && (top..=bottom).contains(&v.y);
                if inside(line.a) || inside(line.b) {
                    0.
                } else {
                    edge.separation(line)
                }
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
        if let Some(issue) = self.obstacles(s, r) {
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
                        .find_map(|leg| self.obstacles(leg, o.outer[1] / 2.))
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
