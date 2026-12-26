//! Bounded Gaia DR3 NESTED HEALPix tiles. The source ID embeds its level-12
//! pixel. Bright and deep bands are disjoint so loading both never duplicates
//! a source. Astrometry stays in the packed file for identification and depth.
use super::catalog::{Star, display_color};
use little_clip_core::file_source::read_file_snapshot;
use serde::Deserialize;
use std::{io::Read, path::Path};

pub const DIRECTORY: &str = "gaia-dr3-v1";
pub const MAX_ROWS: usize = 100_000;
const RECORD_BYTES: usize = 30;
const MAGIC: &[u8; 8] = b"LCGAIA01";

// https://gea.esac.esa.int/archive/documentation/GDR3/Gaia_archive/chap_datamodel/sec_dm_main_source_catalogue/ssec_dm_gaia_source.html
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Tile {
    depth: u8,
    pixel: u64,
}

impl Tile {
    pub const BRIGHT: u8 = 5;
    pub const DEEP: u8 = 7;

    pub fn new(depth: u8, pixel: u64) -> Option<Self> {
        (matches!(depth, Self::BRIGHT | Self::DEEP) && pixel < 12 << (2 * depth))
            .then_some(Self { depth, pixel })
    }

    pub fn for_view(direction: [f32; 3], aperture: f32) -> Vec<Self> {
        let [x, y, z] = direction.map(f64::from);
        let lon = y.atan2(x).rem_euclid(std::f64::consts::TAU);
        let lat = z.atan2(x.hypot(y));
        let radius = f64::from(aperture).atan();
        let nearby = |depth, limit| {
            let mut pixels =
                cdshealpix::nested::cone_coverage_approx_flat(depth, lon, lat, radius).into_vec();
            pixels.sort_unstable_by(|&a, &b| {
                let distance = |index| {
                    let (ra, dec) = cdshealpix::nested::center(depth, index);
                    dec.sin() * lat.sin() + dec.cos() * lat.cos() * (ra - lon).cos()
                };
                distance(b).total_cmp(&distance(a))
            });
            pixels.truncate(limit);
            pixels.into_iter().map(move |pixel| Self { depth, pixel })
        };
        let mut tiles: Vec<_> = if aperture <= 0.055 {
            nearby(Self::BRIGHT, 12).collect()
        } else {
            Vec::new()
        };
        if aperture <= 0.012 {
            tiles.extend(nearby(Self::DEEP, 12));
        }
        tiles.sort_unstable();
        tiles
    }

    pub fn file(self) -> String {
        format!("{}-{}.zst", self.depth, self.pixel)
    }

    pub fn source_ids(self) -> std::ops::Range<u64> {
        let shift = 59 - 2 * self.depth;
        (self.pixel << shift)..((self.pixel + 1) << shift)
    }

    pub fn followed_by(self, next: Self) -> bool {
        self.depth == next.depth && self.pixel + 1 == next.pixel
    }

    pub fn filter(self) -> String {
        self.filter_through(self)
    }

    pub fn filter_through(self, last: Self) -> String {
        let ids = self.source_ids().start..last.source_ids().end;
        let band = if self.depth == Self::BRIGHT {
            "phot_g_mean_mag <= 15"
        } else {
            "phot_g_mean_mag > 15 AND phot_g_mean_mag <= 19"
        };
        format!(
            "g.source_id >= {} AND g.source_id < {} AND {band}",
            ids.start, ids.end
        )
    }
}

#[derive(Clone, Copy, Deserialize)]
pub struct Source {
    pub source_id: u64,
    pub ra: f32,
    pub dec: f32,
    pub phot_g_mean_mag: f32,
    pub bp_rp: Option<f32>,
    pub parallax: Option<f32>,
    pub parallax_error: Option<f32>,
    pub pmra: Option<f32>,
    pub pmdec: Option<f32>,
    #[serde(deserialize_with = "csv_bool")]
    pub has_xp_sampled: bool,
}

fn csv_bool<'de, D: serde::Deserializer<'de>>(value: D) -> Result<bool, D::Error> {
    let text = String::deserialize(value)?;
    match text.as_str() {
        "true" | "True" | "1" => Ok(true),
        "false" | "False" | "0" => Ok(false),
        _ => Err(serde::de::Error::custom(
            "Invalid Gaia XP availability flag",
        )),
    }
}

impl Source {
    pub fn direction(self) -> [f32; 3] {
        let dec = f64::from(self.dec).to_radians();
        let (sd, cd) = dec.sin_cos();
        let (sr, cr) = f64::from(self.ra).to_radians().sin_cos();
        let radial = [cd * cr, cd * sr, sd];
        let east = [-sr, cr, 0.0];
        let north = [-sd * cr, -sd * sr, cd];
        // Gaia astrometry is quoted at J2016.0. Move the stored rendering
        // direction to J2000 with the measured tangent-plane motion.
        let years = -16.0 / 3_600_000.0 * std::f64::consts::PI / 180.0;
        let re = f64::from(self.pmra.unwrap_or_default());
        let rn = f64::from(self.pmdec.unwrap_or_default());
        let pos: [f64; 3] =
            std::array::from_fn(|i| radial[i] + years * (re * east[i] + rn * north[i]));
        let norm = pos
            .into_iter()
            .map(|value| value * value)
            .sum::<f64>()
            .sqrt();
        pos.map(|value| (value / norm) as f32)
    }

    pub fn distance(self) -> Option<f32> {
        let parallax = self.parallax?;
        let uncertainty = self.parallax_error?;
        (uncertainty > 0.0 && parallax > 5.0 * uncertainty).then(|| 1000.0 / parallax)
    }

    pub fn star(self) -> Star {
        Star {
            stellar: None,
            binary: None,
            id: 0,
            gaia_id: Some(self.source_id),
            gaia_spectrum: self.has_xp_sampled,
            gaia_color: self.bp_rp,
            parallax_mas: self.parallax,
            direction: self.direction(),
            name: format!("Gaia DR3 {}", self.source_id).into(),
            hip: None,
            hr: None,
            magnitude: self.phot_g_mean_mag,
            color_index: None,
            luminosity_solar: None,
            spectral_type: "".into(),
            distance_parsecs: self.distance(),
            proper_motion_mas_yr: [self.pmra, self.pmdec],
        }
    }

    pub fn render_vertex(self) -> [f32; 8] {
        let [x, y, z] = self.direction();
        let [r, g, b] = display_color(self.bp_rp.map(|value| value * 0.65 - 0.05));
        [
            x,
            y,
            z,
            self.distance().unwrap_or_default(),
            r,
            g,
            b,
            self.phot_g_mean_mag,
        ]
    }
}

pub fn parse_csv(bytes: &[u8], tile: Tile) -> Result<Vec<Source>, String> {
    let Some(mut rows) = parse_batch(bytes, &[tile])? else {
        return Err("Gaia tile exceeds its source limit".into());
    };
    Ok(rows.remove(0))
}

// TAP is asked for MAX_ROWS + 1. Seeing the extra row means the result
// might be truncated: discard the entire response and split the request.
// Row order is unspecified and a tile may legitimately have no sources.
pub fn parse_batch(bytes: &[u8], tiles: &[Tile]) -> Result<Option<Vec<Vec<Source>>>, String> {
    let Some(&first) = tiles.first() else {
        return Err("Empty Gaia tile range".into());
    };
    if !tiles.windows(2).all(|pair| pair[0].followed_by(pair[1])) {
        return Err("Non-contiguous Gaia tile range".into());
    }
    // Also reject an HTML/XML service error whose first line a CSV parser
    // could otherwise interpret as the header of an empty tile.
    let mut csv = csv::Reader::from_reader(bytes);
    let headers = csv.headers().map_err(|error| error.to_string())?;
    if !headers.iter().eq([
        "source_id",
        "ra",
        "dec",
        "phot_g_mean_mag",
        "bp_rp",
        "parallax",
        "parallax_error",
        "pmra",
        "pmdec",
        "has_xp_sampled",
    ]) {
        return Err("Unexpected Gaia TAP response".into());
    }
    let mut sources = vec![Vec::new(); tiles.len()];
    for (count, row) in csv.deserialize::<Source>().enumerate() {
        if count == MAX_ROWS {
            return Ok(None);
        }
        let source = row.map_err(|error| error.to_string())?;
        let pixel = source.source_id >> (59 - 2 * first.depth);
        let bucket = pixel
            .checked_sub(first.pixel)
            .and_then(|offset| usize::try_from(offset).ok())
            .and_then(|index| sources.get_mut(index))
            .ok_or("Source outside requested Gaia tiles")?;
        if !(0.0..=360.0).contains(&source.ra)
            || !(-90.0..=90.0).contains(&source.dec)
            || !(-5.0..=19.01).contains(&source.phot_g_mean_mag)
            || [
                source.bp_rp,
                source.parallax,
                source.parallax_error,
                source.pmra,
                source.pmdec,
            ]
            .into_iter()
            .flatten()
            .any(|value| !value.is_finite())
        {
            return Err("Invalid source in Gaia TAP response".into());
        }
        bucket.push(source);
    }
    Ok(Some(sources))
}

fn optional(value: Option<f32>, scale: f32) -> i16 {
    value.map_or(i16::MIN, |value| {
        (value * scale).round().clamp(-32767.0, 32767.0) as i16
    })
}

pub fn pack(sources: &[Source]) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::with_capacity(8 + sources.len() * RECORD_BYTES);
    bytes.extend(MAGIC);
    for source in sources {
        bytes.extend(source.source_id.to_le_bytes());
        bytes.extend(source.ra.to_le_bytes());
        bytes.extend(source.dec.to_le_bytes());
        for (value, scale) in [
            (Some(source.phot_g_mean_mag), 1000.0),
            (source.bp_rp, 1000.0),
            (source.parallax, 50.0),
            (source.parallax_error, 100.0),
            (source.pmra, 5.0),
            (source.pmdec, 5.0),
        ] {
            bytes.extend(optional(value, scale).to_le_bytes());
        }
        bytes.extend(u16::from(source.has_xp_sampled).to_le_bytes());
    }
    zstd::encode_all(bytes.as_slice(), 3).map_err(|error| error.to_string())
}

pub fn load(root: &Path, tile: Tile) -> Result<Vec<Source>, String> {
    const RAW_LIMIT: usize = MAX_ROWS * RECORD_BYTES + MAGIC.len();
    let compressed =
        read_file_snapshot(&root.join(DIRECTORY).join(tile.file()), RAW_LIMIT + 50_000)?;
    let mut bytes = Vec::new();
    zstd::Decoder::new(compressed.as_slice())
        .map_err(|error| error.to_string())?
        .take(RAW_LIMIT as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    let records = bytes
        .strip_prefix(MAGIC)
        .ok_or("Unknown Gaia tile format")?;
    if records.len() % RECORD_BYTES != 0 || bytes.len() > RAW_LIMIT {
        return Err("Invalid Gaia tile size".into());
    }
    let ids = tile.source_ids();
    records
        .as_chunks::<RECORD_BYTES>()
        .0
        .iter()
        .map(|row| {
            let id = u64::from_le_bytes(row[..8].try_into().unwrap());
            let float = |offset| f32::from_le_bytes(row[offset..offset + 4].try_into().unwrap());
            let scaled = |offset, scale| {
                let value = i16::from_le_bytes(row[offset..offset + 2].try_into().unwrap());
                (value != i16::MIN).then(|| f32::from(value) / scale)
            };
            let (ra, dec) = (float(8), float(12));
            if !ids.contains(&id) || !(0.0..=360.0).contains(&ra) || !(-90.0..=90.0).contains(&dec)
            {
                return Err("Invalid source in Gaia tile".into());
            }
            Ok(Source {
                source_id: id,
                ra,
                dec,
                phot_g_mean_mag: scaled(16, 1000.0).ok_or("Missing Gaia magnitude")?,
                bp_rp: scaled(18, 1000.0),
                parallax: scaled(20, 50.0),
                parallax_error: scaled(22, 100.0),
                pmra: scaled(24, 5.0),
                pmdec: scaled(26, 5.0),
                has_xp_sampled: row[28] == 1,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_tiles_preserve_exact_source_ids_and_missing_measurements() {
        let tile = Tile::new(Tile::BRIGHT, 1234).unwrap();
        let id = tile.source_ids().start + 345;
        let response = format!(
            "source_id,ra,dec,phot_g_mean_mag,bp_rp,parallax,parallax_error,pmra,pmdec,has_xp_sampled\n{id},110,20,14.123,1.012,2.0,0.06,,-10.2,true\n"
        );
        let sources = parse_csv(response.as_bytes(), tile).unwrap();
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join(DIRECTORY);
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join(tile.file()), pack(&sources).unwrap()).unwrap();
        let source = load(root.path(), tile).unwrap()[0];
        assert_eq!(source.source_id, id);
        assert_eq!(source.pmra, None);
        assert_eq!(source.pmdec, Some(-10.2));
        assert_eq!(source.distance(), Some(500.0));
        assert!(source.has_xp_sampled);
        assert!(parse_csv(response.as_bytes(), Tile::new(Tile::BRIGHT, 1235).unwrap()).is_err());
    }

    #[test]
    fn batch_partitions_unordered_sources_into_exact_tiles_with_gaps() {
        let tiles = [2, 3, 4].map(|i| Tile::new(Tile::DEEP, i).unwrap());
        let first = tiles[0].source_ids().start;
        let end = tiles[2].source_ids().end;
        let header = "source_id,ra,dec,phot_g_mean_mag,bp_rp,parallax,parallax_error,pmra,pmdec,has_xp_sampled\n";
        let row = |id| format!("{id},100,20,17.1,,,,,,false\n");
        let csv = format!("{header}{}{}", row(end - 1), row(first));
        let rows = parse_batch(csv.as_bytes(), &tiles).unwrap().unwrap();
        assert_eq!(rows[0][0].source_id, first);
        assert!(rows[1].is_empty());
        assert_eq!(rows[2][0].source_id, end - 1);
        assert!(parse_batch(csv.as_bytes(), &tiles[..2]).is_err());
        assert!(parse_batch(csv.as_bytes(), &tiles[1..]).is_err());
        assert!(parse_batch(csv.as_bytes(), &[tiles[0], tiles[2]]).is_err());
        assert!(
            parse_batch(
                csv.as_bytes(),
                &[tiles[0], Tile::new(Tile::BRIGHT, 3).unwrap()]
            )
            .is_err()
        );
        let overflow = format!("{header}{}", row(first).repeat(MAX_ROWS + 1));
        assert!(parse_batch(overflow.as_bytes(), &tiles).unwrap().is_none());
    }

    #[test]
    fn tiles_across_the_right_ascension_seam_share_coverage() {
        let first = Tile::for_view([1.0, 0.00001, 0.0], 0.01);
        let second = Tile::for_view([1.0, -0.00001, 0.0], 0.01);
        assert!(first.iter().any(|tile| tile.depth == Tile::DEEP));
        assert!(first.iter().any(|tile| second.contains(tile)));
    }
}
