use super::*;

fn sample() -> File {
    File::open(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../clip-file-formats/tests/fixtures/beacon.lottie"),
    )
    .unwrap()
}

#[test]
fn selected_animation_drives_both_strip_and_full_window() {
    let mut bytes = Vec::new();
    render(document(sample(), 0).unwrap(), 0, false, &mut bytes).unwrap();
    let cut = bytes.iter().position(|b| *b == b'\n').unwrap();
    let header: serde_json::Value = serde_json::from_slice(&bytes[..cut]).unwrap();
    assert_eq!(header["sections"], json!(["beacon", "signal"]));
    assert_eq!(header["omitted_images"], false);
    let frame = 144 * 144 * 4;
    let rgba = &bytes[cut + 1..];
    assert_eq!(rgba.len(), 12 * frame);
    assert_ne!(rgba[..frame], rgba[10 * frame..11 * frame]);
    assert!(document(sample(), 2).is_err());
    bytes.clear();
    render(document(sample(), 1).unwrap(), 68, true, &mut bytes).unwrap();
    let cut = bytes.iter().position(|b| *b == b'\n').unwrap();
    assert_eq!(bytes.len() - cut - 1, 320 * 320 * 4 * 4);
    assert!(render(document(sample(), 0).unwrap(), 72, true, &mut bytes).is_err());
}

fn archive(name: &str, body: &[u8]) -> File {
    let mut writer = zip::ZipWriter::new(tempfile::tempfile().unwrap());
    let opts = zip::write::SimpleFileOptions::default();
    writer.start_file("manifest.json", opts).unwrap();
    writeln!(writer, "{}", json!({"animations":[{"id":name}]})).unwrap();
    writer
        .start_file(format!("animations/{name}.json"), opts)
        .unwrap();
    writer.write_all(body).unwrap();
    writer.finish().unwrap()
}

#[test]
fn legacy_folder_accepts_a_vector_but_never_resolves_an_image_path() {
    let body = br#"{"v":"5.7.4","w":2,"h":1,"ip":0,"op":30,"fr":24,"layers":[{"ty":2,"refId":"0"}],"assets":[{"id":"0","p":"file:///unavailable.png"}]}"#;
    assert!(
        document(archive("drawing", body), 0)
            .unwrap()
            .omitted_images
    );
    let sound = br#"{"v":"5.7.4","w":2,"h":1,"ip":0,"op":30,"fr":24,"layers":[{"ty":6,"refId":"0"}],"assets":[{"id":"0","p":"sound.wav"}]}"#;
    assert!(!document(archive("sound", sound), 0).unwrap().omitted_images);
    assert!(document(archive("../drawing", body), 0).is_err());
    assert!(document(archive("drawing", b"{}"), 0).is_err());
}
