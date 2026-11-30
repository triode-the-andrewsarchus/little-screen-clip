use super::*;
use std::fmt::Write as _;
use std::io::Cursor;

static STOP: AtomicBool = AtomicBool::new(false);

fn load(path: &str, bytes: &[u8]) -> Document {
    preview(Path::new(path), Cursor::new(bytes), &STOP).unwrap()
}

#[test]
fn flipper_classic_preserves_missing_bytes_and_sector_positions() {
    let source = b"Filetype: Flipper NFC device\nVersion: 4\nDevice type: Mifare Classic\nUID: 00 12 34 56\nMifare Classic type: 4K\nATQA: 00 04\nBlock 143: 00 01 02 03 04 05 ?? XX 08 09 0A 0B 0C 0D 0E 0F\n";
    assert!(recognizes(source, Path::new("fixture.nfc")));
    let Document::Memory(memory) = load("fixture.nfc", source) else {
        panic!("memory expected")
    };
    assert_eq!(memory.rows.len(), 256);
    assert_eq!(memory.coverage(), [14, 4096]);
    let trailer = &memory.window(143..144)[0];
    assert_eq!(trailer.sector, Some(32));
    assert_eq!(trailer.role, RowRole::SectorTrailer);
    assert_eq!(trailer.bytes[0], Some(0));
    assert_eq!(trailer.bytes[6], None);
    assert!(!recognizes(source, Path::new("not-an-ibutton.ibtn")));
}

#[test]
fn flipper_1wire_keeps_rom_integrity_and_sram_regions() {
    let source = b"Filetype: Flipper iButton key\nVersion: 2\nProtocol: DS1992\nRom Data: 08 00 00 00 00 00 00 3D\nSram Data: 42 65 6E 63 68 00\n";
    let Document::Memory(memory) = load("fixture.ibtn", source) else {
        panic!("memory expected")
    };
    assert_eq!(memory.rows.len(), 2);
    assert_eq!(memory.rows[0].role, RowRole::Rom);
    assert_eq!(memory.rows[1].name, "SRAM 0");
    assert_eq!(memory.rows[1].bytes[0], Some(0x42));
    assert_eq!(memory.rom_check.unwrap().calculated, 0xf1);
    assert!(!memory.rom_check.unwrap().valid());
    let examples = b"Filetype: Flipper iButton key\nVersion: 1\nKey type: Dallas\nData: 08 DE AD BE EF FA CE 4E\n";
    let Document::Memory(dallas) = load("legacy.ibtn", examples) else {
        panic!("memory expected")
    };
    assert!(dallas.rom_check.unwrap().valid());
}

#[test]
fn raw_and_hex_dumps_agree_without_stealing_rfc5322_email() {
    let raw = vec![0; 1024];
    let hex = "00000000000000000000000000000000\n".repeat(64);
    assert!(recognizes(hex.as_bytes(), Path::new("fixture.eml")));
    assert!(!recognizes_with_length(
        hex.as_bytes(),
        Path::new("partial.eml"),
        hex.len() as u64 + 32,
    ));
    let email = format!("From: sender@example.test\nSubject: tag testing\n\n{hex}");
    assert!(!recognizes(email.as_bytes(), Path::new("email.eml")));
    let Document::Memory(raw) = load("fixture.mfd", &raw) else {
        panic!("memory expected")
    };
    let Document::Memory(hex) = load("fixture.eml", hex.as_bytes()) else {
        panic!("memory expected")
    };
    assert_eq!(raw.rows, hex.rows);
    assert_eq!(raw.rows[3].role, RowRole::SectorTrailer);
}

#[test]
fn trace_probe_distinguishes_can_and_exact_frames_seek_through_checkpoints() {
    let mut trace = Vec::new();
    for row in 0..1024_u32 {
        trace.extend((u32::MAX - 500).wrapping_add(row).to_le_bytes());
        trace.extend(15_u16.to_le_bytes());
        let length = if row % 2 == 0 { 2_u16 } else { 0x8002 };
        trace.extend(length.to_le_bytes());
        trace.extend([(row % 253) as u8, 0x00, 0x80]);
    }
    assert!(recognizes(&trace, Path::new("framed.trace")));
    assert!(!recognizes(
        b"date Mon Jan 1\nbase hex timestamps absolute\n0.00 1 123 Rx d 0\n",
        Path::new("can.trace")
    ));
    let mut truncated = trace.clone();
    truncated.pop();
    assert!(!recognizes(&truncated, Path::new("truncated.trace")));
    let index = build_trace_index(Cursor::new(&trace), &STOP).unwrap();
    assert_eq!(index.rows(), 1024);
    assert_eq!(index.bin_frames, 2);
    assert_eq!(index.bins.iter().map(|bin| bin.tags).sum::<u64>(), 512);
    let meta = read_frame_info(Cursor::new(&trace), &index, 500..503, &STOP).unwrap();
    let frames = read_frames(Cursor::new(&trace), &index, 500..503, &STOP).unwrap();
    assert_eq!(frames[1].info, meta[1]);
    assert_eq!(frames[1].data, [248, 0]);
    assert_eq!(frames[1].parity, [0x80]);
    assert_eq!(frames[1].info.timestamp_ticks, 0);
}

#[test]
fn graph_buffer_overview_retains_single_sample_peaks_and_exact_rows() {
    let mut signal = String::new();
    for row in 0..20_000 {
        let sample = if row == 12_345 { 127 } else { -3 };
        writeln!(signal, "{sample}").unwrap();
    }
    assert!(recognizes_with_length(
        &signal.as_bytes()[..400],
        Path::new("graph.pm3"),
        signal.len() as u64
    ));
    let Document::Signal(preview) = load("graph.pm3", signal.as_bytes()) else {
        panic!("signal expected")
    };
    assert_eq!(preview.samples.len(), 4096);
    assert!(!preview.complete);
    let index = build_signal_index(Cursor::new(&signal), &STOP).unwrap();
    assert_eq!(index.samples(), 20_000);
    assert!(index.bins.iter().any(|bin| bin.max == 127));
    let samples = read_samples(Cursor::new(&signal), &index, 12_344..12_347, &STOP).unwrap();
    assert_eq!(samples, [-3, 127, -3]);
}

const NDEF_LINK: &[u8] = b"\xd1\x01\x0cU\x04example.org";

fn ndef_memory(path: &str, source: &[u8]) -> Memory {
    let Document::Memory(memory) = load(path, source) else {
        panic!("expected tag memory")
    };
    memory
}

fn hex_line(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn raw_ndef_and_proxmark_ultralight_messages_link_to_source_rows() {
    let memory = ndef_memory("link.ndef", NDEF_LINK);
    let records = ndef::inspect(&memory).unwrap();
    assert_eq!(
        (
            records.entries[0].address,
            records.entries[0].value.as_str()
        ),
        (0, "https://example.org")
    );

    let mut dump = [0; 16 * 4];
    dump[12..16].copy_from_slice(&[0xe1, 0x10, 6, 0]);
    dump[16..18].copy_from_slice(&[3, NDEF_LINK.len() as u8]);
    dump[18..18 + NDEF_LINK.len()].copy_from_slice(NDEF_LINK);
    dump[18 + NDEF_LINK.len()] = 0xfe;
    let hex = dump.chunks(4).map(hex_line).collect::<Vec<_>>().join("\n");
    let memory = ndef_memory("ultralight.eml", hex.as_bytes());
    let records = ndef::inspect(&memory).unwrap();
    assert_eq!(
        (
            records.entries[0].address,
            records.entries[0].value.as_str()
        ),
        (4, "https://example.org")
    );
}

#[test]
fn classic_ndef_follows_mad2_and_skips_the_sector_trailers() {
    let mut dump = [0; 4096];
    dump[3 * 16 + 9] = 0xc2;
    // MAD1 assigns sector 1. MAD2 assigns sector 17.
    dump[18..20].copy_from_slice(&[0x03, 0xe1]);
    dump[64 * 16 + 2..64 * 16 + 4].copy_from_slice(&[0x03, 0xe1]);
    let mut tlv = vec![3, NDEF_LINK.len() as u8];
    tlv.extend(NDEF_LINK);
    tlv.push(0xfe);
    // Start near the end of sector 1 so part of the same record is in sector 17.
    let start = 7 * 16 - 5;
    dump[start..7 * 16].copy_from_slice(&tlv[..5]);
    dump[68 * 16..68 * 16 + tlv.len() - 5].copy_from_slice(&tlv[5..]);
    let memory = ndef_memory("classic.mfd", &dump);
    let records = ndef::inspect(&memory).unwrap();
    assert!(!records.partial);
    assert_eq!(
        (
            records.entries[0].address,
            records.entries[0].value.as_str()
        ),
        (6, "https://example.org")
    );
}

#[test]
fn type5_ndef_handles_short_and_extended_capability_containers() {
    for cc in [&[0xe1, 0x40, 3, 0][..], &[0xe2, 0x40, 0, 0, 0, 0, 0, 3]] {
        let mut bytes = cc.to_vec();
        bytes.extend([3, NDEF_LINK.len() as u8]);
        bytes.extend(NDEF_LINK);
        bytes.push(0xfe);
        bytes.resize(cc.len() + 24, 0);
        let source = format!(
            "Filetype: Flipper NFC device\nVersion: 4\nDevice type: SLIX\nUID: E0 04 00 00 00 00 00 00\nBlock Count: {}\nBlock Size: 04\nData Content: {}\n",
            bytes.len() / 4,
            hex_line(&bytes)
        );
        let memory = ndef_memory("type5.nfc", source.as_bytes());
        let records = ndef::inspect(&memory).unwrap();
        assert!(!records.partial);
        assert_eq!(
            (
                records.entries[0].address,
                records.entries[0].value.as_str()
            ),
            ((cc.len() / 4) as u32, "https://example.org")
        );
    }
}

#[test]
fn felica_ndef_uses_the_recorded_service_and_verifies_the_attribute_block() {
    let mut attribute = [0u8; 16];
    attribute[..5].copy_from_slice(&[0x10, 4, 1, 0, 8]);
    attribute[10] = 1;
    attribute[13] = NDEF_LINK.len() as u8;
    let sum: u16 = attribute[..14].iter().map(|&byte| u16::from(byte)).sum();
    attribute[14..].copy_from_slice(&sum.to_be_bytes());
    let mut source = format!(
        "Filetype: Flipper NFC device\nVersion: 4\nDevice type: FeliCa\nUID: 01 01 01 01 01 01 01 01\nSystem 00: 12FC | Key version 0001 |\nBlock 0000: | Service code 000B | Block index 00 | Data: {} |\n",
        hex_line(&attribute)
    );
    let memory = ndef_memory("felica.nfc", source.as_bytes());
    assert!(ndef::inspect(&memory).unwrap().partial);
    writeln!(
        &mut source,
        "Block 0001: | Service code 000B | Block index 01 | Data: {} |",
        hex_line(NDEF_LINK)
    )
    .unwrap();
    let memory = ndef_memory("felica.nfc", source.as_bytes());
    let records = ndef::inspect(&memory).unwrap();
    assert!(!records.partial);
    assert_eq!(
        (
            records.entries[0].address,
            records.entries[0].value.as_str()
        ),
        (1, "https://example.org")
    );
}

#[test]
fn desfire_ndef_needs_its_capability_container_and_visitable_file_bytes() {
    let mut file = vec![0, NDEF_LINK.len() as u8];
    file.extend(NDEF_LINK);
    let source = format!(
        "Filetype: Flipper NFC device\nVersion: 4\nDevice type: Mifare DESFire\nUID: 04 00 00 00 00 00 00\nApplication 010000 File 1: 00 0F 20 01 00 00 FF 04 06 E1 04 00 80 00 00\nApplication 010000 File 2: {}\n",
        hex_line(&file)
    );
    let memory = ndef_memory("desfire.nfc", source.as_bytes());
    let records = ndef::inspect(&memory).unwrap();
    assert!(!records.partial);
    assert_eq!(
        (
            records.entries[0].address,
            records.entries[0].value.as_str()
        ),
        (1, "https://example.org")
    );
    assert!(memory.rows[1].name.contains("File 2"));
    let damaged = source.replace("File 1: 00 0F", "File 1: malformed");
    let memory = ndef_memory("damaged-desfire.nfc", damaged.as_bytes());
    assert!(ndef::inspect(&memory).unwrap().partial);
    assert!(memory.rows[0].name.contains("File 2"));
}
