//! Read the project settings and text scene declarations, never scripts,
//! imported assets, credentials or executable export options.
use super::{AtomicBool, Ordering, Properties};
use crate::inspection::graph::godot::attributes;
use regex::Regex;
use std::{collections::BTreeSet, sync::LazyLock};

pub(super) fn inventory(data: &[u8], ext: &str, cancel: &AtomicBool) -> Result<Properties, String> {
    let text = std::str::from_utf8(data)
        .map_err(|e| e.to_string())?
        .trim_start_matches('\u{feff}');
    let mut out = Properties {
        format: "Godot",
        engine: "Godot".into(),
        ..Default::default()
    };
    if ext == "godot" {
        project(text, &mut out, cancel)?;
    } else {
        scene(text, ext, &mut out, cancel)?;
    }
    Ok(out)
}

// Preserve spaces inside quoted paths and ignore trailing comments.
fn strings(text: &str) -> impl Iterator<Item = &str> {
    static QUOTED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#""((?:\\.|[^"\\])*)"|;.*"#).expect("Godot quoted strings"));
    QUOTED
        .captures_iter(text)
        .filter_map(|c| Some(c.get(1)?.as_str()))
}

fn project(text: &str, out: &mut Properties, cancel: &AtomicBool) -> Result<(), String> {
    let mut section = "";
    let mut paths = BTreeSet::new();
    let mut resources = 0;
    out.plugins = Some(0);
    for line in text.lines().map(str::trim) {
        if cancel.load(Ordering::Relaxed) {
            return Err("Project read cancelled".into());
        }
        if let Some(head) = line.strip_prefix('[').and_then(|s| s.split_once(']')) {
            section = head.0;
            continue;
        }
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        if k.starts_with(';') {
            continue;
        }
        let value = v.trim();
        match (section, k.trim()) {
            ("", "config_version") => {
                out.version = value.split(';').next().unwrap_or_default().trim().into()
            }
            ("application", "config/name") => {
                out.title = strings(value).next().unwrap_or_default().into()
            }
            ("application", "config/features") => {
                out.engine_version = strings(value)
                    .find(|v| v.contains('.') && v.split('.').all(|s| s.parse::<u16>().is_ok()))
                    .unwrap_or_default()
                    .into()
            }
            ("editor_plugins", "enabled") => out.plugins = enabled_count(value),
            _ => {}
        }
        for path in strings(value).filter_map(|s| s.trim_start_matches('*').strip_prefix("res://"))
        {
            resources += 1;
            paths.insert(path);
        }
    }
    out.resources = Some(resources);
    out.dependencies = Some(paths.len());
    Ok(())
}

fn enabled_count(text: &str) -> Option<usize> {
    let trimmed = text.split(';').next()?.trim_end();
    // An unterminated collection is not a complete plugin list.
    if !(trimmed.ends_with(')') || trimmed.ends_with(']')) {
        return None;
    }
    Some(
        strings(text)
            .filter(|s| !s.is_empty())
            .collect::<BTreeSet<_>>()
            .len(),
    )
}

fn scene(text: &str, ext: &str, out: &mut Properties, cancel: &AtomicBool) -> Result<(), String> {
    let mut resources = 0;
    let mut external = 0;
    let mut nodes = 0;
    for line in text.lines().map(str::trim) {
        if cancel.load(Ordering::Relaxed) {
            return Err("Scene read cancelled".into());
        }
        let Some(head) = line
            .strip_prefix('[')
            .and_then(|s| s.rsplit_once(']'))
            .map(|(s, _)| s)
        else {
            continue;
        };
        match head.split_ascii_whitespace().next().unwrap_or_default() {
            "gd_scene" | "gd_resource" => {
                out.version = head
                    .split_ascii_whitespace()
                    .find_map(|k| k.strip_prefix("format="))
                    .unwrap_or_default()
                    .into();
            }
            "node" => {
                nodes += 1;
                if nodes == 1 {
                    let attrs = attributes(head);
                    if !attrs.contains_key("parent") {
                        out.root_node = attrs.get("name").copied().unwrap_or_default().into();
                    }
                }
            }
            "ext_resource" => {
                resources += 1;
                external += 1;
            }
            "resource" | "sub_resource" => resources += 1,
            _ => {}
        }
    }
    out.entities = (ext == "tscn").then_some(nodes);
    out.dependencies = Some(external);
    out.resources = Some(resources);
    Ok(())
}

/// Only top-level preset declarations describe target platforms. Preset
/// options include arbitrary user text and can contain unrelated platform keys.
pub fn export_platforms(data: &[u8]) -> Option<String> {
    let mut preset = false;
    let mut targets = BTreeSet::new();
    for line in std::str::from_utf8(data).ok()?.lines().map(str::trim) {
        if line.starts_with('[') {
            preset = line
                .strip_prefix("[preset.")
                .and_then(|s| s.strip_suffix(']'))
                .is_some_and(|n| n.parse::<u32>().is_ok());
        } else if preset
            && let Some((key, value)) = line.split_once('=')
            && key.trim() == "platform"
            && let Some(name) = strings(value).next()
        {
            targets.insert(name);
        }
    }
    (!targets.is_empty()).then(|| targets.into_iter().collect::<Vec<_>>().join(", "))
}
