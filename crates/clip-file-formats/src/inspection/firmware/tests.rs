use super::*;
use std::io::Write;

fn input(data: &[u8]) -> tempfile::NamedTempFile {
    let mut file = tempfile::NamedTempFile::new().unwrap();
    file.write_all(data).unwrap();
    file
}

fn decode(data: &[u8], ext: &str) -> Result<Image> {
    parse(input(data).as_file_mut(), ext, &AtomicBool::new(false))
}

#[test]
fn intel_segment_offset_wraps_inside_segment_and_entry_uses_cs_ip() {
    let data =
        b"\xef\xbb\xbf:020000021234B6\r\n:02FFFF0041427d\r\n:0400000312340010A3\r\n:00000001FF";
    let image = decode(data, "hex").unwrap();
    assert_eq!(image.entry, Some(0x12350));
    assert_eq!(image.segments.len(), 2);
    assert_eq!(image.segments[0].address, 0x12340);
    assert_eq!(image.segments[0].bytes, b"B");
    assert_eq!(image.segments[1].address, 0x2233f);
    assert_eq!(image.segments[1].bytes, b"A");
}

#[test]
fn linear_wrap_maps_last_and_first_bytes_without_allocating_the_gap() {
    let data = b":02000004FFFFFC\n:02FFFF0041427D\n:04000005FFFF0000F9\n:00000001FF\n";
    let image = decode(data, "hex").unwrap();
    assert_eq!(image.entry, Some(0xffff0000));
    let report = inspect(&image, "hex");
    let map = report.storage.map.unwrap();
    assert_eq!(map.size, 1 << 32);
    assert_eq!(map.unit, "address");
    assert_eq!(map.ranges.len(), 2);
    let [first, last] = &map.ranges[..] else {
        unreachable!()
    };
    assert_eq!((first.start, first.end), (0, 1));
    assert_eq!((last.start, last.end), (0xffff_ffff, 1 << 32));
    assert!(report.rows[first.row].detail.contains("42 "));
    assert!(report.rows[last.row].detail.contains("41 "));
}

#[test]
fn out_of_order_records_merge_adjacent_and_identical_overlaps_only() {
    let data = b":02000200434475\n:0200000041427B\n:02000100424378\n:00000001FF";
    let image = decode(data, "hex").unwrap();
    assert_eq!(image.segments.len(), 1);
    assert_eq!(image.segments[0].bytes, b"ABCD");
    assert_eq!(image.repeated, 2);
    let conflict = b":0200000041427B\n:02000100444574\n:00000001FF";
    assert!(decode(conflict, "hex").unwrap_err().contains("0x00000001"));
}

#[test]
fn intel_rejects_bad_checksum_length_digit_kind_offset_or_termination() {
    for line in [
        ":0200000041427C",
        ":0100000041427C",
        ":02000000414G7B",
        ":00000006FA",
        ":020003040000F7",
        ":020000050000F9",
        ":00000001FF",
    ] {
        let text = format!(":0200000041427B\n{line}\n:00000001FF");
        assert!(decode(text.as_bytes(), "hex").is_err(), "{line}");
    }
    assert!(decode(b":0200000041427B", "hex").is_err());
    assert!(decode(b":00000001FF", "hex").is_err());
}

#[test]
fn s_record_width_and_count_come_from_the_record_type() {
    for (ext, text, address) in [
        ("s19", "S1051000414267\nS5030001FB\nS9031000EC", 0x1000),
        (
            "s28",
            "S206100000414266\nS604000001FA\nS804100000EB",
            0x100000,
        ),
        ("s37", "S30710000000414265\nS70510000000EA", 0x10000000),
        ("srec", "S206100000414266\nS804100000EB", 0x100000),
    ] {
        let data = format!("S00700005665676175\n{text}");
        let image = decode(data.as_bytes(), ext).unwrap();
        assert_eq!(image.segments.len(), 1);
        assert_eq!(image.segments[0].address, address);
        assert_eq!(image.segments[0].bytes, b"AB");
        assert_eq!(image.entry, Some(address));
        assert!(
            inspect(&image, ext)
                .rows
                .iter()
                .any(|row| row.value == "Vega")
        );
    }
}

#[test]
fn s_record_requires_valid_count_checksum_order_and_terminator() {
    for line in [
        "S1051000414268",
        "S1041000414268",
        "S5030002FA",
        "S105FFFF414279",
        "S4030000FC",
        "S904000021DA",
        "S9031000EC",
        "S5030001FB\nS1051000414267",
    ] {
        let text = format!("S1051000414267\n{line}\nS9031000EC");
        assert!(decode(text.as_bytes(), "srec").is_err(), "{line}");
    }
    assert!(decode(b"S1051000414267", "srec").is_err());
}

fn block(index: u32, count: u32, address: u32, payload: &[u8]) -> [u8; 512] {
    let mut data = [0; 512];
    let fields = [
        0x0A324655,
        0x9E5D5157,
        0x2000,
        address,
        payload.len() as u32,
        index,
        count,
        0xE48BFF56,
    ];
    for (chunk, value) in data.as_chunks_mut::<4>().0.iter_mut().zip(fields) {
        chunk.copy_from_slice(&value.to_le_bytes());
    }
    data[32..32 + payload.len()].copy_from_slice(payload);
    data[508..].copy_from_slice(&0x0AB16F30u32.to_le_bytes());
    data
}

#[test]
fn uf2_numbers_include_comments_but_memory_excludes_them() {
    let mut comment = block(1, 3, 0, b"note");
    comment[8] |= 1;
    let data = [block(2, 3, 4, b"EFGH"), comment, block(0, 3, 0, b"ABCD")].concat();
    let image = decode(&data, "uf2").unwrap();
    assert_eq!(image.family, Some(0xE48BFF56));
    assert_eq!(image.segments.len(), 1);
    assert_eq!(image.segments[0].bytes, b"ABCDEFGH");
}

#[test]
fn uf2_rejects_missing_duplicate_conflicting_and_malformed_blocks() {
    let one = block(0, 2, 0, b"ABCD");
    let two = block(1, 2, 4, b"EFGH");
    for offset in [0, 4, 8, 9, 17, 20, 24, 28, 508] {
        let mut bad = two;
        bad[offset] ^= if offset == 9 { 16 } else { 2 };
        assert!(
            decode(&[one, bad].concat(), "uf2").is_err(),
            "offset {offset}"
        );
    }
    assert!(decode(&one, "uf2").is_err());
    assert!(decode(&two[..511], "uf2").is_err());
    for other in [
        one,
        block(1, 2, 0, b"1234"),
        block(1, 2, 0xffff_fffe, b"1234"),
    ] {
        assert!(decode(&[one, other].concat(), "uf2").is_err());
    }
}

#[test]
fn independent_families_are_visible_but_never_blended_for_comparison() {
    let first = block(0, 1, 0, b"ABCD");
    let mut second = block(0, 1, 0, b"EFGH");
    second[28] ^= 1;
    let bytes = [first, second].concat();
    let report = read(input(&bytes).as_file_mut(), "uf2", &AtomicBool::new(false))
        .unwrap()
        .report;
    assert!(report.summary.contains("2 target families"));
    assert!(report.storage.map.is_none());
    assert!(report.rows.iter().any(|row| row.detail.contains("ABCD")));
    assert!(report.rows.iter().any(|row| row.detail.contains("EFGH")));
    assert!(decode(&bytes, "uf2").is_err());
}

#[test]
fn uf2_checksums_span_blocks_and_never_assume_missing_memory_is_zero() {
    use md5::{Digest, Md5};
    let mut first = block(0, 2, 0, b"ABCD");
    first[9] |= 0x40;
    first[488] = 8;
    first[492..508].copy_from_slice(&Md5::digest(b"ABCDEFGH"));
    let second = block(1, 2, 4, b"EFGH");
    assert!(decode(&[first, second].concat(), "uf2").is_ok());
    let damaged = [first, block(1, 2, 4, b"EGGH")].concat();
    assert!(
        decode(&damaged, "uf2")
            .unwrap_err()
            .contains("MD5 checksum mismatch")
    );
    let gap = [first, block(1, 2, 8, b"EFGH")].concat();
    assert!(decode(&gap, "uf2").is_err());
    let report = read(input(&gap).as_file_mut(), "uf2", &AtomicBool::new(false))
        .unwrap()
        .report;
    assert!(
        report
            .rows
            .iter()
            .any(|row| row.value.contains("1 unavailable"))
    );
}

#[test]
fn uf2_short_legacy_payload_checksum_and_descriptor_bounds() {
    use md5::{Digest, Md5};
    let mut data = block(0, 1, 0x8000, b"ABCD");
    data[9] |= 0x40;
    data[36..40].copy_from_slice(&0x8000u32.to_le_bytes());
    data[40] = 4;
    data[44..60].copy_from_slice(&Md5::digest(b"ABCD"));
    assert_eq!(decode(&data, "uf2").unwrap().segments[0].bytes, b"ABCD");
    data[32] ^= 1;
    assert!(
        decode(&data, "uf2")
            .unwrap_err()
            .contains("MD5 checksum mismatch")
    );
    data[16..20].copy_from_slice(&456u32.to_le_bytes());
    assert!(decode(&data, "uf2").unwrap_err().contains("overlaps"));
}

#[test]
fn uf2_extension_tags_are_bounded_labels() {
    let mut data = block(0, 1, 0, b"ABCD");
    data[9] |= 0x80;
    data[36..45].copy_from_slice(b"\x09\xbc\xc7\x9f1.0.1");
    let report = inspect(&decode(&data, "uf2").unwrap(), "uf2");
    assert!(report.rows.iter().any(|row| row.value == "1.0.1"));
    data[36] = 3;
    assert!(decode(&data, "uf2").is_err());
}

#[test]
fn cancellation_and_input_size_are_checked_before_parsing() {
    let mut file = input(b":0200000041427B\n:00000001FF");
    assert!(
        parse(file.as_file_mut(), "hex", &AtomicBool::new(true))
            .unwrap_err()
            .contains("cancelled")
    );
    file.as_file().set_len(MAX_FILE + 1).unwrap();
    assert!(
        parse(file.as_file_mut(), "hex", &AtomicBool::new(false))
            .unwrap_err()
            .contains("limit")
    );
}
