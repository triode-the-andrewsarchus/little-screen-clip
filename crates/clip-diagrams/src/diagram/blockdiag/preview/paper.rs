//! Geometry in the reference engine's integer canvas coordinates. Only
//! normalized colors and escaped plain text can come from the document.
use little_clip_core::font_assets::GRAPHVIZ_FONT_BYTES;
use quick_xml::escape::escape;
use std::fmt::Write;
use ttf_parser::Face;

#[derive(Clone, Copy)]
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
    face: Face<'static>,
    has_shadow: bool,
    pub size: i32,
}

impl Paper {
    pub fn new(size: i32) -> Option<Self> {
        Some(Self {
            svg: String::new(),
            face: Face::parse(GRAPHVIZ_FONT_BYTES[1], 0).ok()?,
            has_shadow: false,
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
        Some(format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {width} {height}" font-family="Arimo" font-size="{}" text-anchor="middle">{}</svg>"#,
            self.size, self.svg
        ))
    }

    pub fn rect(&mut self, box_: Box2, fill: &str, stroke: &str) -> Option<()> {
        let Box2 { x, y, w, h } = box_;
        write!(
            self.svg,
            r#"<rect x="{x}" y="{y}" width="{w}" height="{h}" fill="{fill}" stroke="{stroke}"/>"#
        )
        .ok()
    }

    pub fn shadow(&mut self, box_: Box2, opacity: f32) -> Option<()> {
        // A solid foreground hides everything except the rim. Trace four
        // short gradients instead of filtering a whole plane for each box.
        // Stops sample the original 4.2-unit Gaussian across ±3 deviations.
        if !self.has_shadow {
            self.svg.push_str(r#"<defs><linearGradient id="shadow" gradientUnits="userSpaceOnUse" x1="-12" x2="12" y1="0" y2="0">"#);
            for (i, alpha) in [1., 0.984, 0.923, 0.762, 0.5, 0.238, 0.077, 0.016, 0.]
                .into_iter()
                .enumerate()
            {
                write!(
                    self.svg,
                    r#"<stop offset="{}" stop-opacity="{alpha}"/>"#,
                    i as f32 / 8.
                )
                .ok()?;
            }
            self.svg.push_str("</linearGradient></defs>");
            self.has_shadow = true;
        }
        let Box2 { x, y, w, h } = box_;
        if w.min(h) < 24 {
            return None;
        }
        let (l, t, r, b) = (x + 3, y + 6, x + 3 + w, y + 6 + h);
        for (x, y, len, angle) in [(r, t, h, 0), (r, b, w, 90), (l, b, h, 180), (l, t, w, 270)] {
            write!(self.svg, r#"<path transform="translate({x} {y}) rotate({angle})" d="M-12 12L8 -8Q12 -4 12 0V{len}q0 4 -4 8l-20 -20Z" fill="url(#shadow)" fill-opacity="{opacity}"/>"#).ok()?;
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
        let mut advance = 0;
        let (mut min, mut max) = (0, 0);
        for c in text.chars() {
            let glyph = self.face.glyph_index(c)?;
            advance += i32::from(self.face.glyph_hor_advance(glyph)?);
            if let Some(b) = self.face.glyph_bounding_box(glyph) {
                min = min.min(b.y_min);
                max = max.max(b.y_max);
            }
        }
        let px =
            |v: i32| (v as f32 * self.size as f32 / self.face.units_per_em() as f32).round() as i32;
        Some((px(advance), px(max.into()) - px(min.into())))
    }

    pub fn text(&mut self, box_: Box2, text: &str) -> Option<()> {
        let Box2 { x, y, w, h } = box_;
        let (width, height) = self.measure(text)?;
        if width > w || height > h {
            return None;
        }
        let center = (x + (w - width + 1) / 2) as f32 + width as f32 / 2.0;
        let baseline = y + (h + height + 1) / 2;
        write!(
            self.svg,
            r#"<text x="{center}" y="{baseline}">{}</text>"#,
            escape(text)
        )
        .ok()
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
