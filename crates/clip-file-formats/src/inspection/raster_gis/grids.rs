use super::{AtomicBool, File, Ordering, Raster, position};
use little_clip_core::{file_source::FileSource, geography::basemap};

pub(super) fn srtm(file: &mut File, edge: usize, cancel: &AtomicBool) -> Result<Raster, String> {
    let source = FileSource::capture_file(file)?;
    let (lat, lon) = source
        .path()
        .file_stem()
        .and_then(|s| s.to_str())
        .and_then(basemap::parse_hgt_name)
        .ok_or("Expected a tile name such as N37W122.hgt")?;
    let input = super::super::bytes(file, basemap::hgt::MAX_BYTES as u64)?;
    let tile =
        basemap::SrtmTile::from_hgt_bytes(lat, lon, &input).ok_or("Invalid elevation tile")?;
    let mut r = Raster::new([tile.samples as u32; 2], 1, edge)?;
    r.epsg = Some(4326);
    r.nodata = Some(-32768.);
    r.bands[0].name = "Height (m)".into();
    let dx = 1. / (tile.samples - 1) as f64;
    r.coordinates = Some([
        f64::from(lon) - dx * 0.5,
        dx,
        0.,
        f64::from(lat + 1) + dx * 0.5,
        0.,
        -dx,
    ]);
    let [w, h] = r.preview;
    for y in 0..h {
        if cancel.load(Ordering::Relaxed) {
            return Err("Preview cancelled".into());
        }
        let row = position(y, r.size[1], h) as usize * tile.samples;
        for x in 0..w {
            let index = row + position(x, r.size[0], w) as usize;
            r.bands[0].values[y * w + x] = f32::from(tile.heights[index]);
        }
    }
    Ok(r)
}

pub(super) fn ascii(file: &mut File, edge: usize, cancel: &AtomicBool) -> Result<Raster, String> {
    let data = super::super::bytes(file, 64 << 20)?;
    let mut tokens = data
        .split(u8::is_ascii_whitespace)
        .filter(|s| !s.is_empty())
        .peekable();
    let header = grid_header(&mut tokens)?;
    let mut r = empty_grid(&header, edge)?;
    let [width, height] = r.size;
    let [w, h] = r.preview;
    let mut cursor = 0;
    for y in 0..h {
        if cancel.load(Ordering::Relaxed) {
            return Err("Preview cancelled".into());
        }
        let row = position(y, height, h) * width;
        for i in 0..w {
            let index = row + position(i, width, w);
            let s = tokens
                .nth((index - cursor) as usize)
                .ok_or("Incomplete ASCII grid")?;
            r.bands[0].values[y * w + i] =
                fast_float2::parse(s).map_err(|_| "Invalid grid sample")?;
            cursor = index + 1;
        }
    }
    Ok(r)
}

type Header = std::collections::HashMap<String, f64>;

fn grid_header<'a>(
    tokens: &mut std::iter::Peekable<impl Iterator<Item = &'a [u8]>>,
) -> Result<Header, String> {
    let mut header = Header::new();
    while tokens
        .peek()
        .is_some_and(|s| s[0].is_ascii_alphabetic() && !s.eq_ignore_ascii_case(b"nan"))
    {
        let key = tokens.next().ok_or("Missing header")?;
        if key.len() > 16 || header.len() >= 10 {
            return Err("Invalid ASCII raster header".into());
        }
        let value = fast_float2::parse::<f64, _>(tokens.next().ok_or("Missing header value")?)
            .map_err(|e| e.to_string())?;
        if header
            .insert(
                std::str::from_utf8(key)
                    .map_err(|e| e.to_string())?
                    .to_ascii_lowercase(),
                value,
            )
            .is_some()
        {
            return Err("Repeated grid header".into());
        }
    }
    Ok(header)
}

pub(super) fn header_size(file: &File) -> Result<[u32; 2], String> {
    use std::os::unix::fs::FileExt;
    let mut buf = [0; 4096];
    let n = file.read_at(&mut buf, 0).map_err(|e| e.to_string())?;
    let mut tokens = buf[..n]
        .split(u8::is_ascii_whitespace)
        .filter(|s| !s.is_empty())
        .peekable();
    dimensions(&grid_header(&mut tokens)?)
}

fn dimensions(header: &Header) -> Result<[u32; 2], String> {
    let dim = |key: &str| {
        let n = *header.get(key).ok_or("Missing grid dimensions")?;
        if !(1. ..=16_777_216.).contains(&n) || n.fract() != 0. {
            return Err("Invalid grid dimensions");
        }
        Ok(n as u32)
    };
    Ok([dim("ncols")?, dim("nrows")?])
}

fn empty_grid(header: &Header, edge: usize) -> Result<Raster, String> {
    let [width, height] = dimensions(header)?;
    if u64::from(width) * u64::from(height) > 32 << 20 {
        return Err("Grid exceeds the sample budget".into());
    }
    let mut r = Raster::new([width, height], 1, edge)?;
    r.nodata = header.get("nodata_value").map(|&v| v as f32);
    r.coordinates = Some(placement(header, height)?);
    Ok(r)
}

fn placement(header: &Header, height: u32) -> Result<[f64; 6], &'static str> {
    let x = |key, center, step| {
        header
            .get(key)
            .copied()
            .or_else(|| header.get(center).map(|&v| v - step * 0.5))
            .ok_or("Missing grid origin")
    };
    let step = |key| {
        header
            .get(key)
            .or_else(|| header.get("cellsize"))
            .copied()
            .ok_or("Missing raster cell size")
    };
    let (dx, dy) = (step("dx")?, step("dy")?);
    if !(dx > 0. && dy > 0.) {
        return Err("Invalid grid spacing");
    }
    let (left, bottom) = (
        x("xllcorner", "xllcenter", dx)?,
        x("yllcorner", "yllcenter", dy)?,
    );
    Ok([left, dx, 0., bottom + f64::from(height) * dy, 0., -dy])
}
