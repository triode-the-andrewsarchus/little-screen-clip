use super::super::import_tests::package;
use super::*;
use image::ImageFormat;
use std::io::{Cursor, Write};

fn snapshot(extension: &str, bytes: &[u8]) -> Result<Preview, String> {
    read(
        Path::new(&format!("design.{extension}")),
        bytes,
        &AtomicBool::new(false),
    )
}

fn artwork() -> Vec<u8> {
    let image = image::RgbaImage::from_pixel(3, 2, image::Rgba([200, 75, 10, 255]));
    let mut data = Cursor::new(Vec::new());
    image.write_to(&mut data, ImageFormat::Png).unwrap();
    data.into_inner()
}

fn compound(streams: &[(&str, &[u8])]) -> Vec<u8> {
    let mut doc = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
    for &(name, data) in streams {
        doc.create_stream(name).unwrap().write_all(data).unwrap();
    }
    doc.into_inner().into_inner()
}

#[test]
fn revit_reads_only_the_project_preview_and_its_version() {
    let png = artwork();
    let mut info = vec![0; 14];
    info.extend(4u32.to_le_bytes());
    info.extend("2024".encode_utf16().flat_map(u16::to_le_bytes));
    info.extend(b"private-location");
    let ole = compound(&[("BasicFileInfo", &info), ("Attachment", &png)]);
    let view = snapshot("RVT", &ole).unwrap();
    assert!(view.image.is_none());
    assert_eq!(view.details, [("Revit version".into(), "2024".into())]);
    let ole = compound(&[("BasicFileInfo", &info), ("RevitPreview4.0", &png)]);
    assert_eq!(snapshot("rFa", &ole).unwrap().image.unwrap().width, 3);
    assert!(snapshot("ASM", &ole).is_err());
    assert!(detect(Path::new("main.asm"), b"section .text").is_none());
    assert!(read(Path::new("design.rvt"), &ole, &AtomicBool::new(true)).is_err());
}

#[test]
fn named_property_set_requires_a_bounded_clipboard_field() {
    let png = artwork();
    let mut data = vec![0; 48];
    data[..2].copy_from_slice(&[0xfe, 0xff]);
    data[44..48].copy_from_slice(&48u32.to_le_bytes());
    let size = png.len() as u32;
    for word in [28 + size, 1, 17, 16, 71, 4 + size, u32::MAX] {
        data.extend(word.to_le_bytes());
    }
    data.extend(png);
    let view = |data: &[u8]| {
        snapshot(
            "IDW",
            &compound(&[("\u{5}Zrxrt4arFafyu34gYa3l3ohgHg", data)]),
        )
        .unwrap()
    };
    assert_eq!(view(&data).image.unwrap().height, 2);
    data[68..72].copy_from_slice(&u32::MAX.to_le_bytes());
    assert!(view(&data).image.is_none());
}

#[test]
fn compressed_solidworks_preview_requires_a_valid_checksum() {
    let png = artwork();
    let mut crc = flate2::Crc::new();
    crc.update(&png);
    let mut writer = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::fast());
    writer.write_all(&png).unwrap();
    let data = writer.finish().unwrap();
    let mut bytes = SLDBLOCK.to_vec();
    for value in [0, crc.sum(), data.len() as u32, png.len() as u32, 10] {
        bytes.extend(value.to_le_bytes());
    }
    bytes.extend(b"PreviewPNG".iter().map(|b| b.rotate_right(4)));
    bytes.extend(data);
    assert_eq!(snapshot("slddrw", &bytes).unwrap().image.unwrap().width, 3);
    bytes[10] ^= 1;
    assert!(snapshot("slddrw", &bytes).is_err());
}

#[test]
fn distributed_fusion_uses_the_declared_root_and_skips_materials() {
    let png = artwork();
    let files = [
        ("Manifest.dat", b"FusionDocType".as_slice()),
        ("materials/thumb.png", png.as_slice()),
        ("FusionAssetName[Active]/Previews/small.png", png.as_slice()),
    ];
    let child = package(&files[..2]);
    assert!(snapshot("f3d", &child).unwrap().image.is_none());
    let bytes = package(&[
        ("Manifest.json", br#"{"root":"main.f3d"}"#),
        ("a.f3d", &child),
        ("main.f3d", &package(&files)),
    ]);
    let view = snapshot("F3Z", &bytes).unwrap();
    assert_eq!(view.image.unwrap().width, 3);
    assert!(
        view.details
            .contains(&("Fusion designs".into(), "2".into()))
    );
    assert!(snapshot("3dxml", &child).is_err());
}

#[test]
fn embedded_sketchup_and_dwf_packages_select_named_views() {
    let png = artwork();
    let mut sketch = SKP.to_vec();
    sketch.extend(b"\xff\xfe\xff\x04{\x002\x005\x00}\x00");
    sketch.extend(package(&[("meta/preview_thumbnail.png", &png)]));
    assert_eq!(snapshot("skp", &sketch).unwrap().image.unwrap().width, 3);
    let zip = package(&[("Manifest.xml", b"<Manifest/>"), ("preview.png", &png)]);
    let mut dwf = b"(DWF V06.00)".to_vec();
    dwf.extend(&zip);
    for (extension, body) in [("dwf", dwf), ("3dxml", zip)] {
        assert_eq!(snapshot(extension, &body).unwrap().image.unwrap().height, 2);
    }
}

#[test]
fn dwf_uses_absolute_offsets_and_namespaced_thumbnail_roles() {
    let manifest = br#"<dwf:Manifest xmlns:dwf="DWF-Manifest:6.0" version="6.0">
        <dwf:Properties><dwf:Property name="SourceProductName" value="Inventor"/></dwf:Properties>
        <dwf:Sections>
          <dwf:Section type="com.autodesk.dwf.eModelGlobal" name="global"/>
          <dwf:Section type="com.autodesk.dwf.eModel" title="Robot arm">
            <dwf:Toc>
              <dwf:Resource dwf:role="texture" dwf:href="preview.png"/>
              <dwf:Resource dwf:role="thumbnail" dwf:href="eModel_9\ABC.png"/>
              <dwf:Resource dwf:role="3d streaming graphics" dwf:href="eModel_9\ABC.w3d"/>
            </dwf:Toc>
          </dwf:Section>
        </dwf:Sections>
    </dwf:Manifest>"#;
    let mut output = Cursor::new(Vec::new());
    output.write_all(b"(DWF V06.01)").unwrap();
    let mut zip = zip::ZipWriter::new(output);
    let options = zip::write::SimpleFileOptions::default();
    zip.start_file("manifest.xml", options).unwrap();
    zip.write_all(manifest).unwrap();
    zip.start_file(r"eModel_9\ABC.png", options).unwrap();
    zip.write_all(&artwork()).unwrap();
    let bytes = zip.finish().unwrap().into_inner();
    assert!(crate::zip_content::archive(&bytes).is_err());
    assert!(crate::zip_content::archive(&bytes[12..]).is_err());
    assert!(crate::zip_content::prefixed_archive(&bytes, usize::MAX).is_err());
    let view = snapshot("DWF", &bytes).unwrap();
    assert_eq!(view.image.unwrap().width, 3);
    for pair in [
        ("DWF version", "06.01"),
        ("Created with", "Inventor"),
        ("Resources", "3"),
        ("Graphics streams", "1"),
        ("Declared previews", "1"),
        ("Models", "1"),
        ("Model 1", "Robot arm"),
    ] {
        assert!(view.details.contains(&(pair.0.into(), pair.1.into())));
    }
    let only_texture = package(&[("manifest.xml", manifest), ("preview.png", &artwork())]);
    assert!(snapshot("dwf", &only_texture).unwrap().image.is_none());
    let repackaged = package(&[
        ("dwf/documents/1/manifest.xml", manifest),
        ("dwf/documents/1/eModel_9/ABC.png", &artwork()),
    ]);
    assert_eq!(
        snapshot("dwfx", &repackaged).unwrap().image.unwrap().width,
        3
    );
}

#[test]
fn dwfx_lists_sheets_and_resolves_an_opc_cover_in_the_package_only() {
    let manifest = br#"<Manifest version="6.0"><Sections>
        <Section type="com.autodesk.dwf.ePlot" title="Plan &amp; layout"/>
        <Section type="com.autodesk.dwf.ePlot" name="Elevation"/>
    </Sections></Manifest>"#;
    let properties =
        br#"<DWFProperties><Property name="DWFFormatVersion" value="7.00"/></DWFProperties>"#;
    let rels = br#"<Relationships>
        <Relationship Type="metadata/thumbnail" TargetMode="External" Target="/x.png"/>
        <Relationship Type="metadata/thumbnail" Target="/data/B234.png"/>
    </Relationships>"#;
    let bytes = package(&[
        ("[Content_Types].xml", b"<Types/>"),
        ("dwf/documents/1/manifest.xml", manifest),
        ("dwf/documents/1/7.DWFProperties.xml", properties),
        ("dwf/documents/1/page.fpage", b"<FixedPage/>"),
        ("_rels/.rels", rels),
        ("data/B234.png", &artwork()),
    ]);
    let view = snapshot("dwfx", &bytes).unwrap();
    assert_eq!(view.image.unwrap().height, 2);
    for pair in [
        ("DWF version", "7.00"),
        ("Manifest version", "6.0"),
        ("Sheets", "2"),
        ("Sheet 1", "Plan & layout"),
        ("Sheet 2", "Elevation"),
        ("Fixed pages", "1"),
    ] {
        assert!(view.details.contains(&(pair.0.into(), pair.1.into())));
    }
    let malformed = package(&[(
        "manifest.xml",
        br#"<!DOCTYPE Manifest [<!ENTITY x 'entity'>]><Manifest>&x;</Manifest>"#,
    )]);
    assert!(snapshot("dwfx", &malformed).is_err());
}

#[test]
fn dwfx_maps_each_saved_view_to_its_sheet_and_deduplicates_the_cover() {
    let manifest = br#"<Manifest><Sections>
       <Section type="com.autodesk.dwf.ePlot" title="Plan">
         <Resource role="thumbnail" href="/pages/a.png"/>
       </Section>
       <Section type="com.autodesk.dwf.ePlot" title="Unpublished"/>
       <Section type="com.autodesk.dwf.eModel" title="Perspective">
         <Resource role="thumbnail" href="/pages/b.png"/>
       </Section>
    </Sections></Manifest>"#;
    let rels = br#"<Relationships>
        <Relationship Type="metadata/thumbnail" Target="/pages/a.png"/>
    </Relationships>"#;
    let mut second = Cursor::new(Vec::new());
    image::RgbaImage::new(7, 5)
        .write_to(&mut second, ImageFormat::Png)
        .unwrap();
    let data = package(&[
        ("_rels/.rels", rels),
        ("dwf/documents/1/manifest.xml", manifest),
        ("pages/a.png", &artwork()),
        ("pages/b.png", second.get_ref()),
    ]);
    let (view, sheets) =
        read_with_sheets(Path::new("plan.dwfx"), &data, &AtomicBool::new(false)).unwrap();
    assert!(!sheets.limited);
    assert_eq!(view.image, snapshot("dwfx", &data).unwrap().image);
    assert_eq!(sheets.images.len(), 2);
    for ((row, image), (title, width)) in
        sheets.images.iter().zip([("Plan", 3), ("Perspective", 7)])
    {
        assert_eq!(view.details[row.unwrap()].1, title);
        assert_eq!(image.width, width);
    }
}

#[test]
fn dwf_caps_sheet_decodes_and_keeps_the_full_count() {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut manifest = String::from("<Manifest>");
    let image = artwork();
    let options = zip::write::SimpleFileOptions::default();
    for i in 0..40 {
        zip.start_file(format!("{i}.png"), options).unwrap();
        zip.write_all(&image).unwrap();
        manifest.push_str(&format!(
            r#"<Section type="ePlot" title="Page {i}"><Resource role="thumbnail" href="{i}.png"/></Section>"#
        ));
    }
    manifest.push_str("</Manifest>");
    zip.start_file("manifest.xml", options).unwrap();
    zip.write_all(manifest.as_bytes()).unwrap();
    let data = zip.finish().unwrap().into_inner();
    let (view, sheets) =
        read_with_sheets(Path::new("plan.dwf"), &data, &AtomicBool::new(false)).unwrap();
    assert!(sheets.limited);
    assert_eq!(sheets.images.len(), 32);
    assert!(view.details.contains(&("Sheets".into(), "40".into())));
}

#[test]
fn archicad_uses_project_preview_object_only() {
    let mut bytes = b"ROF FDB ".to_vec();
    bytes.resize(32, 0);
    let mut object = vec![0; 256];
    object[..2].copy_from_slice(b"BL");
    object[2] = 16;
    object[9] = 0xb0;
    object[27] = 225;
    object[31..47].copy_from_slice(&[
        0x98, 0x8b, 0x37, 0xd8, 0x7c, 0x43, 0x47, 0x47, 0x86, 0x3d, 0xee, 0x9d, 0x09, 0x64, 0x69,
        0xd5,
    ]);
    let png = artwork();
    object[72..72 + png.len()].copy_from_slice(&png);
    bytes.extend(object);
    assert_eq!(snapshot("pln", &bytes).unwrap().image.unwrap().width, 3);
    bytes[63] ^= 1;
    assert!(snapshot("pla", &bytes).unwrap().image.is_none());
}

#[test]
fn acis_counts_only_records_and_local_point_ranges() {
    let text = b"700 0 1 0\n@4 Test @8 ACIS 7.0 @4 2005\n1 1e-6 1e-10\n\
        -0 body $-1 # -1 face $0 # -2 note @8 # face # #\n\
        -3 point $-1 -2 1 0 # -4 point $-1 4 3 -2 # End-of-ACIS-data";
    let preview = snapshot("SAT", text).unwrap();
    assert!(preview.image.is_none());
    for (field, value) in [
        ("Records", "5"),
        ("Faces", "1"),
        ("Point X", "-2.000000 – 4.000000"),
    ] {
        assert!(preview.details.contains(&(field.into(), value.into())));
    }
    assert!(snapshot("sat", &text[..text.len() - 20]).is_err());
    assert!(snapshot("sab", text).is_err());
}

#[test]
fn acis_binary_requires_record_boundaries_and_supports_asm_tables() {
    for signature in [b"ACIS BinaryFile", b"ASM BinaryFile4"] {
        let mut data = signature.to_vec();
        for value in [21800_u32, 0, 1, 0] {
            data.extend(value.to_le_bytes());
        }
        data.extend(b"\x07\x04Tool\x07\x04ACIS\x07\x00");
        for n in [1.0_f64, 1e-6, 1e-10] {
            data.push(6);
            data.extend(n.to_le_bytes());
        }
        data.extend(b"\x0d\x04body\x11\x0d\x05point\x13");
        for n in [1.25_f64, 2., 3.] {
            data.extend(n.to_le_bytes());
        }
        data.extend(b"\x11\x0e\x03End\x0e\x02of\x0e\x03ASM\x0d\x04data");
        let preview = snapshot("sab", &data).unwrap();
        assert!(preview.details.contains(&("Bodies".into(), "1".into())));
        assert!(preview.details.contains(&("Points".into(), "1".into())));
        for end in 0..data.len() {
            assert!(snapshot("sab", &data[..end]).is_err());
        }
    }
}

#[test]
fn creo_checks_model_kind_revision_and_thumbnail_offset() {
    let png = artwork();
    let mut doc =
        b"#UGC:2 DRAWING 1934 1460 800\n#- CMNM 009plate.drw\n#-END_OF_UGC_HEADER\n".to_vec();
    let line = |s: &str| format!("{s:#<80}\n");
    doc.extend(line("#UGC_TOC 2 1 81 17").bytes());
    let row = doc.len();
    doc.extend(
        line(&format!(
            "THMB_IMG_MAIN a2 {:x} {:x} 1934",
            15 + png.len(),
            png.len()
        ))
        .bytes(),
    );
    doc.extend(b"#THMB_IMG_MAIN\n");
    doc.extend(png);
    let view = snapshot("DrW.41", &doc).unwrap();
    assert_eq!(view.title, "Creo drawing");
    assert_eq!(view.image.unwrap().width, 3);
    assert!(
        view.details
            .contains(&("File revision".into(), "41".into()))
    );
    assert!(view.details.contains(&("Model".into(), "plate.drw".into())));
    assert!(snapshot("drw", &doc).is_ok());
    assert!(snapshot("drw.test", &doc).is_err());
    assert!(snapshot("asm.1", &doc).is_err());
    assert!(snapshot("prt", &doc).is_err());
    assert!(snapshot("prt.1", b"SPLMSSTR").is_err());
    // A fake pointer into another section must never select a nearby image.
    doc[row + 14] = b'9';
    assert!(snapshot("drw.2", &doc).unwrap().image.is_none());
}

#[test]
fn creo_numbered_parts_and_assemblies_do_not_override_generic_names() {
    for (ext, kind) in [("PRT", "PART"), ("asm", "ASSEMBLY")] {
        let path = format!("piece.{ext}.7");
        let data = format!("#UGC:1 {kind} 800\n#-END_OF_UGC_HEADER\n#P_OBJECT 800\n");
        assert_eq!(
            creo_extension(Path::new(&path)),
            Some(ext.to_ascii_lowercase().as_str())
        );
        assert!(snapshot(&format!("{ext}.7"), data.as_bytes()).is_ok());
        assert!(snapshot(ext, b"#UGC:2 PART 12\n").is_err());
        assert!(snapshot(ext, b"section .text\n").is_err());
    }
}

#[test]
fn inventor_assembly_counts_instances_only_in_a_paired_browser_stream() {
    let mut raw = vec![0; 13];
    for (name, class) in [
        ("Pin:1", "AmPartInstEntry"),
        ("Pin:2", "AmPartInstEntry"),
        ("Mate:1", "AmMateEntry"),
        ("Other:1", "NotPartInstEntry"),
    ] {
        for value in [name, class] {
            raw.extend((value.encode_utf16().count() as u32).to_le_bytes());
            raw.extend(value.encode_utf16().flat_map(u16::to_le_bytes));
        }
    }
    let mut encoder = flate2::write::ZlibEncoder::new(vec![0; 18], flate2::Compression::fast());
    encoder.write_all(&raw).unwrap();
    let packed = encoder.finish().unwrap();
    let file = |segment: &str| {
        let mut meta = b"\x19\0\0\0RSe Meta Stream Version 8".to_vec();
        meta.resize(47, 0);
        meta.extend((segment.len() as u32).to_le_bytes());
        meta.extend(segment.encode_utf16().flat_map(u16::to_le_bytes));
        let mut doc = cfb::CompoundFile::create(Cursor::new(Vec::new())).unwrap();
        doc.create_storage("RSeStorage").unwrap();
        for (kind, data) in [("M", &meta), ("B", &packed)] {
            doc.create_stream(format!("RSeStorage/{kind}abcdefghijklmnopqrstuvwxyz"))
                .unwrap()
                .write_all(data)
                .unwrap();
        }
        doc.into_inner().into_inner()
    };
    let view = snapshot("iam", &file("AmBrowserSegment")).unwrap();
    assert!(
        view.details
            .contains(&("2 × Component".into(), "Pin".into()))
    );
    assert!(
        view.details
            .contains(&("Mate constraints".into(), "1".into()))
    );
    assert!(
        snapshot("iam", &file("AmGraphicsSegment"))
            .unwrap()
            .details
            .is_empty()
    );
}
