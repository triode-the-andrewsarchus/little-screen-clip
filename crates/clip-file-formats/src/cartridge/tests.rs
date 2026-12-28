use super::*;

fn read(ext: &str, bytes: &[u8]) -> Result<Document, String> {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join(format!("sample.{ext}"));
    std::fs::write(&path, bytes).unwrap();
    Document::read(&path, &AtomicBool::new(false))
}

#[test]
fn nes_size_includes_trainer_and_extended_mapper() {
    let mut bytes = vec![0; 16 + 16384 + 512];
    bytes[..10].copy_from_slice(b"NES\x1a\x01\x00\x34\x48\x02\x00");
    let doc = read("NES", &bytes).unwrap();
    assert!(doc.facts.contains(&("Mapper", "579".into())));
    assert!(doc.notices.is_empty());
    bytes.pop();
    assert!(!read("nes", &bytes).unwrap().notices.is_empty());
}

#[test]
fn word_order_comes_from_bytes_and_original_header_is_preserved() {
    let mut bytes = [0; 64];
    bytes[..4].copy_from_slice(&[0x80, 0x37, 0x12, 0x40]);
    bytes[32..39].copy_from_slice(b"HORIZON");
    bytes[59..63].copy_from_slice(b"NABE");
    for (ext, n) in [("n64", 1), ("z64", 2), ("v64", 4)] {
        let mut copy = bytes;
        for word in copy.chunks_exact_mut(n) {
            word.reverse();
        }
        let doc = read(ext, &copy).unwrap();
        assert_eq!(doc.title, "HORIZON");
        assert_eq!(doc.header, copy);
        assert!(doc.facts.contains(&("Game code", "NABE".into())));
    }
}

#[test]
fn snes_finds_hirom_behind_copier_prefix() {
    let mut bytes = vec![0; 65536 + 512];
    let offset = 0xffc0 + 512;
    bytes[offset..offset + 6].copy_from_slice(b"HARBOR");
    bytes[offset + 21] = 0x31;
    bytes[offset + 28..offset + 32].copy_from_slice(&[0x55, 0x55, 0xaa, 0xaa]);
    for ext in ["smc", "sfc"] {
        let doc = read(ext, &bytes).unwrap();
        assert_eq!(doc.header_offset, offset as u64);
        assert_eq!(doc.title, "HARBOR");
        assert!(doc.notices.is_empty());
    }
}

#[test]
fn ds_decodes_tiled_banner_and_ignores_bad_offsets() {
    let mut bytes = vec![0; 0x640];
    bytes[0..4].copy_from_slice(b"DEMO");
    bytes[0x68..0x6c].copy_from_slice(&0x200u32.to_le_bytes());
    let banner = &mut bytes[0x200..];
    banner[0] = 1;
    banner[0x20 + 32] = 0x10;
    banner[0x222] = 31;
    banner[0x340..0x344].copy_from_slice(b"H\0i\0");
    let doc = read("nds", &bytes).unwrap();
    assert_eq!(doc.title, "Hi");
    let icon = doc.icon.unwrap();
    assert_eq!(
        &icon.premultiplied_rgba[32..40],
        &[0, 0, 0, 0, 255, 0, 0, 255]
    );
    bytes[0x68..0x6c].copy_from_slice(&u32::MAX.to_le_bytes());
    let doc = read("nds", &bytes).unwrap();
    assert!(doc.icon.is_none());
    assert_eq!(doc.title, "DEMO");
}

#[test]
fn game_boy_size_and_header_check_are_independent() {
    let mut bytes = vec![0; 32768];
    bytes[0x134..0x138].copy_from_slice(b"DEMO");
    bytes[0x143] = 0xc0;
    bytes[0x14d] = bytes[0x134..=0x14c]
        .iter()
        .fold(0u8, |s, b| s.wrapping_sub(*b).wrapping_sub(1));
    let doc = read("gb", &bytes).unwrap();
    assert_eq!(doc.platform, Platform::Gbc);
    assert!(doc.notices.is_empty());
    bytes[0x148] = 3;
    assert_eq!(read("gbc", &bytes).unwrap().notices.len(), 2);
}

#[test]
fn advance_and_sega_headers_expose_codes() {
    let mut bytes = vec![0; 0x200];
    bytes[0xac..0xb0].copy_from_slice(b"ETCJ");
    bytes[0xb2] = 0x96;
    assert!(
        read("gba", &bytes)
            .unwrap()
            .facts
            .contains(&("Game code", "ETCJ".into()))
    );
    bytes[0x100..0x104].copy_from_slice(b"SEGA");
    bytes[0x150..0x154].copy_from_slice(b"DEMO");
    assert_eq!(read("gen", &bytes).unwrap().title, "DEMO");
    bytes.resize(0x2000, 0);
    bytes[0x1ff0..0x1ff8].copy_from_slice(b"TMR SEGA");
    bytes[0x1fff] = 0x60;
    assert_eq!(read("gg", &bytes).unwrap().platform, Platform::GameGear);
    bytes[0x1fff] = 0x30;
    assert_eq!(
        read("sms", &bytes).unwrap().platform,
        Platform::MasterSystem
    );
}

#[test]
fn incomplete_headers_and_wrong_signatures_are_not_identified() {
    for ext in ["nes", "n64", "nds", "gb", "gba", "sfc", "sms", "gg", "gen"] {
        assert!(read(ext, &[0; 10]).is_err());
        assert!(read(ext, &[0; 65536]).is_err());
    }
}
