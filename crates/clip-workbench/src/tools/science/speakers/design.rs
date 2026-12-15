//! Matched drivers share one chamber. Physical inputs are mm, cm² and litres.
use super::{
    acoustics::SPEED,
    cabinet::{area, outline},
};
use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, TAU};

pub const PROJECT_BYTES: usize = 16 * 1024;
pub const MAX_DRIVERS: usize = 8;
pub const MAX_PORTS: usize = 12;
pub type Offsets = [[f64; 2]; MAX_DRIVERS + MAX_PORTS];

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Driver {
    pub fs: f64,
    pub vas: f64,
    pub qts: f64,
    pub qes: f64,
    pub sd: f64,
    pub re: f64,
    pub le: f64,
    pub xmax: f64,
    pub rim: f64,
    pub cutout: f64,
    pub depth: f64,
    pub displacement: f64,
}
impl Default for Driver {
    fn default() -> Self {
        Self {
            fs: 27.,
            vas: 70.,
            qts: 0.40,
            qes: 0.45,
            sd: 330.,
            re: 6.2,
            le: 0.,
            xmax: 12.,
            rim: 262.,
            cutout: 232.,
            depth: 137.,
            displacement: 2.5,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Amplifier {
    pub power: f64,
    pub resistance: f64,
    pub high_pass: bool,
    pub cutoff: f64,
    pub fourth_order: bool,
}
impl Default for Amplifier {
    fn default() -> Self {
        Self {
            power: 100.,
            resistance: 0.,
            high_pass: false,
            cutoff: 22.,
            fourth_order: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vent {
    pub count: usize,
    pub slot: bool,
    pub diameter: f64,
    pub tube_wall: f64,
    pub width: f64,
    pub height: f64,
    pub factor: f64,
    pub ql: f64,
}
impl Default for Vent {
    fn default() -> Self {
        Self {
            count: 1,
            slot: false,
            diameter: 80.,
            tube_wall: 3.,
            width: 180.,
            height: 28.,
            factor: 0.732,
            ql: 7.,
        }
    }
}

impl Vent {
    pub fn opening(self) -> [f64; 2] {
        if self.slot {
            [self.width, self.height]
        } else {
            [self.diameter; 2]
        }
    }
    pub fn outside(self, wall: f64) -> [f64; 2] {
        let thick = if self.slot { wall } else { self.tube_wall };
        self.opening().map(|v| v + 2. * thick)
    }
    /// Cross section in m² for all parallel vents, either air or outside envelope.
    pub fn area(self, dimensions: [f64; 2]) -> f64 {
        let ratio = if self.slot { 1. } else { PI / 4. };
        dimensions[0] * dimensions[1] * 1e-6 * ratio * self.count as f64
    }
    pub fn equivalent_diameter(self) -> f64 {
        if self.slot {
            (4. * self.width * self.height / PI).sqrt()
        } else {
            self.diameter
        }
    }
    /// Effective length minus the end correction for each parallel duct.
    pub fn length(self, net: f64, fb: f64) -> f64 {
        1e6 * self.area(self.opening()) * (SPEED / (TAU * fb)).powi(2) / net
            - self.factor * self.equivalent_diameter()
    }
    pub fn tuning(self, net: f64, length: f64) -> f64 {
        let effective = length + self.factor * self.equivalent_diameter();
        SPEED / TAU * (1e6 * self.area(self.opening()) / (net * effective)).sqrt()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Shape {
    #[default]
    Rectangle,
    Wedge,
    Wedge2,
    Hexagon,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum Brace {
    #[default]
    None,
    Window,
    Cross,
    Shelf,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Project {
    #[serde(default)]
    pub interior: super::interior::Interior,
    #[serde(default)]
    pub shape: Shape,
    #[serde(default)]
    pub brace: Brace,
    #[serde(default)]
    pub opposed: bool,
    pub driver: Driver,
    pub amp: Amplifier,
    pub vent: Vent,
    pub count: usize,
    pub series: usize,
    pub vented: bool,
    pub fixed: bool,
    pub net: f64,
    pub fb: f64,
    pub width: f64,
    pub height: f64,
    pub wall: f64,
    pub depth: f64,
    pub length: f64,
    pub extra: f64,
    pub columns: usize,
    pub offsets: Offsets,
}
impl Default for Project {
    fn default() -> Self {
        Self {
            interior: Default::default(),
            shape: Shape::Rectangle,
            brace: Brace::None,
            opposed: false,
            driver: Driver::default(),
            amp: Amplifier::default(),
            vent: Vent::default(),
            count: 1,
            series: 1,
            vented: true,
            fixed: false,
            net: 48.,
            fb: 31.,
            width: 350.,
            height: 450.,
            wall: 18.,
            depth: 435.,
            length: 267.,
            extra: 0.,
            columns: 1,
            offsets: [[0.; 2]; MAX_DRIVERS + MAX_PORTS],
        }
    }
}

/// Resolved inputs for both directions. Net excludes the driver baskets,
/// the part of each duct inside the box, and the user's bracing allowance.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Size {
    pub depth: f64,
    pub net: f64,
    pub fb: f64,
    pub length: f64,
    pub gross: f64,
    pub vents: f64,
    pub drivers: f64,
    pub braces: f64,
    pub panels: f64,
}
impl Project {
    pub fn parallel(&self) -> usize {
        self.count / self.series
    }
    pub fn ratio(&self) -> f64 {
        self.series as f64 / self.parallel() as f64
    }
    pub fn qtc(&self, net: f64) -> f64 {
        let d = self.driver;
        // Cable resistance impairs electrical damping.
        let qe = d.qes * (1. + self.amp.resistance / (self.ratio() * d.re));
        (1. + d.vas * self.count as f64 / net).sqrt() / (1. / d.qts - 1. / d.qes + 1. / qe)
    }
    pub fn size(&self) -> Result<Size, &'static str> {
        let w = self.width - 2. * self.wall;
        let h = self.height - 2. * self.wall;
        if w <= 0. || h <= 0. {
            return Err("Width and height must exceed twice the wall thickness.");
        }
        let drivers = self.count as f64 * self.driver.displacement;
        let length = match (self.vented, self.fixed) {
            (false, _) => 0.,
            (true, true) => self.length,
            (true, false) => self.vent.length(self.net, self.fb),
        };
        let vents = (length - self.wall).max(0.) * self.vent.area(self.vent.outside(self.wall));
        let braces = self.ribs().iter().map(|r| area(r)).sum::<f64>() * self.wall * 1e-6;
        let solids = drivers + self.extra + vents + braces;
        let face = area(&outline(self.shape, self.width, self.height, self.wall));
        let lost = self.wall + self.shape.mean_inset(self.height, self.wall);
        let (gross, panels) = self.resolve_air(face * 1e-6, lost, solids)?;
        let net = gross - solids - panels;
        if net < 0.001 {
            return Err(
                "The parts fill the cabinet. Increase its dimensions or reduce displacement.",
            );
        }
        let depth = if self.fixed {
            self.depth
        } else {
            lost + gross * 1e6 / face
        };
        if depth <= self.wall + self.shape.inset(self.height, self.wall, self.wall) {
            return Err("The sloped back reaches the front. Increase depth or net volume.");
        }
        let fb = if !self.vented {
            0.
        } else if self.fixed {
            self.vent.tuning(net, length)
        } else {
            self.fb
        };
        Ok(Size {
            depth,
            net,
            fb,
            length,
            gross,
            vents,
            drivers,
            braces,
            panels,
        })
    }

    /// Switching the independent variables should not change the design.
    pub fn set_fixed(&mut self, fixed: bool) -> Result<(), &'static str> {
        if self.fixed == fixed {
            return Ok(());
        }
        let s = self.size()?;
        if fixed {
            if !(5.0..=10000.).contains(&s.depth)
                || self.vented && !(1.0..=10000.).contains(&s.length)
            {
                return Err("The calculated depth or port length is outside the editable range.");
            }
            self.depth = s.depth;
            if self.vented {
                self.length = s.length;
            }
        } else {
            if !(0.1..=5000.).contains(&s.net) || self.vented && !(5.0..=300.).contains(&s.fb) {
                return Err("The resulting volume or tuning is outside the target range.");
            }
            self.net = s.net;
            if self.vented {
                self.fb = s.fb;
            }
        }
        self.fixed = fixed;
        Ok(())
    }

    /// A linked change preserves net volume and port area per woofer, and
    /// targets the same air depth by allocating as many baffle cells as needed.
    pub fn set_count(&mut self, n: usize, linked: bool) {
        let old = self.count;
        let n = if self.opposed {
            (n + usize::from(n >= old)).clamp(2, MAX_DRIVERS) & !1
        } else {
            n
        };
        let all_series = self.series == old && old > 1;
        self.count = n;
        self.series = if all_series { n } else { 1 };
        self.columns = (self.face_count() as f64).sqrt().ceil() as usize;
        self.clear_offsets();
        if linked {
            let scale = n as f64 / old as f64;
            self.net = (self.net * scale).clamp(0.1, 5000.);
            self.vent.count =
                ((self.vent.count as f64 * scale).round() as usize).clamp(1, MAX_PORTS);
            self.fit();
        }
    }
    pub fn clear_offsets(&mut self) {
        self.offsets = [[0.; 2]; MAX_DRIVERS + MAX_PORTS];
    }
    pub fn fit(&mut self) {
        let [vw, vh] = self.vent.outside(self.wall);
        let rim = self.driver.rim;
        let driver_width = if self.opposed {
            // The motors face each other across the width.
            (2. * self.driver.depth + 30. - 2. * self.wall).max(20.)
        } else {
            (rim + 34.) * self.columns as f64
        };
        let driver_height = (rim + 28.) * self.face_count().div_ceil(self.columns) as f64;
        let port_width = if self.vented {
            (vw + 16.) * self.vent.count as f64
        } else {
            0.
        };
        let port_height = if self.vented { vh + 20. } else { 0. };
        self.width = (driver_width.max(port_width) + 2. * self.wall)
            .ceil()
            .clamp(50., 10000.);
        self.height = (driver_height + port_height + 2. * self.wall)
            .ceil()
            .clamp(50., 10000.);
        self.clear_offsets();
        if self.opposed && !self.fixed && self.shape != Shape::Hexagon {
            // Prefer a compact footprint while keeping enough side length
            // for every column, the wedge taper and the vent.
            let height = self.height - 2. * self.wall;
            let side = (rim + 34.) * self.columns as f64 + self.shape.inset(self.height, 0., 0.);
            let duct = if self.vented {
                self.vent.length(self.net, self.fb) + self.vent.equivalent_diameter()
            } else {
                0.
            };
            let area = self.net * 1e6 / height;
            let span = area.sqrt().min(area / side.max(duct));
            self.width = self.width.max((span + 2. * self.wall).ceil()).min(10000.);
        }
        if self.shape == Shape::Hexagon {
            if self.opposed {
                self.width = self
                    .width
                    .max((driver_height * 2. + 2. * self.wall) * super::cabinet::COS30)
                    .ceil()
                    .min(8660.);
            }
            self.fit_hex();
        }
    }
}

impl Driver {
    pub fn validate(&self) -> Result<(), &'static str> {
        if self.qts >= self.qes {
            return Err("Qes must exceed Qts. Check the two Q values.");
        }
        Ok(())
    }
}

impl Project {
    /// The compliance ratio is n·Vas / Vb. Use the effective driver Q after
    /// wiring and source resistance rather than the catalog free-air Q.
    pub fn sealed_volume(&self, q: f64) -> Option<f64> {
        self.driver.validate().ok()?;
        let q0 = self.qtc(f64::INFINITY);
        let net = self.driver.vas * self.count as f64 / ((q / q0).powi(2) - 1.);
        (0.1..=5000.).contains(&net).then_some(net)
    }

    pub fn read(json: &str) -> Result<Self, String> {
        if json.len() > PROJECT_BYTES {
            return Err("A project can contain up to 16 KiB of JSON.".into());
        }
        let mut p: Self = serde_json::from_str(json).map_err(|e| e.to_string())?;
        // Older opposed hex cabinets had horizontal flats and rear drivers.
        // Rotate the cross-section without changing its area.
        if p.opposed
            && p.shape == Shape::Hexagon
            && (p.height - p.width * super::cabinet::COS30).abs() <= 1e-6
        {
            std::mem::swap(&mut p.width, &mut p.height);
        }
        p.check_array()?;
        p.interior.validate()?;
        p.numeric_bounds()?;
        p.driver.validate()?;
        p.size()?;
        Ok(p)
    }

    fn check_array(&self) -> Result<(), String> {
        let p = self;
        if !(1..=MAX_DRIVERS).contains(&p.count)
            || !(1..=p.count).contains(&p.series)
            || !p.count.is_multiple_of(p.series)
            || !(1..=p.face_count()).contains(&p.columns)
            || !(1..=MAX_PORTS).contains(&p.vent.count)
        {
            return Err("Check the driver count, column count, wiring and port count.".into());
        }
        if p.offsets.iter().flatten().any(|v| v.abs() > 20000.) {
            return Err("The baffle position is outside the editable range.".into());
        }
        Ok(())
    }

    fn numeric_bounds(&self) -> Result<(), String> {
        if self.opposed && !self.count.is_multiple_of(2) {
            return Err("Opposed drivers need pairs on parallel faces.".into());
        }
        if self.shape == Shape::Hexagon && (self.height - self.hex_height()).abs() > 1e-6 {
            return Err("Hexagonal width and height must form a regular hexagon.".into());
        }
        let (d, v, a) = (self.driver, self.vent, self.amp);
        for (name, value, min, max) in [
            ("Width", self.width, 50., 10000.),
            ("Height", self.height, 50., 10000.),
            ("Depth", self.depth, 5., 10000.),
            ("Thickness", self.wall, 1., 150.),
            ("Port length", self.length, 1., 10000.),
            ("Braces", self.extra, 0., 500.),
            ("Net volume", self.net, 0.1, 5000.),
            ("Tuning", self.fb, 5., 300.),
            ("Fs", d.fs, 1., 500.),
            ("Vas", d.vas, 0.001, 5000.),
            ("Qts", d.qts, 0.02, 5.),
            ("Qes", d.qes, 0.02, 10.),
            ("Sd", d.sd, 1., 5000.),
            ("Xmax", d.xmax, 0.01, 120.),
            ("Re", d.re, 0.05, 100.),
            ("Le", d.le, 0., 200.),
            ("Frame", d.rim, 5., 2000.),
            ("Cutout", d.cutout, 3., 2000.),
            ("Mounting depth", d.depth, 1., 3000.),
            ("Displacement", d.displacement, 0., 500.),
            ("Diameter", v.diameter, 5., 1000.),
            ("Tube wall", v.tube_wall, 0., 50.),
            ("Slot width", v.width, 5., 3000.),
            ("Slot height", v.height, 2., 1500.),
            ("Ql", v.ql, 1., 100.),
            ("End correction", v.factor, 0., 2.),
            ("Power", a.power, 0.01, 100000.),
            ("Resistance", a.resistance, 0., 100.),
            ("Cutoff", a.cutoff, 1., 300.),
        ] {
            if !(min..=max).contains(&value) {
                return Err(format!(
                    "{name} must be between {min} and {max} in metric units."
                ));
            }
        }
        Ok(())
    }
}
