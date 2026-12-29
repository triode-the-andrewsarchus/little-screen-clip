use super::*;
use std::os::unix::fs::FileExt;

fn inspect(ext: &str, data: &[u8]) -> Result<Report, String> {
    let mut file = tempfile::tempfile().unwrap();
    file.write_all_at(data, 0).unwrap();
    Ok(read(&mut file, ext, &AtomicBool::new(false))?.report)
}

#[test]
fn routing_keeps_source_maps_and_non_vectors_out() {
    for input in [
        r#"{"version":3,"mappings":"AAAA","sourcesContent":["Tool: armlink"]}"#,
        "\u{feff}  {\n\"version\":3,\n\"sources\":[\"IAR ELF Linker\"]}",
        ")]}'\n{\"version\":3,\"file\":\"bundle.js\"}",
        "unrelated map",
    ] {
        assert!(!recognizes("map", input.as_bytes()));
        assert!(inspect("map", input.as_bytes()).is_err());
    }
    assert!(!recognizes("bit", b"\xff\0unknown format"));
    assert!(!recognizes("svf", b"// SIR 8 TDI (AA);\n! ignored"));
    assert!(!recognizes("svf", b"stateful code"));
}

#[test]
fn gnu_uses_output_sections_and_keeps_references_and_symbols() {
    let data = b"Discarded input sections
 .dropped 0x0 0x200
Memory Configuration
FLASH 0x08000000 0x100 xr
*default* 0x0 0xffffffffffffffff
Linker script and memory map
.long_output_name
       0x08000000 0x10
 .text 0x08000000 0x10 display.o
       0x08000004 draw(int, int)
Cross Reference Table
Symbol               File
draw(int, int)       display.o
                     main.o
";
    assert!(recognizes("map", data));
    let report = inspect("map", data).unwrap();
    let map = report.storage.map.unwrap();
    assert_eq!(map.size, 0x08000100);
    assert_eq!(map.unit, "address");
    assert_eq!(map.ranges.len(), 2);
    let section = &map.ranges[1];
    assert_eq!(section.kind, "Section");
    assert_eq!((section.start, section.end), (0x08000000, 0x08000010));
    assert_eq!(report.rows[section.row].name, ".long_output_name");
    assert_eq!(report.rows[2].value, "0x08000004");
    assert_eq!(report.rows[2].name, "draw(int, int)");
    assert_eq!(report.rows[4].name, "draw(int, int)");
    assert_eq!(report.rows[4].value, "main.o");
    assert!(
        inspect(
            "map",
            b"Linker script and memory map\n.text 0xffffffffffffffff 0x1"
        )
        .is_err()
    );
}

#[test]
fn text_readers_bound_source_bytes_and_respect_cancellation() {
    let mut file = tempfile::tempfile().unwrap();
    file.set_len((32 << 20) + 1).unwrap();
    for ext in ["map", "svf"] {
        assert!(read(&mut file, ext, &AtomicBool::new(false)).is_err());
    }
    for ext in ["map", "svf", "bit", "sof"] {
        assert!(
            matches!(read(&mut file, ext, &AtomicBool::new(true)), Err(e) if e.contains("cancelled"))
        );
    }
}

#[test]
fn lld_distinguishes_hex_sizes_symbol_columns_and_runtime_addresses() {
    let data = b" VMA LMA Size Align Out     In      Symbol
 2000 1000 10 4 .data
 2000 1000 10 4         meter.o:(.data)
 2000 1000 10 4                 meter
 0 0 40 4 .symtab";
    let report = inspect("map", data).unwrap();
    assert_eq!(report.storage.map.unwrap().size, 0x2010);
    assert_eq!(report.rows.len(), 2);
    assert_eq!(report.rows[1].name, "meter");
    assert!(report.rows[1].value.ends_with("16 B"));
    let coff = b"Address Size Align Out In Symbol\n00001000 00000031 4096 .text";
    assert_eq!(
        inspect("map", coff).unwrap().storage.map.unwrap().size,
        0x1031
    );
}

#[test]
fn arm_handles_both_execution_layouts_and_zero_initialized_sections() {
    let data = b"Component: ARM Compiler Tool: armlink
Section Cross References
main.o(.text) refers to tick.o(.text) for step
Global Symbols
step 0x08000101 Thumb Code 8 tick.o(i.step)
Memory Map of the image
Execution Region ER_IROM (Base: 0x08000100, Size: 0x10, Max: 0x20)
0x08000100 0x8 Code RO 12 * i.step tick.o
Execution Region RW_IRAM (Exec base: 0x20000000, Load base: 0x08000110, Size: 0x40, Max: 0x100)
0x20000000 - 0x40 Zero RW 5 .bss tick.o";
    let report = inspect("map", data).unwrap();
    assert_eq!(report.rows[1].name, "i.step");
    assert_eq!(report.rows[3].name, ".bss");
    assert_eq!(report.storage.map.unwrap().size, 0x20000040);
    assert!(report.rows[4].value.contains("8 B"));
    assert!(report.rows[5].value.contains("main.o"));
}

#[test]
fn iar_placement_and_entries_allow_alignment_and_wrapping() {
    let data = b"# IAR ELF Linker
*** PLACEMENT SUMMARY
\"P1\": place in [from 0x800'0000 to 0x800'0fff] |
               [from 0x800'1000 to 0x800'1fff] { ro };
.text ro code 0x800'0010 4 0x30 main.o
.const const 0x800'0040 0x10 main.o
*** ENTRY LIST
an_entry_with_a_long_name
         0x800'0011 0x30 Code Gb main.o";
    let report = inspect("map", data).unwrap();
    assert_eq!(report.storage.map.unwrap().size, 0x8002000);
    assert!(report.rows[2].value.contains("48 B"));
    assert_eq!(report.rows[4].name, "an_entry_with_a_long_name");
}

#[test]
fn xilinx_declared_size_cannot_extend_beyond_the_file() {
    let data = b"\x00\x09\x0f\xf0\x0f\xf0\x0f\xf0\x0f\xf0\x00\x00\x01a\0\x04top\0b\0\x04xc7\0c\0\x0b2025/01/02\0d\0\x0909:00:00\0e\0\0\0\x04\xaa\x99\x55\x66";
    assert!(recognizes("bit", data));
    let report = inspect("bit", data).unwrap();
    assert_eq!(report.rows[1].value, "xc7");
    assert_eq!(report.storage.map.unwrap().ranges[4].end, data.len() as u64);
    for len in 0..data.len() {
        assert!(inspect("bit", &data[..len]).is_err());
    }
}

#[test]
fn lattice_preamble_and_altera_records_have_distinct_boundaries() {
    let lattice = b"LSCC\xff\0Part: LFE5U\0\xff\xff\xff\xbd\xb3\x3b\0\0\0";
    assert!(recognizes("bit", lattice));
    let report = inspect("bit", lattice).unwrap();
    assert_eq!(report.rows[0].value, "LFE5U");
    let ranges = report.storage.map.unwrap().ranges;
    assert_eq!(ranges[0].start, 6);
    assert_eq!(ranges[1].start, lattice.len() as u64 - 8);
    let sof = b"SOF\0\0\0\0\0\x02\0\0\0\x02\0\x05\0\0\x005CSE\0\x11\0\x02\0\0\0xx";
    for ext in ["bit", "sof"] {
        assert!(recognizes(ext, sof));
        let report = inspect(ext, sof).unwrap();
        assert_eq!(report.rows[0].value, "5CSE");
        assert_eq!(report.storage.map.unwrap().ranges[1].kind, "Payload");
        assert!(inspect(ext, &sof[..sof.len() - 1]).is_err());
    }
}

#[test]
fn svf_preserves_inline_masks_and_excludes_comments_and_headers_from_scan_counts() {
    let input = b"! SDR 10;\nFREQUENCY; HIR 2 TDI(3); // SIR 10;\nsir 4 tdi(f); sdr 8 TDI (00\nca) ! ;\n TDO (52) MASK(FF);";
    assert!(recognizes("svf", input));
    let report = inspect("svf", input).unwrap();
    assert!(report.summary.contains("2 scans · 12 SIR/SDR bits"));
    assert_eq!(report.rows[3].detail, "TDI (00ca)\nTDO (52)\nMASK (FF)");
    assert_eq!(report.rows[3].span.unwrap().start, 3.);
    assert_eq!(report.rows[3].span.unwrap().lane, 1);
    assert!(matches!(
        report.visual,
        Visual::Timeline { unit: "command" }
    ));
}

#[test]
fn svf_validates_hex_width_without_allocating_for_declared_bits() {
    for data in [
        "SIR 3 TDI (8);",
        "SDR 8 TDO (ZZ);",
        "SDR 8 TDI (FF)",
        "SIR 0;",
        "SIR 8 TDI(00) tdi(01);",
        "SDR 8 TDI();",
        "RUNTEST;",
        "SIR 9 TDI (11;",
    ] {
        assert!(inspect("svf", data.as_bytes()).is_err());
    }
    let data = format!("SDR 4294967295 TDI ({}) MASK(1);", "F".repeat(8192));
    let report = inspect("svf", data.as_bytes()).unwrap();
    assert!(report.rows[0].detail.contains("8192 hex digits"));
    assert!(report.rows[0].detail.ends_with("MASK (1)"));
    assert!(report.rows[0].detail.len() < 160);
}
