use document_svg_drawio::source::{Orthogonal, decode_page, display_label, encode_page};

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
