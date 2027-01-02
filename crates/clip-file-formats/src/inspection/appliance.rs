//! Read saved virtual hardware only. Media, URLs and host devices are labels.
mod ovf;
mod package;
#[cfg(test)]
mod tests;
mod vbox;

use super::{AtomicBool, File, Inspection, Ordering, Report, graph::Diagram};
use little_clip_core::file_inventory::format_size;
use std::io::Read;

type Element<'a> = roxmltree::Node<'a, 'a>;

pub(super) fn read(file: &File, ext: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
    let (archive, bytes) = source(file, ext, cancel)?;
    let xml = crate::xml(&bytes)?;
    let root = xml.root_element();
    let report = match (ext, root.tag_name().name()) {
        ("vbox", "VirtualBox") => vbox::machine(root)?,
        ("ova" | "ovf", "Envelope") => ovf::envelope(root, &archive, cancel)?,
        _ => return Err("Unexpected virtual machine descriptor".into()),
    };
    Ok(Inspection {
        report,
        image: None,
    })
}

fn source(
    file: &File,
    ext: &str,
    cancel: &AtomicBool,
) -> Result<(package::Package, Vec<u8>), String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Appliance preview cancelled".into());
    }
    let mut archive = package::Package::default();
    let bytes = if ext == "ova" {
        archive.scan(file, cancel)?
    } else {
        descriptor(file)?
    };
    Ok((archive, bytes))
}

#[derive(Default)]
pub struct Machine {
    pub systems: usize,
    pub name: String,
    pub guest: String,
    pub hardware: String,
    pub snapshots: Option<usize>,
    pub cpus: Option<u32>,
    pub ram: Option<u64>,
}

/// Inspect only the current configuration of the first machine. Alternate
/// deployment profiles and saved hardware in snapshots do not add to CPU/RAM.
pub fn machine(file: &File, ext: &str, cancel: &AtomicBool) -> Result<Machine, String> {
    let (_, bytes) = source(file, ext, cancel)?;
    let xml = crate::xml(&bytes)?;
    let root = xml.root_element();
    match (ext, root.tag_name().name()) {
        ("vbox", "VirtualBox") => vbox::inventory(root),
        ("ova" | "ovf", "Envelope") => ovf::inventory(root),
        _ => Err("Unexpected virtual machine descriptor".into()),
    }
}

const MAX_XML: u64 = 4 << 20;

fn descriptor(reader: impl Read) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    reader
        .take(MAX_XML + 1)
        .read_to_end(&mut data)
        .map_err(|e| e.to_string())?;
    if data.len() as u64 > MAX_XML {
        return Err("Virtual machine descriptor exceeds 4 MiB".into());
    }
    Ok(data)
}

// OVF 0.9 used Content and Section with a qualified xsi:type. Match both
// spellings by local name, regardless of the producer's namespace prefix.
fn named(node: Element<'_>, name: &str) -> bool {
    let tag = node.tag_name().name();
    if matches!(tag, "Section" | "Content") {
        let ty = attr(node, "type").rsplit(':').next().unwrap_or_default();
        return ty.strip_suffix("_Type").unwrap_or(ty) == name;
    }
    tag == name
}

fn children<'a>(node: Element<'a>, name: &'static str) -> impl Iterator<Item = Element<'a>> {
    node.children().filter(move |n| named(*n, name))
}

fn attr<'a>(node: Element<'a>, name: &str) -> &'a str {
    node.attributes()
        .find(|a| a.name() == name)
        .map_or("", |a| a.value())
}

fn text<'a>(node: Element<'a>, name: &'static str) -> &'a str {
    children(node, name)
        .next()
        .and_then(|n| n.text())
        .unwrap_or_default()
        .trim()
}

fn first<'a>(values: &[&'a str]) -> &'a str {
    values
        .iter()
        .copied()
        .find(|s| !s.is_empty())
        .unwrap_or_default()
}

fn fields(pairs: &[(&str, &str)]) -> String {
    let mut result = String::new();
    for &(key, value) in pairs {
        if !value.is_empty() {
            if !result.is_empty() {
                result.push('\n');
            }
            result.push_str(key);
            result.push_str("  ");
            result.push_str(value);
        }
    }
    result
}

/// Keep a controller aligned with its first attachment. The next controller
/// starts below the previous one's last disk, including empty drives.
struct Topology<'a> {
    diagram: &'a mut Diagram,
    root: usize,
    row: usize,
    attached: bool,
}

impl<'a> Topology<'a> {
    fn new(diagram: &'a mut Diagram, name: &str, detail: &str) -> Result<Self, String> {
        diagram.sheet(name)?;
        let root = diagram.node(name, "Virtual machine", detail, None, Some([0., 0.]))?;
        Ok(Self {
            diagram,
            root,
            row: 0,
            attached: false,
        })
    }

    fn device(&mut self, label: &str, kind: &str, detail: &str) -> Result<usize, String> {
        let pos = [196., self.row as f32 * 44.];
        self.row += 1;
        self.attached = false;
        self.diagram
            .node(label, kind, detail, Some(self.root), Some(pos))
    }

    fn attach(
        &mut self,
        parent: usize,
        label: &str,
        kind: &str,
        detail: &str,
    ) -> Result<(), String> {
        if self.attached {
            self.row += 1;
        }
        self.attached = true;
        let pos = [392., (self.row - 1) as f32 * 44.];
        self.diagram
            .node(label, kind, detail, Some(parent), Some(pos))?;
        Ok(())
    }
}
