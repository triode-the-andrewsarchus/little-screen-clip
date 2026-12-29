//! Native mxGraph pages composed with the existing bounded SVG pipeline.
use document_svg_drawio::source::CellStyle;

/// Prepare a small transparent tile for the graphical layout indexer.
/// The pixels use premultiplied RGBA and the frame uses cell fractions.
pub fn cell_artwork(style: &CellStyle, size: [f64; 2]) -> Option<(image::RgbaImage, [f64; 4])> {
    let (svg, frame) = style.artwork_with_icons(size, super::icons::linked)?;
    let (tree, warnings) = super::parse_svg(
        &svg,
        super::fonts::metric_fonts(),
        "Arimo",
        super::ImagePolicy::DrawingTile,
    )
    .ok()?;
    if !warnings.is_empty() {
        return None;
    }
    let size = tree.size();
    let scale = (96.0 / size.width().max(size.height())).min(4.0);
    let w = (size.width() * scale).ceil().max(1.0) as u32;
    let h = (size.height() * scale).ceil().max(1.0) as u32;
    let mut tile = tiny_skia::Pixmap::new(w, h)?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(w as f32 / size.width(), h as f32 / size.height()),
        &mut tile.as_mut(),
    );
    Some((image::RgbaImage::from_raw(w, h, tile.take())?, frame))
}

pub(super) fn svg(source: &str) -> Result<(String, Vec<String>), String> {
    let report = document_svg_drawio::render_with_icons(
        source.as_bytes(),
        document_svg_drawio::Limits::default(),
        super::icons::linked,
    )
    .map_err(|error| format!("draw.io: {error}"))?;
    let (svg, limitations) = super::compose_svg(
        report.pages,
        super::fonts::metric_fonts(),
        "Arimo",
        super::ImagePolicy::Drawing,
        super::ViewportPolicy::FitContent,
    )?;
    let mut warnings = report.warnings;
    warnings.extend(limitations);
    Ok((svg, warnings))
}

#[cfg(test)]
mod tests {
    #[test]
    fn embedded_cloud_stencil_and_offline_logo_match_the_cell_tiles() {
        use super::*;
        let cloud = "shape=mxgraph.gcp2.google_cloud_platform;fillColor=#f6f6f6;";
        let logo = "image;image=https://upload.wikimedia.org/wikipedia/de/8/89/FirefoxLogo.svg";
        for style in [cloud, logo] {
            let (tile, _) = cell_artwork(&CellStyle::parse(style), [80., 80.]).unwrap();
            assert!(
                tile.pixels()
                    .any(|p| p[0] > 180 && p[1] < 160 && p[3] == 255)
            );
            let source = format!(
                r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" parent="1" vertex="1" style="{style}"><mxGeometry width="80" height="80" as="geometry"/></mxCell></root></mxGraphModel>"#
            );
            let (svg, notes) = svg(&source).unwrap();
            assert!(!svg.contains("upload.wikimedia"));
            if style == cloud {
                for color in ["#f44336", "#448aff", "#43a047", "#ffc107"] {
                    assert!(svg.to_lowercase().contains(color), "{color}");
                }
            } else {
                assert!(svg.contains("data:image/png"));
                assert!(
                    notes
                        .iter()
                        .any(|message| message.contains("bundled symbols"))
                );
            }
        }
    }

    #[test]
    fn native_pages_outline_labels_and_keep_authored_colors() {
        let source =
            include_str!("../../../../vendor/document-svg-drawio/tests/fixtures/basic.drawio");
        let (svg, warnings) = super::svg(source).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(svg.contains("<path"));
        assert!(svg.to_ascii_lowercase().contains("#dae8fc"));
        let rendered =
            super::super::render_inline(little_clip_core::diagram::Format::Drawio, source, None)
                .unwrap();
        assert!(!rendered.png.is_empty());
    }

    #[test]
    fn static_embedded_svg_with_color_classes_is_flattened() {
        use base64::Engine;

        let icon = r##"<svg xmlns="http://www.w3.org/2000/svg" width="12" height="12"><style>.accent{fill:#f00}</style><rect class="accent" width="12" height="12"/></svg>"##;
        let payload = base64::engine::general_purpose::STANDARD.encode(icon);
        let source = format!(
            r#"<mxGraphModel><root><mxCell id="0"/><mxCell id="1" parent="0"/><mxCell id="2" parent="1" vertex="1" style="shape=image;image=data:image/svg+xml,{payload}"><mxGeometry width="12" height="12" as="geometry"/></mxCell></root></mxGraphModel>"#
        );
        let (svg, warnings) = super::svg(&source).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(svg.contains("data:image/png"));
        assert!(!svg.contains("data:image/svg"));
    }
}
