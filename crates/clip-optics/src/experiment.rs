//! Reproducible educational wave experiments. Each calculation represents one
//! wavelength. The detector of a partially coherent experiment also carries
//! the ensemble Stokes average, separate from the coherent reference field.
mod aperture;
pub mod etalon;
mod hologram;
mod interference;
pub mod paths;
use crate::{
    C,
    field::{
        Field, Grid, Propagation,
        jones::{self, Jones},
        phasor,
    },
    pupil::Aberration,
};
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Kind {
    #[default]
    Young,
    Slit,
    Airy,
    Poisson,
    Grating,
    ZonePlate,
    Blades,
    Speckle,
    Michelson,
    MachZehnder,
    Polarization,
    Rings,
    Etalon,
    Stress,
    Modulator,
    Hologram,
}

impl Kind {
    pub const ALL: [(Self, &'static str); 16] = [
        (Self::Young, "Young’s double slit"),
        (Self::Slit, "Single slit"),
        (Self::Airy, "Circular aperture · Airy disk"),
        (Self::Poisson, "Opaque disk · Poisson spot"),
        (Self::Grating, "Diffraction grating"),
        (Self::ZonePlate, "Fresnel zone plate"),
        (Self::Blades, "Aperture blades · spikes"),
        (Self::Speckle, "Laser speckle"),
        (Self::Michelson, "Michelson interferometer"),
        (Self::MachZehnder, "Mach–Zehnder interferometer"),
        (Self::Polarization, "Polarization eraser"),
        (Self::Rings, "Newton’s rings"),
        (Self::Etalon, "Fabry–Pérot etalon"),
        (Self::Stress, "Stress birefringence"),
        (Self::Modulator, "Phase modulator"),
        (Self::Hologram, "Off-axis hologram"),
    ];
    pub fn name(self) -> &'static str {
        Self::ALL
            .iter()
            .find(|(k, _)| *k == self)
            .map_or("", |(_, name)| name)
    }
    pub fn arms(self) -> bool {
        matches!(
            self,
            Self::Michelson | Self::MachZehnder | Self::Polarization | Self::Rings
        )
    }
    pub fn interferometer(self) -> bool {
        self.arms() || self == Self::Etalon
    }
    pub fn aperture(self) -> bool {
        !self.interferometer() && self != Self::Hologram
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Experiment {
    pub kind: Kind,
    pub model: Propagation,
    pub distance_mm: f64,
    pub radius_mm: f64,
    pub slit_mm: f64,
    pub period_mm: f64,
    pub angle_deg: f64,
    pub blades: u8,
    pub focal_mm: f64,
    pub design_nm: f64,
    pub aberration: Aberration,
    pub seed: u32,
    pub amplitude: String,
    pub phase: String,
    pub axis_deg: f64,
    pub ellipticity_deg: f64,
    pub analyzer: Option<f64>,
    pub retardance_nm: f64,
    pub arm_deg: f64,
    pub delay_um: f64,
    pub tilt_mrad: f64,
    pub reflectivity: f64,
    /// Complementary two-arm output, or the reflected etalon port.
    pub bright_port: bool,
    /// The absolute degree of mutual coherence at equal path lengths.
    pub overlap: f64,
    /// RMS width of the Gaussian coherence envelope. Zero means infinite.
    pub coherence_um: f64,
}

impl Default for Experiment {
    fn default() -> Self {
        Self {
            kind: Kind::Young,
            model: Propagation::FarField,
            distance_mm: 1000.,
            radius_mm: 0.67,
            slit_mm: 0.094,
            period_mm: 0.46,
            angle_deg: 0.,
            blades: 6,
            focal_mm: 80.,
            design_nm: 550.,
            aberration: Default::default(),
            seed: 1,
            amplitude: "1".into(),
            phase: "3 * theta + 1.4 * cos(30 * x)".into(),
            axis_deg: 0.,
            ellipticity_deg: 0.,
            analyzer: None,
            retardance_nm: 0.,
            arm_deg: 0.,
            delay_um: 0.,
            tilt_mrad: 1.4,
            reflectivity: 0.5,
            bright_port: false,
            overlap: 1.,
            coherence_um: 0.,
        }
    }
}

impl Experiment {
    pub fn preset(kind: Kind) -> Self {
        use Kind::*;
        let mut s = Self {
            kind,
            ..Default::default()
        };
        match kind {
            Grating => {
                s.period_mm = 0.14;
                s.slit_mm = 0.065;
            }
            Poisson => {
                s.model = Propagation::Angular;
                s.distance_mm = 55.;
                s.radius_mm = 0.24;
            }
            ZonePlate => {
                s.model = Propagation::Fresnel;
                s.distance_mm = s.focal_mm;
            }
            Speckle => {
                s.period_mm = 0.032;
            }
            Polarization => {
                s.arm_deg = 90.;
                s.bright_port = true;
            }
            Rings => {
                s.focal_mm = 110.;
                s.tilt_mrad = 0.;
            }
            Etalon => {
                s.delay_um = 12.;
                s.reflectivity = 0.72;
                s.tilt_mrad = 0.65;
            }
            Stress => {
                s.model = Propagation::Fresnel;
                s.distance_mm = 0.;
                s.analyzer = Some(90.);
                s.retardance_nm = 2200.;
                s.radius_mm = 1.1;
            }
            Modulator => {
                s.model = Propagation::Fresnel;
                s.distance_mm = 60.;
            }
            Hologram => {
                s.model = Propagation::Fresnel;
                s.distance_mm = 65.;
                s.tilt_mrad = 13.;
            }
            _ => {}
        }
        s
    }

    pub fn valid(&self) -> bool {
        (0.0..=1e7).contains(&self.distance_mm)
            && [self.radius_mm, self.period_mm, self.slit_mm, self.focal_mm]
                .iter()
                .all(|v| (1e-7..=1e6).contains(v))
            && (3..=24).contains(&self.blades)
            && (200.0..=3000.).contains(&self.design_nm)
            && self.amplitude.len() <= 4096
            && self.phase.len() <= 4096
            && self.aberration.valid()
            && self.valid_illumination()
    }

    fn valid_illumination(&self) -> bool {
        (0.0..=0.9999).contains(&self.reflectivity)
            && (0.0..=1.).contains(&self.overlap)
            && (0.0..=1e8).contains(&self.coherence_um)
            && self.delay_um.abs() <= 1e6
            && self.tilt_mrad.abs() <= 500.
            && self.retardance_nm.abs() <= 1e6
            && self.ellipticity_deg.abs() <= 45.
            && [
                self.angle_deg,
                self.arm_deg,
                self.axis_deg,
                self.analyzer.unwrap_or(0.),
            ]
            .iter()
            .all(|v| v.abs() <= 360.)
    }
}

pub struct Observation {
    /// Field just after a screen, or the first recombining arm.
    pub intermediate: Jones,
    /// Recorded transmission, the second arm or the prompt etalon reflection.
    pub second: Option<Jones>,
    /// Coherent detector field. In a mixture this is a reference mode only.
    pub detector: Jones,
    pub ensemble: Option<Vec<[f64; 4]>>,
    pub warnings: Vec<String>,
}

impl Observation {
    /// Actual detector measurements, including path decoherence if present.
    pub fn measurements(&self) -> impl Iterator<Item = [f64; 4]> + '_ {
        self.detector.samples().enumerate().map(|(i, v)| {
            self.ensemble
                .as_ref()
                .map_or_else(|| jones::stokes(v), |e| e[i])
        })
    }

    pub fn stokes(&self) -> Vec<[f64; 4]> {
        self.measurements().collect()
    }
}

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Cancelled".into())
    } else {
        Ok(())
    }
}

impl Experiment {
    pub fn run(&self, input: &Jones, cancel: &AtomicBool) -> Result<Observation, String> {
        if !self.valid() {
            return Err("Check experiment parameters.".into());
        }
        check(cancel)?;
        let mut observation = if self.kind.interferometer() {
            self.interfere(input, cancel)?
        } else if self.kind == Kind::Hologram {
            self.hologram(input, cancel)?
        } else {
            self.diffract(input, cancel)?
        };
        check(cancel)?;
        if !self.kind.interferometer() {
            if let Some(angle) = self.analyzer {
                observation.detector.analyzer(angle, 0.);
            }
            if let Some(warning) = input.grid().sampling_warning(self.distance_mm, self.model) {
                observation.warnings.push(warning);
            }
        }
        if !observation.detector.power().is_finite() {
            return Err("Non-finite detector field. Check illumination and sampling.".into());
        }
        Ok(observation)
    }

    /// Generates the uniform illumination within a finite square window,
    /// or a Gaussian beam for the opaque obstacle and speckle experiments.
    pub fn illumination(&self, g: Grid, width_mm: f64) -> Jones {
        let gaussian = matches!(self.kind, Kind::Poisson | Kind::Speckle | Kind::Modulator);
        let field = Field::generate(g, |x, y| {
            if x.abs().max(y.abs()) > width_mm * 0.5 {
                return C::default();
            }
            let amplitude = if gaussian {
                (-(x * x + y * y) / (width_mm * 0.28).powi(2)).exp()
            } else {
                1.
            };
            C::from(amplitude)
        });
        Jones::polarized(field, self.axis_deg, self.ellipticity_deg)
    }
}

#[cfg(test)]
mod tests;
