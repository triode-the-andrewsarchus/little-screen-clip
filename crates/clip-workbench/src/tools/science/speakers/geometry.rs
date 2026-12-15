//! One baffle definition is shared by the 3D mesh, draggable front, fit
//! checks and millimetre templates. The datum is the outside top-left corner.
use super::{
    cabinet::{COS30, Polygon, outline},
    design::{Brace, MAX_DRIVERS, Project, Shape, Size},
};
use std::fmt::Write;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opening {
    pub index: usize,
    pub center: [f64; 2],
    /// True baffle cutout. Tubes pass through the baffle, slots butt against it.
    pub cut: [f64; 2],
    /// Clearance occupied by a rim or the outside of the duct.
    pub outer: [f64; 2],
    pub slot: bool,
}
impl Opening {
    pub fn driver(self) -> bool {
        self.index < MAX_DRIVERS
    }
    pub fn name(self) -> String {
        if self.driver() {
            format!("Woofer {}", self.index + 1)
        } else {
            format!("Port {}", self.index + 1 - MAX_DRIVERS)
        }
    }
    pub fn contains(self, point: [f64; 2]) -> bool {
        let [x, y] = [0, 1].map(|i| (point[i] - self.center[i]).abs());
        if self.slot {
            x <= self.outer[0] / 2. && y <= self.outer[1] / 2.
        } else {
            x.hypot(y) <= self.outer[0] / 2.
        }
    }
    pub fn intersects(self, other: Self) -> bool {
        let [x, y] = [0, 1].map(|i| (self.center[i] - other.center[i]).abs());
        let (w, h) = (
            (self.outer[0] + other.outer[0]) / 2.,
            (self.outer[1] + other.outer[1]) / 2.,
        );
        match (self.slot, other.slot) {
            (false, false) => x.hypot(y) < w + 2.,
            (true, true) => x < w + 2. && y < h + 2.,
            _ => {
                let rect = if self.slot { self } else { other };
                let dx = (x - rect.outer[0] / 2.).max(0.);
                let dy = (y - rect.outer[1] / 2.).max(0.);
                dx.hypot(dy) < w - rect.outer[0] / 2. + 2.
            }
        }
    }
    pub fn inside(self, p: &Project) -> bool {
        let dims = [p.width, p.height];
        if p.shape == Shape::Hexagon {
            let dx = (self.center[0] - p.width / 2.).abs();
            let dy = (self.center[1] - p.height / 2.).abs();
            let support = if self.slot {
                self.outer[0] * COS30 / 2. + self.outer[1] / 4. + p.wall
            } else {
                (self.outer[0] / 2.).max(self.cut[0] / 2. + p.wall)
            };
            if dx * COS30 + dy / 2. + support + 2. > p.height / 2. {
                return false;
            }
        }
        (0..2).all(|i| {
            let limit = (self.outer[i] / 2. + 2.).max(p.wall + 2. + self.cut[i] / 2.);
            let limit = if self.slot {
                p.wall + 2. + self.outer[i] / 2.
            } else {
                limit
            };
            self.center[i] >= limit && self.center[i] <= dims[i] - limit
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Geometry {
    pub shape: Shape,
    pub opposed: bool,
    pub brace: Brace,
    pub ribs: Vec<Polygon>,
    pub brace_z: f64,
    pub width: f64,
    pub height: f64,
    pub depth: f64,
    pub wall: f64,
    pub basket: f64,
    pub length: f64,
    pub bore: f64,
    pub openings: Vec<Opening>,
}

impl Project {
    /// Find the first whole-mm span that clears the diagonal walls. Use
    /// the same rim and port footprints as the front-panel editor.
    pub fn fit_hex(&mut self) {
        let mut lo = self
            .width
            .max(self.height / COS30)
            .ceil()
            .clamp(58., 10000.);
        let mut hi = 10000.;
        while lo < hi {
            self.width = ((lo + hi) / 2.).floor();
            self.height = self.hex_height();
            if Geometry::layout(self).iter().all(|o| o.inside(self)) {
                hi = self.width;
            } else {
                lo = self.width + 1.;
            }
        }
        self.width = hi;
        self.height = self.hex_height();
    }
}
impl Geometry {
    fn layout(p: &Project) -> Vec<Opening> {
        let mut openings = Vec::new();
        let [vw, vh] = p.vent.outside(p.wall);
        let band = if p.vented { vh + 20. } else { 0. };
        let [width, height] = [p.width, p.height].map(|v| v - 2. * p.wall);
        let n = p.face_count();
        let rows = n.div_ceil(p.columns);
        let span = |count: usize, pitch: f64| {
            if p.shape == Shape::Hexagon {
                width.min(pitch * count as f64)
            } else {
                width
            }
        };
        let center_x = |i: usize, count: usize, pitch: f64| {
            p.width / 2. + span(count, pitch) * ((i as f64 + 0.5) / count as f64 - 0.5)
        };
        for i in 0..n {
            let (row, col) = (i / p.columns, i % p.columns);
            let cols = (n - row * p.columns).min(p.columns);
            let center = [
                center_x(col, cols, p.driver.rim + 24.) + p.offsets[i][0],
                p.wall + (height - band) * (row as f64 + 0.5) / rows as f64 + p.offsets[i][1],
            ];
            openings.push(Opening {
                index: i,
                center,
                cut: [p.driver.cutout; 2],
                outer: [p.driver.rim; 2],
                slot: false,
            });
        }
        if p.vented {
            for i in 0..p.vent.count {
                let index = MAX_DRIVERS + i;
                let center = [
                    center_x(i, p.vent.count, vw + 12.) + p.offsets[index][0],
                    p.height - p.wall - band / 2. + p.offsets[index][1],
                ];
                let outer = [vw, vh];
                let cut = if p.vent.slot { p.vent.opening() } else { outer };
                openings.push(Opening {
                    index,
                    center,
                    cut,
                    outer,
                    slot: p.vent.slot,
                });
            }
        }
        openings
    }
    pub fn new(p: &Project, size: Size) -> Self {
        let openings = Self::layout(p);
        let back = size.depth - p.shape.inset(p.height, p.wall, p.wall);
        let last = back
            - p.wall
            - if p.opposed {
                (p.driver.depth - p.wall).max(0.)
            } else {
                0.
            };
        let first = p.driver.depth.max(size.length).max(p.wall);
        let brace_z = ((first + last) * 0.5).min(last).max(p.wall);
        Self {
            shape: p.shape,
            opposed: p.opposed,
            brace: p.brace,
            ribs: p.ribs(),
            brace_z,
            width: p.width,
            height: p.height,
            depth: size.depth,
            wall: p.wall,
            basket: p.driver.depth,
            length: size.length,
            bore: p.vent.diameter,
            openings,
        }
    }

    pub fn profile(&self, inset: f64) -> Polygon {
        outline(self.shape, self.width, self.height, inset)
    }
    fn clearance(&self, o: Opening) -> f64 {
        let y = (o.center[1] - o.outer[1] / 2.).max(self.wall);
        self.depth - self.shape.inset(self.height, y, self.wall)
    }

    /// Minimum free distance along any basket or duct axis, including
    /// obstructions within its footprint. The rear of a paired woofer
    /// faces another motor rather than the cabinet wall.
    pub fn rear_gap(&self, driver: bool) -> f64 {
        let reach = if driver { self.basket } else { self.length };
        self.openings
            .iter()
            .copied()
            .filter(|o| o.driver() == driver)
            .map(|o| {
                let mut limit = self.clearance(o);
                if self.opposed && driver {
                    limit = limit.min(self.depth - self.basket);
                }
                if self.ribs.iter().any(|r| overlaps(r, o)) {
                    limit = limit.min(self.brace_z);
                }
                limit - reach
            })
            .fold(f64::INFINITY, f64::min)
    }

    pub fn faults(&self, p: &Project) -> Vec<String> {
        let mut errors = Vec::new();
        if p.driver.rim <= p.driver.cutout {
            errors.push("The frame must be larger than the driver cutout.".into());
        }
        if self.opposed && self.basket * 2. >= self.depth {
            errors.push("Opposed baskets collide. Increase depth.".into());
        } else if self
            .openings
            .iter()
            .any(|&o| o.driver() && self.basket >= self.clearance(o))
        {
            errors.push("The driver reaches the back panel. Increase depth.".into());
        }
        if p.vented {
            if self.length <= self.wall {
                errors.push(
                    "Port shorter than the baffle. Increase port area or lower tuning.".into(),
                );
            } else if self
                .openings
                .iter()
                .any(|&o| !o.driver() && self.length >= self.clearance(o))
            {
                errors.push(
                    "Straight port reaches the back. Reduce its length or increase depth.".into(),
                );
            }
        }
        self.check_bracing(&mut errors);
        for (i, &a) in self.openings.iter().enumerate() {
            if !a.inside(p) {
                errors.push(format!("{} is too close to a cabinet edge.", a.name()));
            }
            for &b in &self.openings[..i] {
                if a.intersects(b) {
                    errors.push(format!(
                        "{} and {} need more separation.",
                        a.name(),
                        b.name()
                    ));
                }
            }
        }
        errors
    }

    fn check_bracing(&self, errors: &mut Vec<String>) {
        if !self.ribs.is_empty() {
            let end = self.brace_z + self.wall;
            if end > self.depth - self.shape.inset(self.height, self.wall, self.wall)
                || self.opposed && end > self.depth - self.basket
            {
                errors.push("Brace will not clear the rear assembly.".into());
            }
            for &o in &self.openings {
                let reach = if o.driver() { self.basket } else { self.length };
                if reach >= self.brace_z && self.ribs.iter().any(|r| overlaps(r, o)) {
                    errors.push(format!(
                        "{} obstructed by brace. Increase depth or move the opening.",
                        o.name()
                    ));
                }
            }
        }
    }
    pub fn panels(&self) -> Vec<Panel> {
        let inside = self.depth - 2. * self.wall;
        let w = self.width - 2. * self.wall;
        let mut parts = match self.shape {
            Shape::Rectangle => vec![
                Panel::pair("Front / back", self.width, self.height),
                Panel::pair("Sides", inside, self.height),
                Panel::pair("Top / bottom", w, inside),
            ],
            Shape::Hexagon => vec![
                Panel::pair("Hex face blank", self.width, self.height),
                Panel {
                    count: 6,
                    name: "Sides · 30° bevel",
                    w: self.width / 2.,
                    h: inside,
                },
            ],
            shape => {
                let (k, s) = shape.slope(self.height);
                let mut panels = vec![
                    Panel::one("Front", self.width, self.height),
                    Panel::pair("Side blank", inside, self.height),
                    Panel::one("Sloped back", self.width, k * s.hypot(1.)),
                    Panel::one("Top blank", w, inside - k * s + self.wall * s),
                    Panel::one("Bottom blank", w, inside),
                ];
                if k < self.height {
                    panels.push(Panel::one("Lower back", self.width, self.height - k));
                }
                panels
            }
        };
        if self.brace != Brace::None {
            let height = self.height - 2. * self.wall;
            let width = if self.shape == Shape::Hexagon {
                height / COS30
            } else {
                w
            };
            parts.push(Panel::one("Brace blank", width, height));
        }
        if let Some(slot) = self.openings.iter().find(|a| a.slot) {
            let count = self.openings.iter().filter(|a| a.slot).count() * 2;
            let d = self.length - self.wall;
            parts.push(Panel {
                count,
                name: "Duct top / bottom",
                w: slot.outer[0],
                h: d,
            });
            parts.push(Panel {
                count,
                name: "Duct sides",
                w: slot.cut[1],
                h: d,
            });
        }
        parts
    }

    pub fn stock_csv(&self) -> String {
        let mut csv = String::from("Panel,Quantity,Width_mm,Height_mm,Thickness_mm\n");
        for panel in self.panels() {
            let _ = writeln!(
                csv,
                "{},{},{:.3},{:.3},{:.3}",
                panel.name, panel.count, panel.w, panel.h, self.wall
            );
        }
        if let Some(tube) = self.openings.iter().find(|a| !a.driver() && !a.slot) {
            let count = self.openings.iter().filter(|a| !a.driver()).count();
            let _ = writeln!(
                csv,
                "Round tube (OD x length),{count},{:.3},{:.3},{:.3}",
                tube.outer[0],
                self.length,
                (tube.outer[0] - self.bore) / 2.
            );
        }
        csv
    }
    pub fn svg(&self) -> String {
        let w = self.width;
        let h = self.height;
        let mut groups = String::new();
        self.baffle(&mut groups, false);
        let mut y = h;
        if self.opposed {
            y += 10.;
            let _ = writeln!(
                groups,
                r#"<g transform="translate(0 {y})"><title>Rear · seen from outside</title>"#
            );
            self.baffle(&mut groups, true);
            groups.push_str("</g>");
            y += h;
        }
        if self.brace != Brace::None {
            y += 10.;
            let _ = writeln!(
                groups,
                r#"<g transform="translate(0 {y})"><title>Brace · join touching regions</title>"#
            );
            // Trace the outer outline and opening, without seams between rail segments.
            for path in self.brace_paths() {
                polygon(&mut groups, &path);
            }
            groups.push_str("</g>");
            y += h;
        }
        format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}mm" height="{y}mm" viewBox="0 0 {w} {y}">
<title>Baffles and bracing · millimetres</title>
<g stroke="black" stroke-width="0.1" fill="none">{groups}</g></svg>
"#
        )
    }
    fn brace_paths(&self) -> Vec<Polygon> {
        match self.brace {
            Brace::None => Vec::new(),
            Brace::Window => vec![
                self.profile(self.wall),
                self.ribs.iter().map(|r| r[3]).collect(),
            ],
            Brace::Shelf => self.ribs.clone(),
            Brace::Cross => {
                let (s, t, b) = (&self.ribs[0], &self.ribs[1], &self.ribs[2]);
                vec![vec![
                    s[0], t[3], t[0], t[1], t[2], s[1], s[2], s[3], b[1], b[2], b[3], b[0], s[4],
                    s[5],
                ]]
            }
        }
    }
    fn baffle(&self, svg: &mut String, rear: bool) {
        polygon(svg, &self.profile(0.));
        for opening in self.openings.iter().filter(|o| !rear || o.driver()) {
            let [x, cy] = opening.center;
            let cx = if rear { self.width - x } else { x };
            let [w, h] = opening.cut;
            if opening.slot {
                let _ = writeln!(
                    svg,
                    r#"<rect x="{}" y="{}" width="{w}" height="{h}"/>"#,
                    cx - w / 2.,
                    cy - h / 2.
                );
            } else {
                let _ = writeln!(svg, r#"<circle cx="{cx}" cy="{cy}" r="{}"/>"#, w / 2.);
            }
        }
    }
}
fn polygon(svg: &mut String, points: &Polygon) {
    svg.push_str(r#"<polygon points=""#);
    for [x, y] in points {
        let _ = write!(svg, "{x},{y} ");
    }
    svg.push_str("\"/>\n");
}

pub struct Panel {
    pub count: usize,
    pub name: &'static str,
    pub w: f64,
    pub h: f64,
}
impl Panel {
    fn one(name: &'static str, w: f64, h: f64) -> Self {
        Self {
            name,
            w,
            h,
            count: 1,
        }
    }
    fn pair(name: &'static str, w: f64, h: f64) -> Self {
        Self {
            name,
            count: 2,
            w,
            h,
        }
    }
}

// Separating axes for a convex rib and a circular or slot clearance.
fn overlaps(rib: &Polygon, o: Opening) -> bool {
    let edges = rib
        .iter()
        .zip(rib.iter().cycle().skip(1))
        .map(|(a, b)| [b[1] - a[1], a[0] - b[0]]);
    let radial = rib.iter().map(|a| [a[0] - o.center[0], a[1] - o.center[1]]);
    edges
        .chain(radial)
        .chain([[1., 0.], [0., 1.]])
        .all(|[u, v]| {
            let r = if o.slot {
                (o.outer[0] * u.abs() + o.outer[1] * v.abs()) / 2.
            } else {
                o.cut[0] * u.hypot(v) / 2.
            };
            let mut min = f64::INFINITY;
            let mut max = f64::NEG_INFINITY;
            for [x, y] in rib {
                let t = (x - o.center[0]) * u + (y - o.center[1]) * v;
                min = min.min(t);
                max = max.max(t);
            }
            min <= r && max >= -r
        })
}
