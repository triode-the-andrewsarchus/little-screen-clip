//! Read-only Obsidian Bases. A base is a view definition, not a file of records.
//! Passive strips never enumerate notes. Explicit viewers resolve a bounded local snapshot.
mod notes;
mod query;

use little_clip_core::{eda::CompanionScope, file_source::read_file_snapshot_with_source};
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::BTreeMap,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub const MAX_BYTES: usize = 64 * 1024;
const MAX_VIEWS: usize = 16;
const MAX_COLUMNS: usize = 24;

#[derive(Debug, Deserialize)]
pub struct Base {
    pub views: Vec<View>,
    #[serde(default)]
    pub filters: Value,
    #[serde(default)]
    pub formulas: BTreeMap<String, String>,
    #[serde(default)]
    pub summaries: BTreeMap<String, String>,
    #[serde(default)]
    properties: BTreeMap<String, Property>,
}

#[derive(Debug, Deserialize)]
struct Property {
    #[serde(rename = "displayName")]
    display_name: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct View {
    #[serde(rename = "type")]
    pub kind: String,
    pub name: String,
    #[serde(default)]
    pub order: Vec<String>,
    #[serde(default)]
    pub filters: Value,
    #[serde(default)]
    pub sort: Vec<Sort>,
    #[serde(rename = "groupBy")]
    pub group: Option<Sort>,
    #[serde(rename = "groupOrder")]
    pub group_order: Option<Vec<Value>>,
    pub limit: Option<usize>,
    #[serde(default)]
    pub summaries: BTreeMap<String, String>,
}

#[derive(Debug, Deserialize)]
pub struct Sort {
    pub property: String,
    #[serde(default)]
    pub direction: String,
}

#[derive(Debug)]
pub struct Sheet {
    pub columns: Vec<String>,
    pub rows: Vec<Row>,
    pub summary: Vec<String>,
    pub warnings: Vec<String>,
}

#[derive(Debug)]
pub struct Row {
    pub path: String,
    pub values: Vec<String>,
    pub group: Option<String>,
}

pub struct Snapshot {
    pub base: Base,
    pub sheets: Vec<Result<Sheet, String>>,
    pub coverage: String,
    pub source: String,
}

impl Base {
    /// Parse a bounded, self-contained YAML definition without loading dependencies.
    pub fn parse(text: &str) -> Result<Self, String> {
        if text.len() > MAX_BYTES {
            return Err("Base exceeds the 64 KiB limit".into());
        }
        let options = serde_saphyr::options! {
            budget: serde_saphyr::budget! {
                max_depth: 24,
                flow_nesting_limit: 24,
                max_events: 16_384,
                max_nodes: 4_096,
                max_aliases: 0,
                max_anchors: 0,
                max_total_scalar_bytes: MAX_BYTES,
                max_documents: 1,
                max_inclusion_depth: 0,
            },
            reject_unsupported_tags: true,
            strict_booleans:true,
        };
        let mut base: Base = serde_saphyr::from_str_with_options(text, options)
            .map_err(|e| format!("Base YAML · {e}"))?;
        if !(1..=MAX_VIEWS).contains(&base.views.len())
            || base.formulas.len() > 32
            || base.summaries.len() > 32
        {
            return Err("Expected 1–16 views and up to 32 formulas and 32 summaries".into());
        }
        for v in &mut base.views {
            if v.order.is_empty() {
                v.order.push("file.name".into());
                v.order.extend(
                    base.properties
                        .keys()
                        .filter(|k| **k != "file.name")
                        .cloned(),
                );
            }
            if v.group_order.as_ref().is_some_and(|a| a.len() > 384) {
                return Err("Too many group labels".into());
            }
            if v.order.len() > MAX_COLUMNS || v.sort.len() > 8 {
                return Err("Preview supports up to 24 properties and 8 sort keys per view".into());
            }
        }
        Ok(base)
    }

    /// Distinct properties configured or shown across the saved views.
    /// Does not enumerate any files in the surrounding vault.
    pub fn property_count(&self) -> usize {
        self.properties
            .keys()
            .chain(self.views.iter().flat_map(|v| &v.order))
            .collect::<std::collections::BTreeSet<_>>()
            .len()
    }

    pub fn label<'a>(&'a self, key: &'a str) -> &'a str {
        self.properties
            .get(key)
            .and_then(|p| p.display_name.as_deref())
            .unwrap_or_else(|| key.strip_prefix("note.").unwrap_or(key))
    }

    /// A short, human-readable description shared by passive and full views.
    pub fn criteria(&self, view: &View) -> String {
        self.criteria_with_sort(view, None)
    }

    /// Keep saved filters and limits while describing the visible row order.
    pub fn criteria_with_sort(&self, view: &View, active: Option<(&str, bool)>) -> String {
        let mut items = Vec::new();
        for value in [&self.filters, &view.filters] {
            if value.is_null() {
                continue;
            }
            let label = match value {
                Value::String(s) => s.clone(),
                Value::Object(map) if map.len() == 1 => {
                    let (op, list) = map.iter().next().unwrap();
                    let parts = list.as_array().map(Vec::as_slice).unwrap_or_default();
                    match parts {
                        [Value::String(s)] if op == "not" => format!("not {s}"),
                        [Value::String(s)] => s.clone(),
                        _ => format!("{} filters ({op})", parts.len()),
                    }
                }
                _ => "Custom filter".into(),
            };
            items.push(label);
        }
        if let Some(group) = &view.group {
            items.push(format!("Group by {}", self.label(&group.property)))
        }
        if let Some((label, descending)) = active {
            let direction = if descending { "DESC" } else { "ASC" };
            items.push(format!("Sort by {label} {direction}"));
        } else if let Some(sort) = view.sort.first() {
            items.push(format!(
                "Sort by {} {}",
                self.label(&sort.property),
                sort.direction
            ))
        }
        if let Some(limit) = view.limit {
            items.push(format!("Limit {limit}"))
        }
        if items.is_empty() {
            return "All files".into();
        }
        let mut text = items.join("  ·  ");
        if text.len() > 320 {
            text.truncate(text.floor_char_boundary(317));
            text.push('…');
        }
        text
    }

    pub fn read(path: &Path) -> Result<String, String> {
        let (bytes, _) =
            read_file_snapshot_with_source(path, MAX_BYTES).map_err(|e| e.to_string())?;
        String::from_utf8(bytes).map_err(|_| "A base must contain UTF-8 YAML".into())
    }
}

impl Snapshot {
    pub fn load(path: &Path, token: &AtomicBool, scope: CompanionScope) -> Result<Self, String> {
        let (bytes, origin) =
            read_file_snapshot_with_source(path, MAX_BYTES).map_err(|e| e.to_string())?;
        let text = String::from_utf8(bytes).map_err(|_| "A base must contain UTF-8 YAML")?;
        let snapshot = Self::from_source(text, origin.path(), token, scope)?;
        origin.check()?;
        Ok(snapshot)
    }

    pub fn from_source(
        source: String,
        path: &Path,
        token: &AtomicBool,
        scope: CompanionScope,
    ) -> Result<Self, String> {
        if token.load(Ordering::Relaxed) {
            return Err("Base loading cancelled".into());
        }
        let base = Base::parse(&source)?;
        let (notes, coverage) = match scope {
            CompanionScope::Local => notes::collect(path, token)?,
            CompanionScope::SourceOnly => (
                Vec::new(),
                "Source only · related files are unavailable in this location".into(),
            ),
        };
        let origin = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let sheets = query::evaluate(&base, notes, origin, token)?;
        Ok(Self {
            base,
            sheets,
            coverage,
            source,
        })
    }
}

#[cfg(test)]
mod tests;
