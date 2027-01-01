//! Static visual programs. Script layout is computed once on the inspection
//! worker, then shared by the strip and the viewer. No project code runs.
mod layout;
mod scratch;
pub use layout::connection_counts;
#[cfg(test)]
mod tests;

use super::{AtomicBool, File, ImageThumbnail, Inspection, Ordering, Report, Visual, bytes, graph};
use serde_json::Value;
use std::sync::atomic::AtomicU64;

#[derive(Default)]
pub struct Blocks {
    pub generation: u64,
    pub bricks: Vec<Brick>,
    pub actors: Vec<Actor>,
    pub costumes: Vec<Costume>,
    pub sounds: Vec<Sound>,
    pub stage: Option<ImageThumbnail>,
}

pub struct Brick {
    pub row: usize,
    pub pos: [f32; 2],
    pub size: [f32; 2],
    pub label: String,
    pub category: String,
    pub nested: bool,
}

pub struct Actor {
    pub row: usize,
    pub bounds: Option<[f32; 4]>,
}

pub struct Costume {
    pub row: usize,
    pub image: Option<ImageThumbnail>,
}

pub struct Sound {
    pub row: usize,
    pub peaks: Vec<f32>,
}

impl Blocks {
    pub fn heap_bytes(&self) -> usize {
        size_of::<Self>()
            + self.actors.capacity() * size_of::<Actor>()
            + self.bricks.capacity() * size_of::<Brick>()
            + self.costumes.capacity() * size_of::<Costume>()
            + self.sounds.capacity() * size_of::<Sound>()
            + self
                .bricks
                .iter()
                .map(|b| b.label.capacity() + b.category.capacity())
                .sum::<usize>()
            + self
                .costumes
                .iter()
                .filter_map(|t| t.image.as_ref())
                .map(|image| image.premultiplied_rgba.capacity())
                .sum::<usize>()
            + self
                .sounds
                .iter()
                .map(|s| s.peaks.capacity() * size_of::<f32>())
                .sum::<usize>()
            + self
                .stage
                .as_ref()
                .map_or(0, |s| s.premultiplied_rgba.capacity())
    }
}

struct Project<'a> {
    report: Report,
    blocks: Blocks,
    cancel: &'a AtomicBool,
}

impl<'a> Project<'a> {
    fn new(name: &str, cancel: &'a AtomicBool) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        Self {
            report: Report::new(name),
            blocks: Blocks {
                generation: NEXT.fetch_add(1, Ordering::Relaxed),
                ..Default::default()
            },
            cancel,
        }
    }

    fn row(&mut self, name: &str, kind: &str, detail: &str) -> Result<usize, String> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err("Program preview cancelled".into());
        }
        let i = self.report.rows.len();
        if !self.report.row(name, kind, detail) {
            return Err("Project exceeds record budget".into());
        }
        Ok(i)
    }

    fn finish(mut self) -> Result<Inspection, String> {
        if self.report.rows.is_empty() {
            return Err("No script or project objects".into());
        }
        self.report.summary = format!("{} blocks", self.blocks.bricks.len());
        if self.blocks.stage.is_some() {
            self.report.summary += &format!(
                " · {} sprites · {} sounds · saved stage",
                self.blocks.actors.len().saturating_sub(1),
                self.blocks.sounds.len()
            );
        }
        let image = self.blocks.stage.clone();
        self.report.visual = Visual::Blocks(Box::new(self.blocks));
        Ok(Inspection {
            report: self.report,
            image,
        })
    }
}

fn workspace(doc: &Value) -> Option<&[Value]> {
    let blocks = &doc["blocks"];
    blocks
        .as_array()
        .or_else(|| blocks.get("blocks")?.as_array())
        .map(Vec::as_slice)
}

fn json(data: &[u8]) -> Result<Value, String> {
    // Bound materialization of dense arrays and maps as well as source bytes.
    if data
        .iter()
        .filter(|b| matches!(b, b'{' | b'[' | b','))
        .take(500_001)
        .count()
        > 500_000
    {
        return Err("Project exceeds JSON item budget".into());
    }
    serde_json::from_slice(data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data))
        .map_err(|e| e.to_string())
}

pub fn detect_json(data: &[u8]) -> bool {
    if data.len() > 8 << 20 {
        return false;
    }
    // Ordinary JSON files pass this worker too. Avoid constructing a second
    // copy of every document on the way to the user's normal JSON viewer.
    let Ok(source) = std::str::from_utf8(data) else {
        return false;
    };
    ["\"wires\"", "\"blocks\"", "\"connections\""]
        .iter()
        .any(|key| source.contains(key))
        && json(data).is_ok_and(|doc| {
            graph::detect(&doc)
                || workspace(&doc).is_some_and(|items| items.iter().any(|n| n["type"].is_string()))
        })
}

pub fn detect_xml(input: &[u8]) -> bool {
    crate::xml(input).is_ok_and(|doc| {
        let root = doc.root_element();
        root.has_tag_name("xml")
            && root
                .children()
                .any(|n| n.has_tag_name("block") && n.has_attribute("type"))
    })
}

pub(super) fn read(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
    if ext == "sb3" {
        return scratch::read(file, cancel);
    }
    let data = bytes(file, 8 << 20)?;
    let text = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&data);
    if ext == "blocks" && text.trim_ascii_start().starts_with(b"<") {
        return layout::xml(text, cancel);
    }
    let doc = json(text)?;
    if ext == "maxpat" {
        return Ok(Inspection {
            report: graph::patcher(&doc, cancel)?,
            image: None,
        });
    }
    if let Some(items) = workspace(&doc) {
        return layout::blockly(items, cancel);
    }
    Ok(Inspection {
        report: graph::workflow(&doc, cancel)?,
        image: None,
    })
}
