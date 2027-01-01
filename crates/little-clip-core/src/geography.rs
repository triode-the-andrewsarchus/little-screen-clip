//! Bounded WGS84 geometry and offline map/profile preparation.
mod activity;
pub mod basemap;
pub use activity::{Readings, Sensors, TrackStats};
mod fit;
pub use fit::{ActivityMetric, ActivityPlot};
mod geojson;
mod gis;
mod kml;
pub mod places;
mod poi;
pub mod preview;
mod radiacode;
mod tcx;
pub mod trajectory;
pub mod units;
use chrono::{DateTime, Utc};
use roxmltree::{Document as Xml, Node};
use std::sync::atomic::AtomicBool;

/// Maximum encoded geographic document size.
pub const MAX_BYTES: usize = 16 * 1024 * 1024;
/// Astronomical unit in kilometers.
pub const AU_KM: f64 = 149_597_870.7;
const MAX_POINTS: usize = 200_000;
const MAX_PATHS: usize = 4096;
const DRAW_POINTS: usize = 8192;
/// A geographic shape, without inferring a navigable road or terrain.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// Independent locations.
    Point,
    /// Ordered line paths with explicit segment breaks.
    Line,
    /// Closed surface boundaries, with separate outer and inner rings.
    Polygon,
    /// An unplaced shape whose source attributes remain inspectable.
    Empty,
}
/// One supplied WGS84 position.
#[derive(Clone, Debug)]
pub struct Point {
    /// Longitude in degrees.
    pub lon: f64,
    /// Latitude in degrees.
    pub lat: f64,
    /// Supplied elevation in meters, not inferred terrain height.
    pub elevation: Option<f64>,
    /// Original supplied time, without assuming a missing time zone.
    pub time: String,
    /// Measurements supplied by a RadiaCode track.
    pub radiation: Option<RadiationReading>,
}
impl Point {
    /// A supplied instant with an explicit offset. Local wall times remain display text.
    pub fn instant(&self) -> Option<DateTime<Utc>> {
        parse_instant(&self.time)
    }
}
fn parse_instant(text: &str) -> Option<DateTime<Utc>> {
    // RFC 3339 uses -00:00 to describe a known UTC instant with an unknown local offset.
    DateTime::parse_from_rfc3339(text)
        .ok()
        .map(|time| time.to_utc())
}
/// Measurements at one recorded position.
#[derive(Clone, Copy, Debug)]
pub struct RadiationReading {
    /// Reported dose rate in µSv/h, using RadiaCode's unit conversion.
    pub dose_rate_usv_h: Option<f64>,
    /// Counts per second.
    pub count_rate_cps: Option<f64>,
    /// Reported GPS accuracy in meters.
    pub accuracy_m: Option<f64>,
}
/// One bounded drawing sample, retaining an actual input position.
#[derive(Clone, Debug)]
pub struct Sample {
    /// Supplied position.
    pub point: Point,
    /// Offline equirectangular coordinates, north positive, in degrees.
    pub xy: [f64; 2],
    /// Cumulative spherical distance, excluding segment gaps.
    pub distance_m: f64,
    /// Elevation lines must not connect to the previous sample across missing values.
    pub profile_break: bool,
}
/// One named feature and its sampled, explicitly separated paths.
#[derive(Clone)]
pub struct Feature {
    /// Supplied name or a type-specific placeholder.
    pub name: String,
    /// Declared geometry kind.
    pub kind: Kind,
    /// Actual drawing samples; separate paths are never connected.
    pub paths: Vec<Vec<Sample>>,
    /// Number of original positions before drawing reduction.
    pub points: usize,
    /// Spherical distance over all original adjacent positions, not a road distance.
    pub distance_m: f64,
    /// Elevation extrema over all supplied readable elevations.
    pub elevation: Option<[f64; 2]>,
    /// Dose-rate extrema in µSv/h over all readable positions.
    pub dose_rate: Option<[f64; 2]>,
    /// Earliest and latest dated positions, including positions omitted from drawing.
    pub time_range: Option<[DateTime<Utc>; 2]>,
    /// Supplied text properties.
    pub properties: Vec<(String, String)>,
}
/// Prepared offline geography shared by folder previews and the viewer.
pub struct Document {
    /// Supplied document name.
    pub title: String,
    /// Explicitly dated file metadata when the source format supplies it.
    pub capture_time: Option<DateTime<Utc>>,
    /// Features in source order.
    pub features: Vec<Feature>,
    /// Source layer name and ordered feature indices for multi-layer datasets.
    pub layers: Vec<(String, Vec<usize>)>,
    /// Declared projection codes before conversion for map display.
    pub source_epsg: Vec<i32>,
    /// Sensor plots in recording order, including readings without a GPS fix.
    pub activity_plots: Vec<ActivityPlot>,
    /// Measurements over the complete recording before map sampling.
    pub track: TrackStats,
    /// Projected bounds [minimum x, minimum y, maximum x, maximum y].
    pub bounds: [f64; 4],
    /// Unwrapped WGS84 [west, south, east, north], using the same compact
    /// longitude interval as the planar preview. Includes all source positions.
    pub geographic_bounds: Option<[f64; 4]>,
    /// Actual partial-data or unsupported-data disclosures.
    pub notes: Vec<String>,
    /// Total original positions.
    pub points: usize,
    /// Number of drawing samples.
    pub samples: usize,
}
struct RawFeature {
    name: String,
    kind: Kind,
    paths: Vec<Vec<Point>>,
    properties: Vec<(String, String)>,
    time_range: Option<[DateTime<Utc>; 2]>,
}
impl Document {
    /// Earliest and latest recorded positions, or a single file-level capture instant.
    pub fn recorded_range(&self) -> Option<[DateTime<Utc>; 2]> {
        self.features
            .iter()
            .filter_map(|feature| feature.time_range)
            .reduce(|[first, last], [start, end]| [first.min(start), last.max(end)])
            .or_else(|| self.capture_time.map(|time| [time; 2]))
    }

    /// Loads a supported geographic file through a bounded, revision-checked snapshot.
    pub fn from_path(path: &std::path::Path) -> Result<Self, String> {
        Self::from_path_cancellable(path, &AtomicBool::new(false))
    }

    /// Opens a bounded snapshot and checks for cancellation during import.
    ///
    /// # Errors
    /// Returns an error for unreadable, invalid or cancelled imports.
    pub fn from_path_cancellable(
        path: &std::path::Path,
        cancelled: &AtomicBool,
    ) -> Result<Self, String> {
        if gis::shape_path(path) {
            let root =
                crate::kernel_interface::DocumentResources::new(path).map_err(|e| e.to_string())?;
            let name = std::path::Path::new(path.file_name().ok_or("Missing shape filename")?);
            let mut file = root.open(name).map_err(|e| e.to_string())?;
            return Self::from_map_source(name, &mut file, cancelled, |relative| {
                root.open(relative).ok()
            });
        }
        let bytes = crate::file_source::read_file_snapshot(path, MAX_BYTES)?;
        Self::parse_named(path, &bytes, cancelled)
    }

    /// Loads a geographic document from a retained file and its original format hint.
    pub fn from_open_file(
        path: &std::path::Path,
        file: &mut std::fs::File,
    ) -> Result<Self, String> {
        Self::from_map_source(path, file, &AtomicBool::new(false), |_| None)
    }

    /// Imports a desktop map handoff, allowing shapefile companions only when
    /// the named member in the pinned directory still matches the handed-off file.
    ///
    /// # Errors
    /// Rejects a changed shapefile member or an invalid or cancelled map.
    pub fn from_desktop_handoff(
        path: &std::path::Path,
        file: &mut std::fs::File,
        cancelled: &AtomicBool,
    ) -> Result<Self, String> {
        if !gis::shape_path(path) {
            return Self::from_map_source(path, file, cancelled, |_| None);
        }
        let root =
            crate::kernel_interface::DocumentResources::new(path).map_err(|e| e.to_string())?;
        let name = std::path::Path::new(path.file_name().ok_or("Missing shape filename")?);
        let named = root.open(name).map_err(|e| e.to_string())?;
        crate::file_source::FileSource::capture_file(file)?.check_file(&named)?;
        Self::from_map_source(name, file, cancelled, |relative| root.open(relative).ok())
    }

    /// Loads a retained map. The caller confines and admits each requested sibling.
    ///
    /// # Errors
    /// Rejects invalid, changed, oversized or cancelled snapshots.
    pub fn from_map_source(
        path: &std::path::Path,
        file: &mut std::fs::File,
        cancelled: &AtomicBool,
        companion: impl FnMut(&std::path::Path) -> Option<std::fs::File>,
    ) -> Result<Self, String> {
        gis::check(cancelled)?;
        let (bytes, source) = crate::file_source::read_held_snapshot(file, MAX_BYTES)
            .map_err(|error| error.to_string())?;
        let document = if gis::shape_path(path) {
            gis::shape(path, bytes, cancelled, companion)?
        } else {
            Self::parse_named(path, &bytes, cancelled)?
        };
        source.check_file(file)?;
        gis::check(cancelled)?;
        Ok(document)
    }

    fn parse_named(
        path: &std::path::Path,
        bytes: &[u8],
        cancelled: &AtomicBool,
    ) -> Result<Self, String> {
        match path
            .extension()
            .unwrap_or_default()
            .to_ascii_lowercase()
            .to_str()
        {
            Some("geojson") => Self::geojson(bytes),
            Some("gpkg") => gis::geopackage(bytes, cancelled),
            Some("osm") => gis::osm(bytes, cancelled),
            Some("rctrk") => Self::radiacode(bytes),
            Some("gpx") => Self::gpx(bytes),
            Some("kml") => kml::parse(bytes),
            Some("kmz") => kml::archive(bytes),
            Some("tcx") => tcx::parse(bytes),
            Some("fit") => fit::parse(bytes, cancelled),
            Some("poi") => poi::parse(
                path.file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned(),
                bytes,
            ),
            _ => Err("Unsupported geographic file type".into()),
        }
    }

    /// Opens the readable POI sources directly inside a folder on a worker.
    ///
    /// # Errors
    /// Returns a folder-read or cancellation error, or an error when no POI source could be opened.
    pub fn from_poi_folder(
        folder: &std::path::Path,
        cancelled: &std::sync::atomic::AtomicBool,
    ) -> Result<Self, String> {
        poi::folder(folder, cancelled)
    }

    /// Builds a one-point geographic document from a resolved clipboard location.
    pub fn from_location(location: &places::Location) -> Result<Self, String> {
        let [lat, lon] = location.lat_lon;
        if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
            return Err("Location is outside the valid latitude or longitude range".into());
        }
        prepare(
            location.name.clone(),
            vec![RawFeature {
                name: location.name.clone(),
                kind: Kind::Point,
                paths: vec![vec![Point {
                    lon,
                    lat,
                    elevation: None,
                    time: String::new(),
                    radiation: None,
                }]],
                properties: Vec::new(),
                time_range: None,
            }],
            Vec::new(),
        )
    }

    pub fn shape_count(&self) -> usize {
        self.features
            .iter()
            .filter(|feature| feature.kind != Kind::Empty)
            .count()
    }

    /// Reads Android tab-separated and JSON RadiaCode track exports.
    ///
    /// # Errors
    /// Rejects unsupported encodings, tracks without readable positions, and exceeded budgets.
    pub fn radiacode(bytes: &[u8]) -> Result<Self, String> {
        radiacode::parse(bytes)
    }

    /// Parses RFC 7946 points, lines, polygon boundaries and geometry collections.
    ///
    /// # Errors
    /// Rejects invalid coordinates, unsupported declared coordinate systems and exceeded budgets.
    pub fn geojson(bytes: &[u8]) -> Result<Self, String> {
        geojson::parse(bytes)
    }

    /// Reads GPX 1.0/1.1 tracks, routes and waypoints without following external resources.
    ///
    /// # Errors
    /// Rejects invalid XML, non-GPX roots, unreadable positions and exceeded input budgets.
    pub fn gpx(bytes: &[u8]) -> Result<Self, String> {
        let xml = map_xml(bytes)?;
        let root = xml.root_element();
        let namespace = root.tag_name().namespace();
        if root.tag_name().name() != "gpx"
            || !matches!(
                namespace,
                Some("http://www.topografix.com/GPX/1/1" | "http://www.topografix.com/GPX/1/0")
            )
        {
            return Err("Expected a GPX 1.0 or 1.1 document with its GPX namespace".into());
        }
        let mut shapes = XmlFeatures::default();
        for node in root
            .children()
            .filter(|n| n.is_element() && n.tag_name().namespace() == namespace)
        {
            let kind = node.tag_name().name();
            if !matches!(kind, "wpt" | "rte" | "trk") {
                continue;
            }
            shapes.push(gpx_feature(node, kind)?)?;
        }
        let title = children(root, "metadata")
            .next()
            .and_then(|m| child_text(m, "name"))
            .or_else(|| child_text(root, "name"))
            .unwrap_or_default();
        let extensions = xml
            .descendants()
            .filter(|n| {
                n.is_element()
                    && n.tag_name().name() == "extensions"
                    && n.tag_name().namespace() == namespace
            })
            .count();
        let mut notes = Vec::new();
        if extensions > 0 {
            notes.push(format!(
                "{extensions} extension containers. Maps show standard GPX geometry only."
            ));
        }
        let mut document = shapes.finish(title, notes)?;
        document.capture_time = gpx_capture_time(root);
        for track in children(root, "trk") {
            document.track.sensors.gpx_track(track);
        }
        Ok(document)
    }
}
fn gpx_capture_time(root: Node<'_, '_>) -> Option<DateTime<Utc>> {
    children(root, "metadata")
        .next()
        .and_then(|metadata| child_text(metadata, "time"))
        .or_else(|| child_text(root, "time"))
        .and_then(|time| parse_instant(&time))
}

#[derive(Default)]
struct XmlFeatures {
    raw: Vec<RawFeature>,
    points: usize,
    paths: usize,
}

impl XmlFeatures {
    fn push(&mut self, feature: RawFeature) -> Result<(), String> {
        self.points += feature.paths.iter().map(Vec::len).sum::<usize>();
        self.paths += feature.paths.len();
        if self.points > MAX_POINTS || self.paths > MAX_PATHS || self.raw.len() >= MAX_PATHS {
            return Err("Map exceeds its 200,000-position or 4,096-shape/segment limit".into());
        }
        self.raw.push(feature);
        Ok(())
    }

    fn finish(self, title: String, notes: Vec<String>) -> Result<Document, String> {
        if self.points == 0 {
            return Err("No readable geographic positions".into());
        }
        prepare(title, self.raw, notes)
    }
}

fn map_xml(bytes: &[u8]) -> Result<Xml<'_>, String> {
    if bytes.len() > MAX_BYTES {
        return Err("Map exceeds the 16 MiB opening limit".into());
    }
    crate::xml_content::validate(bytes, 1_000_000, 128)?;
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    Xml::parse_with_options(
        text,
        roxmltree::ParsingOptions {
            allow_dtd: false,
            nodes_limit: 800_000,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())
}
fn gpx_feature(node: Node<'_, '_>, kind: &str) -> Result<RawFeature, String> {
    let groups = match kind {
        "wpt" => vec![vec![point(node)?]],
        "rte" => vec![positions(node, "rtept")?],
        _ => children(node, "trkseg")
            .map(|segment| positions(segment, "trkpt"))
            .collect::<Result<Vec<_>, _>>()?,
    };
    let properties = children_text(node, &["desc", "cmt", "src", "type", "number", "sym"]);
    Ok(RawFeature {
        name: child_text(node, "name").unwrap_or_else(|| {
            match kind {
                "wpt" => "Waypoint",
                "rte" => "Route",
                _ => "Track",
            }
            .into()
        }),
        kind: if kind == "wpt" {
            Kind::Point
        } else {
            Kind::Line
        },
        paths: groups,
        properties,
        time_range: None,
    })
}
fn children<'a>(node: Node<'a, 'a>, name: &'a str) -> impl Iterator<Item = Node<'a, 'a>> {
    node.children().filter(move |n| {
        n.is_element()
            && n.tag_name().namespace() == node.tag_name().namespace()
            && n.tag_name().name() == name
    })
}
fn child_text(node: Node<'_, '_>, name: &str) -> Option<String> {
    node.children()
        .find(|n| {
            n.is_element()
                && n.tag_name().namespace() == node.tag_name().namespace()
                && n.tag_name().name() == name
        })
        .and_then(|n| n.text())
        .map(|s| clip(s, 2048))
}
fn children_text(node: Node<'_, '_>, names: &[&str]) -> Vec<(String, String)> {
    names
        .iter()
        .filter_map(|name| child_text(node, name).map(|value| ((*name).into(), value)))
        .collect()
}
fn positions(node: Node<'_, '_>, name: &str) -> Result<Vec<Point>, String> {
    children(node, name)
        .take(MAX_POINTS + 1)
        .map(point)
        .collect()
}
fn point(node: Node<'_, '_>) -> Result<Point, String> {
    xml_point(
        node.attribute("lon"),
        node.attribute("lat"),
        child_text(node, "ele").as_deref(),
        child_text(node, "time").unwrap_or_default(),
    )
}
fn xml_point(
    lon: Option<&str>,
    lat: Option<&str>,
    elevation: Option<&str>,
    time: String,
) -> Result<Point, String> {
    let number = |s: &str| s.trim().parse::<f64>().ok().filter(|v| v.is_finite());
    let lon = lon
        .and_then(number)
        .filter(|v| (-180.0..=180.0).contains(v))
        .ok_or("Unreadable longitude")?;
    let lat = lat
        .and_then(number)
        .filter(|v| (-90.0..=90.0).contains(v))
        .ok_or("Unreadable latitude")?;
    let elevation = elevation
        .map(|text| number(text).ok_or("Unreadable elevation"))
        .transpose()?;
    Ok(Point {
        lon,
        lat,
        elevation,
        time,
        radiation: None,
    })
}
fn validate_ring(points: &[Point]) -> Result<(), String> {
    if points.len() >= 4 {
        let first = &points[0];
        let last = &points[points.len() - 1];
        if first.lon == last.lon && first.lat == last.lat && first.elevation == last.elevation {
            return Ok(());
        }
    }
    Err("A polygon ring needs at least four positions and an equivalent closing position".into())
}
fn clip(value: &str, limit: usize) -> String {
    if value.len() > limit {
        format!("{}…", &value[..value.floor_char_boundary(limit)])
    } else {
        value.into()
    }
}
fn prepare(
    title: String,
    raw: Vec<RawFeature>,
    mut notes: Vec<String>,
) -> Result<Document, String> {
    let points: usize = raw.iter().flat_map(|f| &f.paths).map(Vec::len).sum();
    if points == 0 {
        notes.push("No supplied positions; source attributes remain available.".into());
        return Ok(Document {
            title,
            layers: Vec::new(),
            activity_plots: Vec::new(),
            track: TrackStats::default(),
            source_epsg: Vec::new(),
            capture_time: None,
            features: raw
                .into_iter()
                .map(|feature| Feature {
                    name: feature.name,
                    kind: feature.kind,
                    paths: Vec::new(),
                    points: 0,
                    distance_m: 0.0,
                    elevation: None,
                    dose_rate: None,
                    time_range: feature.time_range,
                    properties: feature.properties,
                })
                .collect(),
            bounds: [0.0, 0.0, 1.0, 1.0],
            geographic_bounds: None,
            notes,
            points: 0,
            samples: 0,
        });
    }
    let (origin, cosine) = projection(&raw, points);
    let mut bounds = [
        f64::INFINITY,
        f64::INFINITY,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
    ];
    let mut features = Vec::new();
    let mut samples = 0;
    let mut track = TrackStats::default();
    for feature in raw {
        let feature = prepare_feature(feature, points, origin, cosine, &mut bounds, &mut track);
        samples += feature.paths.iter().map(Vec::len).sum::<usize>();
        features.push(feature);
    }
    if samples < points {
        notes.push(format!("Drawing uses {samples} of {points} positions. Length and measurement ranges use all positions."));
    }
    if features
        .iter()
        .flat_map(|f| &f.paths)
        .flatten()
        .any(|s| !s.point.time.is_empty() && DateTime::parse_from_rfc3339(&s.point.time).is_err())
    {
        notes.push(
            "Some supplied times are not readable RFC3339 values; their original text is retained."
                .into(),
        );
    }
    Ok(Document {
        title,
        layers: Vec::new(),
        activity_plots: Vec::new(),
        source_epsg: Vec::new(),
        track,
        capture_time: None,
        features,
        bounds,
        geographic_bounds: Some([
            origin + bounds[0] / cosine,
            bounds[1],
            origin + bounds[2] / cosine,
            bounds[3],
        ]),
        notes,
        points,
        samples,
    })
}
/// Fits WGS84 positions into an unwrapped longitude interval without splitting
/// collections that cross the date line.
pub fn geographic_bounds(positions: impl Iterator<Item = [f64; 2]>) -> Option<[f64; 4]> {
    let mut longitudes = Vec::new();
    let (mut south, mut north) = (f64::INFINITY, f64::NEG_INFINITY);
    for [lat, lon] in positions {
        longitudes.push(lon.rem_euclid(360.0));
        south = south.min(lat);
        north = north.max(lat);
    }
    if longitudes.is_empty() {
        return None;
    }
    let west = compact_longitude_origin(&mut longitudes);
    let span = longitudes
        .into_iter()
        .map(|lon| (lon - west).rem_euclid(360.0))
        .fold(0.0, f64::max);
    Some([west, south, west + span, north])
}

fn compact_longitude_origin(longitudes: &mut [f64]) -> f64 {
    longitudes.sort_by(f64::total_cmp);
    let mut gap = (0.0, 0.0);
    for index in 0..longitudes.len() {
        let next = longitudes[(index + 1) % longitudes.len()]
            + if index + 1 == longitudes.len() {
                360.0
            } else {
                0.0
            };
        if next - longitudes[index] > gap.0 {
            gap = (
                next - longitudes[index],
                longitudes[(index + 1) % longitudes.len()],
            );
        }
    }
    gap.1
}

fn projection(raw: &[RawFeature], points: usize) -> (f64, f64) {
    let mut longitudes: Vec<_> = raw
        .iter()
        .flat_map(|f| &f.paths)
        .flatten()
        .map(|p| p.lon.rem_euclid(360.0))
        .collect();
    let origin = compact_longitude_origin(&mut longitudes);
    let latitude = raw
        .iter()
        .flat_map(|f| &f.paths)
        .flatten()
        .map(|p| p.lat)
        .sum::<f64>()
        / points as f64;
    let cosine = latitude.to_radians().cos().abs().max(0.01);
    (origin, cosine)
}
fn prepare_feature(
    feature: RawFeature,
    points: usize,
    origin: f64,
    cosine: f64,
    bounds: &mut [f64; 4],
    track: &mut TrackStats,
) -> Feature {
    let count: usize = feature.paths.iter().map(Vec::len).sum();
    let stride = count.div_ceil((count * DRAW_POINTS / points).max(2)).max(1);
    let mut distance = 0.0;
    let mut elevation: Option<[f64; 2]> = None;
    let mut dose_rate: Option<[f64; 2]> = None;
    let mut time_range = feature.time_range;
    let mut paths = Vec::new();
    for path in feature.paths {
        let mut prepared = Vec::new();
        let mut profile_gap = true;
        let mut previous = None;
        for (index, point) in path.iter().enumerate() {
            let instant = point.instant();
            if let Some(time) = instant {
                let [first, last] = time_range.get_or_insert([time, time]);
                *first = (*first).min(time);
                *last = (*last).max(time);
            }
            if index > 0 && matches!(feature.kind, Kind::Line | Kind::Polygon) {
                let last = &path[index - 1];
                let meters = distance_m(last, point);
                distance += meters;
                if feature.kind == Kind::Line {
                    track.observe(last, point, meters, [previous, instant]);
                }
            }
            previous = instant;
            if let Some(value) = point.elevation {
                let range = elevation.get_or_insert([value, value]);
                range[0] = range[0].min(value);
                range[1] = range[1].max(value);
            }
            if let Some(value) = point.radiation.and_then(|reading| reading.dose_rate_usv_h) {
                let range = dose_rate.get_or_insert([value, value]);
                range[0] = range[0].min(value);
                range[1] = range[1].max(value);
            }
            let xy = [
                (point.lon.rem_euclid(360.0) - origin).rem_euclid(360.0) * cosine,
                point.lat,
            ];
            for axis in 0..2 {
                bounds[axis] = bounds[axis].min(xy[axis]);
                bounds[axis + 2] = bounds[axis + 2].max(xy[axis]);
            }
            profile_gap |= point.elevation.is_none();
            if index % stride == 0 || index + 1 == path.len() {
                prepared.push(Sample {
                    point: point.clone(),
                    xy,
                    distance_m: distance,
                    profile_break: profile_gap,
                });
                profile_gap = point.elevation.is_none();
            }
        }
        if !prepared.is_empty() {
            paths.push(prepared);
        }
    }
    Feature {
        name: feature.name,
        kind: feature.kind,
        paths,
        points: count,
        distance_m: distance,
        elevation,
        dose_rate,
        time_range,
        properties: feature.properties,
    }
}
/// Spherical great-circle distance in meters, not a terrain-following distance.
pub fn distance_m(a: &Point, b: &Point) -> f64 {
    let lat = (b.lat - a.lat).to_radians();
    let lon = (b.lon - a.lon).to_radians();
    let h = (lat / 2.0).sin().powi(2)
        + a.lat.to_radians().cos() * b.lat.to_radians().cos() * (lon / 2.0).sin().powi(2);
    6_371_008.8 * 2.0 * h.clamp(0.0, 1.0).sqrt().asin()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn point_bounds_fit_a_collection_across_the_date_line() {
        let positions = [[-10.0, 179.0], [18.0, -178.0], [0.0, 180.0]];
        assert_eq!(
            geographic_bounds(positions.into_iter()),
            Some([179.0, -10.0, 182.0, 18.0])
        );
        assert_eq!(geographic_bounds(std::iter::empty()), None);
    }

    #[test]
    fn tracks_routes_and_waypoints_preserve_segment_gaps_and_supplied_values() {
        let doc = Document::gpx(include_bytes!("../tests/fixtures/geography/harbor.gpx")).unwrap();
        assert_eq!(doc.title, "Harbor walk");
        assert_eq!(doc.features.len(), 3);
        assert_eq!(doc.points, 8);
        let track = &doc.features[2];
        assert_eq!(track.paths.len(), 2);
        assert_eq!(track.elevation, Some([12.0, 45.0]));
        let mut expected = 0.0;
        for path in &track.paths {
            for pair in path.windows(2) {
                expected += distance_m(&pair[0].point, &pair[1].point);
            }
        }
        assert!((track.distance_m - expected).abs() < 1e-6);
        assert!(track.distance_m > 700.0 && track.distance_m < 1100.0);
        assert_eq!(
            track.paths[1][0].distance_m,
            track.paths[0].last().unwrap().distance_m
        );
        assert!(track.paths[0][0].point.time.ends_with("-06:00"));
        assert_eq!(doc.features[0].distance_m, 0.0);
    }
    #[test]
    fn geojson_retains_dated_features_and_explicit_recording_intervals() {
        let document = Document::geojson(br#"{
            "type":"FeatureCollection",
            "features":[
                {"type":"Feature","geometry":{"type":"Point","coordinates":[0,0]},
                 "properties":{"datetime":"2024-02-02T18:00:00-06:00"}},
                {"type":"Feature","geometry":null,
                 "properties":{"start_datetime":"2024-01-15T12:00:00Z","end_datetime":"2024-04-01T04:00:00Z"}}
            ]
        }"#).unwrap();
        let [first, last] = document.features[0].time_range.unwrap();
        assert_eq!(first.to_rfc3339(), "2024-02-03T00:00:00+00:00");
        assert_eq!(first, last);
        let range = document.features[1].time_range.unwrap();
        assert_eq!(
            range.map(|time| time.format("%Y-%m-%d").to_string()),
            ["2024-01-15", "2024-04-01"]
        );
    }

    #[test]
    fn longitude_wrap_uses_a_compact_dateline_view_and_short_distance() {
        let doc=Document::gpx(br#"<gpx xmlns="http://www.topografix.com/GPX/1/1"><rte><rtept lat="0" lon="179"/><rtept lat="0" lon="-179"/></rte></gpx>"#).unwrap();
        assert!((doc.bounds[2] - doc.bounds[0] - 2.0).abs() < 1e-8);
        assert!((doc.features[0].distance_m - 222_390.16).abs() < 2.0);
    }
    #[test]
    fn invalid_geometry_entities_foreign_points_and_nesting_are_rejected() {
        for text in [
            r#"<gpx xmlns="http://www.topografix.com/GPX/1/1"><wpt lat="NaN" lon="0"/></gpx>"#,
            r#"<gpx xmlns="http://www.topografix.com/GPX/1/1"><wpt lat="91" lon="0"/></gpx>"#,
            r#"<!DOCTYPE gpx [<!ENTITY x "payload">]><gpx xmlns="http://www.topografix.com/GPX/1/1">&x;</gpx>"#,
            r#"<gpx xmlns="http://www.topografix.com/GPX/1/1"><wpt xmlns="urn:other" lat="0" lon="0"/></gpx>"#,
        ] {
            assert!(Document::gpx(text.as_bytes()).is_err());
        }
        let deep = format!("{}{}", "<p>".repeat(129), "</p>".repeat(129));
        assert!(Document::gpx(deep.as_bytes()).is_err());
    }
    #[test]
    fn missing_elevation_breaks_survive_sampling() {
        let points = (0..20_000)
            .map(|i| Point {
                lon: i as f64 / 100_000.0,
                lat: 0.0,
                elevation: (i != 1).then_some(i as f64),
                time: match i {
                    1 => "2012-01-01T00:00:00Z".into(),
                    3 => "1995-01-01T00:00:00Z".into(),
                    _ => String::new(),
                },
                radiation: None,
            })
            .collect();
        let doc = prepare(
            String::new(),
            vec![RawFeature {
                name: "Gap".into(),
                kind: Kind::Line,
                paths: vec![points],
                properties: vec![],
                time_range: None,
            }],
            vec![],
        )
        .unwrap();
        assert!(doc.features[0].paths[0][1].profile_break);
        assert!(!doc.features[0].paths[0][2].profile_break);
        let range = doc.features[0].time_range.unwrap();
        assert_eq!(
            range.map(|time| time.format("%Y").to_string()),
            ["1995", "2012"]
        );
    }
    #[test]
    fn drawing_reduction_keeps_endpoints_and_full_resolution_metrics() {
        let points = (0..20_000)
            .map(|i| Point {
                lon: i as f64 / 100_000.0,
                lat: 0.0,
                elevation: Some(i as f64),
                time: String::new(),
                radiation: None,
            })
            .collect();
        let doc = prepare(
            String::new(),
            vec![RawFeature {
                name: "Dense".into(),
                kind: Kind::Line,
                paths: vec![points],
                properties: vec![],
                time_range: None,
            }],
            vec![],
        )
        .unwrap();
        assert!(doc.samples <= DRAW_POINTS + 2);
        assert_eq!(doc.points, 20_000);
        assert_eq!(
            doc.features[0].paths[0].last().unwrap().point.elevation,
            Some(19_999.0)
        );
        assert_eq!(doc.features[0].elevation, Some([0.0, 19_999.0]));
        assert!(!doc.notes.is_empty());
    }
}
