//! Dense numeric HDF5 datasets, including NetCDF-4 and MATLAB 7.3.
//! The reader owns a bounded snapshot, with no external link or data resolver.
//! Decline a whole catalog if any row cannot be faithfully represented. A
//! selection must refer to the same variable when the fallback handles it.
mod hdf;
mod netcdf;
#[cfg(test)]
mod tests;

use hdf5_reader::{Dataset, Hdf5File, OpenOptions, SliceInfo, SliceInfoElem};
use serde::Serialize;
use std::{fs::File, io::Read, sync::Arc};

const MAX_INPUT: u64 = 16 << 20;
const MAX_CHUNK: usize = 16 << 20;
const MAX_READ: usize = 32 << 20;
const MAX_HEADER: usize = 1 << 20;

#[derive(Serialize)]
pub(crate) struct Packet {
    title: &'static str,
    info: String,
    items: Vec<Field>,
    plane: Option<Plane>,
    limited: bool,
}

#[derive(Serialize)]
struct Field {
    name: String,
    shape: Vec<u64>,
    axes: Vec<String>,
    dtype: &'static str,
    units: String,
    compression: String,
    #[serde(skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    coverage: std::collections::BTreeMap<String, String>,
    detail: String,
    numeric: bool,
    #[serde(skip)]
    source: Dataset,
    #[serde(skip)]
    fill: Option<f64>,
}

#[derive(Serialize)]
struct Plane {
    width: usize,
    height: usize,
    values: Vec<Option<f64>>,
}

pub(crate) fn read(file: File, ext: &str, args: &[String]) -> crate::Result<Option<Packet>> {
    let [row, fixed, mode, edge] = args else {
        return Err("Expected dataset, indices, mode and edge".into());
    };
    let row: usize = row.parse()?;
    let fixed: Vec<u64> = serde_json::from_str(fixed)?;
    let edge: u64 = edge.parse()?;
    if !matches!(mode.as_str(), "read" | "catalog")
        || row >= 512
        || fixed.len() > 30
        || !(1..=192).contains(&edge)
    {
        return Err("Invalid array slice".into());
    }
    let mut bytes = Vec::new();
    file.take(MAX_INPUT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > MAX_INPUT {
        return Ok(None);
    }
    let selection = (mode == "read").then_some((row, fixed.as_slice(), edge));
    Ok(packet(bytes.into(), ext, selection))
}

fn packet(bytes: Arc<[u8]>, ext: &str, selection: Option<(usize, &[u64], u64)>) -> Option<Packet> {
    let options = OpenOptions::default()
        .with_max_chunk_bytes(MAX_CHUNK)
        .with_max_read_bytes(MAX_READ)
        .with_max_object_header_bytes(MAX_HEADER)
        .with_chunk_cache_bytes(4 << 20);
    let file = Hdf5File::from_shared_bytes_with_options(bytes.clone(), options).ok()?;
    let matlab = ext == "mat";
    let (title, info, mut items) = match ext {
        "nc" | "nc4" => netcdf::catalog(&file, bytes)?,
        "h5" | "hdf" | "hdf5" | "mat" => hdf::catalog(&file, &bytes, matlab)?,
        _ => return None,
    };
    // Match the specialist reader's stable sort of planes ahead of vectors.
    items.sort_by_key(|item| item.shape.len() < 2);
    if let Some(first) = items.first_mut() {
        hdf::coverage(&file, first);
    }
    // Stay below its 700 kB escaped metadata budget, including spaces,
    // null weather data and Unicode escapes in the reference representation.
    if serde_json::to_vec(&items).ok()?.len() > 100_000 {
        return None;
    }
    let plane = match selection {
        Some((row, fixed, edge)) => Some(items.get(row)?.slice(fixed, edge, matlab)?),
        None => None,
    };
    Some(Packet {
        title,
        info,
        items,
        plane,
        limited: false,
    })
}

impl Field {
    fn slice(&self, fixed: &[u64], edge: u64, matlab: bool) -> Option<Plane> {
        let rank = self.shape.len();
        let leading = rank.saturating_sub(2);
        if !fixed.is_empty() && fixed.len() != leading {
            return None;
        }
        let mut selections = Vec::with_capacity(rank);
        let mut size = [1, 1];
        for (axis, &n) in self.shape.iter().enumerate() {
            if axis < leading {
                let index = fixed.get(axis).copied().unwrap_or_default();
                if index >= n {
                    return None;
                }
                selections.push(SliceInfoElem::Index(index));
            } else {
                let step = n.div_ceil(edge);
                size[axis + 2 - rank] = n.div_ceil(step) as usize;
                selections.push(SliceInfoElem::Slice {
                    start: 0,
                    end: n,
                    step,
                });
            }
        }
        if matlab {
            selections.reverse();
        }
        let data = hdf::sample(&self.source, self.dtype, &SliceInfo { selections })?;
        let [height, width] = size;
        if data.len() != width * height {
            return None;
        }
        let values = (0..data.len())
            .map(|index| {
                let at = if matlab {
                    index % width * height + index / width
                } else {
                    index
                };
                let value = data[at];
                (value.is_finite() && Some(value) != self.fill).then_some(value)
            })
            .collect();
        Some(Plane {
            width,
            height,
            values,
        })
    }
}

fn clean(s: &str, limit: usize) -> String {
    s.trim().chars().take(limit).collect()
}

fn attributes(pairs: &[(String, String)]) -> String {
    pairs
        .iter()
        .take(24)
        .map(|(k, v)| format!("{} = {}", clean(k, 128), clean(v, 256)))
        .collect::<Vec<_>>()
        .join("\n")
}
