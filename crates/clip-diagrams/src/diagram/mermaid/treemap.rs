//! Fit both lines in a leaf after the portable font substitution. Keep the
//! generated clipping paths, colors, section headers and showValues choice.
use super::layout::{Edits, attr, ems, number};
use roxmltree::Node;

struct Line<'a, 'input> {
    node: Node<'a, 'input>,
    style: &'a str,
    size: f64,
}

impl<'a, 'input> Line<'a, 'input> {
    fn measure(parent: Node<'a, 'input>, class: &str, available: f64) -> Option<Self> {
        let node = parent
            .children()
            .find(|c| c.attribute("class") == Some(class))?;
        let style = node.attribute("style")?;
        let font = style
            .split(';')
            .find_map(|s| s.trim().strip_prefix("font-size:"))?;
        let size = font.trim().strip_suffix("px")?.parse::<f64>().ok()?;
        let em = ems(node.text()?.trim());
        let size = size.min(available / (em * 1.05));
        (size.is_finite() && em > 0.).then_some(Self { node, style, size })
    }
    fn place(&self, edits: &mut Edits, y: f64, size: f64) {
        let mut style = self
            .style
            .split(';')
            .filter(|declaration| {
                !matches!(
                    declaration.trim().split(':').next(),
                    Some("font-size" | "dominant-baseline" | "display")
                )
            })
            .collect::<Vec<_>>()
            .join(";");
        style.push_str(&format!(";font-size:{size:.2}px;dominant-baseline:middle"));
        attr(edits, self.node, "style", style);
        attr(edits, self.node, "y", y);
    }
}

fn leaf(rect: Node<'_, '_>, edits: &mut Edits) -> Option<()> {
    let group = rect.parent()?;
    let w = number(rect, "width")? - 8.;
    let h = number(rect, "height")?;
    let title = Line::measure(group, "treemapLabel", w)?;
    if title.size < 9. || h < 16. {
        return None;
    }
    if let Some(value) = Line::measure(group, "treemapValue", w) {
        let scale = ((h - 9.) / (1.18 * (title.size + value.size))).min(1.);
        let (a, b) = (scale * title.size, scale * value.size);
        if a >= 9. && b >= 8. {
            title.place(edits, h / 2. - (b * 0.59 + 1.5), a);
            value.place(edits, h / 2. + (a * 0.59 + 1.5), b);
            return Some(());
        }
    }
    title.place(edits, h / 2., title.size.min(h * 0.72));
    Some(())
}

pub(super) fn fit(svg: &str) -> Result<String, String> {
    let doc = super::super::engine_document(svg)?;
    let mut edits = Vec::new();
    for rect in doc
        .descendants()
        .filter(|n| n.attribute("class") == Some("treemapLeaf"))
    {
        leaf(rect, &mut edits);
    }
    little_clip_core::diagram::apply_edits(svg, edits)
}

#[cfg(test)]
mod tests {
    #[test]
    fn small_tiles_fit_ink_and_keep_the_value_setting() {
        let tile = r#"<g><rect class="treemapLeaf" width="70" height="55"/><text class="treemapLabel" y="27.5" style="font-size:17px;fill:black">Personal</text><text class="treemapValue" y="44" style="font-size:10px;fill:black;display:none">15</text></g>"#;
        let fixed = super::fit(tile).unwrap();
        assert!(!fixed.contains("display:none"));
        assert!(!fixed.contains("17px"));
        assert!(fixed.contains("fill:black"));
        let without = tile
            .split_once("<text class=\"treemapValue")
            .unwrap()
            .0
            .to_owned()
            + "</g>";
        assert!(!super::fit(&without).unwrap().contains("treemapValue"));
    }
}
