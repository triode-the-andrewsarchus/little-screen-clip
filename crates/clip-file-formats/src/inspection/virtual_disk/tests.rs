use super::*;

fn inspect(ext: &str, data: &[u8]) -> Result<Report> {
    let file = tempfile::tempfile().unwrap();
    file.write_all_at(data, 0).unwrap();
    Ok(read(&file, ext, &AtomicBool::new(false))?.report)
}

fn ranges(report: &Report) -> Vec<(u64, u64, &str)> {
    let map = report.storage.map.as_ref().unwrap();
    let mut cursor = 0;
    let runs = map
        .ranges
        .iter()
        .filter(|r| r.kind != "Partition")
        .map(|r| {
            assert_eq!(cursor, r.start);
            assert!(r.start < r.end && r.row < report.rows.len());
            cursor = r.end;
            (r.start, r.end, r.kind.as_str())
        })
        .collect();
    assert_eq!(cursor, map.size);
    runs
}

#[test]
fn vdi_distinguishes_parent_blocks_zeroes_and_local_mbr() {
    let mut data = vec![0; 1536];
    for (at, n) in [
        (64, 0xbeda_107fu32),
        (68, 0x10001),
        (72, 384),
        (76, 4),
        (340, 512),
        (344, 1024),
        (360, 512),
        (368, 2048),
        (376, 512),
        (384, 4),
        (388, 1),
        (516, u32::MAX),
        (520, u32::MAX - 1),
        (524, u32::MAX),
    ] {
        data[at..at + 4].copy_from_slice(&n.to_le_bytes());
    }
    data[424] = 1;
    data[1534..].copy_from_slice(&[0x55, 0xaa]);
    data[1024 + 450] = 0x83;
    data[1024 + 454] = 1;
    data[1024 + 458] = 2;
    let file = tempfile::tempfile().unwrap();
    file.write_all_at(&data, 0).unwrap();
    let header = geometry(&file, "vdi", &false.into()).unwrap();
    assert_eq!(header.allocation, "Differencing");
    assert_eq!(header.version, "1.1");
    assert!(header.snapshots.is_none());
    let report = inspect("vdi", &data).unwrap();
    assert_eq!(
        ranges(&report),
        [
            (0, 512, "Allocated"),
            (512, 1024, "Backing"),
            (1024, 1536, "Zero"),
            (1536, 2048, "Backing")
        ]
    );
    assert!(report.rows.iter().any(|r| r.name == "Parent UUID"));
    assert!(
        report
            .rows
            .iter()
            .any(|r| r.name == "Partition 1" && r.detail.contains("0x83"))
    );
    let partition = &report.storage.map.as_ref().unwrap().ranges[0];
    assert_eq!(
        (partition.kind.as_str(), partition.start, partition.end),
        ("Partition", 512, 1536)
    );
    data[512] = 1;
    assert!(inspect("vdi", &data).is_err());
}

#[test]
fn vmdk_extent_rows_do_not_resolve_paths_or_merge_adjacent_files() {
    let descriptor = br#"# Disk DescriptorFile
version=1
parentCID=abcdef01
parentFileNameHint="../missing.vmdk"
RW 16 SPARSE "first volume.vmdk"
RDONLY 8 FLAT "/dev/null" 4
RW 4 ZERO
"#;
    let report = inspect("vmdk", descriptor).unwrap();
    assert_eq!(
        ranges(&report),
        [
            (0, 8192, "External"),
            (8192, 12288, "External"),
            (12288, 14336, "Zero")
        ]
    );
    let rows = &report.storage.map.as_ref().unwrap().ranges;
    assert!(
        report.rows[rows[0].row]
            .detail
            .contains("first volume.vmdk")
    );
    assert!(report.rows[rows[1].row].detail.contains("/dev/null"));
    assert!(inspect("vmdk", b"version=1\nRW 18446744073709551615 ZERO").is_err());
}

#[test]
fn vmware_grain_table_and_bad_directory() {
    let mut data = vec![0; 2048];
    data[..4].copy_from_slice(b"KDMV");
    for (at, n) in [
        (4, 1),
        (8, 4),
        (12, 4),
        (20, 1),
        (44, 4),
        (56, 1),
        (64, 3),
        (512, 2),
        (1024, 3),
        (1028, 1),
    ] {
        data[at] = n;
    }
    let report = inspect("vmdk", &data).unwrap();
    assert_eq!(
        ranges(&report),
        [
            (0, 512, "Allocated"),
            (512, 1024, "Zero"),
            (1024, 2048, "Unmapped")
        ]
    );
    data[512] = 4;
    assert!(inspect("vmdk", &data).is_err());
}

fn qcow(bits: u8, clusters: u64) -> Vec<u8> {
    let mut data = vec![0; 5 << bits];
    data[..4].copy_from_slice(b"QFI\xfb");
    data[7] = 3;
    data[23] = bits;
    data[24..32].copy_from_slice(&(clusters << bits).to_be_bytes());
    data[39] = 1;
    data[40..48].copy_from_slice(&(1u64 << bits).to_be_bytes());
    data[103] = 104;
    data[1 << bits..][..8].copy_from_slice(&(2u64 << bits).to_be_bytes());
    data[2 << bits..][..8].copy_from_slice(&(3u64 << bits).to_be_bytes());
    data
}

#[test]
fn qcow_active_map_with_snapshot_and_missing_parent() {
    let mut data = qcow(9, 4);
    data[15] = 112;
    data[19] = 7;
    data[112..119].copy_from_slice(b"missing");
    data[63] = 1;
    data[64..72].copy_from_slice(&2048u64.to_be_bytes());
    data[2048 + 13] = 1;
    data[2048 + 15] = 5;
    data[2088..2094].copy_from_slice(b"7Entry");
    let file = tempfile::tempfile().unwrap();
    file.write_all_at(&data, 0).unwrap();
    let header = geometry(&file, "qcow2", &false.into()).unwrap();
    assert_eq!(header.snapshots, Some(1));
    assert_eq!(header.version, "3");
    data[1039] = 1;
    let report = inspect("qcow2", &data).unwrap();
    assert!(
        report
            .rows
            .iter()
            .any(|row| row.name == "Allocated clusters" && row.value == "1 of 4 scanned")
    );
    assert_eq!(
        ranges(&report),
        [
            (0, 512, "Allocated"),
            (512, 1024, "Zero"),
            (1024, 2048, "Backing")
        ]
    );
    assert!(
        report
            .rows
            .iter()
            .any(|r| r.name == "Backing file" && r.value == "missing")
    );
    assert!(
        report
            .rows
            .iter()
            .any(|r| r.name == "Snapshot 7" && r.value == "Entry")
    );
    data[2048 + 36] = 1;
    assert!(inspect("qcow2", &data).is_err());
}

#[test]
fn qcow_extended_mapping_rejects_contradictory_subcluster_bits() {
    let mut data = qcow(14, 1);
    data[79] = 16;
    let base = 2 << 14;
    data[base + 15] = 3;
    data[base + 11] = 4;
    let report = inspect("qcow2", &data).unwrap();
    assert_eq!(
        ranges(&report),
        [
            (0, 1024, "Allocated"),
            (1024, 1536, "Zero"),
            (1536, 16384, "Unmapped")
        ]
    );
    data[base + 11] = 1;
    assert!(inspect("qcow2", &data).is_err());
}

#[test]
fn fragmented_map_reserves_space_for_uninspected_tail() {
    let mut data = qcow(17, 16384);
    for entry in data[2 << 17..3 << 17]
        .as_chunks_mut::<8>()
        .0
        .iter_mut()
        .step_by(2)
    {
        entry[7] = 1;
    }
    let report = inspect("qcow2", &data).unwrap();
    let runs = ranges(&report);
    assert!(report.limited);
    assert_eq!(runs.len(), MAX_RUNS);
    assert_eq!(runs.last().unwrap().2, "Uninspected");
}

#[test]
fn cancelled_and_truncated_images_never_publish() {
    let file = tempfile::tempfile().unwrap();
    for ext in ["qcow2", "vmdk", "vdi"] {
        let result = read(&file, ext, &AtomicBool::new(true));
        assert!(result.is_err_and(|e| e.contains("cancelled")));
        assert!(inspect(ext, b"KDMV").is_err());
    }
}

#[test]
fn sorting_rejects_invalid_disk_layouts_without_scanning_the_grain_table() {
    let info = |data: &[u8]| {
        let file = tempfile::tempfile().unwrap();
        file.write_all_at(data, 0).unwrap();
        geometry(&file, "vmdk", &AtomicBool::new(false))
    };
    assert!(info(b"RW 4 ZERO").is_err());
    assert_eq!(info(b"version=1\nRW 4 ZERO").unwrap().capacity, 2048);
    let mut header = [0u8; 512];
    header[..4].copy_from_slice(b"KDMV");
    header[4] = 1;
    header[12] = 8;
    header[44] = 4;
    header[56] = 1;
    assert!(info(&header).is_err());
    header[20] = 1;
    let shape = info(&header).unwrap();
    assert_eq!((shape.capacity, shape.unit), (4096, Some(512)));
    assert!(inspect("vmdk", &header).is_err());
}

#[test]
fn vmfs_sparse_extent_uses_its_fixed_table_width() {
    let mut data = vec![0; 35 * 512];
    data[..4].copy_from_slice(b"COWD");
    for (at, n) in [
        (4, 1),
        (8, 3),
        (12, 8),
        (16, 1),
        (20, 1),
        (24, 1),
        (28, 35),
        (512, 2),
        (1024, 34),
    ] {
        data[at] = n;
    }
    let report = inspect("vmdk", &data).unwrap();
    assert_eq!(
        ranges(&report),
        [(0, 512, "Allocated"), (512, 4096, "Unmapped")]
    );
    assert!(inspect("vmdk", &data[..34 * 512]).is_err());
}

#[test]
fn qcow_external_and_compressed_entries_never_expose_guest_bytes() {
    let mut data = qcow(9, 1);
    data[79] = 4;
    data[104..108].copy_from_slice(b"DATA");
    data[111] = 8;
    data[112..120].copy_from_slice(b"disk.raw");
    data[1024..1032].copy_from_slice(&(1u64 << 63).to_be_bytes());
    let report = inspect("qcow2", &data).unwrap();
    assert_eq!(ranges(&report), [(0, 512, "External")]);
    assert!(report.rows.iter().any(|r| r.value == "disk.raw"));
    data[79] = 0;
    data[1024..1032].copy_from_slice(&((1u64 << 62) | 1536).to_be_bytes());
    let report = inspect("qcow2", &data).unwrap();
    assert_eq!(ranges(&report), [(0, 512, "Compressed")]);
    assert!(inspect("qcow2", &data[..1536]).is_err());
}

#[test]
fn sparse_gpt_requires_valid_header_and_partition_checksums() {
    let mut data = qcow(12, 8);
    let guest = &mut data[3 << 12..];
    guest[512..520].copy_from_slice(b"EFI PART");
    guest[512 + 12] = 92;
    guest[512 + 72] = 2;
    guest[512 + 80] = 32; // The zero tail of this table extends into the next hole.
    guest[512 + 84] = 128;
    guest[1024..1040].copy_from_slice(&[
        0x28, 0x73, 0x2a, 0xc1, 0x1f, 0xf8, 0xd2, 0x11, 0xba, 0x4b, 0x00, 0xa0, 0xc9, 0x3e, 0xc9,
        0x3b,
    ]);
    guest[1024 + 32] = 12;
    guest[1024 + 40] = 21;
    guest[1024 + 56] = b'Z';
    let checksum = crc32fast::hash(&guest[1024..5120]);
    guest[512 + 88..512 + 92].copy_from_slice(&checksum.to_le_bytes());
    let header = crc32fast::hash(&guest[512..512 + 92]);
    guest[512 + 16..512 + 20].copy_from_slice(&header.to_le_bytes());
    let mut shape = Geometry::default();
    partitions(guest, 8 << 12, &mut shape);
    assert_eq!(shape.partition_table, "GPT");
    assert_eq!(shape.efi_partition, Some(true));
    let report = inspect("qcow2", &data).unwrap();
    let part = &report.storage.map.as_ref().unwrap().ranges[0];
    assert_eq!(
        (part.kind.as_str(), part.start, part.end),
        ("Partition", 12 * 512, 22 * 512)
    );
    assert!(report.rows[part.row].value.ends_with('Z'));
    data[(3 << 12) + 1024] = 2;
    let report = inspect("qcow2", &data).unwrap();
    assert!(
        report
            .storage
            .map
            .as_ref()
            .unwrap()
            .ranges
            .iter()
            .all(|r| r.kind != "Partition")
    );
}
