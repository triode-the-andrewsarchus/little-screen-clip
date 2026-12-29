use base64::Engine;
use document_svg_drawio::{Limits, render};
use std::io::Write;
const BASIC: &str = include_str!("fixtures/basic.drawio");

#[test]
fn built_in_stencils_render_geometry_instead_of_placeholders() {
    let mut model = String::from("<mxGraphModel><root>");
    let stencils = [
        "mxgraph.world.eu.liechstenstein",
        "mxgraph.world.as.japan",
        "mxgraph.floorplan.bed_single",
        "mxgraph.bpmn.gateway",
        "mxgraph.arrows.bent_right_arrow",
        "mxgraph.gmdl.back",
        "mxgraph.lean_mapping.operator",
        "mxgraph.signs.transportation.truck_1",
        "mxgraph.signs.healthcare.first_aid",
        "mxgraph.pid.vessels.gas_bottle",
        "mxgraph.citrix.firewall",
        "mxgraph.citrix.cache_server",
        "mxgraph.citrix.proxy_server",
        "mxgraph.citrix.xenapp_server",
        "mxgraph.citrix.xenclient_synchronizer",
        "mxgraph.gcp2.laptop",
        "mxgraph.gcp2.mobile_devices",
        "mxgraph.gcp2.phone",
        "mxgraph.gcp2.persistent_disk_snapshot",
    ];
    for (i, name) in stencils.iter().enumerate() {
        model.push_str(&format!(
            r#"<mxCell id="stencil{i}" style="shape={name};strokeWidth=0.2" vertex="1"><mxGeometry x="{}" width="90" height="80"/></mxCell>"#,
            i * 100,
        ));
    }
    model.push_str("</root></mxGraphModel>");
    let report = render(model.as_bytes(), Limits::default()).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    assert!(report.pages[0].contains("stroke-width=\"0.65\""));
    for i in 0..stencils.len() {
        assert!(report.pages[0].contains(&format!("id=\"drawio-stencil{i}-0\"")));
    }
}

#[test]
fn edge_captions_interrupt_the_line_and_relative_child_labels_are_visible() {
    let model = br#"<mxGraphModel><root>
      <mxCell id="edge" edge="1" value="Above the line"><mxGeometry relative="1">
        <mxPoint x="10" y="30" as="sourcePoint"/><mxPoint x="190" y="30" as="targetPoint"/>
      </mxGeometry></mxCell>
      <mxCell id="child" parent="edge" vertex="1" value="Reference"><mxGeometry relative="1" x="0.3" y="12"/></mxCell>
    </root></mxGraphModel>"#;
    let report = render(model, Limits::default()).unwrap();
    let svg = &report.pages[0];
    assert!(svg.contains("drawio-edge-caption-gap"));
    assert!(svg.contains("Above the line") && svg.contains("Reference"));
}

#[test]
fn metadata_substitution_is_scoped_opt_in_literal_and_bounded() {
    let model = r#"<mxGraphModel><root>
      <UserObject id="0" owner="Design" ver="v2"><mxCell/></UserObject>
      <mxCell id="layer" parent="0"/>
      <object id="box" owner="A &amp; B" placeholders="1" label="%owner% %ver% %unknown%">
        <mxCell parent="layer" vertex="1"><mxGeometry width="300" height="60"/></mxCell>
      </object>
      <object id="caption" label="%owner%">
        <mxCell parent="layer" vertex="1"><mxGeometry y="70" width="300" height="60"/></mxCell>
      </object>
    </root></mxGraphModel>"#;
    let page = &render(model.as_bytes(), Limits::default()).unwrap().pages[0];
    for expected in ["A &amp; B", "v2", "%unknown%", "%owner%"] {
        assert!(page.contains(expected), "{page}");
    }
    let repeated = model
        .replace("%ver%", &"%ver%".repeat(256))
        .replace("v2", &"x".repeat(256));
    let limits = Limits {
        inflated_page_bytes: repeated.len() + 16,
        ..Limits::default()
    };
    let err = render(repeated.as_bytes(), limits).unwrap_err();
    assert!(err.to_string().contains("placeholder expansion"), "{err}");
}

#[test]
fn known_electrical_shapes_keep_their_leads_and_lifelines_use_the_header() {
    let mut model = String::from("<mxGraphModel><root>");
    for (id, shape) in [
        "mxgraph.electrical.logic_gates.and",
        "mxgraph.electrical.logic_gates.or",
        "mxgraph.electrical.logic_gates.inverting_contact",
        "mxgraph.electrical.resistors.resistor_2",
        "mxgraph.electrical.miscellaneous.monocell_battery",
        "mxgraph.electrical.resistors.resistor_1",
    ]
    .iter()
    .enumerate()
    {
        model.push_str(&format!(
            r#"<mxCell id="g{id}" style="shape={shape};" vertex="1">
            <mxGeometry x="{}" width="100" height="60"/></mxCell>"#,
            110 * id
        ));
    }
    model.push_str(
        r#"<mxCell id="participant" value="Server" style="shape=umlLifeline;size=32;" vertex="1">
        <mxGeometry y="70" width="100" height="300"/></mxCell></root></mxGraphModel>"#,
    );
    let report = render(model.as_bytes(), Limits::default()).unwrap();
    assert!(report.warnings.is_empty(), "{:?}", report.warnings);
    let page = &report.pages[0];
    for id in [0, 1, 3, 4, 5] {
        assert!(page.contains(&format!("drawio-g{id}-detail-0")), "{page}");
    }
    let label = page
        .split_once(">Server")
        .unwrap()
        .0
        .rsplit_once("<text ")
        .unwrap()
        .1;
    let y: f64 = label
        .split_once("y=\"")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!((70.0..102.0).contains(&y), "{label}");
}

fn compressed(source: &str) -> String {
    let mut encoder =
        flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(source.as_bytes()).unwrap();
    base64::engine::general_purpose::STANDARD.encode(encoder.finish().unwrap())
}

#[test]
fn plain_compressed_and_multiple_pages_preserve_shapes_labels_and_ids() {
    let model = &BASIC[BASIC.find("<mxGraphModel>").unwrap()..BASIC.find("</diagram>").unwrap()];
    let body = compressed(model);
    let encoded = model
        .bytes()
        .map(|byte| format!("%{byte:02X}"))
        .collect::<String>();
    let uri_packed = format!(
        "<mxfile><diagram>{}</diagram></mxfile>",
        compressed(&encoded)
    );
    let packed = format!("<mxfile><diagram>{body}</diagram></mxfile>");
    for source in [BASIC, model, packed.as_str(), uri_packed.as_str()] {
        let report = render(source.as_bytes(), Limits::default()).unwrap();
        assert_eq!(report.pages.len(), 1);
        assert!(report.warnings.is_empty(), "{:?}", report.warnings);
        for expected in [
            "<path", "Source", "Preview", "renders", "drawio-a", "#DAE8FC",
        ] {
            assert!(report.pages[0].contains(expected), "{expected}");
        }
    }
    let source = format!("<mxfile><diagram>{model}</diagram><diagram>{body}</diagram></mxfile>");
    assert_eq!(
        render(source.as_bytes(), Limits::default())
            .unwrap()
            .pages
            .len(),
        2
    );
}

#[test]
fn budgets_reject_source_inflate_event_page_and_svg_overruns() {
    for limits in [
        Limits {
            source_bytes: 10,
            ..Limits::default()
        },
        Limits {
            xml_events: 2,
            ..Limits::default()
        },
        Limits {
            pages: 0,
            ..Limits::default()
        },
        Limits {
            svg_bytes: 100,
            ..Limits::default()
        },
    ] {
        assert!(render(BASIC.as_bytes(), limits).is_err());
    }
    let body = compressed(&" ".repeat(65536));
    let source = format!("<mxfile><diagram>{body}</diagram></mxfile>");
    let error = render(
        source.as_bytes(),
        Limits {
            inflated_page_bytes: 1024,
            ..Limits::default()
        },
    )
    .unwrap_err();
    assert!(error.to_string().contains("expands past"), "{error}");
}

#[test]
fn external_images_are_diagnosed_without_retaining_the_reference() {
    for href in ["file:///etc/passwd", "https://example.com/private.png"] {
        let source = BASIC.replace("rounded=1;", &format!("shape=image;image={href};"));
        let report = render(source.as_bytes(), Limits::default()).unwrap();
        assert!(!report.warnings.is_empty());
        assert!(!report.pages[0].contains("href=\"file:"));
        assert!(!report.pages[0].contains("href=\"https:"));
    }
}

#[test]
fn invalid_containers_and_compressed_data_report_errors() {
    for source in [
        "<xml/>",
        "<mxfile><diagram>broken!</diagram></mxfile>",
        "<mxfile><diagram/></mxfile>",
        "<mxlibrary/>",
    ] {
        assert!(
            render(source.as_bytes(), Limits::default()).is_err(),
            "{source}"
        );
    }
}
