//! Pinned Stellarium Modern figures and HYG J2000 stars, indexed off the UI thread.
use little_clip_core::file_source::read_file_snapshot;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    collections::{HashMap, HashSet},
    io::Read,
    path::Path,
};

pub const FIGURES: &str = "stellarium-modern-v25.4.json";
pub const HYG: &str = "hygdata_v41.csv";
pub const SOURCES: [(&str, &str, usize); 2] = [
    (
        FIGURES,
        "https://raw.githubusercontent.com/Stellarium/stellarium/e12516c74886c7c7c46260eebba4ef34bf4cb05f/skycultures/modern/index.json",
        205_767,
    ),
    (
        HYG,
        "https://raw.githubusercontent.com/astronexus/HYG-Database/c7f7f883fe678cc7680169a50ccd7dcc49b060ce/hyg/CURRENT/hygdata_v41.csv",
        33_932_548,
    ),
];
pub const DOWNLOAD_BYTES: usize = SOURCES[0].2 + SOURCES[1].2;
pub const STELLARIUM_CREDIT: &str = "https://github.com/Stellarium/stellarium/blob/e12516c74886c7c7c46260eebba4ef34bf4cb05f/skycultures/modern/description.md#license";
pub const HYG_CREDIT: &str = "https://github.com/astronexus/HYG-Database/tree/c7f7f883fe678cc7680169a50ccd7dcc49b060ce/hyg/CURRENT";

type Direction = [f32; 3];
type Cell = [i8; 3];

pub fn verified(name: &str, data: impl Read) -> bool {
    let expected = match name {
        FIGURES => "9ed2143eb38767e9e6f19ed06a330ee2e164dfe5d350b2a5bd917b7d68b78374",
        HYG => "d9f69fd86bbf90a4e4d52b4c5c53eacfa6dfc0bfdef85bfd94f095e0bebe4ebd",
        _ => return false,
    };
    let Some(&(_, _, len)) = SOURCES.iter().find(|(file, _, _)| *file == name) else {
        return false;
    };
    let mut digest = Sha256::new();
    std::io::copy(&mut data.take((len + 1) as u64), &mut digest).ok() == Some(len as u64)
        && format!("{:x}", digest.finalize()) == expected
}

#[derive(Clone, Debug)]
pub struct Star {
    pub stellar: Option<super::stellar::Focus>,
    pub binary: Option<super::binary::Focus>,
    pub id: u32,
    pub gaia_id: Option<u64>,
    pub gaia_spectrum: bool,
    pub gaia_color: Option<f32>,
    pub parallax_mas: Option<f32>,
    pub direction: Direction,
    pub name: Box<str>,
    pub hip: Option<u32>,
    pub hr: Option<u32>,
    pub magnitude: f32,
    pub color_index: Option<f32>,
    pub luminosity_solar: Option<f32>,
    pub spectral_type: Box<str>,
    pub distance_parsecs: Option<f32>,
    pub proper_motion_mas_yr: [Option<f32>; 2],
}

impl Star {
    pub fn display_color(&self) -> [f32; 3] {
        display_color(self.visual_color())
    }

    fn visual_color(&self) -> Option<f32> {
        self.color_index
            .or_else(|| self.gaia_color.map(|value| value * 0.65 - 0.05))
    }

    pub fn estimated_temperature(&self) -> Option<f32> {
        let bv = self.visual_color()?.clamp(-0.35, 2.0);
        Some(4600.0 * ((0.92 * bv + 1.7).recip() + (0.92 * bv + 0.62).recip()))
    }

    pub fn display_luminosity(&self) -> Option<f32> {
        self.luminosity_solar.or_else(|| {
            self.gaia_id?;
            let absolute_g = self.magnitude - 5.0 * (self.distance_parsecs? / 10.0).log10();
            Some(10.0_f32.powf(0.4 * (4.67 - absolute_g)))
        })
    }

    pub fn estimated_radius_parsecs(&self) -> Option<f32> {
        if self.hip == Some(91262) {
            // The shader flattens the sphere from Vega's equatorial radius.
            return Some(2.726 * 2.2546e-8);
        }
        if let Some(focus) = self.binary {
            return focus.component().map(|c| c.radius * 2.2546e-8);
        }
        let temperature = self.estimated_temperature()?;
        let luminosity = self.display_luminosity()?;
        // Stefan–Boltzmann display estimate. A passband luminosity proxies
        // bolometric luminosity, without an extinction correction.
        let radius = 2.2546e-8 * luminosity.sqrt() * (5772.0 / temperature).powi(2);
        (radius.is_finite() && radius > 0.0).then_some(radius)
    }

    pub fn render_vertex(&self) -> [f32; 8] {
        let [x, y, z] = self.direction;
        let [r, g, b] = self.display_color();
        [
            x,
            y,
            z,
            self.distance_parsecs.unwrap_or(0.0),
            r,
            g,
            b,
            self.magnitude,
        ]
    }
}

// Piecewise approximation to the visible blackbody color sequence. B−V is
// a photometric color index, while the returned values are linear RGB weights.
pub fn display_color(index: Option<f32>) -> [f32; 3] {
    let anchors = [
        (-0.4, [0.49, 0.65, 1.0]),
        (0.0, [0.72, 0.81, 1.0]),
        (0.55, [1.0, 0.95, 0.83]),
        (1.1, [1.0, 0.72, 0.42]),
        (2.0, [1.0, 0.43, 0.18]),
    ];
    let index = index.unwrap_or(0.35).clamp(-0.4, 2.0);
    for [(low, cool), (high, warm)] in anchors.windows(2).map(|pair| [pair[0], pair[1]]) {
        if index <= high {
            let mix = (index - low) / (high - low);
            return std::array::from_fn(|i| cool[i] + mix * (warm[i] - cool[i]));
        }
    }
    anchors[4].1
}

// Cartesian cells on the unit sphere avoid singularities at the poles and at RA 0h.
fn cell(direction: Direction) -> Cell {
    direction.map(|v| (v * 32.0).floor() as i8)
}

pub struct Catalog {
    pub systems: Vec<std::sync::Arc<super::stellar::System>>,
    pub deep: super::deep_sky::Catalog,
    pub figures: Vec<Direction>,
    pub depth_figures: Vec<[f32; 4]>,
    stars: HashMap<Cell, Vec<Star>>,
}

#[derive(Deserialize)]
struct Culture {
    constellations: Vec<Figure>,
}

#[derive(Deserialize)]
struct Figure {
    lines: Vec<Vec<u32>>,
}

#[derive(Deserialize)]
struct Record<'a> {
    id: u32,
    hip: Option<u32>,
    hd: Option<u32>,
    #[serde(default)]
    hr: Option<u32>,
    #[serde(default)]
    ci: Option<f32>,
    #[serde(default)]
    dist: Option<f32>,
    #[serde(default)]
    lum: Option<f32>,
    #[serde(default)]
    pmra: Option<f32>,
    #[serde(default)]
    pmdec: Option<f32>,
    #[serde(default)]
    spect: &'a str,
    proper: &'a str,
    bayer: &'a str,
    con: &'a str,
    rarad: f64,
    decrad: f64,
    mag: f32,
}

impl Record<'_> {
    fn direction(&self) -> Result<Direction, String> {
        if !self.rarad.is_finite() || !self.decrad.is_finite() || !self.mag.is_finite() {
            return Err(format!(
                "Non-finite coordinates or magnitude for HYG {}",
                self.id
            ));
        }
        let (sin_ra, cos_ra) = self.rarad.sin_cos();
        let (sin_dec, cos_dec) = self.decrad.sin_cos();
        Ok([cos_ra * cos_dec, sin_ra * cos_dec, sin_dec].map(|v| v as f32))
    }

    fn into_star(self) -> Result<Option<Star>, String> {
        if self.id == 0 || (self.mag > 6.5 && self.hip.is_none() && self.hr.is_none()) {
            return Ok(None);
        }
        let direction = self.direction()?;
        // HYG uses the distance 100000 pc for unavailable distances.
        let distance_parsecs = self
            .dist
            .filter(|d| d.is_finite() && *d > 0.0 && *d < 100_000.0);
        Ok(Some(Star {
            stellar: None,
            binary: None,
            id: self.id,
            gaia_id: None,
            gaia_spectrum: false,
            gaia_color: None,
            parallax_mas: None,
            direction,
            name: self.name(),
            hip: self.hip,
            hr: self.hr,
            magnitude: self.mag,
            color_index: self.ci.filter(|v| v.is_finite()),
            luminosity_solar: self.lum.filter(|v| v.is_finite() && *v > 0.0),
            spectral_type: self.spect.into(),
            distance_parsecs,
            proper_motion_mas_yr: [self.pmra, self.pmdec].map(|v| v.filter(|v| v.is_finite())),
        }))
    }

    fn name(&self) -> Box<str> {
        if !self.proper.is_empty() {
            return self.proper.into();
        }
        if !self.bayer.is_empty() && !self.con.is_empty() {
            return format!("{} {}", self.bayer, self.con).into();
        }
        match (self.hip, self.hd) {
            (Some(hip), _) => format!("HIP {hip}").into(),
            (_, Some(hd)) => format!("HD {hd}").into(),
            _ => format!("HYG {}", self.id).into(),
        }
    }
}

impl Catalog {
    pub fn stars(&self) -> impl Iterator<Item = &Star> {
        self.stars.values().flatten()
    }

    pub(super) fn load(dir: &Path) -> Result<Option<Self>, String> {
        if SOURCES.iter().any(|(name, _, _)| !dir.join(name).is_file()) {
            return Ok(None);
        }
        let bytes = |(name, _, size)| {
            let data = read_file_snapshot(&dir.join(name), size)?;
            if !verified(name, data.as_slice()) {
                return Err(format!("Unexpected source contents for {name}"));
            }
            Ok(data)
        };
        let mut catalog = Self::parse(&bytes(SOURCES[0])?, &bytes(SOURCES[1])?)?;
        catalog.systems = super::stellar::load(dir);
        if let Some(root) = dir.parent() {
            catalog.deep = super::deep_sky::Catalog::load(root, |star| {
                catalog
                    .stars
                    .entry(cell(star.direction))
                    .or_default()
                    .push(star);
            });
        }
        Ok(Some(catalog))
    }

    fn parse(figures: &[u8], hyg: &[u8]) -> Result<Self, String> {
        let culture: Culture = serde_json::from_slice(figures).map_err(|e| e.to_string())?;
        let polylines: Vec<_> = culture
            .constellations
            .into_iter()
            .flat_map(|figure| figure.lines)
            .collect();
        let (stars, hip_directions) = index_stars(hyg, &polylines)?;
        let endpoints: Vec<_> = polylines
            .iter()
            .flat_map(|line| line.windows(2))
            .flatten()
            .map(|hip| {
                hip_directions
                    .get(hip)
                    .copied()
                    .ok_or_else(|| format!("Missing constellation endpoint HIP {hip}"))
            })
            .collect::<Result<_, _>>()?;
        let figures = endpoints.iter().map(|&(direction, _)| direction).collect();
        let depth_figures = endpoints
            .as_chunks::<2>()
            .0
            .iter()
            .filter(|edge| edge.iter().all(|(_, distance)| distance.is_some()))
            .flatten()
            .map(|&([x, y, z], distance)| [x, y, z, distance.unwrap_or_default()])
            .collect();
        Ok(Self {
            figures,
            depth_figures,
            systems: vec![],
            deep: Default::default(),
            stars,
        })
    }

    pub fn nearby(&self, ray: Direction, radius: f32) -> impl Iterator<Item = &Star> {
        let [x0, y0, z0] = cell(ray.map(|v| (v - radius).max(-1.0)));
        let [x1, y1, z1] = cell(ray.map(|v| (v + radius).min(1.0)));
        (x0..=x1)
            .flat_map(move |x| {
                (y0..=y1)
                    .flat_map(move |y| (z0..=z1).filter_map(move |z| self.stars.get(&[x, y, z])))
            })
            .flatten()
    }
}

type StarCells = HashMap<Cell, Vec<Star>>;
type HipDirections = HashMap<u32, (Direction, Option<f32>)>;

fn index_stars(hyg: &[u8], polylines: &[Vec<u32>]) -> Result<(StarCells, HipDirections), String> {
    let endpoints: HashSet<_> = polylines.iter().flatten().copied().collect();
    let mut hip_directions = HashMap::with_capacity(endpoints.len());
    let mut stars: HashMap<Cell, Vec<Star>> = HashMap::new();
    let mut reader = csv::Reader::from_reader(hyg);
    let headers = reader.headers().map_err(|e| e.to_string())?.clone();
    let mut values = csv::StringRecord::new();
    while reader.read_record(&mut values).map_err(|e| e.to_string())? {
        let row: Record<'_> = values
            .deserialize(Some(&headers))
            .map_err(|e| e.to_string())?;
        let Some(star) = row.into_star()? else {
            continue;
        };
        if let Some(hip) = star.hip.filter(|hip| endpoints.contains(hip)) {
            hip_directions.insert(hip, (star.direction, star.distance_parsecs));
        }
        stars.entry(cell(star.direction)).or_default().push(star);
    }

    Ok((stars, hip_directions))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_hipparcos_and_line_endpoints_but_excludes_faint_unidentified_sources() {
        let figures = br#"{"constellations":[{"lines":[[1,2,3]]}]}"#;
        let hyg = b"id,hip,hd,proper,bayer,con,rarad,decrad,mag\n0,,,Sol,,,0,0,-26.7\n1,1,,Named star,,,0,0,0.1\n2,2,,,Bet,Ori,1,0,6.8\n3,3,,,,,0,1,2.5\n4,4,,,,,0,0,7.1\n5,,88,,,,0,0,6.2\n6,,,,,,0,0,7.1\n";
        let catalog = Catalog::parse(figures, hyg).unwrap();
        assert_eq!(catalog.figures.len(), 4);
        assert_eq!(catalog.figures[0], [1.0, 0.0, 0.0]);
        assert_eq!(catalog.figures[1], catalog.figures[2]);
        let names = catalog
            .stars
            .values()
            .flatten()
            .map(|star| star.name.as_ref())
            .collect::<HashSet<_>>();
        assert_eq!(
            names,
            HashSet::from(["Named star", "Bet Ori", "HIP 3", "HIP 4", "HD 88"])
        );
        assert_eq!(catalog.nearby([1.0, 0.0, 0.0], 0.0).count(), 3);
    }

    #[test]
    #[ignore = "requires the pinned Stellarium and HYG files in LITTLE_CLIP_STAR_FIXTURE/sky-v1"]
    fn pinned_sources_contain_all_figures_and_visible_stars() {
        let root = std::env::var_os("LITTLE_CLIP_STAR_FIXTURE").expect("Set the fixture root");
        let dir = Path::new(&root).join(super::super::DIRECTORY);
        let catalog = Catalog::load(&dir).unwrap().unwrap();
        assert_eq!(catalog.figures.len(), 695 * 2);
        assert!(catalog.stars().filter(|s| s.magnitude <= 6.5).count() >= 8_800);
        assert!(catalog.stars().count() > 110_000);
        assert!(
            catalog
                .stars
                .values()
                .flatten()
                .any(|star| star.name.as_ref() == "Sirius" && star.hip == Some(32349))
        );
    }
}
