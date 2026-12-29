use document_svg_drawio::source::{CellStyle, Orthogonal, decode_page, display_label, encode_page};

#[test]
fn elbow_waypoints_select_the_shared_run_and_enter_from_an_open_side() {
    let rectangle = CellStyle::default();
    let a = rectangle.terminal([10., 20., 50., 30.]);
    let b = rectangle.terminal([120., 80., 60., 40.]);
    let elbow = CellStyle::parse("edgeStyle=elbowEdgeStyle;elbow=vertical;");
    assert_eq!(
        elbow.route(a, b, &[(208., 30.)]),
        [(60., 30.), (208., 30.), (208., 100.), (180., 100.)]
    );
    let a = rectangle.terminal([10., 20., 50., 30.]);
    let b = rectangle.terminal([120., 80., 60., 40.]);
    assert_eq!(
        elbow.route(a, b, &[(80., 110.)]),
        [(35., 50.), (35., 110.), (120., 110.)]
    );
}

#[test]
fn display_label_uses_the_renderers_html_rules() {
    let label = "<b>Build</b> &amp; test<br><i>λ</i>";
    assert_eq!(display_label(label), "Build & test\nλ");
}

#[test]
fn compressed_page_codec_matches_utf8_and_bounds_the_deflated_uri() {
    let xml =
        r#"<mxGraphModel><root><mxCell value="λ Δ 🪁 %4B &amp; &lt;"/></root></mxGraphModel>"#;
    let packed = encode_page(xml, 1024).unwrap();
    assert_eq!(
        decode_page(packed.as_bytes(), 1024).unwrap(),
        xml.as_bytes()
    );
    assert!(decode_page(packed.as_bytes(), 20).is_err());
    assert!(encode_page(xml, 120).is_err());
    assert!(decode_page(b"unpacked~junk", 2048).is_err());
}

#[test]
fn a_bend_can_choose_the_sides_without_crossing_the_terminal_labels() {
    let route = Orthogonal::from_style("edgeStyle=segmentEdgeStyle").unwrap();
    let a = [10., 10., 80., 40.];
    let b = [150., 80., 60., 40.];
    // Leave through the bottom and arrive from the left.
    let bend = [(30., 90.)];
    let mut expected = vec![(30., 50.), (30., 90.), (150., 90.)];
    assert_eq!(route.route(a, b, &bend), expected);
    expected.reverse();
    assert_eq!(route.route(b, a, &bend), expected);

    let elbow = Orthogonal::from_style("edgeStyle=elbowEdgeStyle;elbow=horizontal").unwrap();
    assert_eq!(
        elbow.route(a, b, &[(30., 65.)]),
        [(30., 50.), (30., 65.), (180., 65.), (180., 80.)]
    );
    let c = [10., 80., 80., 60.];
    for x in [30., 42.] {
        assert_eq!(elbow.route(a, c, &[(x, 65.)]), [(x, 50.), (x, 80.)]);
    }
    let pinned = Orthogonal::from_style("edgeStyle=segmentEdgeStyle;exitX=1;exitY=0.5").unwrap();
    assert_eq!(pinned.route(a, b, &bend)[0], (90., 30.));
}

#[test]
fn single_orthogonal_hint_makes_a_detour_instead_of_a_double_back() {
    let routing = Orthogonal::from_style("edgeStyle=orthogonalEdgeStyle;endArrow=block;").unwrap();
    let a = [20., 20., 120., 60.];
    let b = [240., 20., 120., 60.];
    let path = routing.route(a, b, &[(190., 120.)]);
    assert_eq!(path.first(), Some(&(140., 50.)));
    assert_eq!(path.last(), Some(&(240., 50.)));
    assert!(
        path.windows(2)
            .any(|p| p[0].1 == 120. && p[1].1 == 120. && p[0].0 < 190. && p[1].0 > 190.)
    );
    let rotate = |[x, y, w, h]: [f64; 4]| [y, x, h, w];
    let vertical = routing.route(rotate(a), rotate(b), &[(120., 190.)]);
    assert_eq!(
        vertical,
        path.into_iter().map(|(x, y)| (y, x)).collect::<Vec<_>>()
    );
}
