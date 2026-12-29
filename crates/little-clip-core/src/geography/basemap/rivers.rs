//! Bounded spatial indexes for GRWL and HydroRIVERS centerlines.

pub(in crate::geography) mod dbf;
#[cfg(test)]
mod tests;

use super::{
    spatial_grid::{COLUMNS, ROWS, cell_x, cell_y, index_points},
    storage,
    storage::find_first_with_ext,
};
use dbf::{Dbf, field};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    io::{BufReader, Read},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_MEMBERSHIPS: usize = 16 * 1024 * 1024;
const MAX_RECORDS: usize = 16 * 1024 * 1024;

/// One GRWL river centerline segment with Landsat-measured median wetted width (`width_med` in meters).
#[derive(Clone, Debug)]
pub struct GrwlSegment {
    pub width_med_m: f32,
    pub points: Vec<[f32; 2]>,
}

/// 2°×2° spatially bucketed GRWL summary centerlines.
pub struct GrwlSummaryIndex(SpatialIndex<GrwlSegment>);

impl GrwlSummaryIndex {
    pub fn segments(&self) -> &[GrwlSegment] {
        &self.0.segments
    }

    pub fn load_or_build(dir: &Path, cancelled: &AtomicBool) -> Option<Self> {
        load_or_build(
            dir,
            "grwl",
            "grwl_summary_v2.bin",
            Self::decode_bin,
            Self::build_from_shp,
            |index| index.encode_bin(),
            cancelled,
        )
    }

    pub fn query_bbox(
        &self,
        min_lon: f64,
        min_lat: f64,
        max_lon: f64,
        max_lat: f64,
        min_width_m: f32,
        limit: usize,
    ) -> Vec<&GrwlSegment> {
        self.0
            .query([min_lon, min_lat, max_lon, max_lat], limit, |segment| {
                segment.width_med_m >= min_width_m
            })
    }

    fn build_from_shp(shp: &Path, dbf: &Path, cancelled: &AtomicBool) -> Option<Self> {
        let mut widths = Vec::new();
        if let Some(mut table) = Dbf::open(dbf)? {
            let span = table
                .last("width_med", str::eq_ignore_ascii_case)
                .or_else(|| table.first("width_mean", str::eq_ignore_ascii_case));
            if let Some(span) = span {
                widths = table.read(cancelled, |row| {
                    field(row, &span).parse::<f32>().unwrap_or(30.0).max(1.0)
                })?;
            }
        }
        SpatialIndex::build(
            shp,
            cancelled,
            32,
            |ordinal| Some(widths.get(ordinal).copied().unwrap_or(40.0)),
            |width_med_m, points| GrwlSegment {
                width_med_m,
                points,
            },
        )
        .map(Self)
    }

    fn encode_bin(&self) -> Vec<u8> {
        self.0.encode(|output, value| {
            output.extend_from_slice(&value.width_med_m.to_le_bytes());
            &value.points
        })
    }

    fn decode_bin(bytes: &[u8]) -> Option<Self> {
        SpatialIndex::decode(
            bytes,
            6,
            |bytes| Some(f32::from_le_bytes(take(bytes)?)),
            |width_med_m, points| GrwlSegment {
                width_med_m,
                points,
            },
        )
        .map(Self)
    }
}

/// One HydroRIVERS polyline segment with its Strahler stream order (`ORD_STRA`) and discharge (`DIS_AV_CMS`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RiverSegment {
    pub ord_stra: u8,
    pub dis_cms: f32,
    pub points: Vec<[f32; 2]>,
}

/// 2°×2° spatially bucketed HydroRIVERS centerlines with Strahler order at least 3.
pub struct HydroRiversIndex(SpatialIndex<RiverSegment>);

impl HydroRiversIndex {
    pub fn segments(&self) -> &[RiverSegment] {
        &self.0.segments
    }

    pub fn load_or_build(dir: &Path, cancelled: &AtomicBool) -> Option<Self> {
        load_or_build(
            dir,
            "hydrorivers",
            "rivers_stra3_v3.bin",
            Self::decode_bin,
            Self::build_from_shp,
            |index| index.encode_bin(),
            cancelled,
        )
    }

    pub fn query_bbox(
        &self,
        min_lon: f64,
        min_lat: f64,
        max_lon: f64,
        max_lat: f64,
        min_ord: u8,
        limit: usize,
    ) -> Vec<&RiverSegment> {
        self.0
            .query([min_lon, min_lat, max_lon, max_lat], limit, |segment| {
                segment.ord_stra >= min_ord
            })
    }

    fn build_from_shp(shp: &Path, dbf: &Path, cancelled: &AtomicBool) -> Option<Self> {
        let mut orders = Vec::new();
        if let Some(mut table) = Dbf::open(dbf)?
            && let Some(order) = table.last("ORD_STRA", str::eq)
        {
            let discharge = table.last("DIS_AV_CMS", str::eq);
            orders = table.read(cancelled, |row| {
                let ord = field(row, &order).parse::<u8>().unwrap_or(1);
                let dis = discharge
                    .as_ref()
                    .and_then(|span| field(row, span).parse::<f32>().ok())
                    .unwrap_or(10.0);
                (ord, dis)
            })?;
        }
        SpatialIndex::build(
            shp,
            cancelled,
            24,
            |ordinal| {
                let value = orders.get(ordinal).copied().unwrap_or((3, 15.0));
                (value.0 >= 3).then_some(value)
            },
            |(ord_stra, dis_cms), points| RiverSegment {
                ord_stra,
                dis_cms,
                points,
            },
        )
        .map(Self)
    }

    fn encode_bin(&self) -> Vec<u8> {
        self.0.encode(|output, value| {
            output.push(value.ord_stra);
            output.extend_from_slice(&value.dis_cms.to_le_bytes());
            &value.points
        })
    }

    fn decode_bin(bytes: &[u8]) -> Option<Self> {
        SpatialIndex::decode(
            bytes,
            7,
            |bytes| Some((take::<1>(bytes)?[0], f32::from_le_bytes(take(bytes)?))),
            |(ord_stra, dis_cms), points| RiverSegment {
                ord_stra,
                dis_cms,
                points,
            },
        )
        .map(Self)
    }
}

fn load_or_build<I>(
    dir: &Path,
    dataset: &str,
    cache: &str,
    decode: impl FnOnce(&[u8]) -> Option<I>,
    build: impl FnOnce(&Path, &Path, &AtomicBool) -> Option<I>,
    encode: impl FnOnce(&I) -> Vec<u8>,
    cancelled: &AtomicBool,
) -> Option<I> {
    let cache_path = dir.join(cache);
    if let Ok(bytes) = storage::read(&cache_path)
        && let Some(index) = decode(&bytes)
    {
        return Some(index);
    }
    let shp_path = find_first_with_ext(&dir.join(dataset), &["shp"])?;
    let built = build(&shp_path, &shp_path.with_extension("dbf"), cancelled)?;
    let _ = storage::write(&cache_path, encode(&built));
    Some(built)
}

struct SpatialIndex<S> {
    segments: Vec<S>,
    cells: Vec<Vec<u32>>,
}

impl<S> SpatialIndex<S> {
    fn query(
        &self,
        [west, south, east, north]: [f64; 4],
        limit: usize,
        keep: impl Fn(&S) -> bool,
    ) -> Vec<&S> {
        let mut found = Vec::new();
        if limit == 0 {
            return found;
        }
        let mut seen = HashSet::new();
        for gy in cell_y(south)..=cell_y(north) {
            for gx in cell_x(west)..=cell_x(east) {
                for &id in &self.cells[gy * COLUMNS + gx] {
                    let segment = &self.segments[id as usize];
                    if keep(segment) && seen.insert(id) {
                        found.push(segment);
                        if found.len() == limit {
                            return found;
                        }
                    }
                }
            }
        }
        found
    }

    fn build<A: Copy>(
        path: &Path,
        cancelled: &AtomicBool,
        point_limit: usize,
        attributes: impl Fn(usize) -> Option<A>,
        segment: impl Fn(A, Vec<[f32; 2]>) -> S,
    ) -> Option<Self> {
        let mut reader = BufReader::new(crate::kernel_interface::open_content(path, true).ok()?);
        reader.read_exact(&mut [0; 100]).ok()?;
        let mut segments = Vec::new();
        let mut cells = vec![Vec::new(); COLUMNS * ROWS];
        let mut remaining = MAX_MEMBERSHIPS;
        let mut header = [0u8; 8];
        let mut buffer = Vec::new();
        for ordinal in 0.. {
            if reader.read_exact(&mut header).is_err() {
                break;
            }
            if cancelled.load(Ordering::Relaxed) {
                return None;
            }
            let words = usize::try_from(i32::from_be_bytes(header[4..].try_into().ok()?)).ok()?;
            let size = words.checked_mul(2)?;
            if size > 32 * 1024 * 1024
                || ordinal >= MAX_RECORDS
                || size as u64 > reader.get_ref().metadata().ok()?.len()
            {
                return None;
            }
            if size < 4 {
                break;
            }
            buffer.resize(size, 0);
            if reader.read_exact(&mut buffer).is_err() {
                break;
            }
            if buffer.len() < 44
                || !matches!(
                    i32::from_le_bytes(buffer[..4].try_into().ok()?),
                    3 | 13 | 23
                )
            {
                continue;
            }
            let Some(values) = attributes(ordinal) else {
                continue;
            };
            for points in shp_polyline_parts(&buffer, point_limit)? {
                remaining -= index_points(&mut cells, segments.len() as u32, &points, remaining)?;
                segments.push(segment(values, points));
            }
        }
        Some(Self { segments, cells })
    }

    fn encode(
        &self,
        attributes: impl for<'a> Fn(&mut Vec<u8>, &'a S) -> &'a [[f32; 2]],
    ) -> Vec<u8> {
        let mut output = Vec::new();
        output.extend_from_slice(&(self.segments.len() as u32).to_le_bytes());
        for segment in &self.segments {
            let points = attributes(&mut output, segment);
            let count = points.len().min(u16::MAX as usize) as u16;
            output.extend_from_slice(&count.to_le_bytes());
            for &[lon, lat] in points.iter().take(count.into()) {
                output.extend_from_slice(&lon.to_le_bytes());
                output.extend_from_slice(&lat.to_le_bytes());
            }
        }
        for cell in &self.cells {
            output.extend_from_slice(&(cell.len() as u32).to_le_bytes());
            for id in cell {
                output.extend_from_slice(&id.to_le_bytes());
            }
        }
        output
    }

    fn decode<A>(
        mut bytes: &[u8],
        header_len: usize,
        attributes: impl Fn(&mut &[u8]) -> Option<A>,
        segment: impl Fn(A, Vec<[f32; 2]>) -> S,
    ) -> Option<Self> {
        let segment_count = u32::from_le_bytes(take(&mut bytes)?) as usize;
        if segment_count > 4 * 1024 * 1024 || segment_count > bytes.len() / header_len {
            return None;
        }
        let mut segments = Vec::with_capacity(segment_count);
        for _ in 0..segment_count {
            let values = attributes(&mut bytes)?;
            let count = u16::from_le_bytes(take(&mut bytes)?) as usize;
            if !(2..=256).contains(&count) || count > bytes.len() / 8 {
                return None;
            }
            let points = (0..count)
                .map(|_| read_point(&mut bytes))
                .collect::<Option<_>>()?;
            segments.push(segment(values, points));
        }
        let mut cells = Vec::with_capacity(COLUMNS * ROWS);
        let mut remaining = MAX_MEMBERSHIPS;
        for _ in 0..COLUMNS * ROWS {
            let count = u32::from_le_bytes(take(&mut bytes)?) as usize;
            if count > segment_count || count > bytes.len() / 4 || count > remaining {
                return None;
            }
            remaining -= count;
            let cell = (0..count)
                .map(|_| {
                    let id = u32::from_le_bytes(take(&mut bytes)?);
                    ((id as usize) < segment_count).then_some(id)
                })
                .collect::<Option<_>>()?;
            cells.push(cell);
        }
        bytes.is_empty().then_some(Self { segments, cells })
    }
}

fn take<const N: usize>(bytes: &mut &[u8]) -> Option<[u8; N]> {
    let (&value, rest) = bytes.split_first_chunk::<N>()?;
    *bytes = rest;
    Some(value)
}

fn read_point(bytes: &mut &[u8]) -> Option<[f32; 2]> {
    let lon = f32::from_le_bytes(take(bytes)?);
    let lat = f32::from_le_bytes(take(bytes)?);
    ((-180.0..=180.0).contains(&lon) && (-90.0..=90.0).contains(&lat)).then_some([lon, lat])
}

/// SHP PolyLine/PolyLineZ/PolyLineM share the same XY part table. Sampling
/// restarts inside each part and always retains its original final endpoint.
fn shp_polyline_parts(bytes: &[u8], limit: usize) -> Option<Vec<Vec<[f32; 2]>>> {
    let integer = |offset| {
        usize::try_from(i32::from_le_bytes(
            bytes.get(offset..offset + 4)?.try_into().ok()?,
        ))
        .ok()
    };
    let part_count = integer(36)?;
    let point_count = integer(40)?;
    let points_offset = 44usize.checked_add(part_count.checked_mul(4)?)?;
    bytes.get(..points_offset.checked_add(point_count.checked_mul(16)?)?)?;
    if part_count == 0 || point_count < 2 {
        return None;
    }
    let mut starts: Vec<_> = (0..part_count)
        .map(|i| integer(44 + i * 4))
        .collect::<Option<_>>()?;
    if starts.first().copied() != Some(0)
        || starts.windows(2).any(|w| w[0] >= w[1])
        || *starts.last()? >= point_count
    {
        return None;
    }
    starts.push(point_count);
    let mut parts = Vec::new();
    for span in starts.windows(2) {
        if span[1] - span[0] < 2 {
            continue;
        }
        let length = span[1] - span[0];
        let count = length.min(limit.max(2));
        let indices = (0..count)
            .map(|i| span[0] + ((i as u64 * (length - 1) as u64) / (count - 1) as u64) as usize);
        let mut points = Vec::new();
        for i in indices {
            let p = points_offset + i * 16;
            let lon = f64::from_le_bytes(bytes[p..p + 8].try_into().ok()?) as f32;
            let lat = f64::from_le_bytes(bytes[p + 8..p + 16].try_into().ok()?) as f32;
            if !lon.is_finite() || !lat.is_finite() {
                return None;
            }
            points.push([lon, lat]);
        }
        parts.push(points);
    }
    Some(parts)
}
