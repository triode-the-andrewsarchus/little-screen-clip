use super::*;
use little_clip_core::gallery_image::metadata::{self, Capture};

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let entry = input.entry;
    let (meta, mut capture) =
        metadata::probe_with_capture(&entry.path, entry.revision, input.cancel)?;
    let (w, h) = if (5..=8).contains(&meta.orientation) {
        (meta.height, meta.width)
    } else {
        (meta.width, meta.height)
    };
    out.dimensions(w, h);
    if w > 0 && h > 0 {
        let density = entry.size_bytes as f64 * 8. / (w as f64 * h as f64);
        out.measurement(Field::Density, density, format!("{density:.3} bpp"));
    }
    let data = prefix(input.file, 256 << 10)?;
    capture.embedded(&data);
    exposure(&capture, out);
    labels(&capture, out);
    place(&capture, meta.location, out);
    texture(&capture, &entry.path, out);
    let scale = if capture.number("ResolutionUnit") == Some(3.) {
        2.54
    } else {
        1.
    };
    if capture.number("ResolutionUnit") != Some(1.)
        && let Some(x) = capture.number("XResolution")
    {
        print_size(
            out,
            w,
            h,
            x * scale,
            capture.number("YResolution").unwrap_or(x) * scale,
        );
    }
    if let Some(alpha) = capture.get("Alpha") {
        out.flag(Field::Alpha, alpha == "Yes")
    }
    super::raster::read(&input, &data, out);
    Ok(())
}

pub(super) fn print_size(out: &mut Summary, width: u32, height: u32, x: f64, y: f64) {
    if !(x > 0. && y > 0.) {
        return;
    }
    let w = 25.4 * width as f64 / x;
    let h = 25.4 * height as f64 / y;
    let dpi = if (x - y).abs() < 0.01 {
        format!("{x:.1}")
    } else {
        format!("{x:.1} × {y:.1}")
    };
    out.measurement(Field::Dpi, x, dpi);
    out.measurement(Field::PrintSize, w * h, format!("{w:.1} × {h:.1} mm"));
}

fn exposure(tags: &Capture, out: &mut Summary) {
    for (field, name, unit) in [
        (Field::Focal, "FocalLength", " mm"),
        (Field::Focal35, "FocalLengthIn35mmFormat", " mm"),
        (Field::Kelvin, "ColorTemperature", " K"),
        (Field::Iso, "ISO", ""),
        (Field::FocusDistance, "SubjectDistance", " m"),
        (Field::DynamicRange, "DynamicRange", " EV"),
        (Field::Lux, "Illuminance", " lx"),
        (Field::PeakLight, "Luminance", " cd/m²"),
        (Field::WhiteLight, "WhiteLuminance", " cd/m²"),
    ] {
        if let Some(v) = tags.number(name).filter(|v| *v > 0.) {
            out.measurement(field, v, format!("{v}{unit}"))
        }
    }
    for (field, key) in [
        (Field::ColorDepth, "BitsPerSample"),
        (Field::Channels, "SamplesPerPixel"),
        (Field::Parts, "Parts"),
    ] {
        if let Some(n) = tags
            .get(key)
            .and_then(|s| s.parse::<u32>().ok())
            .filter(|v| *v > 0)
        {
            out.number(field, n)
        }
    }
    if let Some(v) = tags.number("ExposureTime").filter(|v| *v > 0.) {
        let inv = v.recip();
        let text = if inv >= 2. && (inv - inv.round()).abs() < 0.001 {
            format!("1/{inv:.0} s")
        } else {
            format!("{v} s")
        };
        out.measurement(Field::Exposure, v, text);
    }
    if let Some(v) = tags.number("FNumber").filter(|v| *v > 0.) {
        out.measurement(Field::Aperture, v, format!("f/{v}"))
    }
    if let Some(v) = tags.number("ExposureCompensation") {
        out.measurement(Field::Bias, v, format!("{v:+.2} EV"))
    }
    if let Some(v) = tags.get("Flash").and_then(|s| s.parse::<u32>().ok()) {
        out.flag(Field::Flash, v & 1 == 1)
    }
    if let Some(v) = tags.number("Rating").filter(|v| (0.0..=5.0).contains(v)) {
        out.measurement(Field::Rating, v, v.to_string())
    }
}

fn labels(tags: &Capture, out: &mut Summary) {
    for (field, key) in [
        (Field::Make, "Make"),
        (Field::ChannelNames, "ChannelNames"),
        (Field::Compression, "Compression"),
        (Field::ColorLabel, "Label"),
        (Field::Creator, "Artist"),
        (Field::Copyright, "Copyright"),
        (Field::SavedWith, "Software"),
        (Field::Projection, "ProjectionType"),
    ] {
        if let Some(v) = tags.get(key) {
            out.text(field, v)
        }
    }
    for (field, key, other) in [
        (Field::Captured, "DateTimeOriginal", "DateTime"),
        (Field::Camera, "Model", "Make"),
        (Field::Lens, "LensModel", "LensID"),
    ] {
        if let Some(v) = tags.get(key).or_else(|| tags.get(other)) {
            out.text(field, v)
        }
    }
    for (field, key, names) in [
        (
            Field::Program,
            "ExposureProgram",
            &[
                "Undefined",
                "Manual",
                "Program",
                "Aperture priority",
                "Shutter priority",
                "Creative",
                "Action",
                "Portrait",
                "Landscape",
            ][..],
        ),
        (
            Field::Metering,
            "MeteringMode",
            &[
                "Unknown",
                "Average",
                "Center weighted",
                "Spot",
                "Multi-spot",
                "Pattern",
                "Partial",
            ],
        ),
        (Field::Balance, "WhiteBalance", &["Auto", "Manual"]),
        (Field::ColorSpace, "ColorSpace", &["", "sRGB", "Adobe RGB"]),
    ] {
        if let Some(v) = tags.get(key) {
            out.text(
                field,
                v.parse::<usize>()
                    .ok()
                    .and_then(|i| names.get(i))
                    .copied()
                    .unwrap_or(v),
            )
        }
    }
}

// The bundled gazetteer is a point index, not a boundary lookup. Preserve
// explicit locality tags; label the nearby fallback so it cannot imply an address.
fn place(tags: &Capture, location: Option<[f64; 2]>, out: &mut Summary) {
    out.flag(Field::HasGps, location.is_some());
    if let Some([lat, lon]) = location {
        out.measurement(Field::Latitude, lat, format!("{lat:.5}°"));
        out.measurement(Field::Longitude, lon, format!("{lon:.5}°"));
        if tags.get("City").is_none() {
            super::super::nearby([lat, lon], Field::City, out);
        }
    }
    for (field, name) in [
        (Field::City, "City"),
        (Field::Region, "State"),
        (Field::Country, "Country"),
    ] {
        if let Some(v) = tags.get(name) {
            out.text(field, v)
        }
    }
    if let Some(v) = tags.number("GPSAltitude") {
        out.measurement(Field::Altitude, v, format!("{v:.1} m"))
    }
}

pub(super) fn texture(tags: &Capture, path: &std::path::Path, out: &mut Summary) {
    use std::sync::LazyLock;
    static ROLES: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(
        r"(?i)(?:^|[._ -])(albedo|basecolor|diffuse|normal(?:dx|gl)?|roughness|metallic|height|displacement|ao|occlusion|orm|rma|emissive|lightmap)$"
    ).unwrap()
    });
    let suffix = path
        .file_stem()
        .and_then(|v| v.to_str())
        .and_then(|v| ROLES.captures(v))
        .map(|c| c[1].to_ascii_lowercase());
    match suffix.as_deref() {
        Some("orm") => out.text(Field::Packing, "R AO · G roughness · B metallic (name)"),
        Some("rma") => out.text(Field::Packing, "R roughness · G metallic · B AO (name)"),
        Some("normaldx") => out.text(Field::Tangent, "DirectX Y− (name)"),
        Some("normalgl") => out.text(Field::Tangent, "OpenGL Y+ (name)"),
        _ => {}
    }
    if let Some(role) = suffix {
        out.text(Field::TextureRole, format!("{role} (name)"))
    }
    for (field, name) in [
        (Field::Tileable, "Tileable"),
        (Field::Packing, "ChannelPacking"),
        (Field::TextureRole, "TextureType"),
        (Field::Tangent, "NormalMapFormat"),
    ] {
        if let Some(v) = tags.get(name) {
            out.text(field, v)
        }
    }
    for (field, name) in [
        (Field::SunElevation, "LightElevation"),
        (Field::SunAzimuth, "LightAzimuth"),
    ] {
        if let Some(v) = tags.number(name) {
            out.measurement(field, v, format!("{v:.2}°"))
        }
    }
}
