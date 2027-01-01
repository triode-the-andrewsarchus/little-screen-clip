//! Reduced, co-registered bands for map and spectral inspection. Coordinates
//! always refer to source pixel centers, even when the preview is downsampled.
mod coords;
mod gdal;
mod grids;
mod probe;
mod render;
#[cfg(test)]
mod tests;
mod tiff;

use super::{AtomicBool, File, ImageThumbnail, Inspection, Ordering, Report, Visual};
pub use coords::Location;
use coords::Map;
pub use probe::identify;
pub use render::{Display, Mode};
use std::sync::Arc;

/// Source dimensions and channel count, without sampling any tiles.
pub fn dimensions(
    file: &File,
    path: &std::path::Path,
    cancel: &AtomicBool,
) -> Result<([u32; 2], usize), String> {
    let m = metadata(file, path, cancel)?;
    Ok((m.size, m.bands))
}

pub struct Metadata {
    pub size: [u32; 2],
    pub bands: usize,
    pub epsg: Option<u16>,
}

/// Source dimensions and CRS, without sampling pixels or opening any sidecars.
pub fn metadata(
    file: &File,
    path: &std::path::Path,
    cancel: &AtomicBool,
) -> Result<Metadata, String> {
    use std::os::unix::fs::FileExt;
    let len = file.metadata().map_err(|e| e.to_string())?.len() as usize;
    let tag = identify(file, path, len).ok_or("Not a recognized raster map")?;
    let mut epsg = None;
    let (size, bands) = match tag {
        "geotiff" => {
            let dir = probe::directory(len, |buf, offset| file.read_exact_at(buf, offset))
                .ok_or("Missing TIFF directory")?;
            if dir.size.contains(&0) {
                return Err("Invalid raster dimensions".into());
            }
            epsg = dir.epsg(file);
            Ok((dir.size, dir.bands.unwrap_or(1)))
        }
        "srtm" => {
            epsg = Some(4326);
            Ok(([(len as u32 / 2).isqrt(); 2], 1))
        }
        "arcgrid" => Ok((grids::header_size(file)?, 1)),
        "gdal-hfa" => probe::imagine(file)
            .ok_or_else(|| "Unsupported or invalid ERDAS layer directory".into()),
        "gdal-bt" => {
            // The 10-byte BT version string precedes the two little-endian
            // grid dimensions (GDAL frmts/raw/btdataset.cpp).
            Ok((
                probe::grid_size(file, 10).ok_or("Invalid terrain dimensions")?,
                1,
            ))
        }
        _ => gdal::dimensions(file, tag, cancel),
    }?;
    Ok(Metadata { size, bands, epsg })
}

pub struct Band {
    pub name: String,
    pub range: Option<[f32; 2]>,
    values: Vec<f32>,
}

pub struct Raster {
    pub size: [u32; 2],
    pub preview: [usize; 2],
    pub bands: Vec<Band>,
    pub nodata: Option<f32>,
    pub epsg: Option<u16>,
    pub coordinates: Option<[f64; 6]>,
    pub borders: Vec<[[f32; 2]; 2]>,
    pub bounds: Option<[f64; 4]>,
    pub color: bool,
    map: Option<Map>,
    palette: Vec<[u8; 3]>,
    alpha: Option<usize>,
}

pub struct Sample {
    pub pixel: [u32; 2],
    pub location: Option<Location>,
    pub values: Vec<Option<f32>>,
}

fn position(i: usize, size: u32, preview: usize) -> u32 {
    ((i as u64 * 2 + 1) * u64::from(size) / (2 * preview as u64)) as u32
}

impl Raster {
    fn new(size: [u32; 2], count: usize, edge: usize) -> Result<Self, String> {
        if size.contains(&0) || !(1..=64).contains(&count) {
            return Err("Expected a nonempty raster with 1 to 64 bands".into());
        }
        let edge = edge.min(((8 << 20) as f64 / count as f64).sqrt() as usize);
        let reduction = (f64::from(size[0].max(size[1])) / edge as f64).max(1.);
        let preview = size.map(|n| ((f64::from(n) / reduction).round() as usize).max(1));
        let bands = (0..count)
            .map(|i| Band {
                name: format!("Band {}", i + 1),
                values: vec![f32::NAN; preview[0] * preview[1]],
                range: None,
            })
            .collect();
        Ok(Self {
            size,
            preview,
            bands,
            nodata: None,
            epsg: None,
            coordinates: None,
            borders: vec![],
            bounds: None,
            color: false,
            map: None,
            palette: vec![],
            alpha: None,
        })
    }

    fn finish(&mut self, cancel: &AtomicBool) -> Result<(), String> {
        for band in &mut self.bands {
            if cancel.load(Ordering::Relaxed) {
                return Err("Preview cancelled".into());
            }
            let mut lo = f32::INFINITY;
            let mut hi = f32::NEG_INFINITY;
            for x in &mut band.values {
                if Some(*x) == self.nodata || !x.is_finite() {
                    *x = f32::NAN;
                    continue;
                }
                lo = lo.min(*x);
                hi = hi.max(*x);
            }
            band.range = (lo <= hi).then_some([lo, hi]);
        }
        if let Some(affine) = self.coordinates {
            let map = Map::new(affine, self.epsg)?;
            self.bounds = Some(map.bounds(self.size));
            self.borders = map.outlines(self.size, cancel);
            self.map = Some(map);
        }
        Ok(())
    }

    /// The nearest preview sample at a normalized location in the image.
    pub fn sample(&self, uv: [f32; 2]) -> Sample {
        let [w, h] = self.preview;
        let x = ((uv[0] * w as f32) as usize).min(w - 1);
        let y = ((uv[1] * h as f32) as usize).min(h - 1);
        let pixel = [position(x, self.size[0], w), position(y, self.size[1], h)];
        let location = self
            .map
            .as_ref()
            .map(|map| map.location(pixel.map(|p| f64::from(p) + 0.5)));
        let values = self
            .bands
            .iter()
            .map(|b| {
                let v = b.values[y * w + x];
                v.is_finite().then_some(v)
            })
            .collect();
        Sample {
            pixel,
            location,
            values,
        }
    }

    pub fn crs(&self) -> String {
        self.epsg
            .map(|n| format!("EPSG:{n}"))
            .unwrap_or_else(|| "Unspecified CRS".into())
    }

    pub(super) fn heap_bytes(&self) -> usize {
        self.bands.capacity() * size_of::<Band>()
            + self
                .bands
                .iter()
                .map(|b| b.name.capacity() + b.values.capacity() * 4)
                .sum::<usize>()
            + self.palette.capacity() * 3
            + self.borders.capacity() * 16
            + size_of::<Self>()
    }

    fn inspect(self, title: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
        let mut doc = Report::new(title);
        doc.summary = format!(
            "{} × {} · {} bands · {}",
            self.size[0],
            self.size[1],
            self.bands.len(),
            self.crs()
        );
        if let Some([left, bottom, right, top]) = self.bounds {
            doc.row(
                "Extent",
                format!("{left:.4}, {bottom:.4} to {right:.4}, {top:.4}"),
                "Native coordinates",
            );
        }
        for band in &self.bands {
            let range = band
                .range
                .map(|[lo, hi]| format!("{lo} – {hi}"))
                .unwrap_or_else(|| "No data".into());
            doc.row(&band.name, range, "Sample range");
        }
        if let Some(value) = self.nodata {
            doc.row("No data", value.to_string(), "");
        }
        let image = self.render(self.initial(), cancel)?;
        doc.visual = Visual::Raster(Arc::new(self));
        Ok(Inspection {
            report: doc,
            image: Some(image),
        })
    }
}

pub(super) fn read(
    file: &mut File,
    tag: &str,
    strip: bool,
    cancel: &AtomicBool,
) -> Result<Inspection, String> {
    let edge = if strip { 384 } else { 1280 };
    let (title, mut raster) = match tag {
        "srtm" => ("SRTM elevation", grids::srtm(file, edge, cancel)?),
        "arcgrid" => ("ASCII raster", grids::ascii(file, edge, cancel)?),
        "geotiff" => ("GeoTIFF", tiff::native(file, edge, cancel)?),
        _ => ("GDAL raster", gdal::read(file, tag, edge, cancel)?),
    };
    raster.finish(cancel)?;
    raster.inspect(title, cancel)
}
