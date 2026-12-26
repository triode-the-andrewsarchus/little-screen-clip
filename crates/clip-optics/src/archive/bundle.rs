//! Self-contained optical projects. The first, optional image is only a
//! preview. Other entries are typed inputs, never filenames or nested
//! projects. In particular the layout cannot request a filesystem read.
//! Integrity covers both the directory and the original samples.
use super::{
    Media,
    checked::{self, DIGEST, Format},
};
use crate::polarimetry::capture::{Encoding, Pixels, check_size};
use serde::{Deserialize, Serialize};
use std::{
    borrow::Cow,
    io::{Read, Write},
    sync::atomic::AtomicBool,
};

const FORMAT: Format = Format {
    signature: b"LSCBEN01",
    max_header: 16 * 1024,
};
pub const MAX_BYTES: usize = 1 << 30;
pub const MAX_LAYOUT: usize = 4 << 20;
pub const PREVIEW_EDGE: u32 = 448;

/// File order is fixed. A sorted directory permits at most one binding
/// for each input and always puts the preview before any large object.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Role {
    Preview,
    Layout,
    Photo,
    Camera,
    Angles,
    WavePhoto,
    Field,
    Detector,
    Mask,
    Relief,
    Materials,
    PhotoDepth,
}

impl Role {
    pub fn label(self) -> &'static str {
        match self {
            Self::Preview => "input preview",
            Self::Layout => "layout",
            Self::Photo => "shared photograph",
            Self::Camera => "camera source",
            Self::Angles => "light field",
            Self::WavePhoto => "wave photograph",
            Self::Field => "complex input",
            Self::Detector => "detector map",
            Self::Mask => "mask image",
            Self::Relief => "depth or normals",
            Self::Materials => "material map",
            Self::PhotoDepth => "photo depth and confidence",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Storage {
    Layout {
        bytes: usize,
    },
    Rgba {
        size: [u32; 2],
    },
    Native {
        size: [u32; 2],
        encoding: Encoding,
        linear: bool,
    },
    Optical {
        bytes: usize,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub role: Role,
    pub storage: Storage,
}

fn raster_bytes([w, h]: [u32; 2], role: Role) -> Result<usize, String> {
    let (edge, pixels) = match role {
        Role::Preview => (PREVIEW_EDGE, u64::from(PREVIEW_EDGE).pow(2)),
        Role::Mask => (16384, 16_777_216),
        Role::Photo | Role::Relief | Role::Materials => (16384, 48_000_000),
        _ => return Err("Unexpected raster in optical project.".into()),
    };
    let n = u64::from(w) * u64::from(h);
    if n == 0 || w.max(h) > edge || n > pixels {
        return Err(format!("Unsupported {} size · {w} × {h}.", role.label()));
    }
    Ok(n as usize * 4)
}

impl Entry {
    fn bytes(self) -> Result<usize, String> {
        match (self.role, self.storage) {
            (Role::Layout, Storage::Layout { bytes }) if (1..=MAX_LAYOUT).contains(&bytes) => {
                Ok(bytes)
            }
            (role, Storage::Rgba { size }) => raster_bytes(size, role),
            (Role::Camera | Role::WavePhoto, Storage::Native { size, encoding, .. }) => {
                check_size(size)?;
                Ok(size[0] as usize * size[1] as usize * encoding.stride())
            }
            (
                Role::Camera | Role::Angles | Role::Field | Role::Detector | Role::PhotoDepth,
                Storage::Optical { bytes },
            ) if (12..=MAX_BYTES).contains(&bytes) => Ok(bytes),
            _ => Err(format!(
                "Invalid {} type or size in optical project.",
                self.role.label()
            )),
        }
    }
}

#[derive(Serialize, Deserialize)]
struct Directory(Vec<Entry>);

impl Directory {
    fn length(&self, prefix: usize) -> Result<u64, String> {
        if !self.0.windows(2).all(|w| w[0].role < w[1].role)
            || !self.0.iter().any(|v| v.role == Role::Layout)
        {
            return Err("Missing layout, repeated input or unordered optical project.".into());
        }
        if self.0.iter().any(|v| v.role == Role::Angles)
            && !self
                .0
                .iter()
                .any(|v| v.role == Role::Camera && matches!(v.storage, Storage::Optical { .. }))
        {
            return Err("Angular views require a central Stokes map.".into());
        }
        let mut total = prefix as u64 + DIGEST;
        for entry in &self.0 {
            total += entry.bytes()? as u64;
        }
        if total > MAX_BYTES as u64 {
            return Err(
                "Optical projects are limited to 1 GiB. Save large inputs separately.".into(),
            );
        }
        Ok(total)
    }

    fn read(input: &mut impl Read, length: u64) -> Result<(Self, Vec<u8>), String> {
        let (dir, prefix) = FORMAT.parse::<Self>(input, length)?;
        if dir.length(prefix.len())? != length {
            return Err("Optical project size does not match its directory.".into());
        }
        Ok((dir, prefix))
    }
}

/// Read just the bounded directory. The reader is left at the first
/// section. A complete [decode] is required to verify the digest.
pub fn inspect(input: &mut impl Read, length: u64) -> Result<Vec<Entry>, String> {
    let (Directory(entries), _) = Directory::read(input, length)?;
    Ok(entries)
}

#[derive(Debug, PartialEq)]
pub enum Asset<'a> {
    Layout(Cow<'a, [u8]>),
    Rgba([u32; 2], Cow<'a, [u8]>),
    Native {
        size: [u32; 2],
        linear: bool,
        pixels: Pixels<'a>,
    },
    Optical(Cow<'a, [u8]>),
}

fn check_optical(role: Role, data: &[u8]) -> Result<(), String> {
    if role == Role::PhotoDepth {
        let plane = data.get(8..).ok_or("Missing depth reference size.")?;
        return crate::depth::Map::header(plane).map(|_| ());
    }
    let kind = super::unpack(data)?.0.media();
    match (role, kind) {
        (Role::Camera | Role::Detector, Media::Stokes)
        | (Role::Field, Media::Field)
        | (Role::Angles, Media::LightField) => Ok(()),
        _ => Err("Optical input and project role disagree.".into()),
    }
}

impl Asset<'_> {
    fn entry(&self, role: Role) -> Result<Entry, String> {
        let (storage, length) = match self {
            Self::Layout(raw) => (Storage::Layout { bytes: raw.len() }, raw.len()),
            Self::Rgba(size, raw) => (Storage::Rgba { size: *size }, raw.len()),
            Self::Native {
                size,
                linear,
                pixels,
            } => {
                let (encoding, n) = pixels.layout();
                (
                    Storage::Native {
                        size: *size,
                        encoding,
                        linear: *linear,
                    },
                    n,
                )
            }
            Self::Optical(raw) => {
                check_optical(role, raw)?;
                (Storage::Optical { bytes: raw.len() }, raw.len())
            }
        };
        let entry = Entry { role, storage };
        if entry.bytes()? != length {
            return Err(format!(
                "The {} has a different sample count.",
                role.label()
            ));
        }
        Ok(entry)
    }
}

/// Borrow native planes while writing. The caller supplies entries in [Role] order.
pub fn encode(
    output: &mut impl Write,
    assets: &[(Role, Asset<'_>)],
    cancel: &AtomicBool,
) -> Result<(), String> {
    let dir = Directory(
        assets
            .iter()
            .map(|(role, item)| item.entry(*role))
            .collect::<Result<_, _>>()?,
    );
    let prefix = FORMAT.prefix(&dir)?;
    dir.length(prefix.len())?;
    checked::write(output, &prefix, cancel, |put| {
        for (_, asset) in assets {
            match asset {
                Asset::Native { pixels, .. } => pixels.blocks(&mut *put)?,
                Asset::Layout(raw) | Asset::Rgba(_, raw) | Asset::Optical(raw) => put(raw)?,
            }
        }
        Ok(())
    })
}

impl Asset<'static> {
    fn read(reader: &mut checked::Reader<'_, impl Read>, entry: Entry) -> Result<Self, String> {
        let bytes = entry.bytes()?;
        if let Storage::Native {
            size,
            linear,
            encoding,
        } = entry.storage
        {
            return Ok(Self::Native {
                size,
                linear,
                pixels: Pixels::read(reader, encoding, bytes)?,
            });
        }
        let mut data = Vec::new();
        data.try_reserve_exact(bytes).map_err(|e| e.to_string())?;
        reader.read(bytes, |block| {
            data.extend_from_slice(block);
            Ok(())
        })?;
        match entry.storage {
            Storage::Layout { .. } => Ok(Self::Layout(data.into())),
            Storage::Rgba { size } => Ok(Self::Rgba(size, data.into())),
            Storage::Optical { .. } => {
                check_optical(entry.role, &data)?;
                Ok(Self::Optical(data.into()))
            }
            Storage::Native { .. } => unreachable!(),
        }
    }
}

/// Decode one asset at a time. Stage results until the final checksum
/// succeeds. Hosts validate their own layout and optical samples.
pub fn decode(
    input: &mut impl Read,
    length: u64,
    cancel: &AtomicBool,
    mut receive: impl FnMut(Role, Asset<'static>) -> Result<(), String>,
) -> Result<(), String> {
    let (dir, prefix) = Directory::read(input, length)?;
    let mut reader = checked::Reader::new(input, &prefix, cancel)?;
    for entry in dir.0 {
        receive(entry.role, Asset::read(&mut reader, entry)?)?;
    }
    reader.finish()
}

#[cfg(test)]
mod tests;
