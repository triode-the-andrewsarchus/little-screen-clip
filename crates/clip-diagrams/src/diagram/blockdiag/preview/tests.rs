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
fn networks_share_hosts_and_reserve_groups_before_placing_neighbors() {
    example(
        Format::Nwdiag,
        include_str!("../../../../../../docs/examples/diagrams/service.nwdiag"),
        (912, 888),
    );
    let svg = drawing(
        Format::Nwdiag,
        r#"{ network { A; B; C; D; } group { B; D; } network { A; } network { A; } }"#,
    )
    .unwrap();
    assert_eq!(svg.matches(">A</text>").count(), 1);
    assert!(svg.contains(r#"x="508" y="180">D</text>"#));
    assert!(svg.contains(r#"x="660" y="180">C</text>"#));
    assert!(svg.contains("a8 8 0 0 1 0 16"));
    assert!(svg.contains("M212 196L212 244"));
}

#[test]
fn peers_keep_their_columns_and_ipv6_addresses_wrap_once() {
    example(
        Format::Nwdiag,
        "{ network { web01 [address=192.168.0.1]; web02 [address=2001:0db8:bd05:01d2:288a:1fc0:0001:10ee]; } }",
        (1029, 600),
    );
    let svg = drawing(
        Format::Nwdiag,
        r#"nwdiag {
       A [shape=ellipse]; A -- B -- A;
       network lan { B; C [address=::1,color=blue]; }
    }"#,
    )
    .unwrap();
    assert!(svg.contains("0 0 456 588"));
    assert!(svg.contains(r#"<ellipse cx="204" cy="176""#));
    assert!(svg.contains("M204 196L204 248"));
    assert!(svg.contains("M204 248L204 300"));
    assert!(svg.contains(">::1</text>"));
}

#[test]
fn incomplete_links_and_unsupported_network_features_use_the_reference_renderer() {
    for src in [
        "{ network { } }",
        "{ network { one; } orphan; }",
        "{ network { one; } one -- one; }",
        "{ network { one; } two -> three; }",
        "{ network { one [address=not:valid]; } }",
        "{ network { one; } group { group { one; } } }",
        "{ network { one; } group { one; } group { one; } }",
        "{ network { one [shape=unsupported]; } }",
        "{ default_fontfamily=serif; network { one; } }",
    ] {
        assert!(drawing(Format::Nwdiag, src).is_none(), "{src}");
    }
    let chain = (0..34)
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(" -- ");
    assert!(drawing(Format::Nwdiag, &format!("{{ {chain}; }}")).is_none());
}

#[test]
fn sequence_demos_keep_their_lifelines_and_fragment_extents() {
    example(
        Format::Seqdiag,
        include_str!("../../../../../../docs/examples/diagrams/request.seqdiag"),
        (1280, 826),
    );
    example(
        Format::Seqdiag,
        include_str!("../../../../../../docs/examples/diagrams/orders.seqdiag"),
        (1074, 1024),
    );
}

#[test]
fn nested_calls_return_in_reverse_order_and_close_the_correct_activation() {
    let first_return = drawing(Format::Seqdiag, "{ a <- b; a -> b; }").unwrap();
    assert!(first_return.contains(r#"<rect x="316" y="170" width="8" height="46""#));
    let svg = drawing(
        Format::Seqdiag,
        r#"
        seqdiag { a => b [label="load",return="end"] {
                     b => c [label="go"];
                 }
        }
    "#,
    )
    .unwrap();
    assert!(svg.contains("0 0 640 380"));
    for (x, y, h) in [(124, 132, 220), (316, 132, 174), (508, 194, 50)] {
        assert!(svg.contains(&format!(r#"<rect x="{x}" y="{y}" width="8" height="{h}""#)));
    }
    assert!(svg.contains("M504 244L328 244"));
    assert!(svg.contains("M312 306L136 306"));
    assert_eq!(svg.matches(r#"stroke-dasharray="4""#).count(), 2);
    assert!(svg.contains(">end</text>"));
}

#[test]
fn reentrant_messages_delays_and_notes_survive_in_source_order() {
    let svg = drawing(
        Format::Seqdiag,
        r#"{ client ->> api; api --> client;
        ... Queue ...
        loop { api -> api [note="Check <id>"]; }
    }"#,
    )
    .unwrap();
    assert!(svg.contains(r#"stroke-dasharray="2 8""#));
    assert!(svg.contains("M320 170L140 170"));
    assert!(svg.contains("H416v16H336"));
    assert!(svg.contains(">Queue</text>"));
    assert!(svg.contains(">loop</text>"));
    assert!(svg.contains("Check &lt;id&gt;"));
}

#[test]
fn invalid_sequences_are_not_silently_replaced_with_partial_charts() {
    for source in [
        "{ a -> b [color='url(file)']; }",
        "{ a -> b [class=undefined]; }",
        "{ a -> b [unknown]; }",
        "{ a -> b; loop {} }",
        "{ a -> b; plugin autoclass; }",
        "{ class unused [icon=bad]; a -> b; }",
        "{ a -> b; group { c; a; } }",
        "{ a -> b; b -> c [label='bad\\t']; }",
        "{ a -> b; group { c [icon=external]; } }",
    ] {
        assert!(drawing(Format::Seqdiag, source).is_none(), "{source}");
    }
}

#[test]
fn explicit_line_breaks_match_quoted_paragraphs_and_never_split_words() {
    let escaped = drawing(Format::Seqdiag, r#"{ A => B [label="hello\nworld"]; }"#).unwrap();
    let multiline = drawing(
        Format::Seqdiag,
        r#"{ A => B [label="""hello
world"""]; }"#,
    )
    .unwrap();
    assert_eq!(escaped, multiline);
    assert!(escaped.contains("M136 142L312 142"));
    assert!(escaped.contains("y=\"128\">hello</text>"));
    let note = drawing(
        Format::Seqdiag,
        r#"{ A -> B [label="a phrase that wraps between words",note="one\ntwo"]; }"#,
    )
    .unwrap();
    for line in ["one", "two", "words"] {
        assert!(note.contains(&format!("{line}</text>")));
    }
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
