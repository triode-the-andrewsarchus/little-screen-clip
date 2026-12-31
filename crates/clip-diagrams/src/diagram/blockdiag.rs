//! Canonical BlockDiag-family grammars/layouts in an isolated local Python child.

pub(super) mod preview;
mod sources;

const BOOTSTRAP: &str = concat!(
    include_str!("blockdiag/artwork.py"),
    "\n",
    include_str!("blockdiag/bootstrap.py"),
);
const FLAVORS: [&str; 6] = [
    "blockdiag",
    "seqdiag",
    "actdiag",
    "nwdiag",
    "packetdiag",
    "rackdiag",
];

pub(super) fn svg(flavor: &str, source: &str) -> Result<(String, Vec<String>), String> {
    render(flavor, source, matches!(flavor, "actdiag" | "blockdiag"))
}

fn render(flavor: &str, source: &str, targets: bool) -> Result<(String, Vec<String>), String> {
    if !FLAVORS.contains(&flavor) {
        return Err("Unknown BlockDiag family language".into());
    }
    if source.len() > super::MAX_SOURCE || source.trim().is_empty() {
        return Err("BlockDiag source is empty or exceeds the preview budget".into());
    }
    let (svg, warnings) = render_raw(flavor, source, targets)?;
    super::compose_metric([svg], warnings, Some(16))
}

fn render_raw(flavor: &str, source: &str, targets: bool) -> Result<(String, Vec<String>), String> {
    super::python::Program {
        name: "BlockDiag",
        modules: sources::SOURCES,
        adapter: BOOTSTRAP,
    }
    .call(serde_json::json!({"flavor": flavor, "source": source, "targets": targets}))
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLES: [(&str, &str); 6] = [
        (
            "blockdiag",
            include_str!("../../../../docs/examples/diagrams/pipeline.blockdiag"),
        ),
        (
            "seqdiag",
            include_str!("../../../../docs/examples/diagrams/request.seqdiag"),
        ),
        (
            "actdiag",
            include_str!("../../../../docs/examples/diagrams/review.actdiag"),
        ),
        (
            "nwdiag",
            include_str!("../../../../docs/examples/diagrams/service.nwdiag"),
        ),
        (
            "packetdiag",
            include_str!("../../../../docs/examples/diagrams/header.packetdiag"),
        ),
        (
            "rackdiag",
            include_str!("../../../../docs/examples/diagrams/server.rackdiag"),
        ),
    ];

    #[test]
    fn trailing_rack_comments_do_not_become_equipment_names() {
        let image = |label: &str| {
            let source = format!("rackdiag {{\n 8U;\n 2: {label}\n 3: Switch\n}}");
            svg("rackdiag", &source).unwrap().0
        };
        assert_eq!(image("Server 1  // shared"), image("Server 1"));
        assert_ne!(image(r#""Server 1 // shared""#), image("Server 1"));
    }

    #[test]
    fn anonymous_activity_lanes_use_visible_lane_numbers() {
        let image = |lane: &str| {
            let source = format!("actdiag {{ lane {{ {lane} a; }} lane Worker {{ b; }} a -> b; }}");
            let (svg, _) = svg("actdiag", &source).unwrap();
            super::super::rasterize_svg(svg, true, super::super::ImagePolicy::Block)
                .unwrap()
                .png
        };
        assert!(image("") == image("label = \"Lane 1\";"));
        assert!(image("") != image("label = \"Receiving\";"));
    }

    #[test]
    fn explicit_activity_ports_change_routes_and_validate_sides() {
        let source = "actdiag { lane User { A; } lane System { B; } A -> B; }";
        let port = |attrs: &str| source.replace("A -> B;", &format!("A -> B [{attrs}];"));
        let automatic = svg("actdiag", source).unwrap().0;
        let explicit = svg("actdiag", &port("from = left, to = right")).unwrap().0;
        assert_ne!(automatic, explicit);
        assert!(
            svg("actdiag", &port("to = diagonal"))
                .unwrap_err()
                .contains("edge side")
        );
    }

    #[test]
    fn packet_spans_and_rack_headers_keep_legible_labels() {
        let packet = r#"packetdiag { colwidth = 32; 0-15: Header; 16-31: Metadata;
            32-159: Payload [colheight = 2]; 160-191: Trailer; }"#;
        let (xml, _) = render_raw("packetdiag", packet, false).unwrap();
        assert_eq!(xml.matches(">Payload</text>").count(), 1);
        assert!(xml.contains(">Trailer</text>"));
        let (xml, _) = render_raw(
            "rackdiag",
            r#"rackdiag { rack "Production" { 8U; 1: Server; } }"#,
            false,
        )
        .unwrap();
        assert!(xml.contains(">Production</text>"));
    }

    #[test]
    fn sequence_labels_keep_words_intact_and_use_the_fragment_color() {
        let source = r#"seqdiag { edge_length = 90; alt {
            color = red; A -> A [label = "Scan channel"];
            A -> B [label = "WIFI_EVENT_SCAN_DONE"]; } }"#;
        let (xml, _) = render_raw("seqdiag", source, false).unwrap();
        assert!(xml.contains(">WIFI_EVENT_SCAN_DONE</text>"));
        assert!(xml.contains("channel</text>"));
        assert!(svg("seqdiag", source).unwrap().0.contains("#ff0000"));
    }

    #[test]
    fn canonical_languages_render_their_own_layout_with_outlined_labels() {
        for (flavor, source) in EXAMPLES {
            let (svg, warnings) =
                self::svg(flavor, source).unwrap_or_else(|error| panic!("{flavor}: {error}"));
            assert!(svg.contains("<path"), "{flavor}");
            assert!(!svg.contains("<text"), "{flavor}");
            assert!(!svg.contains("<image"), "{flavor}");
            assert!(warnings.is_empty(), "{flavor}: {warnings:?}");
            super::super::rasterize_svg(svg, true, super::super::ImagePolicy::Block).unwrap();
        }
    }

    #[test]
    fn semantic_groups_preserve_plain_raster_crossings_and_authored_text() {
        use super::super::{ImagePolicy, rasterize_svg, tests::unique_svg_ids};
        let crossed = r#"blockdiag {
            "π2" -> b -> c, d;
            b -> f -> d;
            a -> e -> f;
            e -> c [label = "invalid", style = dashed];
            group { label = "Anonymous"; a; b; }
        }"#;
        for (flavor, source) in [EXAMPLES[0], EXAMPLES[2], ("blockdiag", crossed)] {
            let (original, _) = render(flavor, source, false).unwrap();
            let (tagged, _) = svg(flavor, source).unwrap();
            let tree = roxmltree::Document::parse(&tagged).unwrap();
            let ids = unique_svg_ids(&tree);
            for kind in ["node-", "edge-"] {
                let prefix = format!("graph-0-bd-{kind}");
                assert!(
                    ids.iter().any(|id| id.starts_with(&prefix)),
                    "{flavor} {ids:?}"
                );
            }
            let container = match flavor {
                "actdiag" => "graph-0-bd-frame",
                _ if source == crossed => "graph-0-bd-owner-",
                _ => "graph-0-bd-area-",
            };
            assert!(ids.iter().any(|id| id.starts_with(container)), "{ids:?}");
            let pixels = |s| rasterize_svg(s, true, ImagePolicy::Block).unwrap().png;
            assert!(
                pixels(tagged) == pixels(original),
                "grouping altered {flavor}"
            );
        }
    }

    #[test]
    fn every_language_rejects_external_resources_before_model_building() {
        for flavor in FLAVORS {
            for attribute in [
                "default_icon = \"/etc/shadow\";",
                "background = \"https://example.invalid/pixel.png\";",
                "fontpath = \"/etc/shadow\";",
                "plugins = \"host_plugin\";",
                "plugin attributes [name = x];",
            ] {
                let source = format!("{flavor} {{ {attribute} }}");
                let error = svg(flavor, &source).unwrap_err();
                assert!(error.contains("disabled"), "{source}: {error}");
            }
        }
        for flavor in ["blockdiag", "seqdiag", "actdiag", "nwdiag"] {
            let source = format!("{flavor} {{ class external [icon = \"/etc/shadow\"]; }}");
            assert!(svg(flavor, &source).unwrap_err().contains("disabled"));
        }
    }

    #[test]
    fn syntax_and_source_budget_failures_do_not_return_partial_diagrams() {
        for flavor in FLAVORS {
            let error = svg(flavor, &format!("{flavor} {{ broken [label = }}")).unwrap_err();
            assert!(error.contains("BlockDiag"), "{flavor}: {error}");
        }
        assert!(svg("blockdiag", " ").unwrap_err().contains("empty"));
        assert!(
            svg("blockdiag", &"x".repeat(super::super::MAX_SOURCE + 1))
                .unwrap_err()
                .contains("budget")
        );
        assert!(svg("python", "print(1)").unwrap_err().contains("Unknown"));
    }
}
