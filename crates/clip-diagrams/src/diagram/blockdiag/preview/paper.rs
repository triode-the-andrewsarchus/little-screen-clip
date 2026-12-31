//! Geometry in the reference engine's integer canvas coordinates. Only
//! normalized colors and escaped plain text can come from the document.
use quick_xml::escape::escape;
use std::fmt::Write;

// Printable ASCII, sizes 4 through 28. Each entry holds the advance in
// 1/64 pixels and the four ink extents relative to the glyph origin.
type Glyph = (u16, u8, u8, i8, u8);
static METRICS: [[Glyph; 95]; 25] = include!(concat!(env!("OUT_DIR"), "/arimo_metrics.rs"));

#[derive(Clone, Copy, Default)]
pub(super) struct Box2 {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Box2 {
    pub fn overlaps(self, other: Self) -> bool {
        self.x < other.x + other.w
            && other.x < self.x + self.w
            && self.y < other.y + other.h
            && other.y < self.y + self.h
    }
}

pub(super) struct Paper {
    pub svg: String,
    gradients: Vec<String>,
    label_extent: (i32, i32),
    pub size: i32,
}

impl Paper {
    pub fn new(size: i32) -> Option<Self> {
        (4..=28).contains(&size).then(|| Self {
            svg: String::new(),
            gradients: Vec::new(),
            label_extent: (i32::MAX, 0),
            size,
        })
    }

    pub fn finish(self, width: i32, height: i32) -> Option<String> {
        if !(1..=8192).contains(&width)
            || !(1..=8192).contains(&height)
            || self.svg.len() > clip_diagram_protocol::MAX_SVG - 256
        {
            return None;
        }
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" font-family="Arimo" font-size="{}" text-anchor="middle">{}</svg>"#,
            self.size, self.svg
        );
        // Addresses can extend past the outermost column. Only pay for
        // another layout pass if a label approaches the horizontal edge.
        if self.label_extent.0 < 4 || self.label_extent.1 > width - 4 {
            let (fitted, warnings) =
                crate::diagram::compose_metric([svg], Vec::new(), None).ok()?;
            return warnings.is_empty().then_some(fitted);
        }
        Some(svg)
    }

    pub fn rect(&mut self, box_: Box2, fill: &str, stroke: &str) -> Option<()> {
        let Box2 { x, y, w, h } = box_;
        write!(
            self.svg,
            r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="{fill}" stroke="{stroke}"/>"#
        )
        .ok()
    }

    pub fn ellipse(&mut self, area: Box2, fill: &str, stroke: &str) -> Option<()> {
        let (rx, ry) = (area.w / 2, area.h / 2);
        write!(
            self.svg,
            r#"<ellipse cx="{}" cy="{}" rx="{rx}" ry="{ry}" fill="{fill}" stroke="{stroke}"/>"#,
            area.x + rx,
            area.y + ry
        )
        .ok()
    }

    pub fn backdrop(&mut self, area: Box2, fill: &str) -> Option<()> {
        self.rim(area, fill, 1.)?;
        self.rect(
            Box2 {
                x: area.x + 12,
                y: area.y + 12,
                w: area.w - 24,
                h: area.h - 24,
            },
            fill,
            "none",
        )
    }

    pub fn shadow(&mut self, area: Box2, opacity: f32) -> Option<()> {
        // A solid foreground hides the center of the shadow.
        self.rim(
            Box2 {
                x: area.x + 3,
                y: area.y + 6,
                ..area
            },
            "black",
            opacity,
        )
    }

    /// Trace four short gradients instead of filtering a whole plane
    /// for each box. Stops sample the original Gaussian (sigma 4.2).
    fn rim(&mut self, area: Box2, fill: &str, opacity: f32) -> Option<()> {
        let Box2 { x: l, y: t, w, h } = area;
        if w.min(h) < 24 {
            return None;
        }
        let id = if let Some(i) = self.gradients.iter().position(|c| c == fill) {
            i
        } else {
            let id = self.gradients.len();
            self.gradients.push(fill.to_owned());
            write!(self.svg,r#"<defs><linearGradient id="rim{id}" gradientUnits="userSpaceOnUse" x1="-12" x2="12" y1="0" y2="0">"#).ok()?;
            for (i, alpha) in [1., 0.984, 0.923, 0.762, 0.5, 0.238, 0.077, 0.016, 0.]
                .into_iter()
                .enumerate()
            {
                write!(
                    self.svg,
                    r#"<stop offset="{}" stop-color="{fill}" stop-opacity="{alpha}"/>"#,
                    i as f32 / 8.
                )
                .ok()?;
            }
            self.svg.push_str("</linearGradient></defs>");
            id
        };
        let (r, b) = (l + w, t + h);
        for (x, y, len, angle) in [(r, t, h, 0), (r, b, w, 90), (l, b, h, 180), (l, t, w, 270)] {
            write!(self.svg, r#"<path transform="translate({x} {y}) rotate({angle})" d="M-12 12L8 -8Q12 -4 12 0V{len}q0 4 -4 8l-20 -20Z" fill="url(#rim{id})" fill-opacity="{opacity}"/>"#).ok()?;
        }
        Some(())
    }

    pub fn line(&mut self, from: (i32, i32), to: (i32, i32), dash: &str) -> Option<()> {
        let ((x, y), (end_x, end_y)) = (from, to);
        write!(self.svg, r#"<path d="M{x} {y}L{end_x} {end_y}" fill="none" stroke="black" stroke-dasharray="{dash}"/>"#).ok()
    }

    /// Match the integer text boxes used to place bundled Arimo labels.
    /// Leave folding and fallback glyphs to the full renderer.
    pub fn measure(&self, text: &str) -> Option<(i32, i32)> {
        let glyphs = METRICS.get(usize::try_from(self.size).ok()?.checked_sub(4)?)?;
        let (mut advance, mut above, mut below) = (0, 0, 0);
        let (mut left, mut right) = (0, 0);
        for b in text.bytes() {
            let &(dx, a, d, l, r) = glyphs.get(usize::from(b.checked_sub(b' ')?))?;
            let origin = (advance + 32) / 64;
            left = left.min(origin + i32::from(l));
            right = right.max(origin + i32::from(r));
            advance += i32::from(dx);
            above = above.max(a);
            below = below.max(d);
        }
        Some((
            right.max((advance + 32) / 64) - left,
            i32::from(above) + i32::from(below),
        ))
    }

    /// Long unbroken labels such as IPv6 addresses wrap between glyphs.
    pub fn prefix<'a>(&self, text: &'a str, limit: i32) -> Option<(&'a str, &'a str)> {
        if self.measure(text)?.0 <= limit {
            return Some((text, ""));
        }
        if text.contains(' ') {
            return None;
        }
        self.split_at_width(text, limit)
    }

    /// Find the longest fitting prefix of an overlong ASCII label.
    pub fn split_at_width<'a>(&self, text: &'a str, limit: i32) -> Option<(&'a str, &'a str)> {
        if !text.is_ascii() {
            return None;
        }
        let mut lo = 0;
        let mut hi = text.len();
        while lo + 1 < hi {
            let mid = lo.midpoint(hi);
            if self.measure(&text[..mid])?.0 <= limit {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        (lo > 0).then(|| text.split_at(lo))
    }

    pub fn text(&mut self, box_: Box2, text: &str) -> Option<()> {
        if text.is_empty() {
            return Some(());
        }
        let Box2 { x, y, w, h } = box_;
        let (width, height) = self.measure(text)?;
        if width > w || height > h {
            return None;
        }
        let left = x + (w - width + 1) / 2;
        let center = left as f32 + width as f32 / 2.;
        self.label_extent.0 = self.label_extent.0.min(left);
        self.label_extent.1 = self.label_extent.1.max(left + width);
        let baseline = y + (h + height + 1) / 2;
        write!(
            self.svg,
            r#"<text textLength="{width}" x="{center}" y="{baseline}">{}</text>"#,
            escape(text)
        )
        .ok()
    }

    pub fn rotated_text(&mut self, area: Box2, angle: i32, label: &str) -> Option<()> {
        let (x, y, w, h) = match angle {
            90 => (area.x + area.w, area.y, area.h, area.w),
            180 => (area.x + area.w, area.y + area.h, area.w, area.h),
            270 => (area.x, area.y + area.h, area.h, area.w),
            _ => return None,
        };
        write!(self.svg, r#"<g transform="rotate({angle},{x},{y})">"#).ok()?;
        self.text(Box2 { x, y, w, h }, label)?;
        self.svg.push_str("</g>");
        Some(())
    }

    /// Size an equipment or field label together with its optional units.
    pub fn fitted(&mut self, area: Box2, name: &str, details: &str) -> Option<()> {
        let normal = self.size;
        let spacing = if details.is_empty() { 0 } else { 2 };
        loop {
            let (a, ha) = self.measure(name)?;
            let (b, hb) = self.measure(details)?;
            let w = a.max(b).max(1);
            let h = (ha + hb).max(1);
            let size = self
                .size
                .min(self.size * (area.w - 4) / w)
                .min(self.size * (area.h - 3 - spacing) / h);
            if size < 4 {
                return None;
            }
            if size == self.size {
                break;
            }
            self.size = size;
        }
        if self.size != normal {
            write!(self.svg, r#"<g font-size="{}">"#, self.size).ok()?;
        }
        if details.is_empty() {
            self.text(area, name)?;
        } else {
            self.pair(area, name, details)?;
        }
        if self.size != normal {
            self.svg.push_str("</g>");
            self.size = normal;
        }
        Some(())
    }

    pub fn pair(&mut self, area: Box2, name: &str, details: &str) -> Option<()> {
        let a = self.measure(name)?.1;
        let b = self.measure(details)?.1;
        if a + b + 2 > area.h {
            return None;
        }
        let y = area.y + (area.h - a - b - 1) / 2;
        self.text(Box2 { y, h: a, ..area }, name)?;
        self.text(
            Box2 {
                y: y + a + 2,
                h: b,
                ..area
            },
            details,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hinted_extents_keep_descenders_and_reject_unmeasured_labels() {
        let paper = Paper::new(14).unwrap();
        assert_eq!(paper.measure("Find source"), Some((73, 11)));
        assert_eq!(paper.measure("Cached diagram").unwrap().1, 14);
        assert_eq!(Paper::new(11).unwrap().measure("text").unwrap().1, 8);
        assert_eq!(paper.measure(""), Some((0, 0)));
        for label in ["\t", "\u{7f}", "€"] {
            assert!(paper.measure(label).is_none());
        }
        assert!(Paper::new(29).is_none());
        assert!(Paper::new(3).is_none());
    }
}
