//! One baffle definition is shared by the 3D mesh, draggable front, fit
//! checks and millimetre templates. The datum is the outside top-left corner.
use super::design::{MAX_DRIVERS, Project, Size};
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
    pub width: f64,
    pub height: f64,
    pub depth: f64,
    pub wall: f64,
    pub basket: f64,
    pub length: f64,
    pub bore: f64,
    pub openings: Vec<Opening>,
}

impl Geometry {
    pub fn new(p: &Project, size: Size) -> Self {
        let mut openings = Vec::new();
        let [vw, vh] = p.vent.outside(p.wall);
        let band = if p.vented { vh + 20. } else { 0. };
        let [width, height] = [p.width, p.height].map(|v| v - 2. * p.wall);
        let rows = p.count.div_ceil(p.columns);
        for i in 0..p.count {
            let (row, col) = (i / p.columns, i % p.columns);
            let cols = (p.count - row * p.columns).min(p.columns);
            let center = [
                p.wall + width * (col as f64 + 0.5) / cols as f64 + p.offsets[i][0],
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
                    p.wall + width * (i as f64 + 0.5) / p.vent.count as f64 + p.offsets[index][0],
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
        Self {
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

    pub fn faults(&self, p: &Project) -> Vec<String> {
        let mut errors = Vec::new();
        if p.driver.rim <= p.driver.cutout {
            errors.push("The frame must be larger than the driver cutout.".into());
        }
        if self.basket >= self.depth - self.wall {
            errors.push("The driver reaches the back panel. Increase depth.".into());
        }
        if p.vented {
            if self.length <= self.wall {
                errors.push(
                    "Port shorter than the baffle. Increase port area or lower tuning.".into(),
                );
            } else if self.length >= self.depth - self.wall {
                errors.push(
                    "Straight port reaches the back. Reduce its length or increase depth.".into(),
                );
            }
        }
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

    pub fn panels(&self) -> Vec<Panel> {
        let inside = self.depth - 2. * self.wall;
        let w = self.width - 2. * self.wall;
        let mut parts = vec![
            Panel::pair("Front / back", self.width, self.height),
            Panel::pair("Sides", inside, self.height),
            Panel::pair("Top / bottom", w, inside),
        ];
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
        let (w, h) = (self.width, self.height);
        let mut svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}mm" height="{h}mm" viewBox="0 0 {w} {h}">
<title>Front baffle · millimetres</title>
<g stroke="black" stroke-width="0.1" fill="none">
<rect width="{w}" height="{h}"/>
"#
        );
        for opening in &self.openings {
            let [cx, cy] = opening.center;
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
        svg.push_str("</g>\n</svg>\n");
        svg
    }
}

pub struct Panel {
    pub count: usize,
    pub name: &'static str,
    pub w: f64,
    pub h: f64,
}
impl Panel {
    fn pair(name: &'static str, w: f64, h: f64) -> Self {
        Self {
            name,
            count: 2,
            w,
            h,
        }
    }
}
