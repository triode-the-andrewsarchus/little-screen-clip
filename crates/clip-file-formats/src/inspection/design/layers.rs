//! Passive, full-viewer-only layer projections. The saved composite stays
//! separate because not all Pixelmator effects or tile formats can be replayed.
mod bitmap;
mod shape;

use super::{AtomicBool, DocumentResources, Inspection, Ordering, artwork};
use little_clip_core::ImageThumbnail;
use serde::Deserialize;
use std::collections::HashMap;

pub struct Stack {
    pub size: [f32; 2],
    pub items: Vec<Layer>,
}

pub struct Layer {
    /// Canvas pixels from the top left, then width and height.
    pub bounds: [f32; 4],
    pub opacity: f32,
    pub visible: bool,
    pub parent: Option<usize>,
    pub content: Content,
}

pub enum Content {
    Pixels(ImageThumbnail),
    Text(String),
    /// A mask toggles an alternate image of its parent, never a painted layer.
    Mask(ImageThumbnail),
    Group,
    Unavailable,
}

impl Stack {
    pub(crate) fn heap_bytes(&self) -> usize {
        self.items.capacity() * size_of::<Layer>()
            + self
                .items
                .iter()
                .map(|item| match &item.content {
                    Content::Pixels(p) | Content::Mask(p) => p.premultiplied_rgba.capacity(),
                    Content::Text(t) => t.capacity(),
                    _ => 0,
                })
                .sum::<usize>()
    }
}

fn unit() -> f32 {
    1.
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Entry {
    id: String,
    parent: Option<String>,
    visible: bool,
    opacity: Option<f32>,
    group: bool,
    bitmap: bool,
    mask: bool,
    length: usize,
    origin: Option<[f32; 2]>,
    center: Option<[f32; 2]>,
    size: Option<[f32; 2]>,
    #[serde(default = "unit")]
    backing: f32,
    scale: Option<[f32; 2]>,
    angle: f32,
    text: Option<String>,
    paths: Vec<String>,
    fill: Option<shape::Fill>,
}

impl Entry {
    fn frame(&self, height: f32) -> Option<[f32; 4]> {
        let [cx, cy] = self.center?;
        let [sx, sy] = self.scale.unwrap_or([1., 1.]);
        let [w, h] = self.size?;
        let b = self.backing;
        if self.angle != 0.
            || !(0.01..=16.).contains(&b)
            || ![w, h, sx, sy]
                .into_iter()
                .all(|v| (0.001..=1e6).contains(&v))
        {
            return None;
        }
        let (w, h) = (w * b * sx, h * b * sy);
        (w <= 1e6 && h <= 1e6).then_some([cx * b - w / 2., height - cy * b - h / 2., w, h])
    }

    fn project(&self, reader: &mut Reader<'_>, data: &[u8]) -> Option<([f32; 4], Content)> {
        if self.group {
            return Some(([0.; 4], Content::Group));
        }
        if self.bitmap {
            let pixels = reader.budget.read(self, reader.root, data, reader.cancel)?;
            let [x, y] = self.origin.unwrap_or_default();
            let (w, h) = (pixels.width as f32, pixels.height as f32);
            return Some(([x, reader.height - y - h, w, h], Content::Pixels(pixels)));
        }
        let frame = self.frame(reader.height)?;
        if let Some(text) = self.text.as_ref().filter(|s| !s.is_empty()) {
            return Some((frame, Content::Text(text.clone())));
        }
        let pixels = shape::draw(self, frame, &mut reader.budget)?;
        Some((frame, Content::Pixels(pixels)))
    }
}

struct Reader<'a> {
    root: Option<&'a DocumentResources>,
    cancel: &'a AtomicBool,
    height: f32,
    budget: bitmap::Budget,
}

impl Reader<'_> {
    fn load(&mut self, entries: &[Entry], mut bytes: &[u8]) -> Result<Vec<Layer>, String> {
        let mut layers = Vec::with_capacity(entries.len());
        let ids: HashMap<_, _> = entries
            .iter()
            .enumerate()
            .map(|(i, e)| (e.id.as_str(), i))
            .collect();
        for e in entries {
            if self.cancel.load(Ordering::Relaxed) {
                return Err("Cancelled layer preview".into());
            }
            let (chunk, rest) = bytes.split_at_checked(e.length).ok_or("Truncated layer")?;
            bytes = rest;
            let parent = e
                .parent
                .as_ref()
                .and_then(|id| ids.get(id.as_str()))
                .copied();
            let (bounds, content) = e
                .project(self, chunk)
                .unwrap_or(([0.; 4], Content::Unavailable));
            layers.push(Layer {
                parent,
                bounds,
                content,
                visible: e.visible,
                opacity: e.opacity.unwrap_or(100.).clamp(0., 100.) / 100.,
            });
        }
        for (i, _) in entries.iter().enumerate().filter(|(_, e)| e.mask) {
            let masked = mask_image(&layers, i, &mut self.budget);
            layers[i].content = masked.map_or(Content::Unavailable, Content::Mask);
        }
        Ok(layers)
    }
}

fn mask_image(layers: &[Layer], i: usize, budget: &mut bitmap::Budget) -> Option<ImageThumbnail> {
    let mask = &layers[i];
    let parent = layers.get(mask.parent?)?;
    if parent.bounds != mask.bounds {
        return None;
    }
    let (Content::Pixels(base), Content::Pixels(alpha)) = (&parent.content, &mask.content) else {
        return None;
    };
    bitmap::apply_mask(base, alpha, mask.opacity, budget)
}

#[derive(Deserialize)]
struct Manifest {
    size: Option<[f32; 2]>,
    entries: Vec<Entry>,
}

pub(super) fn decode(
    packet: &[u8],
    root: Option<&DocumentResources>,
    cancel: &AtomicBool,
) -> Result<Inspection, String> {
    let line = packet
        .iter()
        .position(|&c| c == b'\n')
        .ok_or("Missing layer header")?;
    let manifest: Manifest = serde_json::from_slice(&packet[..line]).map_err(|e| e.to_string())?;
    let len = manifest
        .entries
        .iter()
        .try_fold(0usize, |n, e| n.checked_add(e.length))
        .ok_or("Layer length overflow")?;
    let (data, art) = packet[line + 1..]
        .split_at_checked(len)
        .ok_or("Truncated layer payload")?;
    let mut doc = artwork::decode(art, cancel)?;
    if manifest.entries.is_empty() || manifest.entries.len() != doc.report.rows.len() {
        return Ok(doc);
    }
    let size = manifest
        .size
        .filter(|s| s.iter().all(|n| (1.0..=1e7).contains(n)))
        .or_else(|| {
            doc.image
                .as_ref()
                .map(|p| [p.width as f32, p.height as f32])
        })
        .unwrap_or([1., 1.]);
    let mut reader = Reader {
        root,
        cancel,
        height: size[1],
        budget: bitmap::Budget::default(),
    };
    let items = reader.load(&manifest.entries, data)?;
    doc.report.layers = Some(Box::new(Stack { size, items }));
    Ok(doc)
}
