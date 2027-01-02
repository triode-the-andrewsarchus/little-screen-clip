use super::*;
use little_clip_core::geography::{Document, Kind, basemap::wrap_lon};
pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    let Input {
        entry,
        file,
        cancel,
        ..
    } = input;
    if input.family == Category::RasterMap {
        let header =
            clip_file_formats::inspection::raster_gis::metadata(file, &entry.path, cancel)?;
        out.dimensions(header.size[0], header.size[1]);
        out.number(Field::Bands, header.bands);
        if let Some(epsg) = header.epsg {
            out.text(Field::Crs, format!("EPSG:{epsg}"));
        }
        return Ok(());
    }
    let document = Document::from_desktop_handoff(&entry.path, file, cancel)?;
    if !document.source_epsg.is_empty() {
        out.text(
            Field::Crs,
            document
                .source_epsg
                .iter()
                .take(40)
                .map(|n| format!("EPSG:{n}"))
                .collect::<Vec<_>>()
                .join(", "),
        );
    } else if matches!(
        input.ext,
        "fit" | "gpx" | "tcx" | "kml" | "kmz" | "osm" | "geojson" | "json"
    ) {
        out.text(Field::Crs, "WGS 84");
    }
    if let Some(range) = document.recorded_range() {
        out.range(range);
    }
    if let Some([west, south, east, north]) = document.geographic_bounds {
        let lat = south.midpoint(north);
        let lon = wrap_lon(west.midpoint(east));
        out.measurement(Field::Latitude, lat, format!("{lat:.5}°"));
        out.measurement(Field::Longitude, lon, format!("{lon:.5}°"));
        for (key, value) in [
            (Field::South, south),
            (Field::North, north),
            (Field::West, wrap_lon(west)),
            (Field::East, wrap_lon(east)),
        ] {
            out.measurement(key, value, format!("{value:.5}°"));
        }
    }
    if input.family == Category::Gps {
        track(&document, out);
    }
    // A point map has no path length. Keep a genuine zero-length line
    // distinct from a map without any lines or polygon boundaries.
    if let Some(distance) = document
        .features
        .iter()
        .filter(|f| matches!(f.kind, Kind::Line | Kind::Polygon))
        .map(|f| f.distance_m)
        .reduce(|total, d| total + d)
    {
        out.measurement(
            Field::Distance,
            distance,
            format!("{:.2} km", distance / 1000.0),
        );
    }
    out.number(Field::Positions, document.points);
    out.number(Field::Shapes, document.shape_count());
    if !document.layers.is_empty() {
        out.number(Field::Layers, document.layers.len());
    }
    Ok(())
}

fn track(doc: &Document, out: &mut Summary) {
    let t = &doc.track;
    let metrics = &t.sensors;
    let paths = doc
        .features
        .iter()
        .filter(|f| f.kind == Kind::Line)
        .flat_map(|f| &f.paths);
    let mut points = paths.flatten();
    if let Some(start) = points.next() {
        let end = points.next_back().unwrap_or(start);
        nearby([start.point.lat, start.point.lon], Field::StartPlace, out);
        nearby([end.point.lat, end.point.lon], Field::EndPlace, out);
    }
    let bounds = doc
        .features
        .iter()
        .filter(|f| f.kind == Kind::Line)
        .filter_map(|f| f.elevation)
        .reduce(|[a, b], [lo, hi]| [a.min(lo), b.max(hi)]);
    if let Some([lo, hi]) = bounds {
        out.measurement(Field::MinElevation, lo, format!("{lo:.1} m"));
        out.measurement(Field::MaxElevation, hi, format!("{hi:.1} m"));
    }
    if let Some([up, down]) = t.climb {
        out.measurement(Field::Ascent, up, format!("{up:.1} m"));
        out.measurement(Field::Descent, down, format!("{down:.1} m"));
    }
    if let Some(seconds) = t.moving_seconds() {
        let estimate = if metrics.moving_seconds.sum().is_none() {
            "≈"
        } else {
            ""
        };
        let seconds = seconds.round() as u64;
        out.amount(
            Field::MovingTime,
            seconds,
            format!("{estimate}{}:{:02}", seconds / 60, seconds % 60),
        );
    }
    if let Some(mean) = t.mean_mps().filter(|s| *s > 0.) {
        let pace = (1000. / mean).round() as u64;
        out.amount(Field::Pace, pace, format!("{}:{:02}", pace / 60, pace % 60));
    }
    out.text(Field::Sport, metrics.sports.join(", "));
    for (key, value, unit) in [
        (Field::MeanSpeed, t.mean_mps().map(|v| v * 3.6), "km/h"),
        (Field::TopSpeed, t.max_mps().map(|v| v * 3.6), "km/h"),
        (Field::MeanHeart, metrics.heart.mean(), "bpm"),
        (Field::MaxHeart, metrics.heart.maximum(), "bpm"),
        (Field::MeanCadence, metrics.cadence.mean(), "/min"),
        (Field::MeanPower, metrics.power.mean(), "W"),
        (Field::Calories, metrics.calories.sum(), "kcal"),
    ] {
        if let Some(n) = value {
            out.measurement(key, n, format!("{n:.1} {unit}"));
        }
    }
}
