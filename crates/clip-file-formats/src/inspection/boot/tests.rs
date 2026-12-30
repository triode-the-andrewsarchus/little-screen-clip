use super::*;
use std::io::Write;
static TOKEN: AtomicBool = AtomicBool::new(false);

fn member(path: &str, mode: u32, body: &[u8]) -> Vec<u8> {
    let mut bytes = b"070702".to_vec();
    let sum = body.iter().map(|&n| u32::from(n)).sum::<u32>();
    for n in [
        1,
        mode,
        0,
        0,
        1,
        0,
        body.len() as u32,
        0,
        0,
        0,
        0,
        path.len() as u32 + 1,
        sum,
    ] {
        write!(bytes, "{n:08x}").unwrap();
    }
    bytes.extend(path.as_bytes());
    bytes.resize((bytes.len() + 1).next_multiple_of(4), 0);
    bytes.extend(body);
    bytes.resize(bytes.len().next_multiple_of(4), 0);
    bytes
}

#[test]
fn early_cpio_then_three_independent_streams_keep_versions_and_links_separate() {
    let trailer = member("TRAILER!!!", 0, b"");
    let mut data = member("early", 0o100644, b"microcode");
    data.extend(&trailer);
    data.extend([0; 16]);
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(&member(
        "./usr/lib/modules/6.1/kernel/test.ko.zst",
        0o100644,
        b"module",
    ))
    .unwrap();
    gz.write_all(&trailer).unwrap();
    data.extend(gz.finish().unwrap());
    let mut xz = xz2::write::XzEncoder::new(Vec::new(), 1);
    xz.write_all(&member("link.ko", 0o120777, b"../../kernel/test.ko"))
        .unwrap();
    data.extend(xz.finish().unwrap());
    let builtins = member(
        "lib/modules/6.1/modules.builtin",
        0o100644,
        b"kernel/clock.ko\n",
    );
    data.extend(zstd::stream::encode_all(&builtins[..], 1).unwrap());
    let mut index = Index::default();
    let report = archive::parse(&data, &mut index, &TOKEN).unwrap();
    assert!(
        report
            .summary
            .starts_with("4 layers · 4 entries · 1 module")
    );
    assert!(
        report
            .rows
            .iter()
            .any(|r| r.name == "03/link.ko" && r.detail.contains("Link"))
    );
    assert_eq!(index.items.len(), 2);
    assert_eq!(index.items[0].key(), (Group::Module, "kernel/test.ko"));
    assert_eq!(index.items[0].size, Some(6));
    assert_eq!(index.items[1].key(), (Group::Builtin, "kernel/clock.ko"));
}
#[test]
fn rejects_bad_archive_ranges_checksums_names_and_expansion() {
    let mut bytes = member("ok", 0o100644, b"ABC");
    let n = bytes.len();
    assert!(archive::parse(&bytes[..n - 2], &mut Index::default(), &TOKEN).is_err());
    bytes[n - 4] ^= 1;
    assert!(archive::parse(&bytes, &mut Index::default(), &TOKEN).is_err());
    let escape = member("../escape", 0o100644, b"");
    assert!(archive::parse(&escape, &mut Index::default(), &TOKEN).is_err());
    assert!(inflate(&bytes[..], 16, &TOKEN).is_err());
    assert!(inflate(&bytes[..], 1024, &AtomicBool::new(true)).is_err());
}
#[test]
fn system_map_retains_high_addresses_duplicates_and_unknown_sizes() {
    let data = b"00000000 A count\nffffffff81000022 T duplicated\nffffffff81000010 t duplicated\n";
    assert!(kernel::recognizes_map(data));
    let mut index = Index::default();
    let doc = kernel::symbols(data, true, &mut index, &TOKEN).unwrap();
    index.finish();
    assert_eq!(index.items.len(), 3);
    assert_eq!(index.items[1].address, Some(0xffffffff81000010));
    assert!(index.items.iter().all(|i| i.size.is_none()));
    assert_eq!(doc.storage.map.unwrap().ranges[0].start, 0xffffffff81000010);
    assert!(!kernel::recognizes_map(b"Source map version 3"));
}
#[test]
fn limine_preserves_legacy_and_modern_references_without_resolving_them() {
    for bytes in [
        &b":Tools\n::Test\nPROTOCOL=linux\nKERNEL_PATH=boot:///linux\nMODULE_PATH=boot:///initrd\n"
            [..],
        b"/+Tools\n//Test\nprotocol: linux\npath: boot():/linux\nmodule_path: boot():/initrd\n",
    ] {
        assert!(config::recognizes(bytes));
        let report = config::parse(bytes, &TOKEN).unwrap();
        assert!(
            report
                .rows
                .iter()
                .any(|r| r.name == "Test" && r.detail.contains("initrd"))
        );
    }
    assert!(config::parse(b"//orphan", &TOKEN).is_err());
}
#[test]
fn kernel_payload_offsets_are_relative_to_end_of_setup_and_checked() {
    let mut data = vec![0; 2690];
    data[510..512].copy_from_slice(&[0x55, 0xaa]);
    data[514..518].copy_from_slice(b"HdrS");
    data[0x206..0x208].copy_from_slice(&0x20fu16.to_le_bytes());
    data[0x248] = 64;
    data[0x24c] = 64;
    data[2624 + 56..2624 + 60].copy_from_slice(b"ARMd");
    let parse = |b: &[u8]| images::parse(b, "boot-x86", true, &mut Index::default(), &TOKEN);
    assert_eq!(recognize("boot-kernel", &data), Some("boot-x86"));
    let doc = parse(&data).unwrap();
    assert!(doc.summary.contains("AArch64"));
    assert!(
        doc.storage
            .map
            .unwrap()
            .ranges
            .iter()
            .any(|r| r.start == 2624 && r.end == 2688)
    );
    data[0x24c] = 67;
    assert!(parse(&data).is_err());
}
#[test]
fn uimage_checks_header_and_payload_independently() {
    let mut bytes = [0; 68];
    bytes[..4].copy_from_slice(b"\x27\x05\x19\x56");
    bytes[15] = 4;
    let crc = crc32fast::hash(&bytes[64..]);
    bytes[24..28].copy_from_slice(&crc.to_be_bytes());
    let header = crc32fast::hash(&bytes[..64]);
    bytes[4..8].copy_from_slice(&header.to_be_bytes());
    bytes[67] = 1;
    let tag = recognize("boot-kernel", &bytes).unwrap();
    let report = images::parse(&bytes, tag, false, &mut Index::default(), &TOKEN).unwrap();
    assert!(
        report
            .rows
            .iter()
            .any(|r| r.name == "Header CRC32" && r.value == "Matches")
    );
    assert!(
        report
            .rows
            .iter()
            .any(|r| r.name == "Data CRC32" && r.value == "Mismatch")
    );
    assert!(images::parse(&bytes[..66], tag, false, &mut Index::default(), &TOKEN).is_err());
}
#[test]
fn conventional_names_still_need_signatures() {
    for name in [
        "MLO",
        "u-boot.bin",
        "SPL",
        "vmlinuz-6.1",
        "Image",
        "initramfs-6.img",
        "System.map",
        "limine.cfg",
    ] {
        let tag = candidate(Path::new(name)).unwrap();
        assert_eq!(recognize(tag, b"unrelated data"), None);
    }
    assert!(candidate(Path::new("Image.png")).is_none());
    assert!(candidate(Path::new("site.map")).is_none());
}

#[test]
fn omap_gp_size_includes_the_gp_header() {
    let mut image = [0u8; 600];
    image[20..30].copy_from_slice(b"CHSETTINGS");
    image[512..516].copy_from_slice(&88u32.to_le_bytes());
    let tag = recognize("boot-loader", &image).unwrap();
    let doc = images::parse(&image, tag, true, &mut Index::default(), &TOKEN).unwrap();
    let map = doc.storage.map.unwrap();
    assert_eq!((map.ranges[1].start, map.ranges[1].end), (520, 600));
    assert!(images::parse(&image[..599], tag, true, &mut Index::default(), &TOKEN).is_err());
}
