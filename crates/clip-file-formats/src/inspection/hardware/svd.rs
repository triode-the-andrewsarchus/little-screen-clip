//! CMSIS-SVD declarations. Resolve nested address offsets and inherited register
//! defaults. Keep array and derivedFrom declarations without expanding them.
use super::*;
use std::fmt::Write;

type Element<'a> = roxmltree::Node<'a, 'a>;

fn child<'a>(node: Element<'a>, key: &str) -> Option<Element<'a>> {
    node.children().find(|c| c.has_tag_name(key))
}

fn text<'a>(node: Element<'a>, key: &str) -> Option<&'a str> {
    child(node, key)?
        .text()
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

fn name(node: Element<'_>) -> Result<&str, String> {
    text(node, "name")
        .filter(|s| s.len() <= 256)
        .ok_or_else(|| "Invalid CMSIS-SVD name".into())
}

pub(super) fn parse(bytes: &[u8], cancel: &AtomicBool) -> Result<Report, String> {
    // Vendor descriptions routinely exceed the general XML event limit.
    little_clip_core::xml_content::validate(bytes, 1_000_000, 64)?;
    check(cancel)?;
    let xml = roxmltree::Document::parse_with_options(
        std::str::from_utf8(bytes).map_err(|e| e.to_string())?,
        roxmltree::ParsingOptions {
            nodes_limit: 500_000,
            ..Default::default()
        },
    )
    .map_err(|e| format!("Invalid CMSIS-SVD XML: {e}"))?;
    let device = xml.root_element();
    if !device.has_tag_name("device") {
        return Err("Expected CMSIS-SVD device".into());
    }
    let mut view = View {
        diagram: Diagram::new(&format!("CMSIS-SVD · {}", name(device)?)),
        bits: Vec::new(),
        counts: [0; 3],
        partial: false,
        cancel,
    };
    view.diagram.sheet("Register map")?;
    view.visit(device, None, &Scope::default())?;
    let [peripherals, registers, fields] = view.counts;
    if peripherals == 0 {
        return Err("No CMSIS-SVD peripherals".into());
    }
    let mut report = view.diagram.finish()?;
    report.register_bits = view.bits;
    let suffix = |n| if n == 1 { "" } else { "s" };
    report.summary = format!(
        "{peripherals} peripheral{} · {registers} register{} · {fields} field{}",
        suffix(peripherals),
        suffix(registers),
        suffix(fields)
    );
    if view.partial {
        report.limited = true;
        report.summary +=
            " · partial · arrays, derivations or unresolved layouts shown as declared";
    }
    Ok(report)
}

#[derive(Default)]
struct Scope<'a> {
    path: String,
    address: Option<u64>,
    size: Option<u64>,
    access: Option<&'a str>,
    reset: Option<&'a str>,
}

impl<'a> Scope<'a> {
    fn nested(&self, node: Element<'a>, name: &str) -> Self {
        let path = if self.path.is_empty() {
            name.to_owned()
        } else {
            format!("{}.{name}", self.path)
        };
        let address = match node.tag_name().name() {
            "peripheral" => text(node, "baseAddress").and_then(number),
            "cluster" | "register" => text(node, "addressOffset")
                .and_then(number)
                .and_then(|offset| self.address?.checked_add(offset)),
            _ => self.address,
        };
        Self {
            path,
            address,
            size: text(node, "size").map(number).unwrap_or(self.size),
            access: text(node, "access").or(self.access),
            reset: text(node, "resetValue").or(self.reset),
        }
    }

    fn detail(&self, node: Element<'_>) -> String {
        let mut detail = self.path.clone();
        if let Some(n) = self.address {
            let _ = write!(detail, "\nAddress {n:#010x}");
        }
        if let Some(n) = self.size {
            let _ = write!(detail, "\nRegister width {n} bits");
        }
        if let Some(access) = self.access {
            let _ = write!(detail, "\nAccess {access}");
        }
        if let Some(reset) = self.reset {
            let _ = write!(detail, "\nRegister reset {reset}");
        }
        if let Some(from) = node.attribute("derivedFrom") {
            let _ = write!(
                detail,
                "\nDerived from {from} · inherited declarations not expanded"
            );
        }
        for key in [
            "vendor",
            "addressUnitBits",
            "description",
            "baseAddress",
            "addressOffset",
            "dim",
            "dimIncrement",
            "dimIndex",
            "readAction",
            "modifiedWriteValues",
        ] {
            if let Some(value) = text(node, key) {
                let _ = write!(detail, "\n{key}  {value}");
            }
        }
        annotations(node, &mut detail);
        detail
    }
}

fn annotations(node: Element<'_>, detail: &mut String) {
    for child in node.children().filter(|n| n.is_element()) {
        let field = |key| text(child, key).unwrap_or("?");
        match child.tag_name().name() {
            "addressBlock" => {
                let _ = write!(
                    detail,
                    "\n{} · offset {} · size {}",
                    field("usage"),
                    field("offset"),
                    field("size")
                );
            }
            "interrupt" => {
                let _ = write!(detail, "\nIRQ {} · {}", field("value"), field("name"));
            }
            "enumeratedValues" => {
                for item in child
                    .children()
                    .filter(|i| i.has_tag_name("enumeratedValue"))
                {
                    let _ = write!(
                        detail,
                        "\n{} · {}",
                        text(item, "value").unwrap_or("default"),
                        text(item, "name").unwrap_or("?")
                    );
                }
            }
            _ => {}
        }
    }
}

struct View<'a> {
    diagram: Diagram,
    bits: Vec<RegisterLayout>,
    counts: [usize; 3],
    partial: bool,
    cancel: &'a AtomicBool,
}

impl View<'_> {
    fn visit<'a>(
        &mut self,
        node: Element<'a>,
        parent: Option<usize>,
        scope: &Scope<'a>,
    ) -> Result<(), String> {
        check(self.cancel)?;
        let name = name(node)?;
        let scope = scope.nested(node, name);
        self.partial |= node.has_attribute("derivedFrom") || child(node, "dim").is_some();
        let mut detail = scope.detail(node);
        let value = self.describe(node, &scope, &mut detail);
        let index = self.diagram.node(name, &value, &detail, parent, None)?;
        let (container, keys): (_, &[_]) = match node.tag_name().name() {
            "device" => (child(node, "peripherals"), &["peripheral"]),
            "peripheral" => (child(node, "registers"), &["register", "cluster"]),
            "cluster" => (Some(node), &["register", "cluster"]),
            "register" => (child(node, "fields"), &["field"]),
            _ => return Ok(()),
        };
        if let Some(container) = container {
            for entry in container
                .children()
                .filter(|n| keys.contains(&n.tag_name().name()))
            {
                self.visit(entry, Some(index), &scope)?;
            }
        }
        Ok(())
    }

    fn describe(&mut self, node: Element<'_>, scope: &Scope<'_>, detail: &mut String) -> String {
        let kind = node.tag_name().name();
        let width = scope.size.filter(|w| (1..=256).contains(w)).unwrap_or(0);
        let mut layout = RegisterLayout {
            width: 0,
            bits: vec![],
        };
        let desc = match kind {
            "field" => {
                self.counts[2] += 1;
                if let Some((lo, hi)) = range(node).filter(|&(_, hi)| hi < width) {
                    layout.width = width as u16;
                    layout.bits = (lo as u16..=hi as u16).collect();
                    let _ = write!(detail, "\nBits [{hi}:{lo}] · width {}", hi - lo + 1);
                    format!("[{hi}:{lo}] · {}", scope.access.unwrap_or("field"))
                } else {
                    self.partial = true;
                    for key in ["bitOffset", "bitWidth", "bitRange", "lsb", "msb"] {
                        if let Some(s) = text(node, key) {
                            let _ = write!(detail, "\n{key}  {s}");
                        }
                    }
                    "Unresolved field range".into()
                }
            }
            "device" => text(node, "description").unwrap_or("Device").to_string(),
            _ => {
                if kind == "peripheral" {
                    self.counts[0] += 1;
                }
                if kind == "register" {
                    self.counts[1] += 1;
                    layout.width = width as u16;
                    self.partial |= width == 0;
                }
                self.partial |= scope.address.is_none();
                let address = scope.address.map_or_else(
                    || "address unresolved".to_string(),
                    |n| format!("{n:#010x}"),
                );
                format!("{kind} · {address}")
            }
        };
        self.bits.push(layout);
        desc
    }
}

fn range(node: Element<'_>) -> Option<(u64, u64)> {
    let (lo, hi) = if let Some(range) = text(node, "bitRange") {
        bounds(range)?
    } else if let Some(offset) = text(node, "bitOffset") {
        let lo = number(offset)?;
        let width = number(text(node, "bitWidth").unwrap_or("1"))?;
        (lo, lo.checked_add(width.checked_sub(1)?)?)
    } else {
        (number(text(node, "lsb")?)?, number(text(node, "msb")?)?)
    };
    (lo <= hi).then_some((lo, hi))
}

fn bounds(raw: &str) -> Option<(u64, u64)> {
    let (hi, lo) = raw.strip_prefix('[')?.strip_suffix(']')?.split_once(':')?;
    Some((number(lo.trim())?, number(hi.trim())?))
}
