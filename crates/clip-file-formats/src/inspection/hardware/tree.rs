//! Shared source and flattened-tree presentation. Cell counts belong to the
//! immediate parent bus. No attempt is made to map a bus address into host RAM.
use super::*;
use std::{collections::HashMap, fmt::Write};

#[derive(Default)]
pub(super) struct Tree {
    nodes: Vec<Device>,
    stack: Vec<usize>,
    properties: usize,
    text_bytes: usize,
    pub notes: String,
    pub partial: bool,
}

struct Device {
    name: String,
    parent: Option<usize>,
    path: String,
    props: Vec<(String, String)>,
    cells: Option<(usize, usize)>,
}

impl Tree {
    pub fn begin(&mut self, name: &str) -> Result<(), String> {
        if name.is_empty()
            || name.len() > 512
            || self.stack.len() >= 64
            || self.nodes.len() >= MAX_ROWS
        {
            return Err("Invalid device name or tree exceeds node/depth limit".into());
        }
        let parent = self.stack.last().copied();
        let unit = name.rsplit(':').next().unwrap_or(name).trim();
        let path = if let Some(i) = parent {
            format!("{}/{unit}", self.nodes[i].path.trim_end_matches('/'))
        } else {
            unit.to_string()
        };
        self.reserve(name.len() + path.len())?;
        self.stack.push(self.nodes.len());
        self.nodes.push(Device {
            name: name.to_owned(),
            path,
            parent,
            props: vec![],
            cells: Some((2, 1)),
        });
        Ok(())
    }

    pub fn end(&mut self) -> Result<bool, String> {
        self.stack.pop().ok_or("Unmatched device-tree node end")?;
        Ok(self.stack.is_empty())
    }

    pub fn property(&mut self, name: &str, value: &str) -> Result<(), String> {
        if name.is_empty() || name.len() > 512 || self.properties >= 100_000 {
            return Err("Invalid property name or too many properties".into());
        }
        let &i = self.stack.last().ok_or("Property outside a device node")?;
        self.reserve(name.len() + value.len())?;
        let node = &mut self.nodes[i];
        if matches!(name, "#address-cells" | "#size-cells") {
            node.cells = node.cells.and_then(|(a, s)| {
                let n = usize::try_from(cell(value)?).ok()?;
                (n <= 4).then_some(if name == "#address-cells" {
                    (n, s)
                } else {
                    (a, n)
                })
            });
        }
        node.props.push((name.to_owned(), value.to_owned()));
        self.properties += 1;
        Ok(())
    }

    fn reserve(&mut self, n: usize) -> Result<(), String> {
        self.text_bytes += n;
        if self.text_bytes > 4 << 20 {
            return Err("Device-tree preview exceeds 4 MiB of text".into());
        }
        Ok(())
    }

    pub fn finish(self, ext: &str, cancel: &AtomicBool) -> Result<Report, String> {
        if !self.stack.is_empty() {
            return Err("Unclosed device-tree node".into());
        }
        let mut diagram = Diagram::new(&format!("Device tree · {}", ext.to_uppercase()));
        diagram.sheet("Devices")?;
        let mut partial = self.partial;
        let bindings = Bindings::collect(&self.nodes);
        for (i, node) in self.nodes.iter().enumerate() {
            check(cancel)?;
            let bus = node.parent.and_then(|p| self.nodes[p].cells);
            let (value, mut detail) = node.describe(bus, &bindings, &mut partial);
            if i == 0 {
                detail.push_str(&self.notes);
            }
            diagram.node(&node.name, &value, &detail, node.parent, None)?;
        }
        let mut report = diagram.finish()?;
        report.summary = format!(
            "{} node{} · {}",
            self.nodes.len(),
            if self.nodes.len() == 1 { "" } else { "s" },
            properties(self.properties)
        );
        if partial {
            report.limited = true;
            report.summary += if ext == "dtb" {
                " · partial values or unresolved addresses"
            } else {
                " · partial source · includes, macros and overlays left as written"
            };
        }
        Ok(report)
    }
}

impl Device {
    fn addresses(&self, name: &str, value: &str, bus: Option<(usize, usize)>) -> Option<String> {
        if name == "reg" {
            let (address, size) = bus?;
            return tuples(value, "Parent bus", &[("address", address), ("size", size)]);
        }
        if value == "present" {
            return Some(" · identity mapping".into());
        }
        let (address, size) = self.cells?;
        let (parent, _) = bus?;
        tuples(
            value,
            "Mapping",
            &[("child", address), ("parent", parent), ("size", size)],
        )
    }

    fn describe(
        &self,
        bus: Option<(usize, usize)>,
        bindings: &Bindings<'_>,
        partial: &mut bool,
    ) -> (String, String) {
        let mut detail = self.path.clone();
        let mut summary = Vec::new();
        for (name, value) in &self.props {
            if detail.len() > 256 << 10 {
                *partial = true;
                break;
            }
            let _ = write!(detail, "\n{name}  {value}");
            if let Some(target) = bindings.first(name, value) {
                let _ = write!(detail, "  → {target}");
            }
            match name.as_str() {
                "model" | "compatible" | "status" => summary.push(value.as_str()),
                "reg" | "ranges" | "dma-ranges" => {
                    if name == "reg" {
                        summary.push(value);
                    }
                    if let Some(decoded) = self.addresses(name, value, bus) {
                        detail.push_str(&decoded);
                    } else {
                        *partial = true;
                        detail.push_str("\n  Bus address unresolved");
                    }
                }
                _ => {}
            }
        }
        let value = if summary.is_empty() {
            properties(self.props.len())
        } else {
            summary.join(" · ")
        };
        (value, detail)
    }
}

fn properties(n: usize) -> String {
    if n == 1 {
        "1 property".into()
    } else {
        format!("{n} properties")
    }
}

// DTS labels and DTB phandles may refer to later nodes. Annotate only the
// first target of a specifier list, since subsequent cells depend on its binding.
#[derive(Default)]
struct Bindings<'a> {
    labels: HashMap<&'a str, &'a str>,
    handles: HashMap<u64, &'a str>,
}

impl<'a> Bindings<'a> {
    fn collect(nodes: &'a [Device]) -> Self {
        let mut bindings = Self::default();
        for node in nodes {
            if node.path.len() > 512 {
                continue;
            }
            if let Some((label, _)) = node.name.split_once(':') {
                bindings.labels.insert(label.trim(), &node.path);
            }
            for (key, value) in &node.props {
                if matches!(key.as_str(), "phandle" | "linux,phandle")
                    && let Some(n @ 1..=0xffff_fffe) = cell(value)
                {
                    bindings.handles.insert(n, &node.path);
                }
            }
        }
        bindings
    }

    fn first(&self, key: &str, raw: &str) -> Option<&str> {
        let value = raw
            .trim_start_matches('<')
            .trim_start()
            .split([' ', '\t', '\n', '>', ','])
            .next()?;
        if let Some(label) = value.strip_prefix('&') {
            return self.labels.get(label).copied();
        }
        if matches!(
            key,
            "interrupt-parent"
                | "clocks"
                | "resets"
                | "power-domains"
                | "phys"
                | "dmas"
                | "gpios"
                | "pwms"
                | "remote-endpoint"
        ) || key.ends_with("-gpios")
            || key.ends_with("-supply")
        {
            self.handles.get(&cell(value)?).copied()
        } else {
            None
        }
    }
}

fn cell(raw: &str) -> Option<u64> {
    let s = raw.trim_matches(['<', '>']).trim();
    if s.starts_with('0') && s.len() > 1 && s.as_bytes()[1].is_ascii_digit() {
        u64::from_str_radix(s, 8).ok()
    } else {
        number(s)
    }
}

fn tuples(raw: &str, title: &str, widths: &[(&str, usize)]) -> Option<String> {
    let stride: usize = widths.iter().map(|(_, n)| n).sum();
    if stride == 0 || !raw.starts_with('<') || !raw.ends_with('>') {
        return None;
    }
    let values = raw
        .split(['<', '>', ',', ' ', '\t', '\r', '\n'])
        .filter(|v| !v.is_empty())
        .take(stride * 32 + 1)
        .map(|v| u32::try_from(cell(v)?).ok())
        .collect::<Option<Vec<_>>>()?;
    if values.is_empty() || !values.len().is_multiple_of(stride) || values.len() / stride > 32 {
        return None;
    }
    let mut text = String::new();
    for mut cells in values.chunks_exact(stride) {
        let _ = write!(text, "\n  {title}");
        for &(label, count) in widths {
            if count != 0 {
                let chunk = cells.split_off(..count)?;
                let n = chunk.iter().fold(0u128, |n, w| n << 32 | u128::from(*w));
                let _ = write!(text, " · {label} {n:#x}");
            }
        }
    }
    Some(text)
}
