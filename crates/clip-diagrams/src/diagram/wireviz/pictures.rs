//! Reserve space in the native layout, then paint verified pixels in the
//! corresponding cell. Graphviz never receives an image path or an IMG tag.
use super::super::{MAX_SVG, pinned_images, svg_document};
use base64::{Engine, engine::general_purpose::STANDARD};
use little_clip_core::diagram::wireviz::{ComponentImage, Harness};
use std::fmt::Write;
use svgtypes::{SimplePathSegment, SimplifyingPathParser};
use tiny_skia::{Point, Rect};

#[derive(Default)]
pub(super) struct Artwork {
    pictures: pinned_images::Pictures,
    slots: Vec<Slot>,
    bytes: usize,
    skipped: bool,
}

struct Slot {
    width: u32,
    height: u32,
    png: String,
}

impl Artwork {
    pub(super) fn registered(harness: &Harness) -> Self {
        let names = harness
            .connectors
            .iter()
            .filter_map(|c| c.image.as_ref())
            .chain(harness.cables.iter().filter_map(|c| c.image.as_ref()))
            .map(|image| image.source.as_str());
        Self {
            pictures: pinned_images::load(names),
            ..Self::default()
        }
    }

    pub(super) fn row(&mut self, table: &mut String, image: Option<&ComponentImage>) {
        let Some(image) = image else { return };
        let Some(data) = self.pictures.get(&image.source) else {
            return;
        };
        if self.slots.len() >= 16 || self.bytes + data.png.len() > MAX_SVG / 4 {
            self.skipped = true;
            return;
        }
        let (w, h) = data.pixels.dimensions();
        let fit_width = f64::from(image.width.unwrap_or(240).min(240)) / f64::from(w);
        let fit_height = f64::from(image.height.unwrap_or(136).min(136)) / f64::from(h);
        let mut scale = fit_width.min(fit_height);
        if image.width.is_none() && image.height.is_none() {
            scale = scale.min(1.);
        }
        let width = (f64::from(w) * scale).round().max(1.) as u32;
        let height = (f64::from(h) * scale).round().max(1.) as u32;
        write!(table, r##"<TR><TD ID="clip-image-{}" TITLE="Picture" BGCOLOR="#ffffff" WIDTH="{}" HEIGHT="{}" ALIGN="CENTER"> </TD></TR>"##,
            self.slots.len(), width + 12, height + 12).unwrap();
        self.bytes += data.png.len();
        self.slots.push(Slot {
            width,
            height,
            png: STANDARD.encode(data.png.as_ref()),
        });
    }

    fn cell(&self, group: roxmltree::Node<'_, '_>) -> Option<(usize, String)> {
        let index = group
            .attribute("id")?
            .strip_prefix("graph-0-a_clip-image-")?
            .parse::<usize>()
            .ok()?;
        let path = group.descendants().find(|node| node.has_tag_name("path"))?;
        let rect = cell_bounds(path.attribute("d")?)?;
        Some((path.range().end, self.slots.get(index)?.image(rect)))
    }

    pub(super) fn embed(self, svg: String, warnings: &mut Vec<String>) -> String {
        if self.slots.is_empty() && !self.skipped {
            return svg;
        }
        let mut output = String::with_capacity(svg.len());
        let (mut start, mut count, mut length) = (0, 0, svg.len());
        if let Ok(doc) = svg_document(&svg) {
            for (end, tag) in doc.descendants().filter_map(|node| self.cell(node)) {
                if length + tag.len() > MAX_SVG || end < start {
                    continue;
                }
                output.push_str(&svg[start..end]);
                output.push_str(&tag);
                start = end;
                length += tag.len();
                count += 1;
            }
        }
        output.push_str(&svg[start..]);
        if svg_document(&output).is_err() {
            warnings.push("Component images exceed the harness preview budget.".into());
            return svg;
        }
        if count != self.slots.len() || self.skipped {
            warnings.push("Some component images did not fit the harness preview.".into());
        }
        output
    }
}

impl Slot {
    fn image(&self, rect: Rect) -> String {
        let Self { width, height, png } = self;
        let x = rect.left() + (rect.width() - *width as f32) * 0.5;
        let y = rect.top() + (rect.height() - *height as f32) * 0.5;
        format!(
            r#"<image x="{x}" y="{y}" width="{width}" height="{height}" xlink:href="data:image/png;base64,{png}"/>"#
        )
    }
}

// The normalization pass outlines solid HTML cell backgrounds as a path.
fn cell_bounds(path: &str) -> Option<Rect> {
    use SimplePathSegment::*;
    let mut points = Vec::with_capacity(5);
    for part in SimplifyingPathParser::from(path) {
        match part.ok()? {
            MoveTo { x, y } | LineTo { x, y } if points.len() < 5 => {
                points.push(Point::from_xy(x as f32, y as f32))
            }
            ClosePath => return Rect::from_points(&points),
            _ => return None,
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::diagram::{graphviz, images, retained};

    #[test]
    fn registered_pictures_fit_both_tables_and_are_never_passed_as_links() {
        let source = "connectors:\n  J: {pincount: 1, image: {src: parts/plug.png, width: 40}}\ncables:\n  W: {wirecount: 1, image: {src: parts/plug.png, height: 28}}\nconnections: [[{J: 1}, {W: 1}]]";
        let harness = little_clip_core::diagram::wireviz::preview(source).unwrap();
        let mut art = Artwork::default();
        let (plain, _) = super::super::dot(&harness, &mut art).unwrap();
        assert!(!plain.contains("clip-image-") && !plain.contains("parts/"));
        let mut pixels = tiny_skia::Pixmap::new(80, 40).unwrap();
        pixels.fill(tiny_skia::Color::from_rgba8(50, 90, 210, 255));
        let image = images::decode(
            "image/png",
            &pixels.encode_png().unwrap(),
            &images::Budget::default(),
        )
        .unwrap();
        art.pictures.insert("parts/plug.png".into(), image);
        let (dot, _) = super::super::dot(&harness, &mut art).unwrap();
        assert!(!dot.contains("parts/") && !dot.contains("<IMG"));
        let (svg, mut warnings) = graphviz::svg(&dot).unwrap();
        let svg = art.embed(svg, &mut warnings);
        assert!(warnings.is_empty(), "{warnings:?}");
        assert!(svg.contains(r#"width="40" height="20" xlink:href="data:image/png;"#));
        assert!(svg.contains(r#"width="56" height="28" xlink:href="data:image/png;"#));
        let prepared = retained::prepare(&svg).unwrap();
        assert_eq!(prepared.images.len(), 2);
        assert!(
            prepared
                .images
                .values()
                .all(|pixels| pixels.get_pixel(0, 0).0 == [50, 90, 210, 255])
        );
    }
}
