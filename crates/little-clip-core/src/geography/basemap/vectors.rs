//! Offline basemap vectors and their compact cache loaders.

use super::storage;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// One major city from Natural Earth Populated Places (`POP_MAX >= 250,000`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CityPoint {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    pub pop_max: u64,
}

/// One Natural Earth Admin 0 (country) or Admin 1 (state/province) boundary polyline.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BorderLine {
    /// True when Natural Earth `FEATURECLA` marks the segment as disputed/indefinite/lease.
    pub disputed: bool,
    /// Polyline vertices `[lon, lat]` in degrees.
    pub points: Vec<[f32; 2]>,
}

/// One GSHHG coastline or lake outline polygon.
#[derive(Clone, Debug)]
pub struct WaterPolygon {
    /// GSHHG level: 1 = land/coastline, 2 = lake, 3 = island-in-lake, 4 = pond.
    pub level: u8,
    /// Bounding box `[min_lon, min_lat, max_lon, max_lat]` in degrees.
    pub bounds: [f32; 4],
    /// Closed ring vertices `[lon, lat]` in degrees.
    pub points: Vec<[f32; 2]>,
}

/// One Natural Earth 1:10m road polyline.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RoadLine {
    /// True for major highways / motorways / beltways.
    pub major: bool,
    /// Bounding box `[min_lon, min_lat, max_lon, max_lat]` in degrees.
    pub bounds: [f32; 4],
    pub points: Vec<[f32; 2]>,
}

/// One Natural Earth 1:10m inland lake / reservoir outline.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct LakePolygon {
    #[serde(default)]
    pub holes: Vec<Vec<[f32; 2]>>,
    /// Bounding box `[min_lon, min_lat, max_lon, max_lat]` in degrees.
    pub bounds: [f32; 4],
    pub points: Vec<[f32; 2]>,
}

fn features(bytes: &[u8], dataset: &str) -> Result<Vec<serde_json::Value>, String> {
    let mut root: serde_json::Value = serde_json::from_slice(bytes)
        .map_err(|error| format!("Invalid {} GeoJSON: {error}", dataset.to_ascii_lowercase()))?;
    match root.get_mut("features").map(serde_json::Value::take) {
        Some(serde_json::Value::Array(features)) => Ok(features),
        _ => Err(format!("{dataset} GeoJSON missing features array")),
    }
}

fn point(value: &serde_json::Value) -> Option<[f32; 2]> {
    let coords = value.as_array()?;
    Some([
        coords.first()?.as_f64()? as f32,
        coords.get(1)?.as_f64()? as f32,
    ])
}

fn sampled_points(ring: &[serde_json::Value], target: usize) -> Vec<[f32; 2]> {
    let step = (ring.len() / target).max(1);
    let mut points = Vec::with_capacity((ring.len() / step).min(target) + 1);
    points.extend(ring.iter().enumerate().filter_map(|(index, value)| {
        if index % step != 0 && index + 1 != ring.len() {
            return None;
        }
        point(value)
    }));
    points
}

fn point_bounds(points: &[[f32; 2]]) -> [f32; 4] {
    points
        .iter()
        .fold([180.0, 90.0, -180.0, -90.0], |b, &[lon, lat]| {
            [b[0].min(lon), b[1].min(lat), b[2].max(lon), b[3].max(lat)]
        })
}

fn geometry_parts(
    feature: &serde_json::Value,
    single: &str,
    multi: &str,
    mut visit: impl FnMut(&[serde_json::Value]),
) {
    let Some(geometry) = feature.get("geometry") else {
        return;
    };
    let Some(coords) = geometry
        .get("coordinates")
        .and_then(|value| value.as_array())
    else {
        return;
    };
    match geometry.get("type").and_then(|value| value.as_str()) {
        Some(kind) if kind == single => visit(coords),
        Some(kind) if kind == multi => {
            for part in coords.iter().filter_map(|value| value.as_array()) {
                visit(part);
            }
        }
        _ => {}
    }
}

/// Parses Natural Earth Populated Places GeoJSON, sorted descending by `POP_MAX`
/// so largest visible cities are labeled first at every zoom level.
pub fn parse_cities_geojson(bytes: &[u8]) -> Result<Vec<CityPoint>, String> {
    let features = features(bytes, "Cities")?;
    let mut cities = Vec::new();
    for feat in features {
        let props = feat.get("properties").and_then(|v| v.as_object());
        let coords = feat
            .get("geometry")
            .and_then(|g| g.get("coordinates"))
            .and_then(|c| c.as_array());
        let (Some(props), Some(coords)) = (props, coords) else {
            continue;
        };
        if coords.len() < 2 {
            continue;
        }
        let pop_max = props
            .get("POP_MAX")
            .or_else(|| props.get("pop_max"))
            .and_then(|v| v.as_u64().or_else(|| v.as_f64().map(|f| f as u64)))
            .unwrap_or(0);
        let name = props
            .get("NAME")
            .or_else(|| props.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .trim()
            .to_string();
        if name.is_empty() {
            continue;
        }
        let (Some(lon), Some(lat)) = (coords[0].as_f64(), coords[1].as_f64()) else {
            continue;
        };
        cities.push(CityPoint {
            name,
            lat,
            lon,
            pop_max,
        });
    }
    cities.sort_by_key(|city| std::cmp::Reverse(city.pop_max));
    Ok(cities)
}

/// Parses a GMT GSHHG binary `.b` shoreline/lake file (44-byte big-endian header per polygon).
pub fn parse_gshhg_b(bytes: &[u8], max_polygons: usize) -> Vec<WaterPolygon> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos + 44 <= bytes.len() && out.len() < max_polygons {
        let _id = i32::from_be_bytes(bytes[pos..pos + 4].try_into().unwrap());
        let Ok(n) = usize::try_from(i32::from_be_bytes(
            bytes[pos + 4..pos + 8].try_into().unwrap(),
        )) else {
            break;
        };
        let flag = i32::from_be_bytes(bytes[pos + 8..pos + 12].try_into().unwrap()) as u32;
        let west = i32::from_be_bytes(bytes[pos + 12..pos + 16].try_into().unwrap()) as f32 * 1e-6;
        let east = i32::from_be_bytes(bytes[pos + 16..pos + 20].try_into().unwrap()) as f32 * 1e-6;
        let south = i32::from_be_bytes(bytes[pos + 20..pos + 24].try_into().unwrap()) as f32 * 1e-6;
        let north = i32::from_be_bytes(bytes[pos + 24..pos + 28].try_into().unwrap()) as f32 * 1e-6;
        pos += 44;
        let Some(needed) = n.checked_mul(8) else {
            break;
        };
        let Some(end) = pos.checked_add(needed) else {
            break;
        };
        if n == 0 || end > bytes.len() {
            break;
        }
        let level = (flag & 0xff) as u8;
        let step = (n / 512).max(1);
        let mut points = Vec::with_capacity((n / step).min(512) + 1);
        for i in (0..n).step_by(step) {
            let p = pos + i * 8;
            let raw_lon = i32::from_be_bytes(bytes[p..p + 4].try_into().unwrap()) as f32 * 1e-6;
            let lon = if raw_lon > 180.0 {
                raw_lon - 360.0
            } else {
                raw_lon
            };
            let lat = i32::from_be_bytes(bytes[p + 4..p + 8].try_into().unwrap()) as f32 * 1e-6;
            points.push([lon, lat]);
        }
        pos += needed;
        if points.len() >= 3 {
            out.push(WaterPolygon {
                level,
                bounds: [west, south, east, north],
                points,
            });
        }
    }
    out
}

pub(super) fn find_gshhg_file(dir: &Path) -> Option<PathBuf> {
    for name in [
        "gshhs_i.b",
        "gshhs_l.b",
        "gshhs_c.b",
        "gshhg/gshhs_i.b",
        "gshhg/gshhs_l.b",
        "gshhg/gshhs_c.b",
    ] {
        let p = dir.join(name);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

fn read_compact<T: serde::de::DeserializeOwned>(path: &Path) -> Option<Vec<T>> {
    serde_json::from_slice(&storage::read(path).ok()?).ok()
}

fn load_vectors<T: Serialize + serde::de::DeserializeOwned>(
    dir: &Path,
    compact_name: &str,
    raw_name: &str,
    parse: impl FnOnce(&[u8]) -> Result<Vec<T>, String>,
) -> Option<Vec<T>> {
    let compact = dir.join(compact_name);
    if let Some(vectors) = read_compact(&compact) {
        return Some(vectors);
    }
    let vectors = parse(&storage::read(dir.join(raw_name)).ok()?).ok()?;
    if let Ok(encoded) = serde_json::to_vec(&vectors) {
        let _ = storage::write(&compact, encoded);
    }
    Some(vectors)
}

pub(super) fn load_cities_from_dir(dir: &Path) -> Vec<CityPoint> {
    load_vectors(
        dir,
        "cities_all.json",
        "ne_10m_populated_places_simple.geojson",
        parse_cities_geojson,
    )
    .or_else(|| read_compact(&dir.join("cities_250k.json")))
    .unwrap_or_default()
}

/// Parses Natural Earth 1:10m Admin 0 / Admin 1 boundary lines GeoJSON into compact polylines,
/// flagging disputed/indefinite/lease boundaries for distinct styling.
pub fn parse_borders_geojson(bytes: &[u8]) -> Result<Vec<BorderLine>, String> {
    let features = features(bytes, "Borders")?;
    let mut lines = Vec::new();
    for feat in features {
        let props = feat.get("properties").and_then(|v| v.as_object());
        let featurecla = props
            .and_then(|p| p.get("FEATURECLA").or_else(|| p.get("featurecla")))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let disputed = featurecla.contains("disput")
            || featurecla.contains("indefin")
            || featurecla.contains("claim")
            || featurecla.contains("lease");
        geometry_parts(&feat, "LineString", "MultiLineString", |ring| {
            let points = sampled_points(ring, 256);
            if points.len() >= 2 {
                lines.push(BorderLine { disputed, points });
            }
        });
    }
    Ok(lines)
}

pub(super) fn load_borders_from_dir(
    dir: &Path,
    compact_name: &str,
    raw_name: &str,
) -> Vec<BorderLine> {
    load_vectors(dir, compact_name, raw_name, parse_borders_geojson).unwrap_or_default()
}

/// Parses Natural Earth 1:10m roads GeoJSON into compact polylines with bounding boxes.
pub fn parse_roads_geojson(bytes: &[u8]) -> Result<Vec<RoadLine>, String> {
    let features = features(bytes, "Roads")?;
    let mut roads = Vec::new();
    for feat in features {
        let props = feat.get("properties").and_then(|v| v.as_object());
        let kind = props
            .and_then(|p| p.get("type").or_else(|| p.get("TYPE")))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        let major = kind.contains("major") || kind.contains("beltway") || kind.contains("motorway");
        geometry_parts(&feat, "LineString", "MultiLineString", |ring| {
            let points = sampled_points(ring, 64);
            if points.len() >= 2 {
                roads.push(RoadLine {
                    major,
                    bounds: point_bounds(&points),
                    points,
                });
            }
        });
    }
    Ok(roads)
}

pub(super) fn load_roads_from_dir(dir: &Path) -> Vec<RoadLine> {
    load_vectors(
        dir,
        "roads_10m.json",
        "ne_10m_roads.geojson",
        parse_roads_geojson,
    )
    .unwrap_or_default()
}

/// Parses Natural Earth 1:10m lakes GeoJSON into compact polygons with bounding boxes.
pub fn parse_lakes_geojson(bytes: &[u8]) -> Result<Vec<LakePolygon>, String> {
    let features = features(bytes, "Lakes")?;
    let mut lakes = Vec::new();
    for feat in features {
        geometry_parts(&feat, "Polygon", "MultiPolygon", |polygon| {
            let Some(outer) = polygon.first().and_then(|value| value.as_array()) else {
                return;
            };
            let points = sampled_points(outer, 128);
            if points.len() < 3 {
                return;
            }
            let holes = polygon
                .iter()
                .skip(1)
                .filter_map(|value| value.as_array())
                .map(|ring| ring.iter().filter_map(point).collect::<Vec<_>>())
                .filter(|ring| ring.len() >= 3)
                .collect();
            lakes.push(LakePolygon {
                bounds: point_bounds(&points),
                points,
                holes,
            });
        });
    }
    Ok(lakes)
}

pub(super) fn load_lakes_from_dir(dir: &Path) -> Vec<LakePolygon> {
    load_vectors(
        dir,
        "lakes_10m_v2.json",
        "ne_10m_lakes.geojson",
        parse_lakes_geojson,
    )
    .unwrap_or_default()
}
