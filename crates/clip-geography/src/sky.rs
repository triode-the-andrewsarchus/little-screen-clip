//! The globe's local ephemeris and inertial sky assets.
pub mod binary;
pub mod catalog;
pub mod cosmos;
pub mod deep_sky;
pub mod gaia;
mod orientation;
pub mod profiles;
pub mod stellar;
pub use orientation::RotationSource;

use super::solar;
use anise::{
    almanac::Almanac,
    astro::Aberration,
    constants::frames::*,
    frames::Frame,
    time::{Epoch, Unit},
};
use chrono::{DateTime, Utc};
use image::{ImageFormat, ImageReader};
use little_clip_core::file_source::read_file_snapshot;
use orientation::Orientation;
use std::{io::Cursor, path::Path, sync::Arc};

pub const DIRECTORY: &str = "sky-v1";
pub const KERNEL: &str = "de440.bsp";
pub const EOP: &str = "finals2000A.all";
pub const STARS: &str = "starmap_2020_4k.exr";
pub const MOON: &str = "lroc_color_poles_2k.tif";
pub const BLUE_MARBLE: &str = "land_ocean_ice_cloud_2048.jpg";
pub const NIGHT: &str = "BlackMarble_2016_01deg.jpg";
pub const KERNEL_BYTES: usize = 119_799_808;
const STARS_BYTES: usize = 35_997_085;
const MOON_BYTES: usize = 3_339_438;
const BLUE_MARBLE_BYTES: usize = 593_729;
pub const NIGHT_BYTES: usize = 779_638;
const EOP_LIMIT: usize = 5_000_000;
pub const PACK_BYTES: u64 =
    (KERNEL_BYTES + STARS_BYTES + MOON_BYTES + EOP_LIMIT + NIGHT_BYTES + BLUE_MARBLE_BYTES) as u64;

pub fn asset_size(name: &str) -> Option<std::ops::RangeInclusive<u64>> {
    let exact = match name {
        KERNEL => KERNEL_BYTES,
        STARS => STARS_BYTES,
        MOON => MOON_BYTES,
        BLUE_MARBLE => BLUE_MARBLE_BYTES,
        NIGHT => NIGHT_BYTES,
        EOP => return Some(1_000_000..=EOP_LIMIT as u64),
        _ => {
            catalog::SOURCES
                .iter()
                .find(|(file, _, _)| *file == name)?
                .2
        }
    } as u64;
    Some(exact..=exact)
}

const PLANETS: [(&str, Frame); 7] = [
    ("Mercury", MERCURY_J2000),
    ("Venus", VENUS_J2000),
    ("Mars", MARS_BARYCENTER_J2000),
    ("Jupiter", JUPITER_BARYCENTER_J2000),
    ("Saturn", SATURN_BARYCENTER_J2000),
    ("Uranus", URANUS_BARYCENTER_J2000),
    ("Neptune", NEPTUNE_BARYCENTER_J2000),
];

// Same order as the DE440 positions and the sky shader's apparent disks.
pub const PLANET_IDS: [super::solar::Id; 7] = [199, 299, 499, 599, 699, 799, 899];

#[derive(Clone)]
pub struct Texture {
    pub size: [i32; 2],
    pub pixels: Arc<[u8]>,
}

pub struct Assets {
    almanac: Almanac,
    domain: (Epoch, Epoch),
    orientation: Orientation,
    pub stars: Texture,
    pub profiles: profiles::Library,
    pub diffuse: Option<Texture>,
    pub milky_way: Option<Texture>,
    pub moon: Option<Texture>,
    pub blue_marble: Option<Texture>,
    pub night: Option<Texture>,
    pub catalog: Result<Option<catalog::Catalog>, String>,
}

#[derive(Clone)]
pub struct Scene {
    // Rows of ICRF → ITRF, also columns of the inverse used by the sky shader.
    pub inertial_rows: [[f32; 3]; 3],
    pub sun: [f32; 3],
    pub time: DateTime<Utc>,
    pub moon: [f32; 3],
    pub lunar_sun: [f32; 3],
    pub lunar_earth: [f32; 3],
    pub solar_possible: bool,
    pub planets: [[f32; 3]; 7],
    pub rotation_source: RotationSource,
    pub modeled_ephemeris: bool,
    pub assets: Arc<Assets>,
}

impl Scene {
    pub fn bodies(&self) -> impl Iterator<Item = (&'static str, [f32; 3])> {
        [("Sun", self.sun), ("Moon", self.moon)]
            .into_iter()
            .chain(PLANETS.into_iter().map(|(name, _)| name).zip(self.planets))
    }
}

impl Assets {
    pub fn star_catalog(&self) -> Option<&catalog::Catalog> {
        self.catalog.as_ref().ok()?.as_ref()
    }

    pub fn load(root: &Path) -> Result<Self, String> {
        let dir = root.join(DIRECTORY);
        let kernel = read_file_snapshot(&dir.join(KERNEL), KERNEL_BYTES)?;
        if kernel.len() != KERNEL_BYTES || !kernel.starts_with(b"DAF/SPK") {
            return Err("Expected the stock JPL DE440 kernel".into());
        }
        let almanac = Almanac::default()
            .load_from_bytes(
                bytes::Bytes::from(kernel)
                    .try_into_mut()
                    .map_err(|_| "Could not own DE440 kernel bytes")?,
            )
            .map_err(|error| error.to_string())?;
        let domain = almanac.spk_domain(301).map_err(|error| error.to_string())?;
        let orientation = read_file_snapshot(&dir.join(EOP), EOP_LIMIT)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
            .map_or_else(Orientation::default, |text| Orientation::parse(&text));
        let stars = read_texture(&dir, STARS, STARS_BYTES, [4096, 2048], ImageFormat::OpenExr)?;
        let diffuse = diffuse_background(&stars);
        Ok(Self {
            almanac,
            domain,
            orientation,
            stars,
            profiles: profiles::Library::load(&dir),
            diffuse: Some(diffuse),
            milky_way: milky_way_band(&dir),
            moon: read_texture(&dir, MOON, MOON_BYTES, [2048, 1024], ImageFormat::Tiff).ok(),
            blue_marble: blue_marble(&dir),
            night: read_texture(&dir, NIGHT, NIGHT_BYTES, [3600, 1800], ImageFormat::Jpeg).ok(),
            catalog: catalog::Catalog::load(&dir),
        })
    }

    pub fn at(self: &Arc<Self>, time: DateTime<Utc>) -> Option<Scene> {
        let (epoch, matrix, rotation_source) = self.orientation.at(time);
        if epoch < self.domain.0 || epoch > self.domain.1 {
            return None;
        }
        let body = |target, observer, time, corrections| {
            let state = self
                .almanac
                .translate(target, observer, time, corrections)
                .ok()?;
            let inertial = state.radius_km.into();
            Some(erfa::vectors_and_matrices::mat_mul_pvec(matrix, inertial).map(|v| v as f32))
        };
        let from_earth = |target| body(target, EARTH_J2000, epoch, Aberration::CN_S);
        let sun = from_earth(SUN_J2000)?;
        let moon = from_earth(MOON_J2000)?;
        let lunar_epoch = epoch - Unit::Second * (norm(moon) as f64 / 299_792.458);
        let from_moon = |target| body(target, MOON_J2000, lunar_epoch, Aberration::CN);
        let lunar_sun = from_moon(SUN_J2000)?;
        let lunar_earth = from_moon(EARTH_J2000)?;
        let dot: f32 = sun.iter().zip(moon).map(|(s, m)| s * m).sum();
        Some(Scene {
            time,
            inertial_rows: matrix.map(|row| row.map(|v| v as f32)),
            sun,
            moon,
            lunar_sun,
            lunar_earth,
            solar_possible: dot / (norm(sun) * norm(moon)) > 0.9993,
            planets: PLANETS.map(|(_, planet)| from_earth(planet).unwrap_or([0.0; 3])),
            rotation_source,
            modeled_ephemeris: false,
            assets: self.clone(),
        })
    }

    pub fn estimate(self: &Arc<Self>, time: DateTime<Utc>) -> Option<Scene> {
        let (_, matrix, rotation_source) = self.orientation.at(time);
        let day = solar::scene_day(time);
        let position = |id| solar::body(id).map(|body| solar::position_au(body, day));
        let earth = position(solar::EARTH)?;
        let moon = position(solar::MOON)?;
        let from = |target: [f64; 3], origin: [f64; 3]| terrestrial_offset(matrix, target, origin);
        Some(Scene {
            time,
            inertial_rows: matrix.map(|row| row.map(|v| v as f32)),
            sun: from([0.0; 3], earth),
            moon: from(moon, earth),
            lunar_sun: from([0.0; 3], moon),
            lunar_earth: from(earth, moon),
            solar_possible: false,
            planets: PLANET_IDS
                .map(|id| position(id).map_or([0.0; 3], |target| from(target, earth))),
            rotation_source,
            modeled_ephemeris: true,
            assets: self.clone(),
        })
    }
}

/// Earth-fixed solar position in km when the optional DE440 pack is absent.
pub fn estimated_sun(time: DateTime<Utc>) -> Option<[f32; 3]> {
    let earth = solar::body(solar::EARTH)?.at(solar::scene_day(time));
    let (_, matrix, _) = Orientation::default().at(time);
    Some(terrestrial_offset(matrix, [0.; 3], earth))
}

fn terrestrial_offset(matrix: [[f64; 3]; 3], target: [f64; 3], origin: [f64; 3]) -> [f32; 3] {
    let [x, y, z] = std::array::from_fn(|i| (target[i] - origin[i]) * solar::AU_KM);
    let (sin, cos) = 23.43928_f64.to_radians().sin_cos();
    erfa::vectors_and_matrices::mat_mul_pvec(matrix, [x, cos * y - sin * z, sin * y + cos * z])
        .map(|value| value as f32)
}

fn norm(vector: [f32; 3]) -> f32 {
    vector.iter().map(|value| value * value).sum::<f32>().sqrt()
}

/// Cloud composite for orbital views. Keep it optional for older offline installs.
pub fn blue_marble(dir: &Path) -> Option<Texture> {
    read_texture(
        dir,
        BLUE_MARBLE,
        BLUE_MARBLE_BYTES,
        [2048, 1024],
        ImageFormat::Jpeg,
    )
    .ok()
}

fn read_texture(
    dir: &Path,
    name: &str,
    max_bytes: usize,
    size: [i32; 2],
    format: ImageFormat,
) -> Result<Texture, String> {
    let bytes = read_file_snapshot(&dir.join(name), max_bytes)?;
    let mut reader = ImageReader::with_format(Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(size[0] as u32);
    limits.max_image_height = Some(size[1] as u32);
    limits.max_alloc = Some(160 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().map_err(|error| error.to_string())?;
    if [image.width(), image.height()] != size.map(|v| v as u32) {
        return Err(format!("Unexpected dimensions for {name}"));
    }
    // The EXR is linear HDR. Tone-map once on the worker; preserve faint stars.
    let pixels = if format == ImageFormat::OpenExr {
        image
            .into_rgb32f()
            .into_raw()
            .into_iter()
            .map(|v| {
                let linear = (v.max(0.0) * 1.4).min(1.0);
                (255.0 * linear.powf(1.0 / 2.2)).round() as u8
            })
            .collect()
    } else {
        image.into_rgb8().into_raw()
    };
    Ok(Texture {
        size,
        pixels: pixels.into(),
    })
}

// Optional Galactic strip, prepared offline so no full 16K EXR decode or
// coordinate conversion is needed on launch. Keep the all-sky fallback.
fn milky_way_band(dir: &Path) -> Option<Texture> {
    const SIZE: [i32; 2] = [8192, 1536];
    let length = (SIZE[0] * SIZE[1] * 3) as usize;
    let bytes = read_file_snapshot(&dir.join("milkyway-8192x1536.rgb.zst"), length).ok()?;
    let pixels = zstd::bulk::decompress(&bytes, length).ok()?;
    (pixels.len() == length).then(|| Texture {
        size: SIZE,
        pixels: pixels.into(),
    })
}

// Reject compact point sources before resampling. A lower-quartile cutoff
// favors the extended Milky Way and retains its lanes across tile boundaries.
fn diffuse_background(source: &Texture) -> Texture {
    const BLOCK: usize = 4;
    let [width, height] = source.size.map(|length| length as usize / BLOCK);
    let stride = source.size[0] as usize * 3;
    let mut pixels = Vec::with_capacity(width * height * 3);
    for y in 0..height {
        for x in 0..width {
            let mut samples = [[0; 3]; BLOCK * BLOCK];
            for (index, rgb) in samples.iter_mut().enumerate() {
                let offset = (y * BLOCK + index / BLOCK) * stride + (x * BLOCK + index % BLOCK) * 3;
                rgb.copy_from_slice(&source.pixels[offset..offset + 3]);
            }
            samples.sort_unstable_by_key(|[r, g, b]| {
                2 * u16::from(*r) + 5 * u16::from(*g) + u16::from(*b)
            });
            let background = &samples[3..8];
            pixels.extend((0..3).map(|i| {
                (background
                    .iter()
                    .map(|pixel| u16::from(pixel[i]))
                    .sum::<u16>()
                    / background.len() as u16) as u8
            }));
        }
    }
    Texture {
        size: [width as i32, height as i32],
        pixels: pixels.into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn earth_has_a_moving_terminator_without_the_sky_pack() {
        let noon = estimated_sun("2026-03-20T12:00:00Z".parse().unwrap()).unwrap();
        let midnight = estimated_sun("2026-03-21T00:00:00Z".parse().unwrap()).unwrap();
        assert!(noon[0] > 1.4e8 && midnight[0] < -1.4e8);
        assert!(noon[2].abs() < 0.02 * norm(noon));
    }

    #[test]
    fn missing_or_truncated_galactic_strip_leaves_the_fallback_available() {
        let dir = tempfile::tempdir().unwrap();
        assert!(milky_way_band(dir.path()).is_none());
        let short = zstd::bulk::compress(&[1, 2, 3], 1).unwrap();
        std::fs::write(dir.path().join("milkyway-8192x1536.rgb.zst"), short).unwrap();
        assert!(milky_way_band(dir.path()).is_none());
    }

    #[test]
    #[ignore = "requires prepare_milky_way.py output under LITTLE_CLIP_SKY_FIXTURE"]
    fn installed_galactic_strip_decodes_with_a_wrapping_longitude() {
        let root = std::env::var_os("LITTLE_CLIP_SKY_FIXTURE").unwrap();
        let band = milky_way_band(&Path::new(&root).join(DIRECTORY)).unwrap();
        assert_eq!(band.size, [8192, 1536]);
        let (rows, _) = band.pixels.as_chunks::<{ 8192 * 3 }>();
        let seam: usize = rows
            .iter()
            .map(|row| row[1].abs_diff(row[row.len() - 2]) as usize)
            .sum();
        assert!(seam < 1536 * 5);
    }

    fn angular(sun: [f64; 3], blocker: [f64; 3], radius: f64) -> [f64; 3] {
        [
            erfa::separation::sep_vectors(sun, blocker),
            (695_700.0 / erfa::vectors_and_matrices::modulus(sun)).asin(),
            (radius / erfa::vectors_and_matrices::modulus(blocker)).asin(),
        ]
    }

    fn at_surface(scene: &Scene, lat: f64, lon: f64) -> [f64; 3] {
        let p = erfa::transform::geodetic_to_geocentric(
            erfa::Ellipsoid::WGS84,
            lon.to_radians(),
            lat.to_radians(),
            0.0,
        );
        let p = p.unwrap();
        let offset =
            |position: [f32; 3]| std::array::from_fn(|i| f64::from(position[i]) - p[i] / 1000.0);
        angular(offset(scene.sun), offset(scene.moon), 1737.4)
    }

    #[test]
    #[ignore = "requires the stock NASA sky files in LITTLE_CLIP_SKY_FIXTURE/sky-v1"]
    fn de440_matches_published_eclipses_and_near_far_full_moons() {
        let root = std::env::var_os("LITTLE_CLIP_SKY_FIXTURE").expect("Set the fixture root");
        let assets = Arc::new(Assets::load(Path::new(&root)).unwrap());
        assert!(assets.moon.is_some(), "NASA albedo decodes");
        assert!(assets.night.is_some(), "Black Marble decodes");
        assert!(assets.blue_marble.is_some(), "Blue Marble decodes");
        let at = |text: &str| assets.at(text.parse().unwrap()).unwrap();

        // NASA GSFC greatest-eclipse geographic points and UT times.
        let total = at("2024-04-08T18:17:16Z");
        assert_eq!(total.rotation_source, RotationSource::Observed);
        assert!(total.solar_possible);
        let [offset, sun, moon] = at_surface(&total, 25.29, -104.13);
        assert!(offset + sun < moon, "total: {offset} + {sun} < {moon}");
        let [offset, sun, moon] = at_surface(&total, 40.0, -104.13);
        assert!(
            (sun - moon).abs() < offset && offset < sun + moon,
            "penumbra"
        );

        let annular = at("2023-10-14T17:59:30Z");
        assert!(annular.solar_possible);
        let [offset, sun, moon] = at_surface(&annular, 11.37, -83.10);
        assert!(offset + moon < sun, "annular: {offset} + {moon} < {sun}");

        let lunar = at("2022-11-08T10:59:11Z");
        assert!(!lunar.solar_possible);
        let [offset, sun, earth] = angular(
            lunar.lunar_sun.map(f64::from),
            lunar.lunar_earth.map(f64::from),
            6371.0,
        );
        let lunar_radius = (1737.4 / f64::from(norm(lunar.moon))).asin();
        assert!(
            offset + sun + lunar_radius < earth,
            "Moon entirely inside the umbra"
        );

        // NASA SVS Dial-a-Moon hourly geocentric distances and diameters.
        for (time, distance, diameter) in [
            ("2024-02-24T13:00:00Z", 405_931.0, 1765.6),
            ("2024-10-17T11:00:00Z", 357_353.0, 2005.6),
        ] {
            let km = f64::from(norm(at(time).moon));
            let arcseconds = (2.0 * (1737.4 / km).asin()).to_degrees() * 3600.0;
            assert!((km - distance).abs() < 15.0, "{time}: {km} km");
            assert!(
                (arcseconds - diameter).abs() < 0.4,
                "{time}: {arcseconds} arcsec"
            );
        }
        assert_eq!(
            at("1600-01-01T00:00:00Z").rotation_source,
            RotationSource::Modeled
        );
        assert!(assets.at("1549-01-01T00:00:00Z".parse().unwrap()).is_none());
        assert!(assets.at("2651-01-01T00:00:00Z".parse().unwrap()).is_none());
        let earlier = assets
            .estimate("1526-06-21T12:00:00Z".parse().unwrap())
            .unwrap();
        assert!(earlier.modeled_ephemeris);
        assert!(
            earlier.sun[0] > 0.8 * norm(earlier.sun),
            "sun near zenith at 0°, 0°"
        );
        assert!((350_000.0..410_000.0).contains(&norm(earlier.moon)));
    }
}
