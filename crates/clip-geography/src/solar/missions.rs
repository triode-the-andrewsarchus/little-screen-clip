//! Mission identities and sampled heliocentric Horizons tracks, in J2000 ecliptic AU.
use super::{AU_KM, EARTH, MOON, SurfaceAxes, body, orbital_position, position_au};

pub const HUBBLE: i32 = -48;

pub const DIRECTORY: &str = "missions-v1";
pub struct Mission {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub model: &'static str,
    pub code: i32,
    pub launch: &'static str,
    pub destination: &'static str,
    pub story: &'static str,
    pub credit: &'static str,
    /// Initial azimuth and elevation of the inspection camera.
    pub view: [f32; 2],
}

/// LRO coordinates in degrees north and east, Mean Earth/Polar Axis frame.
/// https://nssdc.gsfc.nasa.gov/planetary/lunar/lunar_sites.html
pub const TRANQUILITY_BASE: [f64; 2] = [0.67416, 23.47314];
pub const EAGLE: Mission = Mission {
    name: "Lunar Module Eagle",
    aliases: &[
        "Eagle",
        "Apollo 11",
        "Tranquility Base",
        "Lunar Module",
        "Apollo 11 Eagle",
        "LM-5",
        "Apollo Lunar Module",
    ],
    model: "eagle",
    code: MOON,
    launch: "16 Jul 1969",
    destination: "Sea of Tranquility",
    story: "Eagle landed on 20 July 1969 at 0.674° N, 23.473° E. Armstrong and Aldrin returned to lunar orbit in the ascent stage. The descent stage remains on the Moon.",
    credit: "NASA · Apollo lunar module, landing configuration",
    view: [0.6, 0.105],
};

pub const MISSIONS: &[Mission] = &[
    Mission {
        name: "Voyager 1",
        aliases: &["Voyager I", "VGR 1", "Voyager Golden Record", "Golden Disc"],
        model: "voyager",
        code: -31,
        launch: "5 Sep 1977",
        destination: "Interstellar space",
        story: "After Jupiter, Voyager 1 flew close to Saturn’s moon Titan. The encounter bent its path out of the plane of the planets. In 2012 it crossed the heliopause into interstellar space.",
        credit: "NASA / VTAD",
        view: [0.6, 0.38],
    },
    Mission {
        name: "Voyager 2",
        aliases: &[
            "Voyager II",
            "VGR 2",
            "Voyager Golden Record",
            "Golden Disc",
        ],
        model: "voyager",
        code: -32,
        launch: "20 Aug 1977",
        destination: "Interstellar space",
        story: "Launched before its twin, Voyager 2 took the longer route past Jupiter, Saturn, Uranus and Neptune. It crossed the heliopause in 2018.",
        credit: "NASA / VTAD",
        view: [0.6, 0.38],
    },
    Mission {
        name: "Hubble Space Telescope",
        aliases: &["Hubble", "HST"],
        model: "hubble",
        code: -48,
        launch: "24 Apr 1990",
        destination: "Low Earth orbit",
        story: "Hubble’s 2.4 m mirror gathers ultraviolet, visible and near-infrared light. Astronauts visited five times to repair the observatory and replace its instruments.",
        credit: "NASA / VTAD",
        view: [-0.75, 0.44],
    },
    Mission {
        name: "James Webb Space Telescope",
        aliases: &["JWST", "Webb", "James Webb"],
        model: "webb",
        code: -170,
        launch: "25 Dec 2021",
        destination: "Sun–Earth L2",
        story: "Eighteen gold-coated mirror segments form a 6.5 m primary mirror. A five-layer sunshield keeps the infrared telescope cold as it loops around L2.",
        credit: "NASA / Christopher R. Meaney",
        view: [0.6, 0.38],
    },
    Mission {
        name: "Nancy Grace Roman Space Telescope",
        aliases: &["Roman", "Roman Space Telescope", "WFIRST", "RST"],
        model: "roman",
        code: -211,
        launch: "30 Aug 2026",
        destination: "Sun–Earth L2",
        story: "Roman pairs a 2.4 m primary mirror with a wide-field camera to survey large areas of sky. Its coronagraph tests ways to suppress starlight and reveal much fainter companions.",
        credit: "NASA",
        view: [-0.75, 0.44],
    },
    Mission {
        name: "Parker Solar Probe",
        aliases: &["Parker Space Probe", "Parker", "PSP", "Solar Probe Plus"],
        model: "parker",
        code: -96,
        launch: "12 Aug 2018",
        destination: "Solar corona",
        story: "Successive passes by Venus tightened Parker’s orbit. Its carbon-composite heat shield faces the Sun, sheltering instruments as the probe samples the solar wind close to its source.",
        credit: "NASA / Matthew J. Garcia",
        view: [2.55, 0.43],
    },
    Mission {
        name: "New Horizons",
        aliases: &["New Horizons probe", "Pluto probe"],
        model: "horizons",
        code: -98,
        launch: "19 Jan 2006",
        destination: "Kuiper belt",
        story: "New Horizons flew past Pluto and Charon in 2015 and the contact binary Arrokoth in 2019. Its large antenna sends observations back across billions of kilometers.",
        credit: "NASA / VTAD",
        view: [-0.75, 0.44],
    },
    EAGLE,
    Mission {
        name: "Pioneer 10",
        aliases: &["Pioneer F", "Pioneer X"],
        model: "pioneer",
        code: -23,
        launch: "3 Mar 1972",
        destination: "Jupiter flyby",
        story: "Pioneer 10 was the first spacecraft to cross the main asteroid belt and sent back the first close-up images of Jupiter. Its gravity assist put it on a path out of the Solar System.",
        credit: "NASA / JPL / Eyes on the Solar System",
        view: [-0.75, 0.44],
    },
    Mission {
        name: "Pioneer 11",
        aliases: &["Pioneer G", "Pioneer XI"],
        model: "pioneer",
        code: -24,
        launch: "6 Apr 1973",
        destination: "Jupiter and Saturn",
        story: "A close pass by Jupiter sent Pioneer 11 toward Saturn. In 1979 it became the first spacecraft to visit the ringed planet.",
        credit: "NASA / JPL · shared Pioneer 10 design",
        view: [-0.75, 0.44],
    },
];

pub type Tracks = std::collections::BTreeMap<i32, Vec<[f64; 4]>>;

pub fn parse(bytes: &[u8]) -> Option<Tracks> {
    let tracks: Tracks = serde_json::from_slice(bytes).ok()?;
    // Old packs still provide the deep-space positions until refreshed.
    if let Some(rows) = tracks.get(&HUBBLE)
        && (!(2..=32000).contains(&rows.len())
            || rows
                .windows(2)
                .any(|w| !(0.99..=4.01).contains(&(w[1][0] - w[0][0])))
            || rows.iter().any(|r| {
                !(6700.0..7100.).contains(&r[1]) || r[2..].iter().any(|v| !(0.0..=360.).contains(v))
            }))
    {
        return None;
    }
    for m in MISSIONS.iter().filter(|m| m.host().is_none()) {
        let rows = tracks.get(&m.code)?;
        if !(2..=16000).contains(&rows.len())
            || rows.windows(2).any(|w| w[0][0] >= w[1][0])
            || rows
                .iter()
                .flatten()
                .any(|v| !v.is_finite() || v.abs() > 50000.)
        {
            return None;
        }
    }
    Some(tracks)
}

impl Mission {
    pub fn host(&self) -> Option<i32> {
        match self.code {
            HUBBLE => Some(EARTH),
            MOON => Some(MOON),
            _ => None,
        }
    }
    pub fn position(&self, rows: &[[f64; 4]], day: f64) -> Option<[f64; 3]> {
        match self.code {
            MOON if day >= -11122.5 => Some(position_au(body(MOON)?, day)),
            HUBBLE => {
                let center = position_au(body(EARTH)?, day);
                let offset = hubble_km(rows, day)?;
                Some(std::array::from_fn(|i| center[i] + offset[i] / AU_KM))
            }
            _ => interpolate(rows, day),
        }
    }
}

/// Approximate HST position in geocentric J2000 ecliptic km. The Horizons
/// elements are daily snapshots of a nearly circular orbit. Restore the full
/// revolutions between samples before interpolating argument of latitude.
pub fn hubble_km(rows: &[[f64; 4]], day: f64) -> Option<[f64; 3]> {
    // Horizons elements use TDB. Approximate it with TT, since using the
    // UTC clock directly shifts this fast orbit by several degrees.
    let day = super::rotation::tt(day);
    if rows.len() < 2 || !day.is_finite() || day < rows.first()?[0] || day > rows.last()?[0] + 7. {
        return None;
    }
    let i = rows
        .partition_point(|r| r[0] < day)
        .clamp(1, rows.len() - 1);
    let [start, r0, node0, u0] = rows[i - 1];
    let [end, r1, node1, u1] = rows[i];
    let span = end - start;
    let t = (day - start) / span;
    let r = r0 + (r1 - r0) * t.min(1.);
    let motion = (398600.4418 / r0.midpoint(r1).powi(3)).sqrt().to_degrees() * 86400.;
    let wrap = |a: f64| (a + 180.).rem_euclid(360.) - 180.;
    let node = node0 + wrap(node1 - node0) * t;
    let sweep = motion * span + wrap(u1 - u0 - motion * span);
    let equatorial = orbital_position(r, 0., 28.5, node, u0 + sweep * t);
    Some(SurfaceAxes::equator(-90., 90.).to_space(equatorial))
}

/// Time and the first column use the same origin (JD or days from J2000).
pub(crate) fn interpolate(rows: &[[f64; 4]], day: f64) -> Option<[f64; 3]> {
    if rows.len() < 2 || !day.is_finite() || day < rows.first()?[0] || day > rows.last()?[0] {
        return None;
    }
    let i = rows.partition_point(|r| r[0] < day).max(1);
    let (a, b) = (rows[i - 1], rows[i]);
    let t = (day - a[0]) / (b[0] - a[0]);
    t.is_finite()
        .then(|| std::array::from_fn(|j| a[j + 1] + t * (b[j + 1] - a[j + 1])))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hubble_stays_above_earth_and_crosses_the_node_wrap() {
        let rows = [[0., 6850., 3., 340.], [1., 6850., 356., 80.]];
        let p = |day| hubble_km(&rows, day).unwrap();
        for [x, y, z] in [p(0.), p(0.5), p(1.), p(2.)] {
            assert!((x.hypot(y).hypot(z) - 6850.).abs() < 1e-6);
        }
        let a = p(0.);
        let b = p(47. / 1440.);
        assert!(a.into_iter().zip(b).map(|(x, y)| x * y).sum::<f64>() < -4.6e7);
        assert!(hubble_km(&rows, 8.01).is_none());
        assert!(hubble_km(&rows, -1.).is_none());
    }

    #[test]
    fn mission_tracks_include_endpoints_without_extrapolation() {
        let rows = [[1., 1., 2., 3.], [5., 5., 6., 7.]];
        let probe = &MISSIONS[0];
        assert_eq!(probe.position(&rows, 1.), Some([1., 2., 3.]));
        assert_eq!(probe.position(&rows, 3.), Some([3., 4., 5.]));
        assert_eq!(probe.position(&rows, 5.), Some([5., 6., 7.]));
        assert_eq!(probe.position(&rows, 6.), None);
        assert_eq!(probe.position(&[], 3.), None);
        assert_eq!(probe.position(&rows[..1], 1.), None);
        assert_eq!(probe.position(&rows, f64::NAN), None);
    }
}
