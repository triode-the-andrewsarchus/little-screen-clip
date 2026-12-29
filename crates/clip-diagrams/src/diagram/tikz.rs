//! Native TikZ/PGF/pgfplots, with resource loading denied in the engine itself.
mod selection;
pub use super::figure::Mark;
pub const PREFIX: &str = "graph-0-clip-tikz-";
/// Shared xcolor reader, with no TeX evaluation or file access.
pub use tikra::color;
pub(super) fn svg(source: &str) -> Result<(String, Vec<String>), String> {
    let body = source.trim_start_matches('\u{feff}');
    let mut options = tikra::Options::default();
    if source.len() <= 256 * 1024 {
        options = options.parts();
    }
    if !body.is_ascii() {
        options.fallback_fonts = &super::fonts::MATH_FALLBACKS;
    }
    let output =
        tikra::convert_with(body, &options).map_err(|error| format!("TikZ/PGF: {error}"))?;
    if output
        .warnings
        .iter()
        .any(|warning| warning.contains(tikra::RESOURCE_ACCESS_DENIED))
    {
        return Err(format!("TikZ/PGF: {}", tikra::RESOURCE_ACCESS_DENIED));
    }
    let drawing = if options.parts {
        selection::annotate(&output, source)?
    } else {
        output.svg
    };
    let (svg, limitations) = super::compose_svg(
        [drawing],
        super::fonts::metric_fonts(),
        "Tinos",
        super::ImagePolicy::Block,
        super::ViewportPolicy::Preserve,
    )?;
    let mut warnings = output.warnings;
    warnings.extend(limitations);
    Ok((svg, warnings))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn canonical_parts_retain_utf8_ranges_and_no_embedded_source() {
        let source = "\u{feff}\\begin{tikzpicture}\r\n% private draft\r\n\\node[draw] (a) at (-1,0) {Révisé}; \\node[draw] (b) at (4,0) {Two};\r\n  \\draw (a) -- (b);\r\n\\end{tikzpicture}";
        let (result, _) = svg(source).unwrap();
        assert!(!result.contains("private draft"));
        let xml = super::super::svg_document(&result).unwrap();
        let marks: Vec<_> = xml
            .descendants()
            .filter_map(|n| Mark::read(n.attribute("id")?))
            .collect();
        let mut spans = vec![];
        for mark in &marks {
            if let Mark::Statement(range) = mark {
                spans.push(&source[range.clone()]);
            }
        }
        assert_eq!(
            spans,
            [
                r"\node[draw] (a) at (-1,0) {Révisé};",
                r"\node[draw] (b) at (4,0) {Two};",
                r"\draw (a) -- (b);"
            ]
        );
        assert!(matches!(marks[0], Mark::Plane { .. }));
        let prepared = super::super::retained::prepare_preview(&result).unwrap();
        assert!(
            prepared
                .tree
                .node_by_id(&format!(
                    "{PREFIX}part_{}_{}_1",
                    source.find("\\node[draw] (b)").unwrap(),
                    source.find("{Two};").unwrap() + 6
                ))
                .is_some()
        );
    }

    #[test]
    fn native_labels_draw_missing_characters_from_the_embedded_faces() {
        let (output, warnings) =
            svg(r"\begin{tikzpicture}\node[draw] {完了 $x^2$ 😀};\end{tikzpicture}").unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        // The SVG composer expands uses into paths. Neither Chinese glyph
        // nor the emoji should resolve to the same missing-character box.
        let svg = super::super::svg_document(&output).unwrap();
        let outlines: std::collections::HashSet<_> = svg
            .descendants()
            .filter_map(|n| n.attribute("d"))
            .filter(|d| d.len() > 100)
            .collect();
        assert!(outlines.len() >= 5, "{}", outlines.len());
        assert!(!output.contains("<text"));
        super::super::rasterize_svg(output, true, super::super::ImagePolicy::Block).unwrap();
    }

    #[test]
    fn native_tikz_keeps_paths_macros_scopes_nodes_and_outlined_math() {
        let (svg, warnings) = svg(include_str!(
            "../../../../docs/examples/diagrams/native-tikz.tikz"
        ))
        .unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(svg.contains("#295f98"));
        assert!(!svg.contains("<text"));
        assert!(svg.matches("<path").count() > 10);
        super::super::rasterize_svg(svg, true, super::super::ImagePolicy::Block).unwrap();
    }

    #[test]
    fn native_pgf_system_layer_and_pgfplots_share_the_svg_pipeline() {
        for source in [
            include_str!("../../../../docs/examples/diagrams/native-pgf.pgf"),
            include_str!("../../../../docs/examples/diagrams/native-pgfplots.pgfplots"),
        ] {
            let (svg, warnings) = svg(source).unwrap();
            assert!(warnings.is_empty(), "{warnings:?}");
            assert!(svg.matches("<path").count() > 10);
            super::super::rasterize_svg(svg, true, super::super::ImagePolicy::Block).unwrap();
        }
    }

    #[test]
    fn graph_package_commands_share_native_geometry_styles_and_numeric_anchors() {
        let source = r"
            \usepackage{tkz-graph}
            \begin{tikzpicture}
            \GraphInit[vstyle=Normal]
            \SetGraphUnit{2}
            \Vertex{A}
            \NOEA(A){01}
            \EA(01){B}
            \SetUpEdge[lw=1pt,color=red,labeltext=blue]
            \tikzset{EdgeStyle/.style={-stealth,bend right}}
            \Edge[label=3/6](A)(01)
            \draw[blue,->] (01.-11) -- (B);
            \end{tikzpicture}";
        let (drawing, warnings) = svg(source).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(drawing.contains("#ff0000"));
        assert!(drawing.contains("#0000ff"));
        assert!(drawing.matches("<path").count() > 10);
    }

    #[test]
    fn inline_node_pictures_keep_native_geometry_alongside_text() {
        let source = r"
            \begin{tikzpicture}
            \node[align=center] {ABC\tikz[baseline]{\fill[red] (0,0) rectangle (1,0.2);}
            \\ \begin{tikzpicture}\draw[blue,very thick] (0,0) -- (0.6,0.3);\end{tikzpicture} XYZ};
            \end{tikzpicture}";
        let (drawing, warnings) = svg(source).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(drawing.contains("#ff0000"), "{drawing}");
        assert!(drawing.contains("#0000ff"));
        assert!(drawing.matches("<path").count() >= 8);
    }

    #[test]
    fn resource_requests_fail_before_filesystem_resolution() {
        for source in [
            r"\input{Cargo.toml}\begin{tikzpicture}\draw (0,0)--(1,1);\end{tikzpicture}",
            r"\begin{tikzpicture}\includegraphics{Cargo.toml}\end{tikzpicture}",
            r"\begin{tikzpicture}\includegraphics{unresolved-without-extension}\end{tikzpicture}",
            r"\begin{tikzpicture}\node{\includegraphics{Cargo.toml}};\end{tikzpicture}",
            r"\begin{tikzpicture}\node{A\tikz{\includegraphics{Cargo.toml}}};\end{tikzpicture}",
            r"\def\externaldata{Cargo.toml}\begin{tikzpicture}\begin{axis}\addplot table {\externaldata};\end{axis}\end{tikzpicture}",
            r"\begin{tikzpicture}\begin{axis}\addplot table {Cargo.toml};\end{axis}\end{tikzpicture}",
            r"\begin{tikzpicture}\begin{axis}\addplot graphics[xmin=0,xmax=1,ymin=0,ymax=1] {Cargo.toml};\end{axis}\end{tikzpicture}",
            r"\begin{tikzpicture}\immediate\write18{touch forbidden}\draw (0,0)--(1,1);\end{tikzpicture}",
            r"\openout1=forbidden\begin{tikzpicture}\draw (0,0)--(1,1);\end{tikzpicture}",
        ] {
            let error = svg(source).unwrap_err();
            assert!(
                error.contains(tikra::RESOURCE_ACCESS_DENIED),
                "{error}: {source}"
            );
        }
        let denied =
            tikra::engine::pgfplots::table::read_bytes("Cargo.toml", &[], 1024).unwrap_err();
        assert_eq!(denied, tikra::RESOURCE_ACCESS_DENIED);
        assert!(tikra::engine::pgfplots::table::find_file("Cargo.toml", &[]).is_err());
    }

    #[test]
    fn unsupported_commands_keep_diagnostics_and_unusable_source_is_an_error() {
        let graph = r"\begin{tikzpicture}\SetUpEdge[lw=1pt]\Vertex{A}\end{tikzpicture}";
        let error = svg(graph).unwrap_err();
        assert!(
            error.contains("no visible diagram") && error.contains("SetUpEdge"),
            "{error}"
        );
        let (_, warnings) = svg(
            r"\begin{tikzpicture}\draw (0,0)--(1,1);\unsupportedfeature{data};\end{tikzpicture}",
        )
        .unwrap();
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("unsupportedfeature"))
        );
        let (_, warnings) =
            svg(r"\unknownpreamble\begin{tikzpicture}\draw (0,0)--(1,1);\end{tikzpicture}")
                .unwrap();
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("unknownpreamble"))
        );
        assert!(svg("ordinary text, not a picture").is_err());
    }

    #[test]
    fn macro_expansion_is_bounded_and_definitions_do_not_leak_between_figures() {
        let error =
            svg(r"\def\again{\again}\begin{tikzpicture}\again\end{tikzpicture}").unwrap_err();
        assert!(error.contains("macro expansion"), "{error}");
        let (_, warnings) = svg(
            r"\def\custompath{\draw (0,0)--(1,1);}\begin{tikzpicture}\custompath\end{tikzpicture}",
        )
        .unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        let (_, warnings) =
            svg(r"\begin{tikzpicture}\draw (0,0)--(1,0);\custompath;\end{tikzpicture}").unwrap();
        assert!(
            warnings
                .iter()
                .any(|warning| warning.contains("custompath"))
        );
    }
}
