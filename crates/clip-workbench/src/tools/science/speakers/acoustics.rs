//! Linear lumped-parameter model. Matched, in-phase pistons load one chamber.
//! Phasors are RMS. Only the displayed travel and vent speed are peak values.
mod field;
use super::design::{Project, Size};
use num_complex::Complex64 as C;
use std::f64::consts::{SQRT_2, TAU};

pub const SPEED: f64 = 343.2;
const RHO: f64 = 1.204;
pub const N: usize = 480;
pub const LOW: f64 = 5.;
pub const HIGH: f64 = 300.;

pub fn freq(t: f64) -> f64 {
    LOW * (HIGH / LOW).powf(t)
}
pub fn fraction(hz: f64) -> f64 {
    (hz / LOW).ln() / (HIGH / LOW).ln()
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Model {
    pub drivers: usize,
    pub volume: f64,
    pub tuning: f64,
    pub impedance_dc: f64,
    pub input_rms: f64,
    pub moving_mass: f64,
    pub bl: f64,
    pub qms: f64,
    pub xmax: f64,
    pub power: f64,
    pub qtc: f64,
    pub fc: f64,
    area: f64,
    ratio: f64,
    voltage: f64,
    resistance: f64,
    inductance: f64,
    ws: f64,
    compliance_ratio: f64,
    leakage: f64,
    port_area: f64,
    reference: f64,
    filter: Option<(f64, bool)>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Point {
    pub db: f64,
    pub spl: f64,
    pub excursion: f64,
    pub velocity: f64,
    pub impedance: f64,
    pub delay: f64,
}
impl Model {
    pub fn new(project: &Project, size: Size) -> Result<Self, &'static str> {
        let d = project.driver;
        d.validate()?;
        let drive = project.amp;
        let area = d.sd * 1e-4;
        let ws = TAU * d.fs;
        let moving_mass = RHO * SPEED.powi(2) * area.powi(2) / (d.vas * 0.001 * ws.powi(2));
        let bl = (ws * moving_mass * d.re / d.qes).sqrt();
        let qms = 1. / (d.qts.recip() - d.qes.recip());
        let ratio = project.ratio();
        let n = project.count as f64;
        let impedance_dc = d.re * ratio;
        let input_rms = (drive.power * impedance_dc).sqrt();
        let voltage = input_rms / project.series as f64;
        let compliance_ratio = n * d.vas / size.net;
        let reference = RHO / TAU * n * area * bl * voltage / (d.re * moving_mass);
        Ok(Self {
            drivers: project.count,
            volume: size.net,
            tuning: size.fb,
            impedance_dc,
            input_rms,
            moving_mass,
            bl,
            qms,
            power: drive.power,
            xmax: d.xmax,
            qtc: project.qtc(size.net),
            fc: d.fs * (1. + compliance_ratio).sqrt(),
            area,
            ratio,
            voltage,
            resistance: d.re + drive.resistance / ratio,
            inductance: d.le * 1e-3,
            ws,
            compliance_ratio,
            leakage: project.vent.ql,
            port_area: project.vent.area(project.vent.opening()),
            reference,
            filter: drive
                .high_pass
                .then_some((drive.cutoff, drive.fourth_order)),
        })
    }

    /// Analog Butterworth high-pass, two or four poles. The two fourth-order
    /// biquads differ in Q so the response is −3.01 dB at the chosen cutoff.
    fn high_pass(&self, hz: f64) -> C {
        let Some((fc, fourth)) = self.filter else {
            return C::ONE;
        };
        let s = C::new(0., hz / fc);
        let stage = |damping: f64| s * s / (s * s + s * damping + 1.);
        if fourth {
            stage((2. - SQRT_2).sqrt()) * stage((2. + SQRT_2).sqrt())
        } else {
            stage(SQRT_2)
        }
    }

    fn solve(&self, hz: f64) -> (Point, C) {
        let s = C::new(0., TAU * hz);
        let wb = TAU * self.tuning;
        // Ratios of external flow and port flow to the cone flow. As wb → 0
        // the sealed load is exactly one and the port contributes nothing.
        let pole = s * s + s * (wb / self.leakage) + wb * wb;
        let load = s * s / pole;
        let mechanical = self.moving_mass
            * (s + self.ws / self.qms + self.ws.powi(2) / s * (1. + self.compliance_ratio * load));
        let electrical = self.resistance + s * self.inductance;
        let emf = self.bl * self.bl;
        let impedance = self.ratio * (electrical + emf / mechanical).norm();
        let velocity =
            self.bl * self.voltage * self.high_pass(hz) / (mechanical * electrical + emf);
        let flow = self.drivers as f64 * self.area * velocity;
        // Half space at 1 m. Include the small leakage flow in the rear contribution.
        let pressure = s * RHO / TAU * flow * load;
        let amplitude = pressure.norm();
        let db = |v: f64| 20. * v.max(1e-18).log10();
        let point = Point {
            db: db(amplitude / self.reference),
            spl: db(amplitude / 20e-6),
            excursion: 1000. * SQRT_2 * velocity.norm() / s.im,
            velocity: SQRT_2 * (flow * wb.powi(2) / pole).norm() / self.port_area,
            impedance,
            delay: 0.,
        };
        (point, pressure)
    }
    #[cfg(test)]
    pub fn response(&self, hz: f64) -> Point {
        let (mut p, _) = self.solve(hz);
        let delta = hz * 1e-4;
        let (_, a) = self.solve(hz - delta);
        let (_, b) = self.solve(hz + delta);
        p.delay = delay(a, b, 2. * delta);
        p
    }
    pub fn curve(&self) -> Curve {
        self.sweep(|hz| Ok::<_, std::convert::Infallible>(self.solve(hz)))
            .unwrap_or_else(|never| match never {})
    }
    fn sweep<E>(&self, mut sample: impl FnMut(f64) -> Result<(Point, C), E>) -> Result<Curve, E> {
        let mut points = Vec::with_capacity(N + 1);
        let mut pressure = Vec::with_capacity(N + 1);
        let hz = |i: usize| freq(i as f64 / N as f64);
        for i in 0..=N {
            let (p, z) = sample(hz(i))?;
            points.push(p);
            pressure.push(z);
        }
        for (i, p) in points.iter_mut().enumerate() {
            let (a, b) = (i.saturating_sub(1), (i + 1).min(N));
            p.delay = delay(pressure[a], pressure[b], hz(b) - hz(a));
        }
        let mut peak = 0f64;
        let mut speed = 0f64;
        let mut minimum = f64::INFINITY;
        for point in &points {
            peak = peak.max(point.excursion);
            speed = speed.max(point.velocity);
            minimum = minimum.min(point.impedance);
        }
        Ok(Curve {
            modes: Vec::new(),
            model: *self,
            f3: crossing(&points, -3.),
            f10: crossing(&points, -10.),
            points,
            peak,
            speed,
            minimum,
        })
    }
}
fn delay(a: C, b: C, delta: f64) -> f64 {
    // Phase differences on the unit circle avoid a 360° spike at branch cuts.
    -1000. * (b * a.conj()).arg() / (TAU * delta)
}
fn crossing(points: &[Point], db: f64) -> Option<f64> {
    // A diffraction or cavity null can cross the line again at the
    // top of the sweep. Report the low-frequency edge.
    if points.first()?.db >= db {
        return None;
    }
    let i = points
        .windows(2)
        .position(|p| p[0].db < db && p[1].db >= db)?;
    let fraction = (db - points[i].db) / (points[i + 1].db - points[i].db);
    Some(freq((i as f64 + fraction) / N as f64))
}
pub struct Curve {
    pub modes: Vec<f64>,
    pub model: Model,
    pub points: Vec<Point>,
    pub f3: Option<f64>,
    pub f10: Option<f64>,
    pub peak: f64,
    pub speed: f64,
    pub minimum: f64,
}
impl Curve {
    pub fn excursion_power(&self) -> f64 {
        self.model.power * (self.model.xmax / self.peak).powi(2)
    }
    pub fn csv(&self) -> String {
        use std::fmt::Write;
        let mut text = String::from(
            "Hz,relative_dB,SPL_dB_1m,cone_peak_mm,vent_peak_m_s,impedance_ohm,group_delay_ms\n",
        );
        for (i, p) in self.points.iter().enumerate() {
            let _ = writeln!(
                text,
                "{:.6},{:.6},{:.6},{:.6},{:.6},{:.6},{:.6}",
                freq(i as f64 / N as f64),
                p.db,
                p.spl,
                p.excursion,
                p.velocity,
                p.impedance,
                p.delay
            );
        }
        text
    }
}
