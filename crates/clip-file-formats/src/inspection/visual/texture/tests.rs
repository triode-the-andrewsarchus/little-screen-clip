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

#[test]
fn valve_header_rows_flags_and_low_res_preview_align_with_mip_start() {
    let mut data = vec![0u8; 104];
    data[..4].copy_from_slice(b"VTF\0");
    for (at, value) in [
        (4, 7),
        (8, 5),
        (12, 96),
        (16, 4),
        (18, 4),
        (20, 0x41), // PointSample | SRGB
        (24, 2),    // 2 frames
        (52, 13),   // DXT1
        (56, 1),    // 1 mip
        (57, 13),   // DXT1 low-res
        (61, 4),
        (62, 4),
        (63, 1),
        (68, 2),
        (80, 0x01), // Low-res resource
        (84, 96),
        (88, 0x30), // High-res resource
        (92, 104),
    ] {
        data[at] = value;
    }
    // Low-res 4x4 green DXT1 block at offset 96
    data[96..104].copy_from_slice(&[0xe0, 0x07, 0, 0, 0, 0, 0, 0]);
    // High-res 2 frames x 4x4 red/blue DXT1 blocks at offset 104
    data.extend([0x00, 0xf8, 0, 0, 0, 0, 0, 0]);
    data.extend([0x1f, 0x00, 0, 0, 0, 0, 0, 0]);
    let mut report = Report::default();
    let t = read(&data, "vtf", &mut report, &AtomicBool::new(false)).unwrap();
    assert!(report.rows.iter().any(|r| r.name == "VTF header"
        && r.value.contains("v7.5")
        && r.value.contains("2 frames")));
    assert!(report.rows.iter().any(|r| r.name == "VTF flags"
        && r.detail.contains("PointSample")
        && r.detail.contains("SRGB")));
    assert!(report.rows.iter().any(|r| r.name == "Low-res preview"
        && r.value == "4 × 4"
        && r.detail.contains("decoded")));
    assert_eq!(
        t.low_res.as_ref().unwrap().get_pixel(0, 0).0,
        [0, 255, 0, 255]
    );
    assert_eq!(report.rows[t.mip_start].name, "Mip 0");
}

fn dds(words: &[(usize, u32)]) -> Vec<u8> {
    let mut data = vec![0; 128];
    data[..4].copy_from_slice(b"DDS ");
    for &(offset, word) in [
        (4, 124),
        (8, 0x1007),
        (12, 1),
        (16, 1),
        (76, 32),
        (80, 4),
        (108, 0x1000),
    ]
    .iter()
    .chain(words)
    {
        data[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
    }
    data
}

fn dx10(format: u32, cubes: u32, alpha: u32) -> Vec<u8> {
    let mut data = dds(&[(12, 2), (16, 2), (28, 2)]);
    data[84..88].copy_from_slice(b"DX10");
    for value in [
        format,
        3,
        if cubes > 0 { 4 } else { 0 },
        cubes.max(1),
        alpha,
    ] {
        data.extend(value.to_le_bytes());
    }
    data
}

#[test]
fn dds_dx10_cube_arrays_keep_each_faces_mips_together() {
    let mut data = dx10(28, 2, 1);
    for surface in 0..12 {
        data.extend([surface, 22, 88, 255].repeat(4));
        data.extend([100 + surface, 66, 99, 255]);
    }
    let t = parse("dds", &data).unwrap();
    assert_eq!((t.layers, t.faces, t.mips.len()), (2, 6, 2));
    for i in 0..12 {
        assert_eq!(
            t.mips[0].surfaces[i].get_pixel(1, 1).0,
            [i as u8, 22, 88, 255]
        );
        assert_eq!(
            t.mips[1].surfaces[i].get_pixel(0, 0).0,
            [100 + i as u8, 66, 99, 255]
        );
    }
    for end in 0..data.len() {
        assert!(parse("dds", &data[..end]).is_err(), "{end}");
    }
}

#[test]
fn dds_samples_bc1_edges_and_skips_the_remaining_blocks_to_the_next_mip() {
    let mut data = dds(&[(12, 4), (16, 5), (28, 2)]);
    data[84..88].copy_from_slice(b"DXT1");
    for color in [0xf800u16, 0x7e0, 0x1f] {
        data.extend(color.to_le_bytes());
        data.extend([0; 6]);
    }
    let t = parse("dds", &data).unwrap();
    let first = &t.mips[0].surfaces[0];
    assert_eq!(first.get_pixel(0, 3).0, [255, 0, 0, 255]);
    assert_eq!(first.get_pixel(4, 0).0, [0, 255, 0, 255]);
    assert_eq!(t.mips[1].surfaces[0].get_pixel(0, 0).0, [0, 0, 255, 255]);
    assert_eq!(t.thumbnail().unwrap().width, 5);
    data[112..116].copy_from_slice(&0x600u32.to_le_bytes());
    assert!(parse("dds", &data).is_err());
}

#[test]
fn dds_interprets_packed_rgb_and_row_padding_and_rejects_invalid_masks() {
    let mut data = dds(&[
        (8, 0x100f),
        (12, 2),
        (20, 4),
        (80, 64),
        (88, 16),
        (92, 0xf800),
        (96, 0x7e0),
        (100, 31),
    ]);
    data.extend([0, 248, 42, 42, 31, 0, 55, 55]);
    let t = parse("dds", &data).unwrap();
    assert_eq!(
        t.mips[0].surfaces[0].as_raw(),
        &[255, 0, 0, 255, 0, 0, 255, 255]
    );
    for mask in [0xf810u32, 0x18000, 0x8100] {
        data[92..96].copy_from_slice(&mask.to_le_bytes());
        assert!(parse("dds", &data).is_err());
    }
}

#[test]
fn dds_respects_straight_premultiplied_and_opaque_alpha() {
    for (alpha, expected) in [
        (1, [64, 32, 128, 128]),
        (2, [128, 64, 255, 128]),
        (3, [64, 32, 128, 255]),
    ] {
        let mut data = dx10(87, 0, alpha);
        data.extend([128, 32, 64, 128].repeat(5));
        let t = parse("dds", &data).unwrap();
        assert_eq!(t.mips[0].surfaces[0].get_pixel(0, 0).0, expected);
    }
}

#[test]
fn dds_unknown_formats_stay_metadata_only_and_invalid_dimensions_are_declined() {
    let original = dx10(79, 0, 0); // Typeless BC4.
    let t = parse("dds", &original).unwrap();
    assert!(t.mips.is_empty());
    assert!(t.format.contains("DXGI 79"));
    for (offset, word) in [
        (4, 0),
        (76, 0),
        (16, 0),
        (12, 32769),
        (28, 3),
        (24, 2),
        (132, 4),
        (140, 0),
        (140, u32::MAX),
    ] {
        let mut data = original.clone();
        data[offset..offset + 4].copy_from_slice(&word.to_le_bytes());
        assert!(parse("dds", &data).is_err(), "{offset}");
    }
}
