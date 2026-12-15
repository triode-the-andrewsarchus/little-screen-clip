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
        if p.shape == Shape::Hexagon && p.opposed {
            let mut rotated = self;
            rotated.center.swap(0, 1);
            rotated.outer.swap(0, 1);
            rotated.cut.swap(0, 1);
            return rotated.inside(&Project {
                width: p.height,
                height: p.width,
                opposed: false,
                ..*p
            });
        }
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
    pub interior: super::interior::Interior,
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
            .max(if self.opposed {
                self.height * COS30
            } else {
                self.height / COS30
            })
            .ceil()
            .clamp(58., 10000.);
        let mut hi = if self.opposed { 8660. } else { 10000. };
        while lo < hi {
            self.width = ((lo + hi) / 2.).floor();
            self.height = self.hex_height();
            if Geometry::layout(self, 0.)
                .iter()
                .filter(|o| !self.opposed || !o.driver())
                .all(|o| o.inside(self))
            {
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
    fn layout(p: &Project, depth: f64) -> Vec<Opening> {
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
            let hex_side = p.opposed && p.shape == Shape::Hexagon;
            let y = if hex_side {
                p.height / 2.
                    + (p.height / 2. - 2. * p.wall) * ((row as f64 + 0.5) / rows as f64 - 0.5)
            } else {
                p.wall + (height - band) * (row as f64 + 0.5) / rows as f64
            };
            let x = if p.opposed {
                let rear = depth
                    - p.shape
                        .inset(p.height, (y - p.driver.rim / 2.).max(0.), p.wall);
                let extra = if p.brace == Brace::None {
                    0.
                } else {
                    p.wall + 6.
                };
                p.wall + (rear - p.wall - extra).max(0.) * (col as f64 + 0.5) / cols as f64
            } else {
                center_x(col, cols, p.driver.rim + 24.)
            };
            let center = [x + p.offsets[i][0], y + p.offsets[i][1]];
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
                    (if p.opposed && p.shape == Shape::Hexagon {
                        p.height / 2.
                    } else {
                        p.height - p.wall - band / 2.
                    }) + p.offsets[index][1],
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
        let openings = Self::layout(p, size.depth);
        let back = size.depth - p.shape.inset(p.height, p.wall, p.wall);
        let last = back - p.wall;
        let driver_end = if p.opposed {
            openings
                .iter()
                .filter(|o| o.driver())
                .map(|o| o.center[0] + o.cut[0] / 2.)
                .fold(0., f64::max)
        } else {
            p.driver.depth
        };
        let reach = if p.interior.bends > 0 && p.vented {
            p.interior.turn + p.vent.outside(p.wall)[1] * 0.5
        } else {
            size.length
        };
        let first = driver_end.max(reach).max(p.wall);
        let brace_z = ((first + last) * 0.5).min(last).max(p.wall);
        Self {
            interior: p.interior,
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

    pub fn side(&self, o: Opening) -> bool {
        self.opposed && o.driver()
    }

    // Side opening coordinates are (depth from front, height from top).
    // Inset the slope along its normal, including the radius of the hole.
    pub fn fits(&self, p: &Project, o: Opening) -> bool {
        if !self.side(o) {
            return o.inside(p);
        }
        let [z, y] = o.center;
        let r = o.outer[0] / 2. + 2.;
        let edge = if self.shape == Shape::Hexagon {
            self.height / 4. + self.wall / (2. * COS30)
        } else {
            self.wall
        };
        z >= self.wall + r
            && z <= self.depth - self.shape.inset(self.height, y, self.wall + r)
            && y >= edge + r
            && y <= self.height - edge - r
    }
    pub fn clash(&self, a: Opening, b: Opening) -> bool {
        self.side(a) == self.side(b) && a.intersects(b)
    }

    // Axis-aligned conservative motor envelope, narrowed by the circular
    // basket section at the nearest vertical edge of the duct.
    fn motor_limit(&self, duct: Opening) -> f64 {
        if !self.opposed {
            return f64::INFINITY;
        }
        let [x, y] = duct.center;
        if x.min(self.width - x) > self.basket + duct.outer[0] / 2. {
            return f64::INFINITY;
        }
        self.openings
            .iter()
            .filter(|o| o.driver())
            .filter_map(|o| {
                let dy = ((y - o.center[1]).abs() - duct.outer[1] / 2.).max(0.);
                let r = o.cut[0] / 2.;
                (dy < r).then(|| o.center[0] - (r * r - dy * dy).sqrt())
            })
            .fold(f64::INFINITY, f64::min)
    }
    pub fn limit(&self, o: Opening) -> f64 {
        if self.side(o) {
            return self.width - self.basket;
        }
        let mut end = self.clearance(o);
        if !o.driver() {
            end = end.min(self.motor_limit(o));
        }
        if self.ribs.iter().any(|r| overlaps(r, o)) {
            end = end.min(self.brace_z);
        }
        end
    }
    pub fn rear_gap(&self, driver: bool) -> f64 {
        let reach = if driver { self.basket } else { self.length };
        self.openings
            .iter()
            .filter(|o| o.driver() == driver)
            .map(|&o| {
                if driver {
                    self.limit(o) - reach
                } else {
                    self.port_gap(o)
                }
            })
            .fold(f64::INFINITY, f64::min)
    }
    pub fn faults(&self, p: &Project) -> Vec<String> {
        let mut errors = Vec::new();
        if p.driver.rim <= p.driver.cutout {
            errors.push("The frame must be larger than the driver cutout.".into());
        }
        if self.opposed && self.basket * 2. >= self.width {
            errors.push(format!(
                "Opposed baskets collide. Increase width above {:.1} mm.",
                self.basket * 2.
            ));
        } else if !self.opposed && self.rear_gap(true) <= 0. {
            errors.push("Basket hits the back or brace. Increase depth or net volume.".into());
        }
        if p.vented {
            if self.length <= self.wall {
                errors.push(
                    "Port shorter than the baffle. Increase port area or lower tuning.".into(),
                );
            } else if !self.folded() && self.rear_gap(false) <= 0. {
                errors.push(format!(
                    "Port hits a panel or basket. Preview clipped by {:.1} mm.",
                    -self.rear_gap(false)
                ));
            }
        }
        self.check_bracing(&mut errors);
        self.interior_faults(&mut errors);
        for (i, &a) in self.openings.iter().enumerate() {
            if !self.fits(p, a) {
                errors.push(format!("{} is too close to a cabinet edge.", a.name()));
            }
            for &b in &self.openings[..i] {
                if self.clash(a, b) {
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
        if self.ribs.is_empty() {
            return;
        }
        let end = self.brace_z + self.wall;
        if end > self.depth - self.shape.inset(self.height, self.wall, self.wall) {
            errors.push("Brace will not clear the rear assembly.".into());
        }
        for &o in self.openings.iter().filter(|o| self.side(**o)) {
            let [z, y] = o.center;
            let r = o.cut[0] / 2.;
            let dz = (z - z.clamp(self.brace_z, end)).abs();
            if dz >= r {
                continue;
            }
            let span = 2. * (r * r - dz * dz).sqrt();
            for x in [self.basket / 2., self.width - self.basket / 2.] {
                let section = Opening {
                    center: [x, y],
                    outer: [self.basket, span],
                    slot: true,
                    ..o
                };
                if self.ribs.iter().any(|r| overlaps(r, section)) {
                    errors.push(format!(
                        "{} hits the brace. Move the pair forward.",
                        o.name()
                    ));
                    break;
                }
            }
        }
    }
    // Only offer a change after checking the entire resulting assembly.
    pub fn fit_depth(p: &Project) -> Option<Project> {
        let mut candidate = *p;
        let mut low = if p.fixed { p.depth } else { p.net };
        let max = if p.fixed { 10000. } else { 5000. };
        let mut high = (low * 1.05).min(max);
        let mut best = None;
        for _ in 0..240 {
            if p.fixed {
                candidate.depth = high;
            } else {
                candidate.net = high;
            }
            if let Ok(size) = candidate.size() {
                let g = Self::new(&candidate, size);
                if g.faults(&candidate).is_empty()
                    && (!p.vented || g.rear_gap(false) >= p.vent.equivalent_diameter())
                {
                    best = Some(candidate);
                    if high - low <= 0.05 {
                        break;
                    }
                    high = (low + high) / 2.;
                    continue;
                }
            }
            low = high;
            if let Some(ok) = best {
                high = (low + if p.fixed { ok.depth } else { ok.net }) / 2.;
            } else if high >= max {
                break;
            } else {
                high = (high * 1.05).min(max);
            }
        }
        best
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
                    w: self.width.max(self.height) / 2.,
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
            let width = if self.shape == Shape::Hexagon && !self.opposed {
                height / COS30
            } else {
                w
            };
            parts.push(Panel::one("Brace blank", width, height));
        }
        for piece in self.boards() {
            parts.push(Panel::one(
                "Interior blank",
                self.blank_width(piece),
                piece.length(),
            ));
        }
        if let Some(slot) = self.openings.iter().find(|a| a.slot) {
            let count = self.openings.iter().filter(|a| a.slot).count() * 2;
            for (i, leg) in self.route(*slot).legs().enumerate() {
                // Blanks extend to the long points of each 45° miter.
                let start = if i == 0 {
                    -self.wall
                } else {
                    slot.outer[1] / 2.
                };
                let end = if i < self.interior.bends {
                    slot.outer[1] / 2.
                } else {
                    0.
                };
                let d = leg.length() + start + end;
                parts.push(Panel {
                    count,
                    name: if self.folded() {
                        "Duct face blank"
                    } else {
                        "Duct top / bottom"
                    },
                    w: slot.outer[0],
                    h: d,
                });
                parts.push(Panel {
                    count,
                    name: if self.folded() {
                        "Duct side blank"
                    } else {
                        "Duct sides"
                    },
                    w: slot.cut[1],
                    h: d,
                });
            }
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
            for (index, leg) in self.route(*tube).legs().enumerate() {
                let _ = writeln!(
                    csv,
                    "Round tube leg {} (OD x centerline),{count},{:.3},{:.3},{:.3}",
                    index + 1,
                    tube.outer[0],
                    leg.length(),
                    (tube.outer[0] - self.bore) / 2.
                );
            }
        }
        csv
    }
    // Side templates include only the stock between front and rear panels.
    pub fn side_profile(&self, inset: f64) -> Polygon {
        let t = self.wall;
        if self.shape == Shape::Hexagon {
            let start = self.height / 4. + inset / (2. * COS30);
            return vec![
                [t, start],
                [self.depth - t, start],
                [self.depth - t, self.height - start],
                [t, self.height - start],
            ];
        }
        let (k, s) = self.shape.slope(self.height);
        let back = |y| self.depth - self.shape.inset(self.height, y, t);
        let mut path = vec![[t, inset], [back(inset), inset]];
        if s > 0. {
            let bend = k + t * (s.hypot(1.) - 1.) / s;
            if bend < self.height - inset {
                path.push([back(bend), bend]);
            }
        }
        let end = self.height - inset;
        path.extend([[back(end), end], [t, end]]);
        path
    }
    pub fn svg(&self) -> String {
        let section = self.boards().next().is_some() || self.folded();
        let w = if section {
            self.width.max(self.depth)
        } else if self.opposed {
            self.width.max(self.depth - 2. * self.wall)
        } else {
            self.width
        };
        let h = self.height;
        let mut groups = String::new();
        self.baffle(&mut groups, None);
        let mut y = h;
        if self.opposed {
            for (mirror, name) in [(false, "Right"), (true, "Left")] {
                y += 10.;
                let _ = writeln!(
                    groups,
                    r#"<g transform="translate(0 {y})"><title>{name} side · outside</title>"#
                );
                self.baffle(&mut groups, Some(mirror));
                groups.push_str("</g>");
                y += if self.shape == Shape::Hexagon {
                    h / 2.
                } else {
                    h
                };
            }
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
        if section {
            y += 10.;
            let _ = writeln!(
                groups,
                r#"<g transform="translate(0 {y})"><title>Interior side layout · front at left · duct centerlines</title>"#
            );
            self.interior_outline(&mut groups);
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
    fn interior_outline(&self, groups: &mut String) {
        let h = self.height;
        let (k, s) = self.shape.slope(h);
        let mut outline = vec![[0., 0.], [self.depth - k * s, 0.]];
        if k > 0. && k < h {
            outline.push([self.depth, k]);
        }
        outline.extend([[self.depth, h], [0., h]]);
        polygon(groups, &outline);
        for board in self.boards() {
            let n = board.normal() * self.wall / 2.;
            polygon(
                groups,
                &[board.a - n, board.a + n, board.b + n, board.b - n]
                    .map(Into::into)
                    .to_vec(),
            );
        }
        for &o in self.openings.iter().filter(|o| !o.driver()) {
            let path = self.route(o);
            groups.push_str(r#"<polyline stroke-dasharray="4 2" points=""#);
            for v in &path.nodes[..=path.legs] {
                let _ = write!(groups, "{},{} ", v.x, v.y);
            }
            groups.push_str("\"/>");
        }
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
    fn baffle(&self, svg: &mut String, side: Option<bool>) {
        let map = |[x, y]: [f64; 2]| {
            let Some(mirror) = side else { return [x, y] };
            let top = if self.shape == Shape::Hexagon {
                self.height / 4.
            } else {
                0.
            };
            [
                (if mirror { self.depth - x } else { x }) - self.wall,
                y - top,
            ]
        };
        let panel = if side.is_some() {
            self.side_profile(0.)
        } else {
            self.profile(0.)
        };
        polygon(svg, &panel.into_iter().map(map).collect());
        for opening in self
            .openings
            .iter()
            .filter(|o| self.side(**o) == side.is_some())
        {
            let [cx, cy] = map(opening.center);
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
