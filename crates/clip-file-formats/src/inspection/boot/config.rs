//! Display Limine's saved menu. No path resolution, substitution or evaluation.
use super::super::graph::Diagram;
use super::*;

pub(super) fn recognizes(data: &[u8]) -> bool {
    !data.contains(&0)
        && String::from_utf8_lossy(data).lines().any(|raw| {
            let line = raw.trim_start_matches('\u{feff}').trim();
            line.starts_with(['/', ':'])
                || option(line).is_some_and(|(key, _)| {
                    matches!(
                        key.to_ascii_lowercase().as_str(),
                        "timeout" | "default_entry" | "interface_resolution"
                    )
                })
        })
}

fn option(line: &str) -> Option<(&str, &str)> {
    let (key, value) = line.split_once([':', '='])?;
    Some((key.trim(), value.trim()))
}

#[derive(Default)]
struct Entry<'a> {
    title: &'a str,
    depth: usize,
    protocol: &'a str,
    path: &'a str,
    detail: String,
}

impl<'a> Entry<'a> {
    fn add(&mut self, line: &'a str) {
        if let Some((key, value)) = option(line) {
            match key.to_ascii_lowercase().as_str() {
                "protocol" => self.protocol = value,
                "kernel_path" | "path" | "image_path" | "efi_path" => self.path = value,
                _ => (),
            }
        }
        self.detail.push_str(line);
        self.detail.push('\n');
    }
    fn emit(&self, diagram: &mut Diagram, stack: &mut Vec<usize>) -> Result<()> {
        if self.depth > stack.len() || self.depth > 32 {
            return Err("Invalid Limine menu depth".into());
        }
        stack.truncate(self.depth);
        let summary = match (self.protocol, self.path) {
            ("", "") if self.depth == 0 => "Global settings".to_owned(),
            ("", "") => "Menu".to_owned(),
            (s, "") | ("", s) => s.to_owned(),
            (protocol, path) => format!("{protocol} · {path}"),
        };
        let id = diagram.node(
            self.title,
            &summary,
            &self.detail,
            stack.last().copied(),
            None,
        )?;
        stack.push(id);
        Ok(())
    }
}
pub(super) fn parse(bytes: &[u8], token: &AtomicBool) -> Result<Report> {
    let text = std::str::from_utf8(bytes).map_err(|_| "Invalid Limine text")?;
    let mut diagram = Diagram::new("Limine · boot menu");
    diagram.sheet("Boot entries")?;
    let mut entry = Entry {
        title: "Limine",
        ..Default::default()
    };
    let mut stack = Vec::new();
    let mut count = 0;
    for raw in text.trim_start_matches('\u{feff}').lines() {
        check(token)?;
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with(['/', ':']) {
            entry.emit(&mut diagram, &mut stack)?;
            let title = line.trim_start_matches(if line.starts_with('/') { '/' } else { ':' });
            let depth = line.len() - title.len();
            let title = title.trim_start_matches('+').trim();
            if title.is_empty() {
                return Err("Empty Limine menu title".into());
            }
            entry = Entry {
                title,
                depth,
                ..Default::default()
            };
            count += 1;
        } else {
            entry.add(line);
        }
    }
    entry.emit(&mut diagram, &mut stack)?;
    let mut doc = diagram.finish()?;
    let unit = if count == 1 { "entry" } else { "entries" };
    doc.summary = format!("{count} menu {unit} · references shown as written");
    Ok(doc)
}
