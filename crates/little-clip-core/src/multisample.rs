//! Read-only sample mappings, shared by folder strips and the multisample inspector.
pub mod archive;
pub mod nki;
pub mod sf2;
pub mod sfz;
mod sfz_source;
pub mod xml;
use serde::{Deserialize, Serialize};
use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
/// Encoded PCM location in a retained SoundFont snapshot; never a filesystem reference.
#[derive(Clone, Debug)]
pub struct Pcm16Sample {
    pub bytes: std::ops::Range<usize>,
    pub rate: u32,
}
/// A selected source within an instrument, without opening it during mapping.
#[derive(Clone, Debug)]
pub enum EmbeddedSample {
    /// Mono PCM16 in the document's retained SoundFont bytes.
    Pcm16(Pcm16Sample),
    /// An encoded audio member in a separately retained instrument archive.
    Archive { path: String },
}
/// A source region. Ranges are inclusive MIDI values; sample end is exclusive.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Region {
    pub name: String,
    pub sample: String,
    pub key: [u8; 2],
    pub velocity: [u8; 2],
    pub root: u8,
    #[serde(default)]
    pub start: u64,
    #[serde(default)]
    pub end: Option<u64>,
    #[serde(default)]
    pub loops: Vec<[u64; 2]>,
    #[serde(default)]
    pub properties: Vec<(String, String)>,
    #[serde(skip)]
    pub embedded: Option<EmbeddedSample>,
}
/// One preset or instrument, in source order.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Instrument {
    pub name: String,
    pub regions: Vec<Region>,
}
/// A bounded mapping inventory, retaining PCM only for an open SoundFont inspector.
pub struct Document {
    pub instruments: Vec<Instrument>,
    pub notes: Vec<String>,
    pub pcm: Option<Arc<[u8]>>,
}
impl Document {
    /// Validates helper output and parser results before mapping or audition.
    ///
    /// # Errors
    /// Rejects excessive counts/strings, inverted ranges and invalid MIDI values.
    pub fn validate(&self) -> Result<(), String> {
        if self.instruments.len() > 256 {
            return Err("More than 256 instruments".into());
        }
        let mut count = 0;
        let mut bytes = 0;
        for instrument in &self.instruments {
            if instrument.name.len() > 1024 {
                return Err("Instrument name is too long".into());
            }
            for region in &instrument.regions {
                count += 1;
                if count > 8192 {
                    return Err("More than 8,192 sample regions".into());
                }
                validate_region(region)?;
                bytes += metadata_bytes(region);
                if bytes > 16 * 1024 * 1024 {
                    return Err("Region metadata exceeds the 16 MiB display budget".into());
                }
            }
        }
        Ok(())
    }
}
fn validate_mapping_bounds(region: &Region) -> Result<(), String> {
    if region.end.is_some_and(|end| end < region.start) {
        return Err("Sample region end precedes its start".into());
    }
    if region.key[0] > region.key[1]
        || region.key[1] > 127
        || region.velocity[0] > region.velocity[1]
        || region.velocity[1] > 127
        || region.root > 127
    {
        return Err("Invalid MIDI key/velocity mapping".into());
    }
    Ok(())
}
fn validate_region(region: &Region) -> Result<(), String> {
    validate_mapping_bounds(region)?;
    if region.name.len() > 1024
        || region.sample.len() > 4096
        || region.properties.len() > 128
        || region.loops.len() > 32
    {
        return Err("Region metadata exceeds display limits".into());
    }
    if let Some(EmbeddedSample::Archive { path }) = &region.embedded
        && (path.is_empty() || path.len() > 4096)
    {
        return Err("Archive member path exceeds display limits".into());
    }
    if region
        .properties
        .iter()
        .any(|(key, value)| key.len() > 128 || value.len() > 4096)
    {
        return Err("Region attribute exceeds display limits".into());
    }
    Ok(())
}

fn metadata_bytes(region: &Region) -> usize {
    region.name.len()
        + region.sample.len()
        + match &region.embedded {
            Some(EmbeddedSample::Archive { path }) => path.len(),
            _ => 0,
        }
        + region
            .properties
            .iter()
            .map(|(key, value)| key.len() + value.len())
            .sum::<usize>()
}

/// Resolves a virtual sample/include name without allowing it to leave the resource root.
///
/// # Errors
/// Returns an error for invalid, absolute or escaping references.
pub fn local_reference(manifest: &str, reference: &str) -> Result<String, String> {
    let normalized = reference.replace('\\', "/");
    if normalized.starts_with('/') || normalized.contains('\0') || normalized.len() > 4096 {
        return Err("Invalid instrument resource path".into());
    }
    let mut parts: Vec<&str> = manifest
        .rsplit_once('/')
        .map(|(p, _)| p.split('/').collect())
        .unwrap_or_default();
    for part in normalized.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts
                    .pop()
                    .ok_or("Resource path leaves the instrument directory")?;
            }
            part if part.contains(':') => {
                return Err("Instrument resource paths must be relative".into());
            }
            part => parts.push(part),
        }
    }
    if parts.is_empty() {
        return Err("Empty instrument resource path".into());
    }
    Ok(parts.join("/"))
}

/// Parsed instruments and the retained sample archive, when present.
pub struct Mapping {
    /// Instruments and key/velocity regions.
    pub document: Document,
    /// Archive members are read on explicit request.
    pub archive: Option<archive::Archive>,
    /// Relative names and held identities of text included by this mapping.
    pub includes: Vec<(String, crate::file_source::FileSource)>,
}
/// Reads a bounded sample mapping without resolving or opening any samples.
///
/// # Errors
/// Rejects unsupported, malformed, oversized, changed or cancelled inputs.
pub fn read(path: &Path, token: &AtomicBool) -> Result<Mapping, String> {
    if token.load(Ordering::Relaxed) {
        return Err("Multisample opening cancelled".into());
    }
    let ext =
        crate::file_format::lowercase_extension(path).ok_or("Missing multisample extension")?;
    let mapping = match ext.as_ref() {
        "multisample" | "dslibrary" | "xrni" => {
            let (document, archive) = archive::read(path, token)?;
            Mapping {
                document,
                archive: Some(archive),
                includes: Vec::new(),
            }
        }
        "sfz" => {
            let text = sfz_source::read(path, token)?;
            Mapping {
                document: sfz::parse(text.output.as_bytes())?,
                archive: None,
                includes: text.includes,
            }
        }
        _ => Mapping {
            document: read_external(path, &ext, token)?,
            archive: None,
            includes: Vec::new(),
        },
    };
    Ok(mapping)
}

fn read_external(path: &Path, ext: &str, token: &AtomicBool) -> Result<Document, String> {
    if matches!(ext, "nki" | "exs") {
        nki::read(path, token)
    } else {
        let limit = match ext {
            "sf2" => 256 * 1024 * 1024,
            "dspreset" | "xml" => 4 * 1024 * 1024,
            _ => 64 * 1024 * 1024,
        };
        let bytes = crate::file_source::read_file_snapshot(path, limit)?;
        if token.load(Ordering::Relaxed) {
            return Err("Multisample opening cancelled".into());
        }
        match ext {
            "sf2" => sf2::parse(bytes.into()),
            "dspreset" | "xml" => xml::parse(
                &bytes,
                path.file_stem()
                    .and_then(|n| n.to_str())
                    .unwrap_or("Preset"),
            ),
            _ => Err("Unsupported multisample format".into()),
        }
    }
}
