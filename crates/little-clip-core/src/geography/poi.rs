//! Mapsforge point files and folder overlays for the geography viewer.
use super::{Document, Kind, MAX_PATHS, Point, RawFeature, clip, prepare};
use crate::{file_inventory, file_source, sqlite_snapshot};
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const SQLITE_HEADER: &[u8] = b"SQLite format 3\0";
const MAX_VALUE_BYTES: i32 = 64 * 1024;

pub(super) fn parse(title: String, bytes: &[u8]) -> Result<Document, String> {
    prepare(title, points(bytes, MAX_PATHS)?, Vec::new())
}

pub(super) fn folder(folder: &Path, cancelled: &AtomicBool) -> Result<Document, String> {
    let directory = file_inventory::read_directory(folder, cancelled)?;
    if directory.system {
        return Err("POI overlays require an ordinary folder".into());
    }
    let mut features = Vec::new();
    let mut notes = Vec::new();
    let mut skipped = directory.skipped;
    let mut opened = 0;
    for entry in directory.entries.into_iter().filter(|entry| {
        entry.regular_file
            && entry
                .path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("poi"))
    }) {
        if cancelled.load(Ordering::Relaxed) {
            return Err("POI folder opening cancelled".into());
        }
        match read_points(&entry.path, entry.revision, MAX_PATHS - features.len()) {
            Ok(mut points) => {
                for point in &mut points {
                    point
                        .properties
                        .push(("Source".into(), clip(&entry.name, 256)));
                }
                features.extend(points);
                opened += 1;
            }
            Err(error) => {
                skipped += 1;
                if notes.len() < 6 {
                    notes.push(format!("{}: {error}", clip(&entry.name, 128)));
                }
            }
        }
    }
    if opened == 0 {
        return Err(notes
            .into_iter()
            .next()
            .unwrap_or_else(|| "No .poi files were found in this folder".into()));
    }
    if skipped > 0 {
        notes.insert(0, format!("{skipped} entries could not be included."));
    }
    let name = directory
        .path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy();
    let title = format!("{} · {opened} POI files", clip(&name, 128));
    prepare(title, features, notes)
}

fn read_points(path: &Path, revision: u64, limit: usize) -> Result<Vec<RawFeature>, String> {
    file_inventory::check_revision(path, revision)?;
    let bytes = file_source::read_file_snapshot(path, super::MAX_BYTES)?;
    let result = points(&bytes, limit)?;
    file_inventory::check_revision(path, revision)?;
    Ok(result)
}

fn points(bytes: &[u8], limit: usize) -> Result<Vec<RawFeature>, String> {
    if !bytes.starts_with(SQLITE_HEADER) {
        return Err("Unsupported POI format. This reader accepts Mapsforge POI databases.".into());
    }
    mapsforge(bytes, limit).map_err(|error| format!("Cannot read Mapsforge POIs: {error}"))?
}

fn mapsforge(bytes: &[u8], limit: usize) -> rusqlite::Result<Result<Vec<RawFeature>, String>> {
    let mut connection = sqlite_snapshot::open(bytes, MAX_VALUE_BYTES)?;
    // Initialize the built-in R-tree before installing the SELECT-only
    // authorizer. Trusted schema and view expansion are disabled throughout.
    let coordinates = if connection
        .prepare("SELECT lat, lon FROM main.poi_index LIMIT 0")
        .is_ok()
    {
        "SELECT i.lat, i.lon, d.data FROM main.poi_index i
         JOIN main.poi_data d USING (id) LIMIT ?1"
    } else {
        "SELECT i.minLat, i.minLon, d.data FROM main.poi_index i
         JOIN main.poi_data d USING (id) LIMIT ?1"
    };
    sqlite_snapshot::authorize_reads(&mut connection)?;
    let mut query = connection.prepare(coordinates)?;
    let mut rows = query.query([(limit + 1) as u32])?;
    let mut points = Vec::new();
    while let Some(row) = rows.next()? {
        if points.len() == limit {
            return Ok(Err(format!(
                "The POI overlay exceeds its {MAX_PATHS}-point limit"
            )));
        }
        let lat: f64 = row.get(0)?;
        let lon: f64 = row.get(1)?;
        if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
            return Ok(Err(
                "A POI has coordinates outside WGS84 latitude/longitude bounds".into(),
            ));
        }
        let tags: Option<String> = row.get(2)?;
        points.push(feature(lat, lon, tags.as_deref().unwrap_or_default()));
    }
    if points.is_empty() {
        return Ok(Err("The POI database contains no locations".into()));
    }
    Ok(Ok(points))
}

fn feature(lat: f64, lon: f64, data: &str) -> RawFeature {
    let tags = data.split('\r').filter_map(|tag| tag.split_once('='));
    let name = tags
        .clone()
        .find_map(|(key, value)| (key == "name" && !value.is_empty()).then_some(value))
        .unwrap_or("Point of interest");
    RawFeature {
        name: clip(name, 256),
        kind: Kind::Point,
        paths: vec![vec![Point {
            lat,
            lon,
            elevation: None,
            time: String::new(),
            radiation: None,
        }]],
        properties: tags
            .take(24)
            .map(|(key, value)| (clip(key, 128), clip(value, 512)))
            .collect(),
        time_range: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn database(path: &Path, index: &str, name: &str) {
        let db = rusqlite::Connection::open(path).unwrap();
        db.execute_batch(index).unwrap();
        db.execute_batch("CREATE TABLE poi_data (id INTEGER PRIMARY KEY, data TEXT);")
            .unwrap();
        db.execute(
            "INSERT INTO poi_data VALUES (1, ?1)",
            [format!("amenity=library\rname={name}")],
        )
        .unwrap();
    }

    #[test]
    fn folders_combine_legacy_and_rtree_points_with_source_names() {
        let tmp = tempfile::tempdir().unwrap();
        database(
            &tmp.path().join("library.poi"),
            "CREATE TABLE poi_index (id INTEGER PRIMARY KEY, lat REAL, lon REAL);
             INSERT INTO poi_index VALUES (1, 47.6, -122.32);",
            "Library",
        );
        database(
            &tmp.path().join("quay.POI"),
            "CREATE VIRTUAL TABLE poi_index USING rtree(id, minLat, maxLat, minLon, maxLon);
             INSERT INTO poi_index VALUES (1, 47.615, 47.615, -122.34, -122.34);",
            "Quay",
        );
        std::fs::write(tmp.path().join("broken.poi"), "unrecognized").unwrap();
        let document = folder(tmp.path(), &AtomicBool::new(false)).unwrap();
        assert_eq!(document.points, 2, "{:?}", document.notes);
        assert_eq!(document.features[0].name, "Library");
        assert_eq!(document.features[1].name, "Quay");
        assert!(
            document.features[1]
                .properties
                .contains(&("Source".into(), "quay.POI".into()))
        );
        assert!(
            document
                .notes
                .iter()
                .any(|note| note.contains("broken.poi"))
        );
        let single = Document::from_path(&tmp.path().join("quay.POI")).unwrap();
        assert_eq!(single.features[0].name, "Quay");
    }
}
