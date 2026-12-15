//! Coupled linear small-signal model. Coordinates are millimetres until
//! conversion to acoustic impedances, where all quantities are SI.
mod cavity;
mod exterior;
use super::super::{Geometry, Project, geometry::Opening};
use super::{C, Curve, HIGH, Model, Point, RHO, SPEED, SQRT_2, TAU};
use nalgebra::{DMatrix, DVector, Vector3};
use std::sync::atomic::{AtomicBool, Ordering};

type V = Vector3<f64>;
fn checked(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Cancelled".into())
    } else {
        Ok(())
    }
}
struct Port {
    inside: Vec<V>,
    outside: Vec<V>,
}
impl Port {
    fn new(g: &Geometry, o: Opening, right: bool, area: f64) -> Self {
        let diameter = if o.driver() {
            2000. * (2. * area / TAU).sqrt()
        } else {
            g.bore
        };
        let reach = if o.driver() { g.wall } else { g.length };
        let mut inside = vec![];
        let mut outside = vec![];
        // Equal area quadrature over the active cone, bore or slot.
        for i in 0..32 {
            let [dx, dy] = if o.slot {
                [
                    ((i % 8) as f64 - 3.5) * o.cut[0] / 8.,
                    ((i / 8) as f64 - 1.5) * o.cut[1] / 4.,
                ]
            } else {
                let r = diameter * 0.5 * ((i / 8) as f64 / 4. + 0.125).sqrt();
                let (s, c) = (TAU * (i as f64 + 0.5 * (i / 8) as f64) / 8.).sin_cos();
                [r * c, r * s]
            };
            let x = o.center[0] + dx;
            let y = o.center[1] + dy;
            let point = |z| {
                if g.side(o) {
                    V::new(if right { g.width - z } else { z }, y, x)
                } else {
                    V::new(x, y, z)
                }
            };
            if !o.driver() && g.folded() {
                let duct = g.route(o);
                let v = duct.point(duct.legs, dy);
                inside.push(V::new(x, v.y, v.x));
            } else {
                inside.push(point(reach));
            }
            outside.push(point(0.));
        }
        Self { inside, outside }
    }
}
struct Field<'a> {
    m: &'a Model,
    project: &'a Project,
    modes: Vec<cavity::Mode>,
    radiation: exterior::Radiation,
    count: usize,
    q: f64,
}
impl Model {
    pub fn spatial(
        &self,
        project: &Project,
        g: &Geometry,
        angle: f64,
        q: f64,
        cancel: &AtomicBool,
    ) -> Result<Curve, String> {
        checked(cancel)?;
        if let Some(fault) = g.faults(project).first() {
            return Err(fault.clone());
        }
        let mut ports = vec![];
        for &o in &g.openings {
            ports.push(Port::new(g, o, false, self.area));
            if g.side(o) {
                ports.push(Port::new(g, o, true, self.area));
            }
        }
        let modes = cavity::solve(g, &ports, cancel)?;
        let radiation = exterior::Radiation::solve(g, &ports, angle, cancel)?;
        let field = Field {
            m: self,
            project,
            modes,
            radiation,
            count: ports.len(),
            q,
        };
        let mut curve = self.sweep(|hz| {
            checked(cancel)?;
            field.solve(hz)
        })?;
        curve.modes = field
            .modes
            .iter()
            .take(3)
            .map(|mode| mode.omega / TAU)
            .collect();
        Ok(curve)
    }
}
impl Field<'_> {
    // Positive volume flow is outward. Each row gives the opposing
    // pressure at one aperture from all the interior volume sinks.
    fn chamber(&self, s: C) -> DMatrix<C> {
        let m = self.m;
        let stiffness = RHO * SPEED.powi(2) / (0.001 * m.volume);
        let uniform = stiffness / (s + TAU * m.tuning / m.leakage);
        let mut z = DMatrix::from_element(self.count, self.count, uniform);
        let loss = cavity::loss(self.project.interior.lining, s.im / TAU);
        for mode in &self.modes {
            let v = stiffness * s
                / (s * s
                    + s * (mode.omega / self.q + loss * mode.participation)
                    + mode.omega.powi(2));
            for j in 0..self.count {
                let column = v * mode.weight[j];
                for i in 0..self.count {
                    z[(i, j)] += column * mode.weight[i];
                }
            }
        }
        z
    }

    // Unknowns are exterior volume velocities followed by one current
    // per series string. The common source resistor carries their sum.
    fn system(&self, s: C) -> (DMatrix<C>, DVector<C>, f64) {
        let m = self.m;
        let branches = self.project.parallel();
        let n = self.count + branches;
        let mut a = DMatrix::zeros(n, n);
        let mut rhs = DVector::zeros(n);
        let z = self.chamber(s);
        let (ratio, duct) = self.duct(s);
        let motor = m.bl / m.area;
        let mechanical = m.moving_mass * (s + m.ws / m.qms + m.ws.powi(2) / s) / m.area.powi(2);
        for i in 0..self.count {
            for j in 0..self.count {
                a[(i, j)] = z[(i, j)] * if j < m.drivers { 1. } else { ratio };
            }
            if i < m.drivers {
                let branch = self.count + i / self.project.series;
                a[(i, i)] += mechanical;
                a[(i, branch)] = C::from(-motor);
                a[(branch, i)] = C::from(motor);
            } else {
                a[(i, i)] += duct;
            }
        }
        let coil = self.project.driver.re + s * m.inductance;
        for i in self.count..n {
            for j in self.count..n {
                a[(i, j)] = C::from(self.project.amp.resistance);
            }
            a[(i, i)] += coil * self.project.series as f64;
            rhs[i] = m.input_rms * m.high_pass(s.im / TAU);
        }
        (a, rhs, ratio)
    }
    // Lossless uniform duct terminated at the end-corrected pressure node.
    // At low kL this reduces to the original Helmholtz inertance.
    fn duct(&self, s: C) -> (f64, C) {
        let m = self.m;
        if m.tuning == 0. {
            return (1., C::ZERO);
        }
        let area = m.port_area / (self.count - m.drivers) as f64;
        let length = m.port_area * (SPEED / (TAU * m.tuning)).powi(2) / (m.volume * 0.001);
        let (sin, cos) = (s.im * length / SPEED).sin_cos();
        (cos, C::new(0., sin * RHO * SPEED / area))
    }
    fn solve(&self, hz: f64) -> Result<(Point, C), String> {
        let s = C::new(0., TAU * hz);
        let m = self.m;
        let (a, rhs, ratio) = self.system(s);
        let x = a.lu().solve(&rhs).ok_or("Singular acoustic system")?;
        let mut far = C::ZERO;
        let mut total = C::ZERO;
        let mut speed = 0f64;
        let mut travel = 0f64;
        for i in 0..self.count {
            far += x[i] * self.radiation.gain(hz, i);
            if i < m.drivers {
                total += x[i];
                travel = travel.max(x[i].norm() / m.area);
            } else {
                total += x[i] * ratio;
                speed = speed.max(x[i].norm() * (self.count - m.drivers) as f64 / m.port_area);
            }
        }
        // Unlocalized losses are represented by a compact leak at the origin.
        let leak = TAU * m.tuning / m.leakage;
        far -= total * leak / (s + leak);
        let pressure = s * RHO / (2. * TAU) * far;
        let current = x.as_slice()[self.count..].iter().sum::<C>();
        let impedance = (rhs[self.count] / current).norm();
        if !pressure.norm().is_finite() || !impedance.is_finite() {
            return Err("Unresolved pressure or current".into());
        }
        let db = |v: f64| 20. * v.max(1e-18).log10();
        Ok((
            Point {
                db: db(2. * pressure.norm() / m.reference),
                spl: db(pressure.norm() / 20e-6),
                excursion: 1000. * SQRT_2 * travel / s.im,
                velocity: SQRT_2 * speed,
                impedance,
                delay: 0.,
            },
            pressure,
        ))
    }
}
