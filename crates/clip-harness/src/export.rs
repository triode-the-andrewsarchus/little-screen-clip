//! Exports use a single frozen revision. Only locally generated SVG is converted.
use crate::{layout::Drawing, project::Build, report::Report, wireviz::edits::Editable};
use std::fmt::Write;
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Output {
    #[default]
    WireViz,
    Plain,
    Drawing,
    Pdf,
    Wiring,
    Materials,
    Cuts,
    Labels,
    Stickers,
    Tests,
    Checks,
}
impl Output {
    pub const ALL: &[Self] = &[
        Self::WireViz,
        Self::Plain,
        Self::Drawing,
        Self::Pdf,
        Self::Wiring,
        Self::Materials,
        Self::Cuts,
        Self::Labels,
        Self::Stickers,
        Self::Tests,
        Self::Checks,
    ];
    pub fn filename(self) -> &'static str {
        use Output::*;
        match self {
            WireViz => "project.wireviz",
            Plain => "circuit.wireviz",
            Drawing => "assembly.svg",
            Pdf => "assembly.pdf",
            Wiring => "terminations.csv",
            Materials => "materials.csv",
            Cuts => "cuts.csv",
            Labels => "labels.csv",
            Stickers => "labels.pdf",
            Tests => "tests.csv",
            Checks => "checks.csv",
        }
    }
    pub fn bytes(self, source: &str) -> Result<Vec<u8>, String> {
        use Output::*;
        if self == WireViz {
            return Ok(source.as_bytes().to_vec());
        }
        let doc = Editable::parse(source)?;
        if self == Plain {
            return Ok(crate::project::plain(source).as_bytes().to_vec());
        }
        let b = Build::read(source, &doc)?;
        let h = doc.harness();
        let r = Report::new(h, &b);
        let value = match self {
            WireViz | Plain => unreachable!(),
            Wiring => r.wiring.csv(),
            Materials => r.parts.csv(),
            Cuts => r.cuts.csv(),
            Labels => r.labels.csv(),
            Tests => r.test.csv(),
            Checks => r.issues.csv(),
            Drawing | Pdf => drawing(
                &crate::layout::Drawing::new(h, &b, &Default::default()),
                &b,
                &r,
            )?,
            Stickers => stickers(&r)?,
        };
        if !matches!(self, Pdf | Stickers) {
            return Ok(value.into_bytes());
        }
        let mut opts = svg2pdf::usvg::Options {
            font_family: "Cousine".into(),
            ..Default::default()
        };
        opts.fontdb_mut()
            .load_font_data(little_clip_core::font_assets::GRAPHVIZ_FONT_BYTES[5].to_vec());
        let tree = svg2pdf::usvg::Tree::from_str(&value, &opts).map_err(|e| e.to_string())?;
        if tree.root().children().is_empty() {
            return Err("No printable items".into());
        }
        svg2pdf::to_pdf(&tree, Default::default(), Default::default()).map_err(|e| e.to_string())
    }
}
fn text(v: &str, limit: usize) -> String {
    let mut t: String = v
        .chars()
        .filter(|c| !c.is_control())
        .take(limit + 1)
        .collect();
    if t.chars().count() > limit {
        t.pop();
        t.pop();
        t.push('…');
    }
    t.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
fn sheet(width: f32, height: f32) -> Result<String, String> {
    if width.max(height) > 16000. {
        return Err("Drawing too large. Compact the layout or use CSV.".into());
    }
    Ok(format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" font-family="Cousine, monospace" font-size="12"><rect width="100%" height="100%" fill="white"/>"#
    ))
}
fn stickers(r: &Report) -> Result<String, String> {
    let mut out = sheet(768., (r.labels.rows.len().div_ceil(2).max(1) * 72) as f32)?;
    for (i, row) in r.labels.rows.iter().enumerate() {
        let _ = write!(
            out,
            r##"<g transform="translate({} {})"><rect x="4" y="4" width="376" height="64" fill="none" stroke="#667888" stroke-dasharray="3 2"/><text x="16" y="30" font-size="16">{}</text><text x="16" y="52">{}</text></g>"##,
            i % 2 * 384,
            i / 2 * 72,
            text(&row.cells[0], 34),
            text(&row.cells[1], 48)
        );
    }
    Ok(out + "</svg>")
}
fn drawing(layout: &Drawing, b: &Build, r: &Report) -> Result<String, String> {
    let bounds = layout.bounds.expand(30.);
    let mut out = sheet(
        bounds.width().max(800.),
        bounds.height() + 90. + r.cuts.rows.len() as f32 * 20.,
    )?;
    let _ = write!(
        out,
        r#"<text x="24" y="30" font-size="18">{}</text><text x="24" y="52">Assembly schematic · runs in mm · not to scale · {} findings</text><g transform="translate({} {})">"#,
        text(&b.title, 60),
        r.issues.rows.len(),
        -bounds.left(),
        65. - bounds.top()
    );
    for t in &layout.traces {
        let [a, g, z] = t.bands.first().copied().unwrap_or([73, 92, 107]);
        let points = t
            .points
            .iter()
            .map(|p| format!("{},{}", p.x, p.y))
            .collect::<Vec<_>>()
            .join(" ");
        let dash = if t.mating { "5 4" } else { "none" };
        let _ = write!(
            out,
            r##"<g fill="none" stroke-dasharray="{dash}"><polyline points="{points}" stroke="#536375" stroke-width="4"/><polyline points="{points}" stroke="rgb({a},{g},{z})" stroke-width="2"/></g>"##
        );
    }
    for block in &layout.blocks {
        let _ = write!(
            out,
            r##"<g transform="translate({} {})"><rect width="{}" height="{}" rx="5" fill="#eef4f8" stroke="#42566b"/><text x="8" y="18" font-size="14">{}</text><text x="8" y="36">{}</text>"##,
            block.rect.left(),
            block.rect.top(),
            block.rect.width(),
            block.rect.height(),
            text(&block.name, 16),
            text(&block.subtitle, 20)
        );
        for (i, p) in block.ports.iter().enumerate() {
            let _ = write!(
                out,
                r#"<text x="8" y="{}">{}</text>"#,
                block.center(i).y - block.rect.top() + 4.,
                text(&p.label, 20)
            );
        }
        out.push_str("</g>");
    }
    out.push_str("</g>");
    for (i, row) in r.cuts.rows.iter().enumerate() {
        let _ = write!(
            out,
            r#"<text x="24" y="{}">{}    {}    Run {} + {} extra    Cut {} mm × {}</text>"#,
            bounds.height() + 70. + i as f32 * 20.,
            text(&row.cells[0], 14),
            text(&row.cells[1], 24),
            row.cells[2],
            row.cells[3],
            row.cells[4],
            row.cells[5]
        );
    }
    Ok(out + "</svg>")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn workshop_exports_are_regenerated_from_each_circuit() {
        for i in 0..4 {
            let src = crate::examples::example(i);
            for &format in Output::ALL {
                let bytes = format.bytes(&src).unwrap();
                assert!(!bytes.is_empty());
                if format.filename().ends_with(".pdf") {
                    assert!(bytes.starts_with(b"%PDF"));
                }
            }
        }
        let cuts =
            String::from_utf8(Output::Cuts.bytes(&crate::examples::example(0)).unwrap()).unwrap();
        assert!(cuts.contains("2000"), "{cuts}");
    }
}
