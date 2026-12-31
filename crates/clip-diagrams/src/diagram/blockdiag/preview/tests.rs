use super::*;

fn example(format: Format, source: &str, size: (u32, u32)) {
    let image = render(format, source).unwrap();
    assert_eq!((image.width, image.height), size);
    assert!(image.warnings.is_empty(), "{:?}", image.warnings);
    assert!(image.svg.contains("<path"));
    assert!(!image.svg.contains("<text"));
    image.validate(format).unwrap();
}

#[test]
fn fixed_grids_preserve_reference_extents_and_outlined_labels() {
    use Format::*;
    example(
        Packetdiag,
        include_str!("../../../../../../docs/examples/diagrams/header.packetdiag"),
        (1536, 426),
    );
    example(
        Packetdiag,
        include_str!("../../../../../../docs/examples/diagrams/ipv4.packetdiag"),
        (1536, 549),
    );
    example(
        Rackdiag,
        include_str!("../../../../../../docs/examples/diagrams/server.rackdiag"),
        (446, 1024),
    );
    example(
        Rackdiag,
        include_str!("../../../../../../docs/examples/diagrams/lab.rackdiag"),
        (778, 1024),
    );
}

#[test]
fn packets_keep_partial_scales_reversed_fields_and_wrapped_boundaries() {
    let svg = drawing(Format::Packetdiag, "{ 0: A; 1-3: B; }").unwrap();
    assert!(svg.contains("0 0 224 160"));
    assert!(svg.contains(">4</text>"));
    let svg = drawing(
        Format::Packetdiag,
        r#"packetdiag {
        colwidth=8; scale_direction=rtl; scale_interval=2;
        0-3: First; 4-10: Next; * F [rotate=270]; 16-23: Last [height=3];
    }"#,
    )
    .unwrap();
    assert!(svg.contains(r#"<rect x="160" y="80" width="96""#));
    assert_eq!(svg.matches(r#"stroke-dasharray="4""#).count(), 2);
    assert_eq!(svg.matches(">Next</text>").count(), 2);
    assert!(svg.contains("rotate(270,"));
    assert!(svg.contains(r#"y="160" width="192" height="120""#));
}

#[test]
fn staggered_devices_share_their_columns_and_automatic_units() {
    let s =
        r#"rackdiag { 8U; ascending; 1: A [2U]; 1: B; * C [2U]; 3: D; 4: Shelf [1.5A, 12kg]; }"#;
    let svg = drawing(Format::Rackdiag, s).unwrap();
    for (x, y, w, h) in [
        (64, 40, 64, 80),
        (128, 40, 64, 40),
        (128, 80, 64, 80),
        (64, 120, 64, 40),
        (64, 160, 128, 40),
    ] {
        assert!(svg.contains(&format!(
            r#"<rect x="{x}" y="{y}" width="{w}" height="{h}""#
        )));
    }
    assert!(svg.contains("[1.5A/12.0kg]"));
    assert!(!svg.contains("feGaussianBlur"));
}

#[test]
fn markup_is_text_and_unknown_features_never_produce_partial_previews() {
    let svg = drawing(
        Format::Packetdiag,
        r#"packetdiag { 0-15: "<script> & data"; }"#,
    )
    .unwrap();
    assert!(svg.contains("&lt;script&gt; &amp; data"));
    assert!(!svg.contains("<script>"));
    for src in [
        "packetdiag { 5-2: Negative; }",
        "packetdiag { colwidth = 0; 1: Bit; }",
        "packetdiag { 0-7: A [height=2]; 16: B; }",
        "packetdiag { 0-15: A; 4-6: B; }",
        "packetdiag { 1: A [color=red,icon=bad]; }",
        "packetdiag { 0: A; plugin icon; }",
        "packetdiag { 0: A; 99999999999999999: B; }",
        "packetdiag { 0: A [color=\"url(#bad)\"]; }",
        "packetdiag { 0: A; group { 1: B; } }",
        "rackdiag { 1: A; }",
    ] {
        assert!(drawing(Format::Packetdiag, src).is_none(), "{src}");
    }
    for src in [
        "rackdiag { 4U; 3: Switch [3U]; }",
        "rackdiag { 4U; 0: UPS; }",
        "rackdiag { rack { 1: A; } rack { 1: B [url=x]; } }",
        "rackdiag { 1: A; 2: B [1000000U]; }",
        "rackdiag { rack { 1: A; } unknown {} }",
    ] {
        assert!(drawing(Format::Rackdiag, src).is_none(), "{src}");
    }
}
