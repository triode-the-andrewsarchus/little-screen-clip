//! A small DrawingML pass for decks that ship without a saved thumbnail.
//! Resolve only local, typed parts inside the held archive. Pagination and
//! typography remain the job of the full converter.
mod shapes;

use super::{
    AtomicBool, File, ImageThumbnail, OfficeSummary, Ordering, compact, saved_thumbnail, xml,
    xml_excerpt, zip_content,
};
use roxmltree::Node;
use tiny_skia::{Color, Pixmap, PixmapPaint, PixmapRef, Transform};
type Archive = zip::ZipArchive<File>;

pub(super) fn summary(archive: &mut Archive, cancel: &AtomicBool) -> Option<OfficeSummary> {
    let (size, parts) = order(archive)
        .unwrap_or_else(|| ([12192000., 6858000.], vec!["slides/slide1.xml".to_owned()]));
    let mut frames = Vec::new();
    let mut excerpt = String::new();
    let mut pictures = 4;
    for part in parts {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let Some(data) = part_xml(archive, &part) else {
            continue;
        };
        if excerpt.is_empty() {
            excerpt = xml_excerpt(&data).unwrap_or_default();
        }
        if let Some(frame) = render(archive, &part, &data, size, &mut pictures, cancel) {
            frames.push(frame);
        }
    }
    if excerpt.is_empty() {
        excerpt = title(archive).unwrap_or_default();
    }
    let thumbnail = join(&frames);
    Some(OfficeSummary {
        label: if thumbnail.is_some() {
            "Slide layout"
        } else {
            "Slide excerpt"
        },
        thumbnail,
        excerpt,
    })
}

fn title(archive: &mut Archive) -> Option<String> {
    let bytes = zip_content::entry(archive, "docProps/core.xml", 64 << 10).ok()?;
    let doc = xml(&bytes)?;
    let title = doc.descendants().find(|node| node.has_tag_name("title"))?;
    Some(compact(title.text()?))
}

fn part_xml(archive: &mut Archive, part: &str) -> Option<Vec<u8>> {
    zip_content::entry(archive, &format!("ppt/{part}"), 512 << 10).ok()
}

fn order(archive: &mut Archive) -> Option<([f32; 2], Vec<String>)> {
    let data = part_xml(archive, "presentation.xml")?;
    let doc = xml(&data)?;
    let extent = doc.descendants().find(|n| n.has_tag_name("sldSz"))?;
    let size = shapes::extent(extent)?;
    let rels = Links::read(archive, "presentation.xml");
    let ids = doc
        .descendants()
        .filter(|n| n.has_tag_name("sldId"))
        .take(2);
    let parts: Vec<_> = ids
        .filter_map(|id| {
            let reference = id
                .attributes()
                .find(|a| a.namespace().is_some() && a.name() == "id")?;
            rels.by_id(reference.value(), "slides/")
        })
        .collect();
    (!parts.is_empty()).then_some((size, parts))
}

#[derive(Default)]
struct Links(Vec<(String, String)>);

impl Links {
    fn read(archive: &mut Archive, part: &str) -> Self {
        let (dir, file) = part
            .rsplit_once('/')
            .map_or(("".into(), part), |(dir, file)| (format!("{dir}/"), file));
        let key = format!("ppt/{dir}_rels/{file}.rels");
        let Ok(raw) = zip_content::entry(archive, &key, 64 << 10) else {
            return Self::default();
        };
        let Some(doc) = xml(&raw) else {
            return Self::default();
        };
        let parts = doc
            .root_element()
            .children()
            .filter_map(|node| {
                if !node.has_tag_name("Relationship")
                    || node
                        .attribute("TargetMode")
                        .is_some_and(|s| s != "Internal")
                {
                    return None;
                }
                let target = node.attribute("Target")?;
                let relative = target.strip_prefix("/ppt/").or_else(|| {
                    if dir.is_empty() {
                        Some(target)
                    } else {
                        target.strip_prefix("../")
                    }
                })?;
                Some((node.attribute("Id")?.to_owned(), relative.to_owned()))
            })
            .collect();
        Self(parts)
    }
    fn by_id(&self, id: &str, prefix: &str) -> Option<String> {
        let (_, path) = self.0.iter().find(|(key, _)| key == id)?;
        let file = path.strip_prefix(prefix)?;
        if file.is_empty()
            || file.len() > 128
            || file.starts_with('.')
            || !file
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'.' | b'-' | b'_'))
        {
            return None;
        }
        Some(path.to_owned())
    }
    fn only(&self, prefix: &str) -> Option<String> {
        let (id, _) = self
            .0
            .iter()
            .find(|(_, path)| path.starts_with(prefix) && path.ends_with(".xml"))?;
        self.by_id(id, prefix)
    }
}

fn render(
    archive: &mut Archive,
    name: &str,
    data: &[u8],
    [w, h]: [f32; 2],
    pictures: &mut usize,
    cancel: &AtomicBool,
) -> Option<Pixmap> {
    let scale = (256. / w).min(166. / h);
    let mut frame = Pixmap::new((w * scale).round() as u32, (h * scale).round() as u32)?;
    frame.fill(Color::WHITE);
    let slide = xml(data)?;
    let links = Links::read(archive, name);
    let mut parts = vec![];
    if let Some(layout) = links.only("slideLayouts/")
        && let Some(content) = part_xml(archive, &layout)
    {
        let related = Links::read(archive, &layout);
        if let Some(master) = related.only("slideMasters/")
            && let Some(data) = part_xml(archive, &master)
        {
            parts.push((data, Links::read(archive, &master)));
        }
        parts.push((content, related));
    }
    let mut canvas = Slide {
        archive,
        frame: &mut frame,
        pictures,
        painted: false,
        cancel,
        remaining: 384,
    };
    let transform = Transform::from_scale(scale, scale);
    if slide.root_element().attribute("showMasterSp") != Some("0") {
        for (content, related) in parts {
            if let Some(part) = xml(&content) {
                canvas.draw(&part, transform, &related);
            }
        }
    }
    canvas.draw(&slide, transform, &links);
    canvas.painted.then_some(frame)
}

struct Slide<'a> {
    archive: &'a mut Archive,
    frame: &'a mut Pixmap,
    pictures: &'a mut usize,
    painted: bool,
    cancel: &'a AtomicBool,
    remaining: usize,
}

impl Slide<'_> {
    fn draw(&mut self, doc: &roxmltree::Document<'_>, transform: Transform, links: &Links) {
        let Some(scene) = doc.descendants().find(|n| n.has_tag_name("cSld")) else {
            return;
        };
        if let Some(color) = shapes::background(scene) {
            self.frame.fill(color);
            self.painted = color != Color::WHITE;
        }
        if let Some(tree) = scene.children().find(|n| n.has_tag_name("spTree")) {
            self.tree(tree, transform, links, 0);
        }
    }

    fn tree(&mut self, tree: Node<'_, '_>, t: Transform, links: &Links, depth: u8) {
        for node in tree.children().filter(|n| n.is_element()) {
            if self.remaining == 0 || self.cancel.load(Ordering::Relaxed) {
                return;
            }
            self.remaining -= 1;
            match node.tag_name().name() {
                "sp" => self.painted |= shapes::draw(self.frame, node, t).is_some(),
                "pic" => {
                    if self.picture(node, t, links).is_some() {
                        self.painted = true
                    }
                }
                "grpSp" if depth < 6 => {
                    if let Some(local) = shapes::group(node, t) {
                        self.tree(node, local, links, depth + 1)
                    }
                }
                _ => {}
            }
        }
    }

    fn picture(&mut self, node: Node<'_, '_>, t: Transform, links: &Links) -> Option<()> {
        let blip = node.descendants().find(|n| n.has_tag_name("blip"))?;
        let key = blip.attributes().find(|a| a.name() == "embed")?;
        let member = links.by_id(key.value(), "media/")?;
        *self.pictures = self.pictures.checked_sub(1)?;
        let bytes = zip_content::entry(self.archive, &format!("ppt/{member}"), 1 << 20).ok()?;
        if !matches!(
            image::guess_format(&bytes).ok()?,
            image::ImageFormat::Jpeg | image::ImageFormat::Png
        ) {
            return None;
        }
        let image = saved_thumbnail(&bytes)?;
        let photo = PixmapRef::from_bytes(&image.premultiplied_rgba, image.width, image.height)?;
        let placement = shapes::placement(node, t)?;
        let map = placement.pre_scale(1. / image.width as f32, 1. / image.height as f32);
        self.frame
            .draw_pixmap(0, 0, photo, &PixmapPaint::default(), map, None);
        Some(())
    }
}

fn join(frames: &[Pixmap]) -> Option<ImageThumbnail> {
    let first = frames.first()?;
    let width = (first.width() + 6) * frames.len() as u32 - 6;
    let mut strip = Pixmap::new(width, first.height())?;
    for (i, frame) in frames.iter().enumerate() {
        strip.draw_pixmap(
            i as i32 * (first.width() as i32 + 6),
            0,
            frame.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
    Some(ImageThumbnail {
        width,
        height: first.height(),
        premultiplied_rgba: strip.take(),
    })
}

#[cfg(test)]
mod tests;
