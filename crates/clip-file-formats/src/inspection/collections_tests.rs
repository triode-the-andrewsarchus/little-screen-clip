use super::*;
use little_clip_core::kernel_interface::DocumentResources;
use std::path::Path;

#[test]
#[ignore = "requires bubblewrap and cargo build -p clip-font-worker"]
fn type1_sandbox_reads_the_pinned_source_and_preserves_its_position() {
    let token = AtomicBool::new(false);
    for ext in ["pfa", "pfb"] {
        let mut file = fixture(&format!("beacon.{ext}"));
        file.seek(std::io::SeekFrom::Start(16)).unwrap();
        let expected = sandbox::Worker::Font
            .read(&file, &[ext.into()], &token)
            .unwrap()
            .unwrap();
        assert!(expected.starts_with(b"OTTO"));
        assert_eq!(outline_bytes(&mut file, ext, &token).unwrap(), expected);
        assert_eq!(file.stream_position().unwrap(), 16);
        assert!(outline_bytes(&mut file, ext, &true.into()).is_err());
    }
}

fn inspect(name: &str) -> Inspection {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let dir = DocumentResources::in_directory(&root).unwrap();
    let mut file = dir.open_reference(name).unwrap();
    let ext = name.rsplit_once('.').unwrap().1;
    read_with_resources(&mut file, ext, &AtomicBool::new(false), Some(&dir))
        .unwrap_or_else(|e| panic!("{name}: {e}"))
}

#[test]
fn material_parameters_share_the_confined_texture_reader() {
    let doc = inspect("harbor.vmt");
    assert!(doc.report.title.contains("LightmappedGeneric"));
    for (report, mip_rows) in [(&doc.report, false), (&inspect("harbor.vtf").report, true)] {
        let Visual::Asset(asset) = &report.visual else {
            panic!()
        };
        let visual::Kind::Texture(texture) = &asset.kind else {
            panic!()
        };
        assert_eq!(texture.mip_rows, mip_rows);
    }
    assert!(doc.image.is_some());
    assert!(
        doc.report
            .rows
            .iter()
            .any(|r| r.name == "$surfaceprop" && r.value == "wood")
    );
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("unsafe.vmt");
    std::fs::write(&source, "VertexLitGeneric { $basetexture ../other }").unwrap();
    let doc = read_with_resources(
        &mut File::open(source).unwrap(),
        "vmt",
        &AtomicBool::new(false),
        Some(&DocumentResources::in_directory(dir.path()).unwrap()),
    )
    .unwrap();
    assert!(doc.image.is_none());
    assert!(doc.report.summary.contains("unavailable"));
}

#[test]
fn vpk_directory_checks_ranges_and_exposes_resource_folders() {
    let doc = inspect("harbor_dir.vpk");
    assert!(matches!(doc.report.visual, Visual::Graph(_)));
    assert!(
        doc.report
            .rows
            .iter()
            .any(|r| r.name == "materials/boat.vmt" && r.detail.contains("CRC32"))
    );
    let mut bytes = include_bytes!("../../tests/fixtures/harbor_dir.vpk").to_vec();
    for version in [2u32, 1] {
        if version == 1 {
            bytes[4..8].copy_from_slice(&version.to_le_bytes());
            bytes.drain(12..28);
        }
        let f = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(f.path(), &bytes).unwrap();
        let mut file = File::open(f.path()).unwrap();
        assert!(read(&mut file, "vpk", &AtomicBool::new(false)).is_ok());
        std::fs::write(f.path(), &bytes[..bytes.len() - 3]).unwrap();
        assert!(read(&mut file, "vpk", &AtomicBool::new(false)).is_err());
    }
}

#[test]
#[ignore = "uses isolated Python design helpers"]
fn clip_studio_retains_saved_images_and_layer_names() {
    let clip = inspect("harbor.clip");
    assert!(clip.report.summary.contains("300 dpi"));
    assert!(
        clip.report
            .rows
            .iter()
            .any(|r| r.name == "Reference" && r.value.contains("hidden"))
    );
    assert!(clip.image.is_some());
}

#[test]
fn designs_retain_saved_images_layer_names_and_frame_geometry() {
    let sketch = inspect("harbor.sketch");
    let Visual::Artwork(art) = &sketch.report.visual else {
        panic!()
    };
    assert!(art.previews.len() >= 2);
    assert!(
        sketch
            .report
            .rows
            .iter()
            .any(|r| r.value == "Font" && r.name == "Inter-Medium")
    );
    let layout = inspect("harbor.idml");
    let Visual::Artwork(art) = &layout.report.visual else {
        panic!()
    };
    let headline = layout
        .report
        .rows
        .iter()
        .find(|r| r.name == "Headline")
        .unwrap();
    assert!(headline.detail.contains("Evening"));
    assert!(
        art.elements
            .iter()
            .any(|e| e.bounds == Some([480., 0., 480., 650.]))
    );
    let &(index, ref path) = layout.report.media.first().unwrap();
    let link = &layout.report.rows[index];
    assert_eq!(link.value, "Linked asset");
    assert_eq!(&link.name, path);
}

#[test]
fn applications_have_metadata_and_trees() {
    for (ext, field, value) in [
        ("apk", "uses-permission", "android.permission.INTERNET"),
        ("jar", "Main-Class", "org.harbor.Main"),
        ("war", "Implementation-Version", "1.0"),
        ("ear", "Bundled dependency", "lib/harbor.jar"),
        ("crx", "permissions", "tabs"),
        ("xpi", "host_permissions", "https://example.org/*"),
    ] {
        assert_inventory(ext, field, value, true);
    }
}

#[test]
#[ignore = "uses isolated archive readers and 7-Zip"]
fn volumes_have_metadata_and_trees() {
    assert_inventory("iso", "Name", "HARBOR", false);
    assert_inventory("squashfs", "Compression", "zstd", false);
}

fn assert_inventory(ext: &str, field: &str, value: &str, art: bool) {
    let doc = inspect(&format!("harbor.{ext}"));
    assert!(matches!(doc.report.visual, Visual::Graph(_)));
    assert!(
        doc.report
            .rows
            .iter()
            .any(|r| r.name == field && r.value == value),
        "{ext}"
    );
    assert!(doc.report.rows.iter().any(|r| r.name == "Storage"), "{ext}");
    assert_eq!(doc.image.is_some(), art, "{ext}");
}

#[test]
fn dbc_layout_preserves_payload_size_and_counts_only_signals() {
    let input = br#"VERSION ""

NS_ :

BS_:

BU_: Node

BO_ 1 Small: 1 Node
 SG_ Low : 0|8@1+ (1,0) [0|255] "" Node

BO_ 2 Large: 64 Node
 SG_ First : 0|1@1+ (1,0) [0|1] "" Node
 SG_ Last : 511|1@1+ (1,0) [0|1] "" Node

BO_ 3 Empty: 8 Node

"#;
    let doc = dbc(input, &AtomicBool::new(false)).unwrap();
    assert!(doc.summary.starts_with("3 fields"));
    let Visual::Bits(layouts) = doc.visual else {
        panic!()
    };
    assert_eq!(
        layouts.iter().map(|l| l.payload_bytes).collect::<Vec<_>>(),
        [1, 64, 64, 8]
    );
    assert_eq!(layouts[2].bits, [511]);
    assert!(layouts[3].bits.is_empty());
}

#[test]
fn grouped_indesign_frames_preserve_parent_coordinates_and_story_breaks() {
    use std::io::{Seek, Write};
    let source = tempfile::NamedTempFile::new().unwrap();
    let mut zip = zip::ZipWriter::new(source.as_file());
    for (path, xml) in [
        ("designmap.xml", "<Document/>"),
        (
            "Spreads/one.xml",
            r#"<Spread><Group ItemTransform="1 0 0 1 150 50"><Group ItemTransform="2 0 0 2 0 0"><TextFrame Name="Label" ParentStory="a" GeometricBounds="0 0 4 6"/></Group></Group></Spread>"#,
        ),
        (
            "Stories/one.xml",
            r#"<Story Self="a"><CharacterStyleRange><Content>Se</Content></CharacterStyleRange><CharacterStyleRange><Content>a</Content><Br/><Br/><Content>Sky</Content></CharacterStyleRange></Story>"#,
        ),
    ] {
        zip.start_file(path, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(xml.as_bytes()).unwrap();
    }
    let mut file = zip.finish().unwrap();
    file.rewind().unwrap();
    let doc = artwork::read(file, "idml", &AtomicBool::new(false))
        .unwrap()
        .report;
    let row = doc.rows.iter().position(|r| r.name == "Label").unwrap();
    assert!(doc.rows[row].detail.starts_with("Sea\n\nSky"));
    let Visual::Artwork(layout) = doc.visual else {
        panic!()
    };
    assert_eq!(layout.elements[row].bounds, Some([150., 50., 12., 8.]));
}
