use super::super::Visual;
use super::*;

static LIVE: AtomicBool = AtomicBool::new(false);

#[test]
fn dts_audio_and_unrelated_text_do_not_claim_the_tree_reader() {
    assert!(!recognizes("dts", &[0x7f, 0xfe, 0x80, 0x01]));
    assert!(!recognizes("dts", b"// plain text { not a tree }"));
    assert!(recognizes("dts", b"/* board */\n/dts-v1/;\n"));
    assert!(recognizes("dtsi", b"&uart0 { status = \"okay\"; };"));
}

#[test]
fn source_keeps_references_opaque_and_decodes_immediate_parent_cells() {
    let source = r#"
        /dts-v1/;
        #include "not-present.dtsi"
        /include/ "never-opened.dtsi"
        / {
            model = "}; /* literal */";
            #address-cells = <1>;
            #size-cells = <0>;
            uart: serial@18 {
                compatible = "vendor,uart", "ns16550a";
                reg = <0x18>; // } ignored
                #address-cells = <2>; /* { */
                #size-cells = <1>;
                ranges = <0 0x10 0x1000 0x80>;
                child@1 {
                    reg = <1 2 32>, <3 4 64>;
                    clocks = <&{/clk} 4>;
                    data = /incbin/("ignored.bin");
                };
            };
        };
        &uart { status = "okay"; };
    "#;
    let report = dts::parse(source, "dts", &LIVE).unwrap();
    assert!(report.limited);
    assert!(report.rows[0].detail.contains("}; /* literal */"));
    assert!(report.rows[0].detail.contains("never-opened.dtsi"));
    assert!(report.rows[0].detail.contains("not-present.dtsi"));
    assert!(report.rows[1].value.contains("ns16550a"));
    assert!(report.rows[1].detail.contains("address 0x18"));
    assert!(
        report.rows[1]
            .detail
            .contains("child 0x10 · parent 0x1000 · size 0x80")
    );
    let detail = &report.rows[2].detail;
    assert!(detail.starts_with("/serial@18/child@1"));
    assert!(detail.contains("address 0x100000002 · size 0x20"));
    assert!(detail.contains("address 0x300000004 · size 0x40"));
    assert!(detail.contains("&{/clk}"));
    assert!(detail.contains("ignored.bin"));
    let Visual::Graph(g) = report.visual else {
        panic!()
    };
    assert_eq!(g.edges, [(0, 1), (1, 2)]);
    assert_eq!(g.nodes[3].parent, None);
}

#[test]
fn source_limits_malformed_nesting_comments_and_quotes() {
    for text in [
        "/{",
        "/{ }; };",
        "/ { model = \"oops; };",
        "/* x",
        "/ {bad = ;};",
    ] {
        assert!(dts::parse(text, "dtsi", &LIVE).is_err(), "{text}");
    }
    let deep = "a {".repeat(65) + &"};".repeat(65);
    assert!(dts::parse(&deep, "dtsi", &LIVE).is_err());
    assert!(dts::parse("/ {};", "dts", &AtomicBool::new(true)).is_err());
}

fn blob(structure: &[u32]) -> Vec<u8> {
    let size = structure.len() as u32 * 4;
    let header = [
        u32::from_be_bytes(MAGIC),
        60 + size,
        56,
        56 + size,
        40,
        17,
        16,
        0,
        4,
        size,
        0,
        0,
        0,
        0, // empty reservation map
    ];
    let mut bytes: Vec<_> = header
        .into_iter()
        .chain(structure.iter().copied())
        .flat_map(u32::to_be_bytes)
        .collect();
    bytes.extend_from_slice(b"reg\0");
    bytes
}

#[test]
fn flattened_big_endian_cells_use_default_bus_widths_and_checked_bounds() {
    // root, child "cpu", NOP, reg, END_NODE x2, END.
    let bytes = blob(&[1, 0, 1, 0x63707500, 4, 3, 12, 0, 1, 0x4000, 32, 2, 2, 9]);
    let report = dtb::parse(&bytes, &LIVE).unwrap();
    assert_eq!(report.rows[1].name, "cpu");
    assert!(
        report.rows[1]
            .detail
            .contains("address 0x100004000 · size 0x20")
    );
    for len in 0..bytes.len() {
        assert!(dtb::parse(&bytes[..len], &LIVE).is_err());
    }
    for offset in [8, 12, 16, 32, 36, 80, 84] {
        let mut bad = bytes.clone();
        bad[offset..offset + 4].fill(0xff);
        assert!(dtb::parse(&bad, &LIVE).is_err(), "{offset}");
    }
    assert!(dtb::parse(&blob(&[1, 0, 2, 1, 0x61000000, 2, 9]), &LIVE).is_err());
    assert!(dtb::parse(&blob(&[1, 0, 9]), &LIVE).is_err());
}

const SVD: &str = r#"<device><name>Probe</name><size>32</size><access>read-write</access>
<peripherals><peripheral><name>TIMER</name><baseAddress>0x40001000</baseAddress>
<registers><cluster><name>CHANNEL</name><addressOffset>32</addressOffset>
<register><name>CTRL</name><addressOffset>0x4</addressOffset><resetValue>0x20</resetValue>
<fields>
<field><name>ENABLE</name><bitOffset>0</bitOffset><bitWidth>1</bitWidth></field>
<field><name>MODE</name><bitRange>[6:4]</bitRange><access>read-only</access>
<enumeratedValues><enumeratedValue><name>Run</name><value>1</value></enumeratedValue></enumeratedValues></field>
<field><name>TOP</name><lsb>30</lsb><msb>31</msb></field>
</fields></register></cluster></registers></peripheral></peripherals></device>"#;

#[test]
fn register_fields_align_to_rows_and_use_nested_offsets() {
    let report = svd::parse(SVD.as_bytes(), &LIVE).unwrap();
    assert!(!report.limited);
    let Visual::Graph(g) = report.visual else {
        panic!()
    };
    assert_eq!(report.register_bits.len(), g.nodes.len());
    assert_eq!(report.register_bits[3].width, 32);
    assert!(report.register_bits[3].bits.is_empty());
    assert_eq!(g.nodes[5].parent, Some(3));
    assert_eq!(report.register_bits[4].bits, [0]);
    assert_eq!(report.register_bits[5].bits, [4, 5, 6]);
    assert_eq!(report.register_bits[6].bits, [30, 31]);
    assert!(report.rows[3].value.contains("0x40001024"));
    assert!(report.rows[5].value.contains("read-only"));
    assert!(report.rows[5].detail.contains("1 · Run"));
    assert!(report.rows[6].detail.contains("Register reset 0x20"));
    assert!(report.rows[6].detail.contains("read-write"));
}

#[test]
fn invalid_field_ranges_and_address_overflow_never_wrap() {
    let source = SVD
        .replace("0x40001000", "0xffffffffffffffff")
        .replace("[6:4]", "[99:4]")
        .replace("<bitWidth>1", "<bitWidth>0");
    let report = svd::parse(source.as_bytes(), &LIVE).unwrap();
    assert!(report.limited);
    assert!(report.rows[3].value.contains("address unresolved"));
    for field in &report.register_bits[4..=5] {
        assert!(field.bits.is_empty());
        assert_eq!(field.width, 0);
    }
    assert!(
        svd::parse(
            b"<!DOCTYPE x [<!ENTITY e SYSTEM 'not-opened'>]><device/>",
            &LIVE
        )
        .is_err()
    );
    assert!(svd::parse(SVD.as_bytes(), &AtomicBool::new(true)).is_err());
}

#[test]
fn local_references_resolve_forward_without_treating_arbitrary_cells_as_handles() {
    let source = "/ { cpu { clocks = <&osc 0>; resets = <7 1>; clock-frequency = <7>; }; osc: clock { phandle = <7>; }; };";
    let report = dts::parse(source, "dtsi", &LIVE).unwrap();
    let detail = &report.rows[1].detail;
    assert_eq!(detail.matches("→ /clock").count(), 2);
    assert!(detail.contains("clock-frequency  <7>"));
}

#[test]
fn odd_width_and_array_metadata_are_preserved_without_expansion() {
    let source = SVD.replace("<size>32", "<size>12").replace(
        "<register>",
        "<register><dim>1024</dim><dimIncrement>16</dimIncrement>",
    );
    let report = svd::parse(source.as_bytes(), &LIVE).unwrap();
    assert!(report.limited);
    assert_eq!(report.rows.len(), 7);
    assert!(report.rows[3].detail.contains("dimIncrement  16"));
    assert_eq!(report.register_bits[3].width, 12);
    assert_eq!(report.register_bits[5].width, 12);
    assert_eq!(report.register_bits[6].width, 0);
}
