//! Relative visual orbits. Angles on the sky run from north through east.
//! Coordinates are HYG J2000 pointing anchors. All internal offsets are local
//! to the barycenter, so the white dwarfs survive parsec-scale rounding.
use super::catalog::Star;
use crate::solar::{eccentric_anomaly, orbital_position};

#[derive(Clone, Copy, Debug)]
pub struct Component {
    pub hip: Option<u32>,
    pub class: &'static str,
    pub mass: f32,
    pub radius: f32,
    pub temperature: f32,
    pub bv: f32,
    pub magnitude: f32,
}

impl Component {
    pub fn luminosity(self) -> f32 {
        self.radius.powi(2) * (self.temperature / 5772.).powi(4)
    }
}

#[derive(Debug)]
pub struct Pair {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub source: &'static str,
    pub note: &'static str,
    pub components: [Component; 2],
    pub distance: f32,
    pointing: [f64; 2],
    pub period: f64,
    epoch: f64,
    pub axis_au: f64,
    pub eccentricity: f64,
    angles: [f64; 3],
}

const YEAR: f64 = 365.25;
pub static PAIRS: &[Pair] = &[
    // Bond et al. 2017, Table 8, relative visual orbit (arXiv:1703.10625).
    Pair {
        name: "Sirius",
        aliases: &["Sirus", "Alpha Canis Majoris", "Dog Star"],
        source: "Bond et al. (2017) · Davis et al.",
        note: "Sirius B packs roughly the mass of the Sun into a white dwarf about the size of Earth. Its hot surface is easy to miss beside Sirius A.",
        pointing: [1.7677953696021995, -0.291751258517685],
        distance: 2.6371,
        period: 50.1284 * YEAR,
        epoch: (1994.5715 - 2000.) * YEAR,
        axis_au: 7.4957 * 2.6371,
        eccentricity: 0.59142,
        angles: [136.336, 45.400, 149.161],
        components: [
            Component {
                hip: Some(32349),
                class: "A0 V",
                mass: 2.063,
                radius: 1.713,
                temperature: 9845.,
                bv: 0.,
                magnitude: -1.46,
            },
            Component {
                hip: None,
                class: "DA · white dwarf",
                mass: 1.018,
                radius: 0.008098,
                temperature: 25369.,
                bv: -0.27,
                magnitude: 8.44,
            },
        ],
    },
    // Bond et al. 2015 (arXiv:1510.00485).
    Pair {
        name: "Procyon",
        aliases: &["Alpha Canis Minoris"],
        source: "Bond et al. (2015) · Provencal et al.",
        note: "A bright subgiant and a cooling white dwarf orbit a common center of mass. Procyon B has a helium-rich atmosphere.",
        pointing: [2.004083041242831, 0.09119333187796],
        distance: 3.5142,
        period: 40.840 * YEAR,
        epoch: (1968.076 - 2000.) * YEAR,
        axis_au: 4.3075 * 3.5142,
        eccentricity: 0.39785,
        angles: [31.408, 100.683, 89.23],
        components: [
            Component {
                hip: Some(37279),
                class: "F5 IV–V",
                mass: 1.478,
                radius: 2.05,
                temperature: 6530.,
                bv: 0.42,
                magnitude: 0.4,
            },
            Component {
                hip: None,
                class: "DQZ · white dwarf",
                mass: 0.592,
                radius: 0.01232,
                temperature: 7740.,
                bv: 0.3,
                magnitude: 10.82,
            },
        ],
    },
    // Akeson et al. 2021 (arXiv:2104.10086).
    Pair {
        name: "Alpha Centauri",
        aliases: &["Alpha Cen", "α Cen", "Rigil Kentaurus", "Toliman"],
        source: "Akeson et al. (2021)",
        note: "A Sun-like star and a cooler orange dwarf form the inner pair. Proxima Centauri is a separate, much more distant companion.",
        pointing: [3.838179211777228, -1.0617531757704175],
        distance: 1.3319,
        period: 79.762 * YEAR,
        epoch: (1955.564 - 2000.) * YEAR,
        axis_au: 17.493 / 0.75081,
        eccentricity: 0.51947,
        angles: [79.243, 205.073, 231.519],
        components: [
            Component {
                hip: Some(71683),
                class: "G2 V",
                mass: 1.0788,
                radius: 1.2175,
                temperature: 5790.,
                bv: 0.71,
                magnitude: -0.01,
            },
            Component {
                hip: Some(71681),
                class: "K1 V",
                mass: 0.9092,
                radius: 0.8591,
                temperature: 5230.,
                bv: 0.9,
                magnitude: 1.35,
            },
        ],
    },
    // Baron et al. 2012, Tables 4 and 6. Mid-primary eclipse is at
    // longitude -90 degrees (B in front), not a measured periastron.
    Pair {
        name: "Algol",
        aliases: &["Beta Persei", "Demon Star"],
        source: "Baron et al. (2012) · inner AB orbit",
        note: "The larger, cooler star periodically eclipses its brighter neighbor as seen from Earth. The cooler donor is tidally stretched and feeds a modeled stream toward the primary. The tertiary is omitted.",
        pointing: [0.821041501386661, 0.7148108979134763],
        distance: 27.571,
        period: 2.867328,
        epoch: 2441771.353 - 2451545.,
        axis_au: 0.00215 * 27.571,
        eccentricity: 0.,
        angles: [98.70, 43.43, -90.],
        components: [
            Component {
                hip: Some(14576),
                class: "B8 V",
                mass: 3.17,
                radius: 2.73,
                temperature: 12500.,
                bv: -0.1,
                magnitude: 2.2,
            },
            Component {
                hip: None,
                class: "K subgiant",
                mass: 0.70,
                radius: 3.48,
                temperature: 4500.,
                bv: 1.1,
                magnitude: 5.0,
            },
        ],
    },
    // Gorshanov et al. (2007), 51 degree visual solution. The ambiguity
    // in line-of-sight orientation does not change the sky-plane separation.
    Pair {
        name: "61 Cygni",
        aliases: &["61 Cyg", "Flying Star"],
        source: "Gorshanov et al. · Kervella et al.",
        note: "Two nearby orange dwarfs orbit over centuries. Their projected separation is well observed, but the full orbit and magnetic cycles remain approximate.",
        pointing: [5.527840164315857, 0.6763048804390562],
        distance: 3.49,
        period: 678. * YEAR,
        epoch: (1709. - 2000.) * YEAR,
        axis_au: 24.27 * 3.49,
        eccentricity: 0.49,
        angles: [51., 178., 149.],
        components: [
            Component {
                hip: Some(104214),
                class: "K5 V",
                mass: 0.70,
                radius: 0.665,
                temperature: 4400.,
                bv: 1.18,
                magnitude: 5.2,
            },
            Component {
                hip: Some(104217),
                class: "K7 V",
                mass: 0.60,
                radius: 0.595,
                temperature: 4040.,
                bv: 1.37,
                magnitude: 6.05,
            },
        ],
    },
    // Izmailov et al. 2025, VizieR J/other/RAA/25.A5016/table3,
    // WDS 18428+5938. Component properties from the SPIRou studies.
    Pair {
        name: "Struve 2398",
        aliases: &["Gl 725", "GJ 725", "STF 2398"],
        source: "Izmailov et al. (2025) · SPIRou",
        note: "These two red dwarfs are close to the Solar System. Only a fraction of their long orbit has been observed, so the path is a fitted estimate.",
        pointing: [4.89909872516206, 1.040746744087625],
        distance: 3.522,
        period: 1166.7258 * YEAR,
        epoch: (1837.04071 - 2000.) * YEAR,
        axis_au: 27.58147 * 3.522,
        eccentricity: 0.439626839,
        angles: [73.891, 145.317, 321.285],
        components: [
            Component {
                hip: Some(91768),
                class: "M3 V",
                mass: 0.33,
                radius: 0.351,
                temperature: 3470.,
                bv: 1.5,
                magnitude: 8.93,
            },
            Component {
                hip: Some(91772),
                class: "M dwarf",
                mass: 0.25,
                radius: 0.28,
                temperature: 3379.,
                bv: 1.56,
                magnitude: 9.7,
            },
        ],
    },
];

#[derive(Clone, Copy, Debug)]
pub struct Focus {
    pub pair: &'static Pair,
    pub member: Option<usize>,
}

pub fn by_hip(hip: u32) -> Option<&'static Pair> {
    PAIRS
        .iter()
        .find(|p| p.components.iter().any(|c| c.hip == Some(hip)))
}

impl Pair {
    pub fn direction(&self) -> [f32; 3] {
        let [ra, dec] = self.pointing;
        [ra.cos() * dec.cos(), ra.sin() * dec.cos(), dec.sin()].map(|v| v as f32)
    }

    fn relative(&self, day: f64) -> [f64; 3] {
        let mean = (day - self.epoch).rem_euclid(self.period) * std::f64::consts::TAU / self.period;
        let (s, c) = eccentric_anomaly(mean, self.eccentricity).sin_cos();
        let [i, node, omega] = self.angles;
        orbital_position(
            self.axis_au * (c - self.eccentricity),
            self.axis_au * (1. - self.eccentricity.powi(2)).sqrt() * s,
            i,
            node,
            omega,
        )
    }

    pub fn positions(&self, day: f64) -> [[f32; 3]; 2] {
        let [ra, dec] = self.pointing;
        let [n, e, r] = self.relative(day);
        let north = [-ra.cos() * dec.sin(), -ra.sin() * dec.sin(), dec.cos()];
        let east = [-ra.sin(), ra.cos(), 0.];
        let direction = self.direction();
        let [a, b] = self.components;
        [-b.mass, a.mass].map(|mass| {
            std::array::from_fn(|k| {
                (north[k] * n + east[k] * e + f64::from(direction[k]) * r) as f32 * mass
                    / (a.mass + b.mass)
            })
        })
    }

    pub fn star(&'static self, member: Option<usize>) -> Star {
        let focus = Focus { pair: self, member };
        let c = focus.component().unwrap_or(self.components[0]);
        Star {
            stellar: None,
            binary: Some(focus),
            id: 1_000_000
                + self.components[0].hip.unwrap() * 3
                + member.map_or(0, |i| i as u32 + 1),
            direction: self.direction(),
            distance_parsecs: Some(self.distance),
            name: member.map_or_else(
                || self.name.into(),
                |i| format!("{} {}", self.name, ["A", "B"][i]).into(),
            ),
            hip: c.hip,
            hr: None,
            gaia_id: None,
            gaia_spectrum: false,
            gaia_color: None,
            parallax_mas: None,
            magnitude: c.magnitude,
            color_index: Some(c.bv),
            luminosity_solar: Some(c.luminosity()),
            spectral_type: c.class.into(),
            proper_motion_mas_yr: [None; 2],
        }
    }
}

impl Focus {
    pub fn component(self) -> Option<Component> {
        self.member.map(|i| self.pair.components[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn visual_orbits_match_published_separations_and_position_angles() {
        for (pair, (year, arcsec, pa)) in PAIRS.iter().zip([
            (2012.7392, 9.7126, 83.363),
            (2014.7038, 3.7966, 285.721),
            (2010.70, 6.254, 249.010),
        ]) {
            let [n, e, _] = pair.relative((year - 2000.) * YEAR);
            assert!((n.hypot(e) / f64::from(pair.distance) - arcsec).abs() < 0.01);
            assert!((e.atan2(n).to_degrees().rem_euclid(360.) - pa).abs() < 0.1);
        }
    }
    #[test]
    fn components_orbit_the_mass_center_and_repeat() {
        for pair in PAIRS {
            let [a, b] = pair.components;
            let [p, q] = pair.positions(0.);
            for k in 0..3 {
                assert!((p[k] * a.mass + q[k] * b.mass).abs() < 1e-5);
                assert!((pair.positions(pair.period)[0][k] - p[k]).abs() < 1e-5);
            }
        }
        let pair = &PAIRS[3];
        assert!(pair.relative(pair.epoch)[2] < 0.);
    }
}
