//! Passive Valve map and KeyValues inspection. No include expansion or
//! referenced game assets. Coordinates stay in native Hammer units.
mod bsp;
mod vmf;

use super::{Catalog, File, Plan};

pub(super) fn read(file: &mut File, ext: &str, c: &mut Catalog<'_>) -> Result<(), String> {
    c.check()?;
    c.map_files = 1;
    if ext == "bsp" {
        bsp::read(file, c)
    } else {
        vmf::read(file, c)
    }
}

/// Preserve braces, strip line comments and outer quotes, never evaluate keys.
pub(super) fn tokens(mut text: &str) -> Result<Vec<&str>, String> {
    text = text.trim_start_matches('\u{feff}');
    let mut out = Vec::new();
    loop {
        text = text.trim_start();
        if text.is_empty() {
            break;
        }
        if out.len() >= 524_288 {
            return Err("KeyValues exceeds token limit".into());
        }
        if text.starts_with("//") {
            text = text.split_once('\n').map_or("", |(_, rest)| rest);
        } else if let Some(rest) = text.strip_prefix('"') {
            let mut chars = rest.char_indices();
            let end = loop {
                let (i, c) = chars.next().ok_or("Unclosed KeyValues string")?;
                match c {
                    '\\' => {
                        chars.next();
                    }
                    '"' => break i,
                    _ => {}
                }
            };
            out.push(&rest[..end]);
            text = &rest[end + 1..];
        } else {
            let end = text
                .find(|c: char| c.is_whitespace() || matches!(c, '{' | '}' | '"'))
                .unwrap_or(text.len())
                .max(1);
            out.push(&text[..end]);
            text = &text[end..];
        }
    }
    Ok(out)
}

#[derive(Default)]
struct Section<'a> {
    kind: &'a str,
    values: Vec<(&'a str, &'a str)>,
    children: Vec<Section<'a>>,
}

impl<'a> Section<'a> {
    fn get(&self, key: &str) -> Option<&'a str> {
        self.values
            .iter()
            .find_map(|&(k, v)| k.eq_ignore_ascii_case(key).then_some(v))
    }
    fn title(&self) -> &'a str {
        self.get("message")
            .or_else(|| self.get("chaptertitle"))
            .unwrap_or_default()
    }
    fn entity(&self, c: &mut Catalog<'_>) {
        let class = self.get("classname").unwrap_or(self.kind);
        let name = self
            .get("targetname")
            .or_else(|| self.get("message"))
            .or_else(|| self.get("origin"))
            .unwrap_or_default();
        let mut detail = String::new();
        for &(k, v) in &self.values {
            if detail.len() > 256 << 10 {
                c.report.limited = true;
                break;
            }
            detail += &format!("{k} = {v}\n");
        }
        c.report.row(class, name, detail);
    }
}

// Compiled entity lists have anonymous top-level sections, whereas VMF uses
// named sections. Consume either form with a single bounded, iterative stack.
fn sections(text: &str) -> Result<Vec<Section<'_>>, String> {
    let words = tokens(text)?;
    let mut stack = vec![Section::default()];
    let mut words = words.into_iter();
    while let Some(key) = words.next() {
        if key == "}" {
            let child = stack.pop().ok_or("Unexpected closing brace")?;
            stack
                .last_mut()
                .ok_or("Unexpected closing brace")?
                .children
                .push(child);
            continue;
        }
        let (key, value) = if key == "{" {
            ("entity", "{")
        } else {
            (key, words.next().ok_or("Missing KeyValues value")?)
        };
        if value == "{" {
            if stack.len() >= 64 {
                return Err("Map section nesting too deep".into());
            }
            stack.push(Section {
                kind: key,
                ..Default::default()
            });
        } else {
            stack.last_mut().unwrap().values.push((key, value));
        }
    }
    if stack.len() != 1 {
        return Err("Unclosed map section".into());
    }
    Ok(stack.pop().unwrap().children)
}

#[cfg(test)]
mod tests;

pub(super) fn inventory(
    file: &mut File,
    ext: &str,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<super::Properties, String> {
    if ext == "bsp" {
        return bsp::inventory(file, cancel);
    }
    let input = crate::inspection::bytes(file, 4 << 20)?;
    let text = String::from_utf8_lossy(&input);
    let roots = sections(&text)?;
    if ext == "vmt" {
        let [material] = roots.as_slice() else {
            return Err("Malformed material".into());
        };
        return Ok(super::Properties {
            format: "VMT",
            title: material.kind.into(),
            resources: Some(
                material
                    .values
                    .iter()
                    .filter(|(k, _)| k.starts_with('$'))
                    .count(),
            ),
            map: super::MapDetails {
                shader: material.kind.into(),
                surface: material.get("$surfaceprop").unwrap_or_default().into(),
                ..Default::default()
            },
            ..Default::default()
        });
    }
    Ok(vmf_inventory(&roots))
}

fn vmf_inventory(roots: &[Section<'_>]) -> super::Properties {
    let mut brushes = 0;
    let mut lightmap_scale: Option<u32> = None;
    let mut stack = roots.iter().collect::<Vec<_>>();
    let (mut entities, mut sides) = (0, 0);
    while let Some(node) = stack.pop() {
        match node.kind {
            "entity" => entities += 1,
            "solid" => brushes += 1,
            "side" => {
                sides += 1;
                if let Some(scale) = node
                    .get("lightmapscale")
                    .and_then(|s| s.parse::<u32>().ok())
                    .filter(|n| *n > 0)
                {
                    lightmap_scale =
                        Some(lightmap_scale.map_or(scale, |current| current.min(scale)));
                }
            }
            _ => {}
        }
        stack.extend(&node.children);
    }
    super::Properties {
        format: "Hammer VMF",
        title: roots
            .iter()
            .find(|s| s.kind == "world")
            .map(Section::title)
            .unwrap_or_default()
            .into(),
        engine: "Hammer".into(),
        version: roots
            .iter()
            .find(|s| s.kind == "versioninfo")
            .and_then(|s| s.get("editorversion"))
            .unwrap_or_default()
            .into(),
        map: super::MapDetails {
            brushes: Some(brushes),
            lightmap_scale,
            ..Default::default()
        },
        entities: Some(entities),
        faces: Some(sides),
        ..Default::default()
    }
}
