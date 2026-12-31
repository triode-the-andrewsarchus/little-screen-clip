//! Inspect OpenSCAD source independently of the optional, isolated renderer.
//! Re-renders use the same immutable snapshots as the initial preview.
mod render;
mod source;
use super::{Model3d, ModelFormat, import::Geometry, inputs};
use serde_json::Value;
pub use source::{Parameter, Symbol, TokenKind};
use std::{
    fs::File,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub(super) const LIMIT: usize = 1 << 20;
const MAX_RESOURCES: usize = 32;
const MAX_TOTAL: usize = 16 << 20;

#[derive(Debug)]
pub struct Script {
    pub source: String,
    pub symbols: Vec<Symbol>,
    pub parameters: Vec<Parameter>,
    pub tokens: Vec<(std::ops::Range<usize>, TokenKind)>,
    resources: Vec<(String, Vec<u8>)>,
    pub missing: Vec<String>,
    resource_error: Option<String>,
}

impl Script {
    pub fn references(&self) -> impl Iterator<Item = &str> {
        self.resources.iter().map(|(name, _)| name.as_str())
    }

    /// Paths without a local snapshot or a library loaded by this render.
    pub fn unresolved<'a>(&'a self, libraries: &'a [String]) -> impl Iterator<Item = &'a str> {
        self.missing.iter().map(String::as_str).filter(|path| {
            !libraries
                .iter()
                .any(|library| path.trim_start_matches("./") == library)
        })
    }

    pub(super) fn retained_bytes(&self) -> usize {
        self.source.capacity()
            + self
                .missing
                .iter()
                .map(|s| size_of::<String>() + s.capacity())
                .sum::<usize>()
            + self.tokens.capacity() * size_of::<(std::ops::Range<usize>, TokenKind)>()
            + self
                .resources
                .iter()
                .map(|(k, v)| k.capacity() + v.capacity())
                .sum::<usize>()
            + self
                .symbols
                .iter()
                .map(Symbol::retained_bytes)
                .sum::<usize>()
            + self
                .parameters
                .iter()
                .map(Parameter::retained_bytes)
                .sum::<usize>()
    }

    fn collect(
        &mut self,
        mut open: impl FnMut(&str) -> Option<File>,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let mut remaining = MAX_TOTAL;
        let mut queue = source::references(&self.source, Path::new(""))?;
        while let Some(key) = queue.pop() {
            if self.resources.iter().any(|(n, _)| n == &key) || self.missing.contains(&key) {
                continue;
            }
            if cancel.load(Ordering::Relaxed)
                || self.resources.len() + self.missing.len() >= MAX_RESOURCES
            {
                return Err("OpenSCAD cancelled or too many local resources".into());
            }
            let Some(mut file) = open(&key) else {
                self.missing.push(key);
                continue;
            };
            let revision = super::pinned_revision(&file).ok_or("Missing OpenSCAD companion")?;
            let is_script = key.to_ascii_lowercase().ends_with(".scad");
            let bytes = inputs::bounded(
                &mut file,
                if is_script {
                    LIMIT.min(remaining)
                } else {
                    remaining
                },
            )?;
            if super::pinned_revision(&file).as_ref() != Some(&revision) {
                return Err(format!("OpenSCAD companion changed during import: {key}"));
            }
            remaining -= bytes.len();
            if is_script {
                let text =
                    std::str::from_utf8(&bytes).map_err(|_| "Invalid UTF-8 in included script")?;
                queue.extend(source::references(
                    text,
                    Path::new(&key).parent().unwrap_or(Path::new("")),
                )?);
            }
            self.resources.push((key, bytes));
        }
        Ok(())
    }

    /// Render a private variation without looking up the original files again.
    pub fn regenerate(
        self: &Arc<Self>,
        name: String,
        values: &[Value],
        token: &AtomicBool,
    ) -> Result<Model3d, String> {
        if let Some(reason) = &self.resource_error {
            return Err(reason.clone());
        }
        let source = self.variation(values)?;
        self.finish(render::geometry(self, source, token)?, None)
            .mesh(name, ModelFormat::Scad)
    }

    // Dynamic imports can evade the literal companion scan. Keep them, host
    // font lookups and randomness on the independent render path even when
    // no companion bytes have been admitted.
    fn standalone(&self) -> bool {
        self.resources.is_empty()
            && self.missing.is_empty()
            && !self.tokens.iter().any(|(span, _)| {
                matches!(
                    &self.source[span.clone()],
                    "rands"
                        | "text"
                        | "textmetrics"
                        | "fontmetrics"
                        | "include"
                        | "use"
                        | "import"
                        | "surface"
                        | "dxf_dim"
                        | "dxf_cross"
                )
            })
    }

    fn initial(self: &Arc<Self>, name: String, cancel: &AtomicBool) -> Result<Model3d, String> {
        let bytes = self.source.as_bytes().to_vec();
        let render =
            |source| render::geometry(self, source, cancel).map(|data| self.finish(data, None));
        if self.standalone() {
            Model3d::convert_standalone(name, bytes, ModelFormat::Scad, cancel, render)
        } else {
            render(bytes)?.mesh(name, ModelFormat::Scad)
        }
    }

    fn finish(self: &Arc<Self>, mut data: Geometry, error: Option<String>) -> Geometry {
        let info = &mut data.details;
        info.scad = Some(Arc::clone(self));
        info.scad_error = error;
        let missing: Vec<_> = self.unresolved(&info.scad_libraries).collect();
        if !missing.is_empty() {
            info.add("Missing files", missing.join(", "));
            info.properties.rotate_right(1);
        }
        if !info.scad_libraries.is_empty() {
            info.add("Bundled libraries", info.scad_libraries.join(", "));
        }
        info.add("Parameters", self.parameters.len().to_string());
        info.add(
            "Modules",
            self.symbols
                .iter()
                .filter(|s| !s.function)
                .count()
                .to_string(),
        );
        info.add("Source files", (self.resources.len() + 1).to_string());
        data
    }
}

pub(super) fn load(
    name: String,
    bytes: &[u8],
    open: impl FnMut(&str) -> Option<File>,
    cancel: &AtomicBool,
) -> Result<Model3d, String> {
    if bytes.len() > LIMIT || bytes.contains(&0) {
        return Err("Expected an OpenSCAD text file up to 1 MiB".into());
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "Expected UTF-8 OpenSCAD source")?
        .trim_start_matches('\u{feff}');
    let mut script = Script::parse(text)?;
    let collected = script.collect(open, cancel);
    script.resource_error = collected.as_ref().err().cloned();
    let script = Arc::new(script);
    // Keep source-only results out of the shared cache. A repaired script,
    // available renderer or companion should be tried again.
    let result = collected.and_then(|_| script.initial(name.clone(), cancel));
    if cancel.load(Ordering::Relaxed) {
        return Err("OpenSCAD preview cancelled".into());
    }
    result.or_else(|error| {
        script
            .finish(Geometry::default(), Some(error))
            .mesh(name, ModelFormat::Scad)
    })
}

#[cfg(test)]
mod tests;
