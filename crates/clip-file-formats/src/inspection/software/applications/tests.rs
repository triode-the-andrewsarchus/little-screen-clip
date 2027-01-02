use super::*;
use std::io::{Cursor, Write};
use zip::write::SimpleFileOptions;

fn zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, body) in entries {
        writer
            .start_file(*name, SimpleFileOptions::default())
            .unwrap();
        writer.write_all(body).unwrap();
    }
    writer.finish().unwrap().into_inner()
}

fn inspect(bytes: &[u8], ext: &str) -> Result<(Package, Option<ImageThumbnail>)> {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all(bytes).unwrap();
    read(&file, ext, &AtomicBool::new(false), true)
}

fn field(package: &Package, key: &str, value: &str) -> bool {
    package.fields.iter().any(|(k, v)| k == key && v == value)
}

#[test]
fn crx2_and_3_lengths_locate_the_exact_payload_and_localized_manifest() {
    let payload=zip(&[
        ("manifest.json", br#"{"name":"__MSG_app__","default_locale":"es","manifest_version":3,"content_scripts":[{"matches":["https://example.org/*"]}]}"#),
        ("_locales/es/messages.json",br#"{"app":{"message":"Barco"}}"#),
    ]);
    for header in [
        b"Cr24\x02\0\0\0\x02\0\0\0\x03\0\0\0abcde".as_slice(),
        b"Cr24\x03\0\0\0\x02\0\0\0xy",
    ] {
        let mut bytes = [header, payload.as_slice()].concat();
        let (package, _) = inspect(&bytes, "crx").unwrap();
        assert!(field(&package, "Name", "Barco"));
        assert!(field(&package, "Injects into", "https://example.org/*"));
        bytes[8] = 1;
        assert!(inspect(&bytes, "crx").is_err());
    }
    assert!(inspect(&payload, "crx").is_err());
}

#[test]
fn manifest_follows_truncated_inventory_and_unsafe_paths_are_skipped() {
    let mut writer = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    writer.start_file("../escape", options).unwrap();
    for i in 0..10001 {
        writer.start_file(format!("assets/{i}"), options).unwrap();
    }
    writer.start_file("META-INF/MANIFEST.MF", options).unwrap();
    writer
        .write_all(b"Implementation-Title: Caf\xc3\r\n \xa9\r\n\r\nName: entry\r\n")
        .unwrap();
    let bytes = writer.finish().unwrap().into_inner();
    let (package, _) = inspect(&bytes, "jar").unwrap();
    assert!(field(&package, "Name", "Café"));
    assert!(!field(&package, "Name", "entry"));
    assert!(package.limited && package.files.len() <= 10000);
    assert!(
        package
            .files
            .iter()
            .all(|(name, _, _)| !name.contains(".."))
    );
}

#[test]
fn extension_skips_damaged_art_and_rejects_repeated_manifest_names() {
    let mut image = Cursor::new(Vec::new());
    image::RgbaImage::new(16, 16)
        .write_to(&mut image, image::ImageFormat::Png)
        .unwrap();
    let manifest = br#"{"manifest_version":3,"icons":{"256":"bad.png","16":"/good.png"}}"#;
    let bytes = zip(&[
        ("manifest.json", manifest),
        ("bad.png", &vec![0; (2 << 20) + 1]),
        ("good.png", image.get_ref()),
    ]);
    let (package, thumb) = inspect(&bytes, "xpi").unwrap();
    assert!(package.limited && thumb.is_some());
    assert!(field(&package, "Icon candidate", "good.png"));
    let mut duplicate = zip(&[("manifest.json", manifest), ("manifesz.json", manifest)]);
    for i in 0..duplicate.len() - 13 {
        if duplicate[i..].starts_with(b"manifesz.json") {
            duplicate[i + 7] = b't';
        }
    }
    assert!(inspect(&duplicate, "xpi").is_err());
}

#[test]
fn windows_namespaces_signature_and_qualified_asset_paths() {
    let manifest=br#"<Package xmlns="http://schemas.microsoft.com/appx/manifest/foundation/windows10"
        xmlns:uap="urn:example" xmlns:rescap="http://schemas.microsoft.com/appx/manifest/foundation/windows10/restrictedcapabilities">
        <Identity Name="Demo" Publisher="CN=Example" Version="1.2.3.4"/>
        <Properties><DisplayName>ms-resource:Title</DisplayName></Properties>
        <Applications><Application Id="App"><uap:VisualElements Square44x44Logo="Assets\Logo.png"/></Application></Applications>
        <Capabilities><rescap:Capability Name="runFullTrust"/></Capabilities>
        </Package>"#;
    let mut icon = Cursor::new(Vec::new());
    image::RgbaImage::new(32, 32)
        .write_to(&mut icon, image::ImageFormat::Png)
        .unwrap();
    let bytes = zip(&[
        ("APPXMANIFEST.XML", manifest),
        ("appxsignature.p7x", b"x"),
        ("other/logo.png", b"invalid"),
        (
            "Assets\\Logo.targetsize-32_altform-unplated.png",
            icon.get_ref(),
        ),
    ]);
    for ext in ["appx", "msix"] {
        let (package, thumb) = inspect(&bytes, ext).unwrap();
        assert!(thumb.is_some() && !package.limited);
        assert!(field(&package, "Name", "Demo"));
        assert!(field(&package, "Restricted capability", "runFullTrust"));
        assert!(field(&package, "Signature file", "Present · unverified"));
        assert!(field(
            &package,
            "Icon candidate",
            "Assets/Logo.targetsize-32_altform-unplated.png"
        ));
    }
    let wrong = String::from_utf8_lossy(manifest).replace("<Identity", "<uap:Identity");
    assert!(inspect(&zip(&[("AppxManifest.xml", wrong.as_bytes())]), "msix").is_err());
}

#[test]
fn android_text_and_invalid_binary_manifest_bounds() {
    let text=br#"<manifest xmlns:a="http://schemas.android.com/apk/res/android" package="test.app" a:versionName="3"><uses-sdk a:minSdkVersion="23"/><activity a:name="Demo"/></manifest>"#;
    let bytes = zip(&[("AndroidManifest.xml", text)]);
    let (package, _) = inspect(&bytes, "apk").unwrap();
    assert!(field(&package, "versionName", "3"));
    assert!(field(&package, "minSdkVersion", "23"));
    assert!(field(&package, "activity", "Demo"));

    let apk = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/harbor.apk"
    ));
    let mut archive = zip_content::archive(apk).unwrap();
    let bytes = zip_content::entry(&mut archive, "AndroidManifest.xml", 1 << 20).unwrap();
    let pool_len = u32::from_le_bytes(bytes[12..16].try_into().unwrap()) as usize;
    let mut repeated = bytes[..8 + pool_len].to_vec();
    repeated.extend_from_slice(&bytes[8..]);
    let length = repeated.len() as u32;
    repeated[4..8].copy_from_slice(&length.to_le_bytes());
    let duplicate = zip(&[("AndroidManifest.xml", &repeated)]);
    assert!(
        matches!(inspect(&duplicate,"apk"),Err(reason) if reason.contains("Duplicate Android string pool"))
    );

    // Root end, string pool size and count, pool start and first string offset.
    for at in [4, 12, 16, 28, 36] {
        let mut malformed = bytes.clone();
        malformed[at..at + 4].fill(255);
        assert!(
            inspect(&zip(&[("AndroidManifest.xml", &malformed)]), "apk").is_err(),
            "{at}"
        );
    }
}
