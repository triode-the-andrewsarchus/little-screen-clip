use super::*;

fn windows_sample(ext: &str) -> Vec<u8> {
    let mut logo = tempfile::NamedTempFile::new().unwrap();
    image::RgbaImage::new(48, 48)
        .write_to(logo.as_file_mut(), image::ImageFormat::Png)
        .unwrap();
    let script = concat!(
        include_str!("../../../../scripts/doc_windows_packages.py"),
        "\nimport sys\next = sys.argv[1]\n",
        "sys.stdout.buffer.write(cabinet_sample() if ext == 'cab' else ",
        "windows_package(ext, open('/input', 'rb').read()))",
    );
    sandbox::run(
        &File::open(logo.path()).unwrap(),
        script,
        &[ext.to_owned()],
        false,
        &AtomicBool::new(false),
    )
    .unwrap()
}

fn inspect_package(bytes: &[u8], ext: &str) -> Result<Inspection, String> {
    let package = tempfile::NamedTempFile::new().unwrap();
    std::fs::write(package.path(), bytes).unwrap();
    read(
        &mut File::open(package.path()).unwrap(),
        ext,
        &AtomicBool::new(false),
    )
}

#[test]
#[ignore = "requires bubblewrap and libarchive"]
fn windows_packages_resolve_qualified_logos_and_namespaced_capabilities() {
    for (ext, title) in [("msix", "Atlas Tide Log"), ("appx", "Atlas Pocket Guide")] {
        let bytes = windows_sample(ext);
        let Inspection { report, image } = inspect_package(&bytes, ext).unwrap();
        assert!(report.title.contains(title));
        assert!(image.is_some());
        let has = |key: &str, value: &str| {
            report
                .rows
                .iter()
                .any(|r| r.name == key && r.value.contains(value))
        };
        assert!(has("Version", "2.4.1.0"));
        assert!(has("Depends", "Atlas.Charts"));
        assert!(has("Capability", "internetClient"));
        assert!(has("Device capability", "location"));
        assert_eq!(has("Restricted capability", "runFullTrust"), ext == "msix");
        assert!(has("Icon candidate", "Assets/Tides.scale-200.png"));
        assert!(has("Signature file", "Not listed"));
        assert!(!report.limited);
    }
}

#[test]
#[ignore = "requires bubblewrap and libarchive"]
fn windows_packages_reject_duplicate_oversized_and_dtd_manifests() {
    use std::io::Write;

    for (data, duplicate, expected) in [
        (b"<Package/>".to_vec(), true, "ambiguous"),
        (vec![b' '; (2 << 20) + 1], false, "oversized"),
        (
            b"<!DOCTYPE Package><Package/>".to_vec(),
            false,
            "document types",
        ),
    ] {
        let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        archive.start_file("AppxManifest.xml", options).unwrap();
        archive.write_all(&data).unwrap();
        if duplicate {
            archive.start_file("APPXMANIFEST.XML", options).unwrap();
            archive.write_all(&data).unwrap();
        }
        let bytes = archive.finish().unwrap().into_inner();
        let error = inspect_package(&bytes, "appx").err().unwrap();
        assert!(error.contains(expected), "{error}");
    }
}

#[test]
#[ignore = "requires bubblewrap and libarchive"]
fn windows_packages_inventory_cabinet_and_bound_folder_offsets() {
    let mut bytes = windows_sample("cab");
    let report = inspect_package(&bytes, "cab").unwrap().report;
    assert!(
        report
            .rows
            .iter()
            .any(|r| r.name == "Compression" && r.value.contains("MSZIP"))
    );
    assert!(
        report
            .rows
            .iter()
            .any(|r| r.name == "Guide/Legend.txt" && r.detail.contains("36 bytes"))
    );
    assert!(inspect_package(&bytes[..70], "cab").is_err());
    let mut split = bytes.clone();
    split[30] = 2;
    let partial = inspect_package(&split, "cab").unwrap().report;
    assert!(partial.limited && partial.summary.contains("metadata only"));
    assert!(!partial.summary.contains("0 files"));
    bytes[36..40].fill(0xff);
    assert!(inspect_package(&bytes, "cab").is_err());
}
