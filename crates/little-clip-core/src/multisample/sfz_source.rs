//! Bounded textual SFZ includes and defines, through guarded immutable snapshots.
use crate::{
    file_source::{FileSource, read_held_snapshot},
    kernel_interface::DocumentResources,
};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};
#[derive(Default)]
pub(super) struct Preprocessor {
    pub(super) includes: Vec<(String, FileSource)>,
    bytes: usize,
    pub(super) output: String,
    defines: BTreeMap<String, String>,
}
const MAX_BYTES: usize = 16 * 1024 * 1024;
const MAX_FILES: usize = 32;

pub(super) fn read(path: &Path, token: &AtomicBool) -> Result<Preprocessor, String> {
    let base = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let resources = DocumentResources::in_directory(base).map_err(|error| error.to_string())?;
    let initial = crate::file_source::read_file_snapshot(path, MAX_BYTES)?;
    let mut reader = Preprocessor::default();
    reader.file("", &initial, &resources, token)?;
    Ok(reader)
}
impl Preprocessor {
    fn file(
        &mut self,
        path: &str,
        bytes: &[u8],
        resources: &DocumentResources,
        token: &AtomicBool,
    ) -> Result<(), String> {
        if token.load(Ordering::Relaxed) {
            return Err("SFZ opening cancelled".into());
        }
        self.bytes += bytes.len();
        let text = std::str::from_utf8(bytes).map_err(|_| "SFZ must be UTF-8 text")?;
        let text = crate::multisample::sfz::strip_comments(text)?;
        for line in text.lines() {
            self.line(line.trim(), path, resources, token)?;
        }
        Ok(())
    }
    fn include(
        &mut self,
        include: &str,
        path: &str,
        resources: &DocumentResources,
        token: &AtomicBool,
    ) -> Result<(), String> {
        if token.load(Ordering::Relaxed) {
            return Err("SFZ opening cancelled".into());
        }
        if self.includes.len() + 1 >= MAX_FILES {
            return Err("SFZ exceeds the 32-file include limit (or has an include cycle)".into());
        }
        let include = self.expand(include.trim())?;
        let include = include
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .ok_or("Expected a quoted SFZ include path")?;
        let relative = super::local_reference(path, include)?;
        let (bytes, source) = resources
            .open_reference(&relative)
            .and_then(|mut f| read_held_snapshot(&mut f, MAX_BYTES - self.bytes))
            .map_err(|error| format!("Cannot read SFZ include {relative}: {error}"))?;
        self.includes.push((relative.clone(), source));
        self.file(&relative, &bytes, resources, token)
    }
    fn line(
        &mut self,
        line: &str,
        path: &str,
        resources: &DocumentResources,
        token: &AtomicBool,
    ) -> Result<(), String> {
        if let Some(include) = line.strip_prefix("#include") {
            self.include(include, path, resources, token)?;
        } else if let Some(define) = line.strip_prefix("#define") {
            let (name, value) = define
                .trim()
                .split_once(char::is_whitespace)
                .ok_or("Malformed SFZ define")?;
            if !name.starts_with('$')
                || name.len() > 128
                || value.len() > 4096
                || self.defines.len() >= 128
            {
                return Err("SFZ define exceeds limits".into());
            }
            self.defines.insert(name.into(), value.trim().into());
        } else if line.starts_with('#') {
            return Err("Unsupported SFZ preprocessing directive".into());
        } else {
            let expanded = self.expand(line)?;
            if self.output.len() + expanded.len() > 16 * 1024 * 1024 {
                return Err("Expanded SFZ exceeds 16 MiB".into());
            }
            self.output.push_str(&expanded);
            self.output.push('\n');
        }
        Ok(())
    }
    fn expand(&self, text: &str) -> Result<String, String> {
        let mut result = text.to_owned();
        for _ in 0..8 {
            let mut expanded = String::new();
            let mut rest = result.as_str();
            while let Some(at) = rest.find('$') {
                expanded.push_str(&rest[..at]);
                let variable = &rest[at..];
                let length = 1 + variable[1..]
                    .bytes()
                    .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
                    .count();
                let value = self
                    .defines
                    .get(&variable[..length])
                    .ok_or_else(|| format!("Undefined SFZ variable {}", &variable[..length]))?;
                if expanded.len() + value.len() + rest.len() > 16 * 1024 * 1024 {
                    return Err("Expanded SFZ variable exceeds limits".into());
                }
                expanded.push_str(value);
                rest = &variable[length..];
            }
            expanded.push_str(rest);
            result = expanded;
            if !result.contains('$') {
                return Ok(result);
            }
        }
        Err("SFZ variables are cyclic or nested more than eight levels".into())
    }
}
