//! Read package metadata without unpacking, executing or following any member.
//! The central directory supplies sizes. Only manifests and icon candidates
//! need local headers or decompression.
mod android;
mod manifests;
#[cfg(test)]
mod tests;
mod windows;

use super::{File, ImageThumbnail, Package, icon};
use little_clip_core::zip_content;
use std::{
    collections::BTreeMap,
    os::unix::fs::FileExt,
    sync::atomic::{AtomicBool, Ordering},
};

type Result<T> = std::result::Result<T, String>;

pub(super) fn read(
    file: &File,
    ext: &str,
    cancel: &AtomicBool,
) -> Result<(Package, Option<ImageThumbnail>)> {
    let prefix = if ext == "crx" { crx_prefix(file)? } else { 0 };
    let archive =
        zip_content::package_archive(file.try_clone().map_err(|e| e.to_string())?, prefix)?;
    let mut package = Package::default();
    let mut data = Contents::catalog(
        archive,
        &mut package,
        matches!(ext, "appx" | "msix"),
        cancel,
    )?;
    let candidates = match ext {
        "apk" => android::read(&mut data, &mut package)?,
        "xpi" | "crx" => manifests::extension(&mut data, &mut package)?,
        "appx" | "msix" => windows::read(&mut data, &mut package)?,
        _ => manifests::java(&mut data, &mut package, ext)?,
    };
    let image = data.icon(&mut package, candidates, cancel)?;
    if package.fields.is_empty() {
        return Err("Missing package metadata".into());
    }
    Ok((package, image))
}

fn crx_prefix(file: &File) -> Result<u64> {
    let mut header = [0u8; 16];
    file.read_exact_at(&mut header, 0)
        .map_err(|_| "Truncated CRX header")?;
    if !header.starts_with(b"Cr24") {
        return Err("Unrecognized CRX header".into());
    }
    let length = u32::from_le_bytes(header[8..12].try_into().unwrap());
    match u32::from_le_bytes(header[4..8].try_into().unwrap()) {
        2 => Ok(16
            + u64::from(length)
            + u64::from(u32::from_le_bytes(header[12..16].try_into().unwrap()))),
        3 => Ok(12 + u64::from(length)),
        _ => Err("Unrecognized CRX version".into()),
    }
}

impl Package {
    fn field(&mut self, key: &str, value: &str) {
        if value.is_empty() {
            return;
        }
        if self.fields.len() >= 384 {
            self.limited = true;
            return;
        }
        let clipped: String = value.chars().take(2048).collect();
        self.limited |= clipped.len() < value.len();
        self.fields.push((key.chars().take(64).collect(), clipped));
    }
}

#[derive(Default)]
struct Inventory {
    files: BTreeMap<String, (&'static str, u64)>,
    name_bytes: usize,
    limited: bool,
}

impl Inventory {
    fn add(&mut self, path: &str, directory: bool, size: u64) -> Option<String> {
        if self.name_bytes >= 1 << 20
            || self.files.len() >= 10_000
            || path.len() > 512
            || size > 1 << 46
            || path.chars().any(char::is_control)
        {
            self.limited = true;
            return None;
        }
        let parts: Vec<_> = path
            .split('/')
            .filter(|s| !matches!(*s, "" | "."))
            .collect();
        if parts.len() > 32 || parts.contains(&"..") {
            self.limited = true;
            return None;
        }
        let name = parts.join("/");
        if name.is_empty() || self.files.contains_key(&name) {
            return None;
        }
        let kind = if directory { "Directory" } else { "File" };
        let size = if directory { 0 } else { size };
        self.name_bytes += name.len();
        self.files.insert(name.clone(), (kind, size));
        for (end, _) in name.match_indices('/') {
            let parent = &name[..end];
            let (kind, total) = self.files.entry(parent.into()).or_insert_with(|| {
                self.name_bytes += parent.len();
                ("Directory", 0)
            });
            if *kind == "Directory" {
                *total += size;
            }
        }
        Some(name)
    }
}

struct Contents {
    archive: zip::ZipArchive<File>,
    names: BTreeMap<String, usize>,
}

impl Contents {
    fn catalog(
        archive: zip::ZipArchive<File>,
        package: &mut Package,
        windows: bool,
        cancel: &AtomicBool,
    ) -> Result<Self> {
        let mut names = BTreeMap::new();
        let mut required = BTreeMap::new();
        let mut inventory = Inventory::default();
        let index = archive.metadata();
        for i in 0..index.len() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Preview cancelled".into());
            }
            let entry = index.entry(i).map_err(|e| e.to_string())?;
            let mut path = entry.name().map_err(|e| e.to_string())?;
            // Exact manifest paths remain available after the display budget is exhausted.
            if windows {
                if path.eq_ignore_ascii_case("AppxManifest.xml")
                    && required.insert("AppxManifest.xml", i).is_some()
                {
                    return Err("Duplicate or ambiguous AppxManifest.xml".into());
                }
                if path.eq_ignore_ascii_case("AppxSignature.p7x") {
                    required.insert("AppxSignature.p7x", i);
                }
                if path.contains('\\') {
                    path = path.replace('\\', "/").into();
                }
            } else if let Some(name) = [
                "META-INF/MANIFEST.MF",
                "AndroidManifest.xml",
                "manifest.json",
            ]
            .into_iter()
            .find(|s| path == *s)
            {
                required.insert(name, i);
            }
            if let Some(name) = inventory.add(&path, entry.is_dir(), entry.size()) {
                names.insert(name, i);
            }
        }
        if windows && !required.contains_key("AppxManifest.xml") {
            return Err("Missing AppxManifest.xml".into());
        }
        names.extend(required.into_iter().map(|(k, i)| (k.to_owned(), i)));
        package.files = inventory
            .files
            .into_iter()
            .map(|(name, (kind, size))| (name, kind.into(), size))
            .collect();
        package.limited = inventory.limited;
        Ok(Self { archive, names })
    }

    fn member(&mut self, name: &str) -> Result<Vec<u8>> {
        let i = *self
            .names
            .get(name)
            .ok_or_else(|| format!("Missing {name}"))?;
        let index = self.archive.metadata();
        let entry = index.entry(i).map_err(|e| e.to_string())?;
        if !entry.is_file() || entry.size() > 2 << 20 || entry.compressed_size() > 4 << 20 {
            return Err("Invalid or oversized package metadata".into());
        }
        zip_content::entry(
            &mut self.archive,
            &entry.name().map_err(|e| e.to_string())?,
            2 << 20,
        )
    }

    fn icon(
        &mut self,
        package: &mut Package,
        candidates: Vec<String>,
        cancel: &AtomicBool,
    ) -> Result<Option<ImageThumbnail>> {
        for candidate in candidates.iter().take(12) {
            if cancel.load(Ordering::Relaxed) {
                return Err("Preview cancelled".into());
            }
            let path = candidate.trim_start_matches('/');
            if !self.names.contains_key(path)
                || !matches!(
                    path.rsplit('.')
                        .next()
                        .map(str::to_ascii_lowercase)
                        .as_deref(),
                    Some("png" | "webp")
                )
            {
                continue;
            }
            if let Some(image) = self.member(path).ok().and_then(|bytes| icon(&bytes)) {
                package.field("Icon candidate", path);
                return Ok(Some(image));
            }
            // Optional artwork may be damaged independently of the manifest.
            package.limited = true;
        }
        Ok(None)
    }
}

fn xml_text(data: &[u8]) -> Result<std::borrow::Cow<'_, str>> {
    let (encoding, skip) = encoding_rs::Encoding::for_bom(data).unwrap_or((encoding_rs::UTF_8, 0));
    encoding
        .decode_without_bom_handling_and_without_replacement(&data[skip..])
        .ok_or_else(|| "Invalid XML encoding".into())
}
