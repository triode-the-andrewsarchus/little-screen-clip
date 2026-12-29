//! Inspect package metadata in memory. ZIP member names are display strings,
//! never filesystem paths. Only known metadata, icons and one pack layer open.
use super::*;
use little_clip_core::{
    ImageThumbnail,
    zip_content::{archive, archive_file, entry},
};
use serde_json::Value;
use std::{collections::BTreeMap, io::Seek};
use zip::ZipArchive;

struct Package<'a> {
    cancel: &'a AtomicBool,
    report: Report,
    image: Option<ImageThumbnail>,
    icon_rank: u8,
    inventory: BTreeMap<String, u64>,
    opened: usize,
    expanded: usize,
    metadata: usize,
}

pub(super) fn read(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
    let mut zip = archive_file(file.try_clone().map_err(|e| e.to_string())?, 1 << 30)?;
    let kind = match ext {
        "mcpack" => "pack",
        "mcaddon" => "add-on",
        "mctemplate" => "template",
        _ => "world",
    };
    let mut p = Package {
        cancel,
        report: Report::new(format!("Bedrock · {kind}")),
        image: None,
        icon_rank: 0,
        inventory: BTreeMap::new(),
        opened: 0,
        expanded: 0,
        metadata: 0,
    };
    p.scan(&mut zip, "")?;
    if p.metadata == 0 {
        return Err("No readable Bedrock metadata".into());
    }
    let first = p.report.rows.len();
    p.report.summary = format!(
        "{} archive entries · {} metadata files",
        p.inventory.len(),
        p.metadata
    );
    for (name, size) in p.inventory {
        if !p.report.row(
            &name,
            format!("{size} bytes"),
            format!("{name}\n{size} bytes uncompressed"),
        ) {
            break;
        }
    }
    super::super::graph::file_tree(&mut p.report, first);
    Ok(Inspection {
        report: p.report,
        image: p.image,
    })
}

impl Package<'_> {
    fn scan<R: Read + Seek>(
        &mut self,
        zip: &mut ZipArchive<R>,
        prefix: &str,
    ) -> Result<(), String> {
        for index in 0..zip.len() {
            check(self.cancel)?;
            if self.inventory.len() >= 8192 || self.expanded >= 32 << 20 {
                self.report.limited = true;
                break;
            }
            let member = zip.by_index_raw(index).map_err(|e| e.to_string())?;
            let name = member.name().map_err(|e| e.to_string())?.into_owned();
            let size = member.size();
            let cost = size.max(member.compressed_size());
            drop(member);
            if name.len() + prefix.len() > 512 {
                self.report.limited = true;
                continue;
            }
            let path = format!("{prefix}{name}");
            self.inventory.insert(path.clone(), size);
            let leaf = name
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .to_ascii_lowercase();
            let limit = match leaf.as_str() {
                "levelname.txt" => 4096,
                "manifest.json" => 1 << 20,
                "level.dat" => 4 << 20,
                "world_icon.jpeg" | "world_icon.jpg" | "pack_icon.png" => 4 << 20,
                _ if prefix.is_empty() && leaf.ends_with(".mcpack") => 16 << 20,
                _ => continue,
            };
            if self.opened >= 64
                || cost > limit as u64
                || cost > (32usize << 20).saturating_sub(self.expanded) as u64
            {
                self.report.limited = true;
                continue;
            }
            self.opened += 1;
            self.expanded += cost as usize;
            let parsed = entry(zip, &name, limit).and_then(|data| {
                self.expanded += data.len().saturating_sub(cost as usize);
                self.inspect(&path, &leaf, &data)
            });
            if let Err(message) = parsed {
                self.report.limited = true;
                self.report.row(&path, "Metadata unavailable", message);
            }
        }
        Ok(())
    }

    fn inspect(&mut self, path: &str, leaf: &str, data: &[u8]) -> Result<(), String> {
        match leaf {
            "manifest.json" => self.manifest(path, data)?,
            "levelname.txt" => {
                let name = std::str::from_utf8(data).map_err(|e| e.to_string())?.trim();
                self.report.row("World name", name, path);
                self.metadata += 1;
            }
            "level.dat" => {
                let root = nbt::parse(data, self.cancel)?;
                let summary = nbt::metadata(&root);
                self.report
                    .row("World settings", &summary, format!("{path}\n{summary}"));
                self.metadata += 1;
            }
            name if name.ends_with(".mcpack") => {
                self.scan(&mut archive(data)?, &format!("{path}/"))?
            }
            _ => {
                let rank = if leaf == "pack_icon.png" { 1 } else { 2 };
                if rank > self.icon_rank {
                    let icon =
                        ImageThumbnail::generate(data, 512, 512).ok_or("Invalid package icon")?;
                    self.image = Some(icon);
                    self.icon_rank = rank;
                }
            }
        }
        Ok(())
    }

    fn manifest(&mut self, path: &str, data: &[u8]) -> Result<(), String> {
        let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
        let doc: Value = serde_json::from_slice(data).map_err(|e| e.to_string())?;
        let header = doc["header"]
            .as_object()
            .ok_or("Missing Bedrock manifest header")?;
        let name = header
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("Untitled pack");
        self.report.row(
            name,
            "Manifest",
            format!("{path}\n{}", String::from_utf8_lossy(data)),
        );
        for key in ["uuid", "description", "version", "min_engine_version"] {
            if let Some(v) = header.get(key) {
                let value = v
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| v.to_string());
                self.report.row(key, &value, format!("{path}\n{value}"));
            }
        }
        if let Some(modules) = doc["modules"].as_array() {
            for module in modules {
                if !self.report.row(
                    "Module",
                    module["type"].as_str().unwrap_or("Unknown"),
                    module.to_string(),
                ) {
                    break;
                }
            }
        }
        self.metadata += 1;
        Ok(())
    }
}
