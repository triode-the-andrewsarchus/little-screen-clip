use super::*;
fn parse(ext: &str, input: &[u8]) -> Result<Texture> {
    read(input, ext, &mut Report::default(), &AtomicBool::new(false))
}
#[test]
fn cubemap_mips_keep_faces_in_wire_order() {
    let bytes = include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/survey.ktx"
    ));
    let t = parse("ktx", bytes).unwrap();
    assert_eq!((t.faces, t.mips.len(), t.mips[5].width), (6, 6, 1));
    assert_eq!(t.mips[0].surfaces[0].get_pixel(0, 0).0, [28, 160, 221, 255]);
    assert_ne!(t.mips[0].surfaces[0], t.mips[0].surfaces[1]);
    assert!(parse("ktx", &bytes[..bytes.len() - 1]).is_err());
}
#[test]
fn ktx2_zstd_layers_and_invalid_expanded_size() {
    let mut header = vec![0u8; 128];
    header[..12].copy_from_slice(b"\xabKTX 20\xbb\r\n\x1a\n");
    for (at, value) in [
        (12, 37),
        (16, 1),
        (20, 1),
        (24, 1),
        (32, 2),
        (36, 1),
        (40, 1),
        (44, 2),
        (48, 104),
        (52, 24),
        (80, 128),
        (96, 8),
        (104, 24),
    ] {
        header[at] = value;
    }
    let bytes = zstd::stream::encode_all(&[20, 40, 30, 255, 120, 60, 70, 128][..], 1).unwrap();
    header[88] = bytes.len() as u8;
    header.extend(bytes);
    let t = parse("ktx2", &header).unwrap();
    assert_eq!(t.layers, 2);
    assert_eq!(t.mips[0].surfaces[1].get_pixel(0, 0).0, [120, 60, 70, 128]);
    header[96] = 32;
    assert!(parse("ktx2", &header).is_err());
}
#[test]
fn valve_dxt1_reads_smallest_mip_first_and_locates_resource() {
    let mut data = vec![0; 96];
    data[..4].copy_from_slice(b"VTF\0");
    for (at, value) in [
        (4, 7),
        (8, 5),
        (12, 88),
        (16, 4),
        (18, 4),
        (24, 1),
        (52, 13),
        (56, 2),
        (63, 1),
        (68, 1),
        (80, 48),
        (84, 96),
    ] {
        data[at] = value;
    }
    data.extend([0x1f, 0, 0, 0, 0, 0, 0, 0, 0, 0xf8, 0, 0, 0, 0, 0, 0]);
    let t = parse("vtf", &data).unwrap();
    assert_eq!(t.mips[0].surfaces[0].get_pixel(0, 0).0, [255, 0, 0, 255]);
    assert_eq!(t.mips[1].surfaces[0].get_pixel(0, 0).0, [0, 0, 255, 255]);
    data[84] = 30;
    assert!(parse("vtf", &data).is_err());
}
