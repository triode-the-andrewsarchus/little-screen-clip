use super::*;

#[test]
fn classic_and_pro_report_the_same_layer_order_and_picture_as_the_viewer() {
    for ext in ["pxm", "pxd"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/fixtures/harbor.{ext}"));
        let drawing = read(File::open(path).unwrap()).unwrap().unwrap();
        assert_eq!(drawing.header["summary"], "520 × 320 px · 4 layers");
        let rows = drawing.header["rows"].as_array().unwrap();
        assert_eq!(rows[0][0], "Canvas");
        assert_eq!(rows[1][0], "Sky");
        assert_eq!(rows[4][0], "Water");
        assert_eq!(rows[5][0], "Saved preview");
        assert_eq!(drawing.header["limited"], false);
        let raster = image::load_from_memory(&drawing.image).unwrap();
        assert_eq!([raster.width(), raster.height()], [520, 320]);
    }
}

#[test]
fn blank_central_crc_requires_a_matching_local_record() {
    use zip::write::SimpleFileOptions;
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(b"PXMDMETA\0\0\0\0").unwrap();
    let mut writer = zip::ZipWriter::new(file);
    writer
        .start_file(
            "metadata.info",
            SimpleFileOptions::default().compression_method(CompressionMethod::Stored),
        )
        .unwrap();
    writer.write_all(b"fixture").unwrap();
    let file = writer.finish().unwrap();
    let zip = zip_content::absolute_package_archive(file.try_clone().unwrap(), 12).unwrap();
    file.write_all_at(&[0; 4], zip.central_directory_start() + 16)
        .unwrap();
    let read_record = || {
        let mut zip = zip_content::absolute_package_archive(file.try_clone()?, 12)?;
        member(&mut zip, &file, 12, "metadata.info")
    };
    assert_eq!(read_record().unwrap(), b"fixture");
    file.write_all_at(&[0; 4], 12 + 22).unwrap();
    assert!(read_record().is_err());
    file.write_all_at(&7_u32.to_le_bytes(), 12 + 22).unwrap();
    file.write_all_at(&[0; 4], 12 + 14).unwrap();
    assert!(read_record().is_err());
}

#[test]
fn associated_alpha_is_straightened_only_once() {
    use tiff::{
        encoder::{TiffEncoder, colortype},
        tags::Tag,
    };
    for (tag, red) in [(1_u16, 128), (2, 64)] {
        let mut bytes = io::Cursor::new(Vec::new());
        let mut tiff = TiffEncoder::new(&mut bytes).unwrap();
        let mut image = tiff.new_image::<colortype::RGBA8>(1, 1).unwrap();
        image
            .encoder()
            .write_tag(Tag::ExtraSamples, &[tag][..])
            .unwrap();
        image.write_data(&[64, 0, 0, 128]).unwrap();
        let png = picture::prepare(bytes.into_inner()).unwrap().unwrap();
        let image = image::load_from_memory(&png).unwrap().to_rgba8();
        assert_eq!(image.as_raw(), &[red, 0, 0, 128]);
    }
}

#[test]
fn oversized_records_and_sqlite_views_cannot_supply_layer_attributes() {
    let mut db = rusqlite::Connection::open_in_memory().unwrap();
    db.execute_batch("CREATE TABLE document_info(name TEXT, value TEXT);
        CREATE TABLE layer_info(layer_uuid TEXT, name TEXT, value TEXT);
        INSERT INTO layer_info VALUES ('A', 'PTImageIOFormatLayerNameInfoKey', CAST(zeroblob(8192) AS TEXT));
        CREATE TABLE document_layer AS SELECT 'A' AS layer_uuid, 'test' AS type, NULL AS parent_uuid, 0 AS index_at_parent;").unwrap();
    let layers = index::Layers::read(&db, false).unwrap();
    assert_eq!(layers.summary(), "1 layer");
    assert_eq!(layers.rows[0][0], "A");
    db.execute_batch(
        "ALTER TABLE document_layer RENAME TO raw_layers;
                      CREATE VIEW document_layer AS SELECT * FROM raw_layers;",
    )
    .unwrap();
    sqlite_snapshot::authorize_reads(&mut db).unwrap();
    assert!(index::Layers::read(&db, false).is_err());
}

#[test]
fn invalid_quick_look_images_keep_the_index_and_unsupported_layouts_defer() {
    use tiff::encoder::{TiffEncoder, colortype};
    let mut buffer = io::Cursor::new(Vec::new());
    let mut encoder = TiffEncoder::new(&mut buffer).unwrap();
    encoder
        .write_image::<colortype::Gray8>(1, 1, &[127])
        .unwrap();
    assert!(picture::prepare(buffer.into_inner()).unwrap().is_none());

    let fixture = include_bytes!("../../../tests/fixtures/harbor.pxd");
    let mut archive = ZipArchive::new(io::Cursor::new(fixture)).unwrap();
    let mut writer = zip::ZipWriter::new(tempfile::tempfile().unwrap());
    writer
        .raw_copy_file(archive.by_name("metadata.info").unwrap())
        .unwrap();
    writer
        .start_file(
            "QuickLook/Thumbnail.tiff",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
    writer.write_all(b"II*\0truncated").unwrap();
    let drawing = read(writer.finish().unwrap()).unwrap().unwrap();
    assert_eq!(drawing.header["summary"], "520 × 320 px · 4 layers");
    assert_eq!(drawing.header["limited"], true);
    assert!(drawing.image.is_empty());
}

#[test]
fn sort_metadata_skips_all_preview_blobs() {
    for ext in ["pxd", "pxm", "clip"] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(format!("tests/fixtures/harbor.{ext}"));
        let meta = inventory::read(File::open(path).unwrap(), ext).unwrap();
        assert!(matches!(meta.layers, Some(1..)));
        if ext != "clip" {
            assert_eq!(meta.dimensions, Some((520, 320)));
            assert_eq!(meta.layers, Some(4));
        }
    }
}
