//! Level headers and resource directories, independent of texture decoding,
//! terrain rasterization and plan generation.
use super::*;
use crate::inspection::{bytes, voxel};

#[derive(Default)]
pub struct Properties {
    pub format: &'static str,
    pub title: String,
    pub version: String,
    pub resources: Option<usize>,
    pub entities: Option<usize>,
    pub vertices: Option<usize>,
    pub faces: Option<usize>,
    pub shape: Option<[usize; 3]>,
    pub regions: Option<usize>,
    pub spawn: [Option<i32>; 2],
    pub chunks: Option<usize>,
    pub maps: Option<usize>,
    pub unpacked: Option<u64>,
}

pub fn inventory(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Properties, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Game metadata cancelled".into());
    }
    match ext {
        "mcr" | "mca" | "dat" | "dat_old" | "nbt" | "schem" | "schematic" | "litematic" => {
            voxel::inventory(file, ext, cancel)
        }
        "pk3" | "pk4" | "mcworld" | "mctemplate" | "mcpack" | "mcaddon" => {
            package(file, ext, cancel)
        }
        "vmf" | "bsp" | "vmt" => valve::inventory(file, ext),
        "wad" => wad::inventory(file, cancel),
        "vpk" => vpk::inventory(file, cancel),
        "tscn" | "tres" | "godot" => godot(&bytes(file, 4 << 20)?, ext),
        _ => Err("Unknown game file".into()),
    }
}

fn godot(data: &[u8], ext: &str) -> Result<Properties, String> {
    let text = std::str::from_utf8(data).map_err(|e| e.to_string())?;
    let mut props = Properties {
        format: "Godot",
        ..Default::default()
    };
    let mut resources = 0;
    let mut nodes = 0;
    for line in text.lines().map(str::trim) {
        if let Some(key) = line
            .strip_prefix('[')
            .and_then(|s| s.split([' ', ']']).next())
        {
            if key == "node" {
                nodes += 1
            }
            if matches!(key, "sub_resource" | "ext_resource" | "resource") {
                resources += 1
            }
        }
        if ext == "godot" {
            if let Some(version) = line.strip_prefix("config_version=") {
                props.version = version.trim().to_string();
            }
            if let Some((_, value)) = line.split_once('=') {
                resources += value.matches("\"res://").count();
            }
        }
        if let Some(name) = line.strip_prefix("config/name=") {
            props.title = name.trim_matches('"').to_string()
        }
    }
    props.entities = (ext == "tscn").then_some(nodes);
    props.resources = Some(resources);
    Ok(props)
}

fn package(file: &File, ext: &str, cancel: &AtomicBool) -> Result<Properties, String> {
    use little_clip_core::zip_content;
    let mut zip = zip_content::archive_file(file.try_clone().map_err(|e| e.to_string())?, 1 << 30)?;
    let bedrock = ext.starts_with("mc");
    let mut props = Properties {
        format: if bedrock { "Bedrock" } else { "id Tech" },
        ..Default::default()
    };
    let mut files = 0;
    let mut total = 0u64;
    let mut maps = 0;
    for i in 0..zip.len() {
        if cancel.load(Ordering::Relaxed) {
            return Err("Game inventory cancelled".into());
        }
        let item = zip.by_index_raw(i).map_err(|e| e.to_string())?;
        if item.is_dir() {
            continue;
        }
        files += 1;
        total = total
            .checked_add(item.size())
            .ok_or("Game package size overflow")?;
        if item
            .name()
            .map_err(|e| e.to_string())?
            .to_ascii_lowercase()
            .ends_with(".bsp")
        {
            maps += 1
        }
    }
    props.resources = Some(files);
    props.unpacked = Some(total);
    if bedrock {
        bedrock_metadata(&mut zip, &mut props, cancel)
    } else {
        props.maps = Some(maps)
    }
    Ok(props)
}

fn bedrock_metadata(zip: &mut zip::ZipArchive<File>, props: &mut Properties, cancel: &AtomicBool) {
    use little_clip_core::zip_content::entry;
    if let Ok(data) = entry(zip, "level.dat", 1 << 20) {
        let _ = voxel::metadata(&data, props, cancel);
    }
    if let Ok(data) = entry(zip, "levelname.txt", 4096) {
        props.title = String::from_utf8_lossy(&data).trim().into();
    }
    if let Ok(data) = entry(zip, "manifest.json", 256 << 10)
        && let Ok(manifest) = serde_json::from_slice::<serde_json::Value>(&data)
    {
        let header = &manifest["header"];
        if props.title.is_empty() {
            props.title = header["name"].as_str().unwrap_or_default().into()
        }
        if let Some(items) = header["version"].as_array() {
            props.version = items
                .iter()
                .take(4)
                .filter_map(|n| n.as_u64())
                .map(|n| n.to_string())
                .collect::<Vec<_>>()
                .join(".")
        }
    }
}
