//! Passive LightBurn layout reader. Only in-document paths and embedded pictures
//! are used. Layer parameters describe the saved project, never machine commands.
mod geometry;
mod path;
mod render;
#[cfg(test)]
mod tests;

use super::{ImageThumbnail, Inspection, Report, Visual, counted};
use roxmltree::Node;
use std::{
    fs::File,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tiny_skia::{Path, Rect, Transform};

pub struct Project {
    pub layers: Vec<Layer>,
    pub skipped: usize,
    pub substituted: usize,
    bounds: Rect,
}

pub struct Layer {
    pub index: u8,
    pub visible: bool,
    pub output: bool,
    pub engrave: bool,
    priority: u32,
    shapes: Vec<Shape>,
}

enum Shape {
    Outline(Path),
    Bitmap(tiny_skia::Pixmap, Transform, Rect),
}

impl Layer {
    pub fn mask(&self) -> u32 {
        1 << self.index
    }
    pub fn rgb(&self) -> [u8; 3] {
        // https://docs.lightburnsoftware.com/legacy/LayerColors
        const COLORS: [u32; 32] = [
            0x000000, 0x0000FF, 0xFF0000, 0x00E000, 0xD0D000, 0xFF8000, 0x00E0E0, 0xFF00FF,
            0xB4B4B4, 0x0000A0, 0xA00000, 0x00A000, 0xA0A000, 0xC08000, 0x00A0FF, 0xA000A0,
            0x808080, 0x7D87B9, 0xBB7784, 0x4A6FE3, 0xD33F6A, 0x8CD78C, 0xF0B98D, 0xF6C4E1,
            0xFA9ED4, 0x500A78, 0xB45A00, 0x004754, 0x86FA88, 0xFFDB66, 0xF36926, 0x0C96D9,
        ];
        let [_, r, g, b] = COLORS[self.index as usize].to_be_bytes();
        [r, g, b]
    }
}

fn child<'a>(node: Node<'a, '_>, key: &str) -> Option<&'a str> {
    node.children().find(|c| c.has_tag_name(key))?.text()
}

fn num(node: Node<'_, '_>, key: &str) -> Option<f32> {
    node.attribute(key)?
        .parse::<f32>()
        .ok()
        .filter(|v| v.is_finite() && v.abs() <= 1e7)
}

fn field<'a>(node: Node<'a, '_>, key: &str) -> Option<&'a str> {
    node.children()
        .find(|c| c.has_tag_name(key))?
        .attribute("Value")
}

fn parameter_list(setting: Node<'_, '_>) -> String {
    let mut result = Vec::new();
    for (key, label, unit) in [
        ("speed", "Speed", " mm/s"),
        ("maxPower", "Power", "%"),
        ("minPower", "Minimum", "%"),
        ("numPasses", "Passes", ""),
        ("interval", "Interval", " mm"),
        ("kerf", "Kerf", " mm"),
        ("angle", "Angle", "°"),
        ("frequency", "Frequency", " Hz"),
        ("dpi", "DPI", ""),
        ("ditherMode", "Dither", ""),
    ] {
        if let Some(value) = field(setting, key).filter(|v| v.len() <= 64) {
            result.push(format!("{label}  {value}{unit}"));
        }
    }
    result.join("\n")
}

fn layer(setting: Node<'_, '_>, index: u8) -> Layer {
    let mode = setting.attribute("type").unwrap_or("Cut");
    Layer {
        index,
        visible: field(setting, "hide") != Some("1"),
        output: index < 30 && field(setting, "doOutput") != Some("0"),
        engrave: matches!(mode, "Scan" | "Scan+Cut" | "Fill" | "OffsetFill"),
        priority: field(setting, "priority")
            .and_then(|v| v.parse().ok())
            .unwrap_or(u32::from(index)),
        shapes: vec![],
    }
}

fn describe(report: &mut Report, layer: &Layer, setting: Option<Node<'_, '_>>) {
    let name = setting.and_then(|s| field(s, "name")).unwrap_or_default();
    let id = if layer.index < 30 {
        format!("C{:02}", layer.index)
    } else {
        format!("T{}", layer.index - 29)
    };
    let label = if name == id || name.is_empty() {
        id
    } else {
        format!("{id}  {name}")
    };
    let mode = setting.and_then(|s| s.attribute("type")).unwrap_or("Path");
    let mut detail = setting.map(parameter_list).unwrap_or_default();
    if let Some(s) = setting {
        for pass in s.children().filter(|c| c.has_tag_name("SubLayer")).take(16) {
            detail.push_str(&format!(
                "\n{} · {}\n{}",
                pass.attribute("type").unwrap_or("Sub-layer"),
                field(pass, "subname").unwrap_or_default(),
                parameter_list(pass)
            ));
        }
    }
    let enabled = if layer.output { "" } else { " · output off" };
    report.row(
        label,
        format!(
            "{mode} · {}{enabled}",
            counted(layer.shapes.len() as u64, "shape")
        ),
        detail,
    );
}

fn layer_settings<'a, 'input>(
    root: Node<'a, 'input>,
) -> Result<[Option<Node<'a, 'input>>; 32], String> {
    if !root.has_tag_name("LightBurnProject") {
        return Err("Expected a LightBurn project".into());
    }
    let mut settings = [None; 32];
    for n in root
        .children()
        .filter(|n| matches!(n.tag_name().name(), "CutSetting" | "CutSetting_Img"))
    {
        let index: usize = field(n, "index")
            .unwrap_or("0")
            .parse()
            .map_err(|_| "Invalid layer index")?;
        *settings.get_mut(index).ok_or("Unknown LightBurn layer")? = Some(n);
    }
    Ok(settings)
}

#[derive(Default)]
pub struct Inventory {
    pub layers: usize,
    pub enabled: usize,
    pub engraving: usize,
    pub paths: usize,
    pub images: usize,
}

/// Count saved layer configurations and source objects without decoding images or tessellating paths.
pub fn inventory(bytes: &[u8], cancel: &AtomicBool) -> Result<Inventory, String> {
    let doc = crate::xml(bytes)?;
    let root = doc.root_element();
    let mut info = Inventory::default();
    for (i, setting) in layer_settings(root)?.into_iter().enumerate() {
        if let Some(node) = setting {
            let item = layer(node, i as u8);
            info.layers += 1;
            info.enabled += usize::from(item.output);
            info.engraving +=
                usize::from(item.output && (item.engrave || node.has_tag_name("CutSetting_Img")));
        }
    }
    for node in root.descendants().filter(|n| n.has_tag_name("Shape")) {
        if cancel.load(Ordering::Relaxed) {
            return Err("LightBurn metadata cancelled".into());
        }
        match node.attribute("Type") {
            Some("Bitmap") => info.images += 1,
            Some("Path" | "Rect" | "Ellipse" | "Polygon" | "Text") => info.paths += 1,
            _ => {}
        }
    }
    Ok(info)
}

pub(super) fn read(
    file: &mut File,
    cancel: &AtomicBool,
    strip: bool,
) -> Result<Inspection, String> {
    let data = super::bytes(file, 32 << 20)?;
    let doc = crate::xml(&data)?;
    let root = doc.root_element();
    let settings = layer_settings(root)?;
    let mut reader = geometry::Reader::default();
    for (i, s) in settings.iter().enumerate() {
        if let Some(s) = s {
            reader.layers.push(layer(*s, i as u8))
        }
    }
    // Device origins can be any corner. The board size is not always stored,
    // so fit the actual artwork after restoring the document's orientation.
    let direction = |name| {
        if root.attribute(name) == Some("True") {
            -1.
        } else {
            1.
        }
    };
    reader.device = Transform::from_scale(direction("MirrorX"), direction("MirrorY"));
    reader.visit(root, reader.device, cancel)?;
    reader.finish(settings, strip, cancel)
}

impl Project {
    pub fn size(&self) -> [f32; 2] {
        [self.bounds.width(), self.bounds.height()]
    }
    pub fn visible(&self) -> u32 {
        self.layers
            .iter()
            .filter(|l| l.visible)
            .fold(0, |mask, l| mask | l.mask())
    }
    pub(super) fn heap_bytes(&self) -> usize {
        self.layers.capacity() * size_of::<Layer>()
            + self
                .layers
                .iter()
                .map(|layer| {
                    layer.shapes.capacity() * size_of::<Shape>()
                        + layer
                            .shapes
                            .iter()
                            .map(|s| match s {
                                Shape::Outline(p) => p.points().len() * 16 + p.len() * 2,
                                Shape::Bitmap(p, ..) => p.data().len(),
                            })
                            .sum::<usize>()
                })
                .sum::<usize>()
    }
}

impl geometry::Reader {
    fn finish(
        mut self,
        settings: [Option<Node<'_, '_>>; 32],
        strip: bool,
        cancel: &AtomicBool,
    ) -> Result<Inspection, String> {
        let bounds = self.bounds.ok_or("No readable LightBurn geometry")?;
        self.layers.sort_by_key(|l| l.priority);
        let mut report = Report::new("LightBurn");
        for l in &self.layers {
            describe(&mut report, l, settings[l.index as usize]);
        }
        report.limited = self.skipped > 0 || self.substituted > 0 || report.limited;
        let shapes = self.layers.iter().map(|l| l.shapes.len() as u64).sum();
        report.summary = format!(
            "{:.1} × {:.1} mm · {} · {}",
            bounds.width(),
            bounds.height(),
            counted(self.layers.len() as u64, "layer"),
            counted(shapes, "shape")
        );
        let project = Project {
            layers: self.layers,
            skipped: self.skipped,
            substituted: self.substituted,
            bounds,
        };
        let thumb = project.overview(if strip { 384 } else { 1024 }, cancel)?;
        report.visual = Visual::LightBurn(Arc::new(project));
        Ok(Inspection {
            report,
            image: Some(thumb),
        })
    }
}
