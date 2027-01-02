use super::*;
use std::io::{Seek, Write};

const WAD: &[u8] = include_bytes!("../../../tests/fixtures/harbor.wad");

fn load(data: &[u8], ext: &str) -> Result<Inspection, String> {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(data).unwrap();
    file.rewind().unwrap();
    read(&mut file, ext, &AtomicBool::new(false))
}

#[test]
fn wad_plan_and_palette_textures_point_to_directory_rows() {
    let result = load(WAD, "wad").unwrap();
    let Visual::Levels(view) = result.report.visual else {
        panic!("Expected level package")
    };
    let map = &view.maps[0];
    assert_eq!(result.report.rows[map.row].name, "MAP01");
    assert_eq!(map.edges.len(), 31);
    assert_eq!(map.max, [320., 184.]);
    assert_eq!(view.textures.len(), 3);
    let first = &view.textures[0];
    assert_eq!(result.report.rows[first.row].name, "TILES");
    assert_eq!(&first.image.premultiplied_rgba[..4], &[19, 38, 243, 255]);
    assert!(view.heap_bytes() >= 3 * 64 * 64 * 4);
}

#[test]
fn wad_rejects_out_of_range_resource_and_vertex_offsets() {
    let mut bad = WAD.to_vec();
    let dir = u32::from_le_bytes(bad[8..12].try_into().unwrap()) as usize;
    bad[dir + 32..dir + 36].fill(255);
    assert!(load(&bad, "wad").is_err());
    let mut bad = WAD.to_vec();
    bad[12..14].fill(255);
    assert!(load(&bad, "wad").is_err());
}

fn archive(files: &[(&str, &[u8])], ext: &str) -> Report {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for &(name, bytes) in files {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(bytes).unwrap();
    }
    let data = zip.finish().unwrap().into_inner();
    load(&data, ext).unwrap().report
}

#[test]
fn pk4_world_surface_and_tga_are_clickable_resources() {
    let proc = br#"mapProcFile003
        model { /* name */ "_area0" 1 {
            "stone" 3 3 ( 0 0 0 0 0 0 0 1 ) ( 2 1 0 0 0 0 0 1 ) ( 2 3 0 0 0 0 0 1 )
            0 1 2 } }"#;
    let mut tga = [0; 21];
    tga[2] = 2;
    tga[12] = 1;
    tga[14] = 1;
    tga[16] = 24;
    tga[18..].copy_from_slice(&[11, 23, 45]);
    let report = archive(
        &[
            ("maps/dock.proc", proc),
            ("textures/stone.tga", &tga),
            ("scripts/a.script", b"invalid"),
            ("models/a.md5mesh", b"test"),
            ("sounds/effect.ogg", b"test"),
        ],
        "pk4",
    );
    let Visual::Levels(view) = report.visual else {
        panic!()
    };
    assert_eq!(report.rows.len(), 5);
    assert!(report.summary.contains("Models 1 · Sounds 1 · Textures 1"));
    assert_eq!(view.maps[0].edges.len(), 3);
    assert_eq!(view.maps[0].max, [2., 3.]);
    assert_eq!(
        &view.textures[0].image.premultiplied_rgba,
        &[45, 23, 11, 255]
    );
}

#[test]
fn pk3_mesh_faces_and_nested_wad_are_indexed_without_extraction() {
    let mut bytes = vec![0; 144 + 132 + 12 + 104];
    bytes[..4].copy_from_slice(b"IBSP");
    let mut write = |at: usize, n: u32| bytes[at..at + 4].copy_from_slice(&n.to_le_bytes());
    write(4, 46);
    for (i, start, len) in [(10, 144, 132), (11, 276, 12), (13, 288, 104)] {
        write(8 + i * 8, start);
        write(12 + i * 8, len);
    }
    write(144 + 44, 2f32.to_bits());
    write(144 + 92, 5f32.to_bits());
    write(280, 1);
    write(284, 2);
    write(288 + 8, 1);
    write(288 + 16, 3);
    write(288 + 24, 3);
    let report = archive(
        &[("maps/dock.bsp", &bytes), ("maps/harbor.wad", WAD)],
        "pk3",
    );
    let Visual::Levels(view) = report.visual else {
        panic!()
    };
    assert_eq!(view.maps.len(), 2);
    assert_eq!(view.maps[0].max, [2., 5.]);
    assert_eq!(view.maps[1].max, [320., 184.]);
    bytes[280] = 9;
    assert!(mesh::bsp(0, &bytes, &AtomicBool::new(false)).is_none());
}

#[test]
fn udmf_ignores_comments_and_resolves_forward_references() {
    let text = br#"namespace="ZDoom"; // vertex{x=5;y=25;}
    linedef{v1=0;v2=1;} vertex{x=1.5;y=-2;} vertex{x=2;y=3;}"#;
    let plan = mesh::textmap(0, text, &AtomicBool::new(false)).unwrap();
    assert_eq!(plan.edges, [[[1.5, -2.], [2., 3.]]]);
}

#[test]
fn iwads_classify_namespace_entries_before_sound_prefixes() {
    let entries = [
        "S_START", "DSICON", "S_END", "DSPUNCH", "D_THEME", "TITLEPIC",
    ];
    let mut bytes = b"IWAD".to_vec();
    bytes.extend((entries.len() as u32).to_le_bytes());
    bytes.extend(13u32.to_le_bytes());
    bytes.push(1);
    for name in entries {
        bytes.extend(12u32.to_le_bytes());
        bytes.extend(u32::from(!name.starts_with("S_")).to_le_bytes());
        bytes.extend(name.as_bytes());
        bytes.resize(bytes.len() + 8 - name.len(), 0);
    }
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(&bytes).unwrap();
    let info = inventory(&mut file, "wad", &false.into()).unwrap();
    assert_eq!(info.format, "IWAD");
    assert_eq!(info.graphics, Some(2));
    assert_eq!(info.sounds, Some(2));
}
