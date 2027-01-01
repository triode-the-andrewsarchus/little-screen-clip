use super::*;
use std::path::Path;

const OSM:&[u8]=br#"<osm version="0.6"><way id="7"><nd ref="1"/><nd ref="2"/><nd ref="88"/><nd ref="3"/><nd ref="4"/><tag k="name" v="Pier"/><tag k="highway" v="service"/></way>
<node id="1" lon="2" lat="3"/><node id="2" lon="3" lat="4"/>
<node id="3" lon="4" lat="5"/><node id="4" lon="5" lat="6"><tag k="amenity" v="bench"/></node>
<relation id="9"><member type="way" ref="7" role="outer"/></relation></osm>"#;

#[test]
fn osm_forward_references_retain_tags_and_split_gaps() {
    let doc = osm(OSM, &AtomicBool::new(false)).unwrap();
    assert_eq!(doc.features.len(), 3);
    assert_eq!(doc.layers.len(), 3);
    assert_eq!(doc.features[0].name, "Pier");
    assert_eq!(
        doc.features[0]
            .paths
            .iter()
            .map(Vec::len)
            .collect::<Vec<_>>(),
        [2, 2]
    );
    assert_eq!(doc.features[2].kind, Kind::Empty);
    assert!(doc.notes.iter().any(|n| n.contains("unresolved")));
    assert!(osm(OSM, &AtomicBool::new(true)).is_err());
    assert!(
        osm(
            br#"<osm><node id="1" lon="1" lat="91"/></osm>"#,
            &AtomicBool::new(false)
        )
        .is_err()
    );
}

fn shape_header(content: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0; 100];
    bytes[..4].copy_from_slice(&9994u32.to_be_bytes());
    bytes[24..28].copy_from_slice(&(50 + content.len() as u32 / 2).to_be_bytes());
    bytes[28..32].copy_from_slice(&1000u32.to_le_bytes());
    bytes[32..36].copy_from_slice(&1u32.to_le_bytes());
    bytes.extend(content);
    bytes
}

fn point_shape() -> Vec<u8> {
    let mut record = 1u32.to_be_bytes().to_vec();
    record.extend(10u32.to_be_bytes());
    record.extend(1u32.to_le_bytes());
    record.extend(4f64.to_le_bytes());
    record.extend(5f64.to_le_bytes());
    shape_header(&record)
}

#[test]
fn opens_any_shapefile_member_and_preserves_row_alignment() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("pier.shp");
    std::fs::write(&path, point_shape()).unwrap();
    let shx = [50u32.to_be_bytes(), 10u32.to_be_bytes()].concat();
    std::fs::write(path.with_extension("shx"), shape_header(&shx)).unwrap();
    let mut dbf = vec![0; 65];
    dbf[0] = 3;
    dbf[4] = 1;
    dbf[8] = 65;
    dbf[10] = 9;
    dbf[32..36].copy_from_slice(b"NAME");
    dbf[43] = b'C';
    dbf[48] = 8;
    dbf[64] = 13;
    dbf.extend(b" Landing ");
    std::fs::write(path.with_extension("dbf"), dbf).unwrap();
    std::fs::write(path.with_extension("prj"), b"GEOGCS[\"GCS_WGS_1984\"]").unwrap();
    for ext in ["shp", "shx", "dbf", "prj"] {
        let member = path.with_extension(ext);
        let mut file = crate::kernel_interface::open_content(&member, true).unwrap();
        let doc =
            Document::from_desktop_handoff(&member, &mut file, &AtomicBool::new(false)).unwrap();
        assert_eq!(doc.features[0].name, "Landing");
        assert_eq!(doc.features[0].paths[0][0].point.lon, 4.);
        let doc = Document::from_path(&member).unwrap();
        assert_eq!(doc.features[0].name, "Landing");
        assert!(
            doc.features[0]
                .properties
                .iter()
                .any(|(k, v)| k == "Shape index" && v.contains("100"))
        );
        assert_eq!(doc.features[0].paths[0][0].point.lon, 4.);
    }
    let mut file = crate::kernel_interface::open_content(&path, true).unwrap();
    std::fs::rename(&path, dir.path().join("old.shp")).unwrap();
    std::fs::write(&path, point_shape()).unwrap();
    assert!(Document::from_desktop_handoff(&path, &mut file, &AtomicBool::new(false)).is_err());
}

#[test]
fn shapefile_retains_points_without_companions_and_rejects_bad_lengths() {
    let token = AtomicBool::new(false);
    let path = Path::new("maps/Pier.SHP");
    let doc = shape(path, point_shape(), &token, |name| {
        assert_eq!(name.parent(), path.parent());
        None
    })
    .unwrap();
    assert_eq!(doc.points, 1);
    assert!(doc.notes.iter().any(|s| s.contains(".dbf")));
    let mut bytes = point_shape();
    bytes[104..108].copy_from_slice(&u32::MAX.to_be_bytes());
    assert!(shape(path, bytes, &token, |_| None).is_err());
}

#[test]
fn geopackage_features_are_read_only_layered_and_reprojected() {
    let mut db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch(r#"PRAGMA application_id=0x47504b47;
    CREATE TABLE gpkg_contents(table_name,data_type);
    INSERT INTO gpkg_contents VALUES('points','features'),('imagery','tiles'),('hidden','features');
    CREATE TABLE gpkg_geometry_columns(table_name,column_name,geometry_type_name,srs_id);
    INSERT INTO gpkg_geometry_columns VALUES('points','shape','POINT',9001);
    CREATE TABLE gpkg_spatial_ref_sys(srs_id,organization,organization_coordsys_id);
    INSERT INTO gpkg_spatial_ref_sys VALUES(9001,'EPSG',3857);
    CREATE TABLE points(name TEXT,shape BLOB);
    CREATE VIEW hidden AS SELECT 'Never revealed' AS name;
    CREATE TABLE imagery(tile_data BLOB);
    CREATE TABLE gpkg_tile_matrix(table_name,zoom_level,matrix_width,matrix_height,tile_width,tile_height);
    INSERT INTO gpkg_tile_matrix VALUES('imagery',3,8,8,256,256);"#).unwrap();
    let mut blob = b"GP\0\x01".to_vec();
    blob.extend(9001u32.to_le_bytes());
    blob.push(0);
    blob.extend(1u32.to_be_bytes());
    blob.extend(111319.49079327357f64.to_be_bytes());
    blob.extend(0f64.to_be_bytes());
    db.execute("INSERT INTO points VALUES('Station',?1)", [blob])
        .unwrap();
    let snapshot = db.serialize(rusqlite::MAIN_DB).unwrap();
    let doc = geopackage(&snapshot, &AtomicBool::new(false)).unwrap();
    assert_eq!(doc.layers.len(), 2);
    assert_eq!(doc.source_epsg, [3857]);
    assert_eq!(doc.features[0].name, "Station");
    assert!((doc.features[0].paths[0][0].point.lon - 1.).abs() < 1e-8);
    assert!(doc.features[1].properties[0].1.contains("256"));
    assert!(doc.notes.iter().any(|n| n.contains("Skipped")));
}

#[test]
fn wkb_huge_and_truncated_rings_never_publish_a_partial_shape() {
    let mut item = feature(String::new(), vec![]);
    let mut bytes = b"GP\0\x01".to_vec();
    bytes.extend(4326u32.to_le_bytes());
    bytes.push(1);
    bytes.extend(3u32.to_le_bytes());
    bytes.extend(1u32.to_le_bytes());
    for n in [4, u32::MAX] {
        let mut broken = bytes.clone();
        broken.extend(n.to_le_bytes());
        assert!(wkb::attach(&broken, 4326, Projection::Geographic, &mut item).is_err());
        assert!(item.paths.is_empty());
    }
}

#[test]
fn multipart_paths_are_not_joined_across_shapefile_parts() {
    let mut record = vec![0; 36];
    record[..4].copy_from_slice(&3u32.to_le_bytes());
    for n in [2u32, 4, 0, 2] {
        record.extend(n.to_le_bytes());
    }
    for value in [1f64, 1., 2., 2., 8., 8., 9., 9.] {
        record.extend(value.to_le_bytes());
    }
    let mut data = 1u32.to_be_bytes().to_vec();
    data.extend(((record.len() / 2) as u32).to_be_bytes());
    data.extend(record);
    let mut bytes = shape_header(&data);
    bytes[32..36].copy_from_slice(&3u32.to_le_bytes());
    let path = Path::new("coast.shp");
    let token = AtomicBool::new(false);
    let doc = shape(path, bytes.clone(), &token, |_| None).unwrap();
    assert_eq!(doc.features[0].kind, Kind::Line);
    assert_eq!(doc.features[0].paths.len(), 2);
    bytes[156..160].copy_from_slice(&6u32.to_le_bytes());
    assert!(shape(path, bytes, &token, |_| None).is_err());
}
