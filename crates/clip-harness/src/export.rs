//! Exports use a single frozen revision. Only locally generated SVG is converted.
use crate::{
    layout::{Block, Drawing, Trace},
    project::Build,
    report::Report,
    wireviz::edits::Editable,
};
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
fn conductor(out: &mut String, t: &Trace) {
    let points = t
        .stroke()
        .iter()
        .map(|p| format!("{:.2},{:.2}", p.x, p.y))
        .collect::<Vec<_>>()
        .join(" ");
    // Knock out the strand underneath a crossover. A junction is always
    // explicit, through a terminal. The neutral border keeps white cores visible.
    let _ = write!(
        out,
        r##"<g fill="none" stroke-linejoin="round"><polyline points="{points}" stroke="#fff" stroke-width="9"/>"##
    );
    if t.mating {
        let _ = write!(
            out,
            r##"<polyline points="{points}" stroke="#56687b" stroke-width="2" stroke-dasharray="6 4"/>"##
        );
    } else {
        let [r, g, b] = t.bands.first().copied().unwrap_or([74, 106, 128]);
        let _ = write!(
            out,
            r##"<polyline points="{points}" stroke="#586777" stroke-width="5"/><polyline points="{points}" stroke="rgb({r},{g},{b})" stroke-width="3"/>"##
        );
        for (n, [r, g, b]) in t.bands.iter().enumerate().skip(1) {
            let _ = write!(
                out,
                r#"<polyline points="{points}" stroke="rgb({r},{g},{b})" stroke-width="3" stroke-dasharray="6 {}" stroke-dashoffset="-{}"/>"#,
                6 * (t.bands.len() - 1),
                6 * n
            );
        }
    }
    out.push_str("</g>");
}

fn component(out: &mut String, b: &Block) {
    let rect = b.rect;
    let w = rect.width();
    let _ = write!(
        out,
        r##"<g transform="translate({} {})" fill="#172838"><rect width="{w}" height="{}" rx="5" fill="#fbfcfe" stroke="#42566b"/><rect width="{w}" height="{}" rx="5" fill="#e5edf4" stroke="#42566b"/><text x="9" y="19" font-size="15">{}</text><text x="9" y="37" font-size="11">{}</text>"##,
        rect.left(),
        rect.top(),
        rect.height(),
        crate::layout::HEADER,
        text(&b.name, 15),
        text(&b.subtitle, 21)
    );
    for (i, p) in b.ports.iter().enumerate() {
        let y = b.center(i).y - rect.top();
        let fill = p
            .bands
            .first()
            .map(|[r, g, b]| format!("rgb({r},{g},{b})"))
            .unwrap_or("#536375".into());
        let _ = write!(
            out,
            r##"<g transform="translate(0 {y})"><circle r="3.5" fill="{fill}" stroke="#435669"/><circle cx="{w}" r="3.5" fill="{fill}" stroke="#435669"/><text x="10" y="4" xml:space="preserve">{}</text></g>"##,
            text(&format!("{}   {}", p.id, p.label), 19)
        );
    }
    out.push_str("</g>");
}

fn drawing(layout: &Drawing, b: &Build, r: &Report) -> Result<String, String> {
    let bounds = layout.bounds.expand(30.);
    let mut out = sheet(
        bounds.width().max(800.),
        bounds.height() + 125. + r.cuts.rows.len() as f32 * 24.,
    )?;
    let _ = write!(
        out,
        r#"<text x="24" y="30" font-size="18">{}</text><text x="24" y="52">Assembly schematic · runs in mm · not to scale · {} findings</text><g transform="translate({} {})">"#,
        text(
            if b.title.trim().is_empty() {
                "Wiring harness"
            } else {
                &b.title
            },
            60
        ),
        r.issues.rows.len(),
        -bounds.left(),
        65. - bounds.top()
    );
    for t in &layout.traces {
        conductor(&mut out, t);
    }
    for block in &layout.blocks {
        component(&mut out, block);
    }
    out.push_str("</g>");
    if !r.cuts.rows.is_empty() {
        cut_list(&mut out, r, bounds.height() + 65.);
    }
    Ok(out + "</svg>")
}

fn cut_list(out: &mut String, r: &Report, top: f32) {
    const CELLS: [(usize, usize); 6] = [
        (24, 15),
        (150, 24),
        (370, 13),
        (474, 12),
        (576, 13),
        (696, 10),
    ];
    let _ = write!(
        out,
        r##"<g transform="translate(0 {top})" fill="#172838"><rect x="14" width="772" height="25" rx="4" fill="#e5edf4"/>"##
    );
    for ((x, _), title) in CELLS.iter().zip(r.cuts.columns) {
        let _ = write!(out, r#"<text x="{x}" y="17">{title}</text>"#);
    }
    for (i, row) in r.cuts.rows.iter().enumerate() {
        let y = 43 + i * 24;
        for (j, (&(x, max), s)) in CELLS.iter().zip(&row.cells).enumerate() {
            let value = if j == 4 && s == "—" { "Unset" } else { s };
            let _ = write!(out, r#"<text x="{x}" y="{y}">{}</text>"#, text(value, max));
        }
    }
    out.push_str("</g>");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn assembly_keeps_the_conductor_bands_and_crossing_gaps() {
        let src = include_str!("../../../docs/examples/diagrams/harness-wiring.wireviz");
        let svg = String::from_utf8(Output::Drawing.bytes(src).unwrap()).unwrap();
        assert!(svg.contains(">Unset<") && svg.contains(">Wiring harness<"));
        assert!(svg.contains("stroke-dashoffset=\"-6\""));
        let links = Editable::parse(src).unwrap().harness().links.len();
        assert_eq!(svg.matches("stroke-width=\"9\"").count(), links);
        assert!(Output::Pdf.bytes(src).unwrap().starts_with(b"%PDF"));
    }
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
