use regex::bytes::Regex;
use std::{
    collections::HashMap,
    io::{self, Write},
};

#[derive(Default)]
pub(crate) struct Header {
    source: String,
    properties: Vec<(String, String)>,
    groups: Vec<(String, usize, usize)>,
    storeys: HashMap<String, String>,
    pub cones: bool,
}

impl Header {
    pub fn new(name: &str, source: &[u8]) -> Result<Self, String> {
        let mut header = Self {
            source: name.into(),
            cones: name.ends_with(".x3d") && source.windows(5).any(|s| s == b"<Cone"),
            ..Self::default()
        };
        if name.ends_with(".ifc") {
            header.building(source).map_err(|e| e.to_string())?;
        }
        Ok(header)
    }

    pub fn detail(&mut self, label: &str, value: impl ToString) {
        if self.properties.len() < 88 {
            self.properties.push((
                label.chars().take(80).collect(),
                value.to_string().chars().take(200).collect(),
            ));
        }
    }

    pub fn node(&mut self, label: &str, depth: usize) {
        if !label.is_empty() && label != self.source && !label.starts_with('$') {
            self.detail(&format!("Level {depth}"), label);
        }
    }

    pub fn group(&mut self, label: &str, depth: usize, start: usize, end: usize) {
        let name = if let Some(storey) = label.strip_prefix("IfcBuildingStorey") {
            let rest = storey.strip_prefix('_').unwrap_or(storey);
            let (title, guid) = rest.rsplit_once('_').unwrap_or(("", rest));
            self.storeys
                .get(guid)
                .map(String::as_str)
                .filter(|s| !s.is_empty())
                .unwrap_or(if title.is_empty() { label } else { title })
        } else if depth == 1 && !self.source.ends_with(".ifc") {
            label
        } else {
            return;
        };
        let name = name.chars().take(128).collect();
        self.range(name, start, end);
    }

    pub fn range(&mut self, name: String, start: usize, end: usize) {
        if !name.is_empty() && start < end && self.groups.len() < 512 {
            self.groups.push((name, start, end));
        }
    }

    fn building(&mut self, bytes: &[u8]) -> Result<(), regex::Error> {
        let schema = Regex::new(r"(?i-u)FILE_SCHEMA\s*\(\s*\(\s*'([^']+)'")?;
        let project = Regex::new(r"(?i-u)IFCPROJECT\s*\(\s*'[^']*'\s*,[^,]*,\s*'([^']*)'")?;
        if let Some(m) = schema.captures(&bytes[..bytes.len().min(128 << 10)]) {
            self.detail("Schema", String::from_utf8_lossy(&m[1]));
        }
        if let Some(m) = project.captures(bytes) {
            self.detail("Project", String::from_utf8_lossy(&m[1]));
        }

        let entities = Regex::new(r"(?i-u)#\d+\s*=\s*(IFC\w{1,80})\s*\(")?;
        let (mut count, mut levels, mut spaces) = (0, 0, 0);
        for m in entities.captures_iter(bytes) {
            count += 1;
            levels += usize::from(m[1].eq_ignore_ascii_case(b"IFCBUILDINGSTOREY"));
            spaces += usize::from(m[1].eq_ignore_ascii_case(b"IFCSPACE"));
        }
        self.detail("Entities", count);
        self.detail("Storeys", levels);
        self.detail("Spaces", spaces);
        let names =
            Regex::new(r"(?i-u)IFCBUILDINGSTOREY\s*\(\s*'([^']{1,22})'\s*,[^,]*,\s*'([^']*)'")?;
        for m in names.captures_iter(bytes).take(32_768) {
            self.storeys.insert(
                String::from_utf8_lossy(&m[1]).into_owned(),
                String::from_utf8_lossy(&m[2]).chars().take(128).collect(),
            );
        }
        Ok(())
    }

    pub fn write(&self, out: &mut impl Write, count: usize, textured: bool) -> io::Result<()> {
        let header = serde_json::json!({
            "count":count, "properties":self.properties, "groups":self.groups, "textured":textured
        });
        writeln!(out, "{header}")
    }
}
