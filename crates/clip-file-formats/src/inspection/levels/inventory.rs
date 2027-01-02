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
    pub minecraft: Minecraft,
    pub engine: String,
    pub map: MapDetails,
}

#[derive(Default)]
pub struct MapDetails {
    pub shader: String,
    pub surface: String,
    pub brushes: Option<usize>,
    pub lightmap_scale: Option<u32>,
    pub baked: Option<bool>,
    pub hulls: Option<usize>,
    pub solids: Option<usize>,
}

#[derive(Default)]
pub struct Minecraft {
    pub seed: Option<i64>,
    pub mode: String,
    pub generator: String,
    pub dimensions: String,
    pub blocks: Option<usize>,
    pub palette: Option<usize>,
    pub block_entities: Option<usize>,
    pub pack_uuid: String,
    pub pack_version: String,
    pub min_engine: String,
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
        "vmf" | "bsp" | "vmt" => valve::inventory(file, ext, cancel),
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
    if !cancel.load(Ordering::Relaxed)
        && let Some(data) = single_manifest(zip)
        && let Ok(manifest) = serde_json::from_slice::<serde_json::Value>(&data)
    {
        let header = &manifest["header"];
        if props.title.is_empty() {
            props.title = header["name"].as_str().unwrap_or_default().into();
        }
        props.minecraft.pack_uuid = header["uuid"].as_str().unwrap_or_default().into();
        props.minecraft.pack_version = version(&header["version"]).unwrap_or_default();
        props.minecraft.min_engine = version(&header["min_engine_version"]).unwrap_or_default();
        if props.version.is_empty() {
            props.version.clone_from(&props.minecraft.pack_version);
        }
    }
}

// A bundle may contain several unrelated packs. Do not attribute one
// pack's UUID and compatibility requirements to the entire bundle.
fn single_manifest(zip: &mut zip::ZipArchive<File>) -> Option<Vec<u8>> {
    use little_clip_core::zip_content::{archive, entry};
    if zip.index_for_name("manifest.json").is_some() {
        return entry(zip, "manifest.json", 256 << 10).ok();
    }
    let mut candidate = None;
    for path in zip.file_names() {
        let path = path.ok()?;
        if path.to_ascii_lowercase().ends_with(".mcpack") || path.ends_with("/manifest.json") {
            if candidate.is_some() || path.len() > 512 {
                return None;
            }
            candidate = Some(path.into_owned());
        }
    }
    let name = candidate?;
    if name.ends_with("/manifest.json") {
        return entry(zip, &name, 256 << 10).ok();
    }
    let index = zip.index_for_name(&name)?;
    if zip.by_index_raw(index).ok()?.compressed_size() > 4 << 20 {
        return None;
    }
    let data = entry(zip, &name, 4 << 20).ok()?;
    let mut pack = archive(&data).ok()?;
    entry(&mut pack, "manifest.json", 256 << 10).ok()
}

fn version(value: &serde_json::Value) -> Option<String> {
    if let Some(v) = value.as_str() {
        return Some(v.to_owned());
    }
    let parts = value.as_array()?;
    if !(1..=4).contains(&parts.len()) {
        return None;
    }
    Some(
        parts
            .iter()
            .map(|n| Some(n.as_u64()?.to_string()))
            .collect::<Option<Vec<_>>>()?
            .join("."),
    )
}
