//! Use source sizes and the viewer's default dataset, never a reduced preview.
mod dicom;
mod sky;
use super::*;
use clip_file_formats::inspection::{arrays, astronomy};
use little_clip_core::kernel_interface::DocumentResources;

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let ext = little_clip_core::file_format::inspection_extension(&input.entry.path)
        .or_else(|| lowercase_extension(&input.entry.path))
        .unwrap_or_default();
    match input.family {
        Category::Medical => volume(input.file, &ext, None, input.cancel, input.choices, out),
        Category::Sensor => recording(input.file, &ext, input.cancel, out),
        Category::Optical => optical(input.file, &ext, input.entry.size_bytes, out),
        Category::Astronomy => observation(input.file, &ext, input.cancel, out),
        Category::Array
            if matches!(
                input.entry.name.as_str(),
                "zarr.json" | ".zarray" | ".zgroup"
            ) =>
        {
            standalone(input.file, out)
        }
        _ => datasets(input.file, &ext, None, input.cancel, out),
    }
}

pub(super) fn datasets(
    file: &File,
    ext: &str,
    root: Option<&DocumentResources>,
    cancel: &AtomicBool,
    out: &mut Summary,
) -> Result<(), String> {
    let (items, limited) = arrays::catalog(file, ext, root, cancel)?;
    if !limited {
        out.number(Field::Datasets, items.len());
        if ext == "mat"
            && items
                .iter()
                .all(|d| !d.name.trim_start_matches('/').contains('/'))
        {
            out.number(Field::Variables, items.len());
        }
        if let Some(total) = items
            .iter()
            .try_fold(0u64, |n, d| n.checked_add(d.payload_bytes()?))
        {
            out.bytes(Field::ArrayBytes, total);
        }
    }
    let Some(first) = items.first() else {
        return Ok(());
    };
    if let Some(forecast) = &first.weather {
        if let Ok(t) = chrono::NaiveDateTime::parse_from_str(&forecast.time, "%Y%m%d %H%M UTC") {
            out.timestamp(Field::Forecast, t.and_utc());
        }
        out.text(Field::Variable, &forecast.variable);
        // Pressure values sort numerically within their level system.
        if let Some(("isobaricInhPa", value)) = forecast.level.rsplit_once(' ')
            && let Ok(hpa) = value.parse::<f64>()
        {
            out.measurement(Field::Level, hpa, format!("{hpa} hPa"));
        } else {
            out.text(Field::Level, &forecast.level);
        }
        if let [height, width] = first.shape.as_slice() {
            out.number(Field::Width, *width);
            out.number(Field::Height, *height);
        }
    } else {
        out.shape(&first.shape);
        out.number(Field::Rank, first.shape.len());
        out.text(Field::Dtype, &first.dtype);
        out.text(
            Field::DatasetNames,
            items
                .iter()
                .take(20)
                .map(|item| item.name.as_str())
                .collect::<Vec<_>>()
                .join(", "),
        );
        out.text(Field::Units, &first.units);
        out.text(Field::Compression, &first.compression);
        axes(out, &first.shape, first.axes.iter().map(String::as_str));
        coverage(out, &first.coverage);
    }
    Ok(())
}

fn axes<'a>(out: &mut Summary, shape: &[usize], names: impl Iterator<Item = &'a str>) {
    let axes: Vec<_> = names.take(shape.len()).collect();
    if let Some(i) = axes.iter().position(|n| n.eq_ignore_ascii_case("time")) {
        out.number(Field::TimeSteps, shape[i]);
    }
    if axes.iter().any(|s| !s.is_empty() && !s.starts_with("dim ")) {
        out.text(Field::AxisNames, axes.join(", "));
    }
}

fn coverage(out: &mut Summary, attrs: &std::collections::BTreeMap<String, String>) {
    for (field, key) in [
        (Field::TrackStart, "time_coverage_start"),
        (Field::TrackEnd, "time_coverage_end"),
    ] {
        if let Some(value) = attrs.get(key) {
            out.recorded(field, value);
        }
    }
    for (field, key, range) in [
        (Field::South, "geospatial_lat_min", -90.0..=90.),
        (Field::North, "geospatial_lat_max", -90.0..=90.),
        (Field::West, "geospatial_lon_min", -180.0..=360.),
        (Field::East, "geospatial_lon_max", -180.0..=360.),
    ] {
        if let Some(v) = attrs
            .get(key)
            .and_then(|s| s.parse::<f64>().ok())
            .filter(|n| range.contains(n))
        {
            out.measurement(field, v, format!("{v:.5}°"));
        }
    }
}

// A loose JSON marker grants no access to adjacent files.
fn standalone(file: &File, out: &mut Summary) -> Result<(), String> {
    let meta: serde_json::Value =
        serde_json::from_slice(&prefix(file, 256 << 10)?).map_err(|e| e.to_string())?;
    if let Some(axes) = meta["shape"].as_array().filter(|s| s.len() <= 32)
        && let Some(shape) = axes
            .iter()
            .map(|n| usize::try_from(n.as_u64()?).ok())
            .collect::<Option<Vec<_>>>()
    {
        out.shape(&shape);
        out.number(Field::Rank, shape.len());
        out.number(Field::Datasets, 1);
        zarr_properties(out, &meta, &shape);
        if let Some(dtype) = meta["dtype"]
            .as_str()
            .or_else(|| meta["data_type"].as_str())
        {
            out.text(Field::Dtype, dtype);
        }
    }
    Ok(())
}

fn zarr_properties(out: &mut Summary, meta: &serde_json::Value, shape: &[usize]) {
    let attrs = &meta["attributes"];
    coverage(out, &arrays::coverage(attrs));
    if let Some(units) = attrs["units"].as_str() {
        out.text(Field::Units, units);
    }
    if let Some(names) = meta["dimension_names"]
        .as_array()
        .or_else(|| attrs["_ARRAY_DIMENSIONS"].as_array())
    {
        axes(out, shape, names.iter().map(|n| n.as_str().unwrap_or("")));
    }
    if let Some(v) = meta.get("compressor") {
        if let Some(name) = v["id"].as_str() {
            out.text(Field::Compression, name);
        } else if v.is_null() {
            out.text(Field::Compression, "None");
        }
    } else if let Some(codecs) = meta["codecs"].as_array() {
        let names = codecs
            .iter()
            .filter_map(|c| c["name"].as_str())
            .filter(|s| *s != "bytes" && *s != "transpose");
        out.text(Field::Compression, list(names));
    }
}

fn observation(
    file: &File,
    ext: &str,
    cancel: &AtomicBool,
    out: &mut Summary,
) -> Result<(), String> {
    let (report, size) = astronomy::headers(file, ext, cancel)?;
    if let Some([w, h]) = size {
        out.number(Field::Width, w);
        out.number(Field::Height, h);
    }
    sky::fields(&report, out);
    Ok(())
}

fn optical(file: &mut File, ext: &str, length: u64, out: &mut Summary) -> Result<(), String> {
    use clip_optics::{
        archive::{
            self, Media,
            bundle::{self, Role, Storage},
        },
        polarimetry::capture::Manifest,
    };
    let media = Media::for_extension(ext).ok_or("Unknown optics file")?;
    out.text(Field::OpticKind, media.details().0);
    let pitch = match media {
        Media::Capture => {
            let (capture, _) = Manifest::inspect(file, length)?;
            let exposures = capture.exposures.iter().flatten();
            if let Some([w, h]) = exposures.clone().next().map(|e| e.size) {
                out.dimensions(w, h);
            }
            out.number(Field::Exposures, exposures.count());
            Some(capture.options.pitch_um)
        }
        Media::Bench => {
            let entries = bundle::inspect(file, length)?;
            if let Some([w, h]) = entries
                .iter()
                .filter(|e| e.role != Role::Preview)
                .find_map(|e| match e.storage {
                    Storage::Rgba { size } | Storage::Native { size, .. } => Some(size),
                    _ => None,
                })
            {
                out.dimensions(w, h);
            }
            None
        }
        Media::Mask => None,
        _ => {
            let (header, _) = archive::prefix(&prefix(file, archive::MAX_PREFIX)?, length)?;
            out.dimensions(header.width, header.height);
            if let Some(nm) = header.wavelength_nm {
                out.measurement(Field::Wavelength, nm, format!("{nm} nm"));
            }
            header.pitch_mm.map(|p| p * 1000.)
        }
    };
    if let Some(um) = pitch.filter(|p| *p > 0.) {
        out.measurement(Field::Pitch, um, format!("{um:.4} µm"));
    }
    Ok(())
}

pub(super) fn volume(
    file: &mut File,
    ext: &str,
    root: Option<&DocumentResources>,
    token: &AtomicBool,
    choices: &Choices,
    out: &mut Summary,
) -> Result<(), String> {
    let geometry = if ext == "dcm" {
        dicom::read(file, root, token, choices, out)?
    } else {
        clip_file_formats::inspection::medical::geometry(file, ext, root, token)?
    };
    let [w, h, z] = geometry.size;
    out.number(Field::Width, w);
    out.number(Field::Height, h);
    out.number(Field::Slices, z);
    out.number(Field::Frames, geometry.frames);
    if let Some([x, y, z]) = geometry.spacing_mm {
        out.measurement(
            Field::Spacing,
            f64::from(x) * f64::from(y) * f64::from(z),
            format!("{x:.3} × {y:.3} × {z:.3} mm"),
        );
    }
    Ok(())
}

pub(super) fn recording(
    file: &mut File,
    tag: &str,
    token: &AtomicBool,
    out: &mut Summary,
) -> Result<(), String> {
    let inv = clip_file_formats::inspection::robotics::inventory(file, tag, token)?;
    if let Some(n) = inv.topics {
        out.number(Field::Topics, n)
    }
    if let Some(n) = inv.messages {
        out.number(Field::Messages, n)
    }
    if let Some(ns) = inv.duration_ns {
        out.number(Field::Duration, ns / 1_000_000)
    }
    if let Some(ns) = inv.start_ns
        && let Some(start) = chrono::DateTime::from_timestamp(
            (ns / 1_000_000_000) as i64,
            (ns % 1_000_000_000) as u32,
        )
    {
        out.timestamp(Field::TrackStart, start);
    }
    Ok(())
}
