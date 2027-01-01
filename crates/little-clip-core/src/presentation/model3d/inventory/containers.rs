use super::*;

pub(super) fn read(
    kind: Format,
    file: &mut File,
    size: u64,
    cancel: &AtomicBool,
    out: &mut Inventory,
) -> Result<()> {
    if kind == Format::Scene(Scene::Blend) {
        return crate::blend_image::inventory(file, cancel, out).map_err(err);
    }
    let bytes = if kind == Format::Scene(Scene::Usdz) {
        let mut zip = zip_content::archive_file(file.try_clone().map_err(err)?, 1 << 30)?;
        let root = zip
            .file_names()
            .next()
            .and_then(|item| item.ok())
            .ok_or("Empty USD package")?
            .into_owned();
        zip_content::entry(&mut zip, &root, MAX_INDEX)?
    } else if size <= MAX_INDEX as u64 {
        read_held_snapshot(file, MAX_INDEX).map_err(err)?.0
    } else {
        return Ok(());
    };
    match kind {
        Format::Fbx => super::fbx::read(&bytes, cancel, out)?,
        Format::Scene(Scene::ThreeDs) => three_ds(&bytes, out)?,
        Format::Scene(Scene::Vrml) => vrml(&bytes, out)?,
        Format::Scene(Scene::Usd | Scene::Usdz | Scene::Usdc | Scene::Usda) => usd(&bytes, out)?,
        _ => {}
    }
    Ok(())
}

// IDs from https://github.com/assimp/assimp/blob/master/code/AssetLib/3DS/3DSHelper.h
fn three_ds(bytes: &[u8], out: &mut Inventory) -> Result<()> {
    if !bytes.starts_with(b"MM") {
        return Err("Missing 3DS main chunk".into());
    }
    let mut todo = vec![(bytes, 0)];
    let mut remaining = 65_536usize;
    while let Some((mut stream, depth)) = todo.pop() {
        if depth > 8 {
            return Err("Excessive 3DS nesting".into());
        }
        while !stream.is_empty() {
            if remaining == 0 {
                return Err("Excessive 3DS chunks".into());
            }
            remaining -= 1;
            let (head, tail) = stream.split_at_checked(6).ok_or("Truncated 3DS chunk")?;
            let id = u16::from_le_bytes([head[0], head[1]]);
            let size = u32::from_le_bytes(head[2..].try_into().unwrap()) as usize;
            let (data, next) = tail
                .split_at_checked(size.checked_sub(6).ok_or("Invalid 3DS chunk size")?)
                .ok_or("Invalid 3DS chunk")?;
            match id {
                0x4d4d | 0x3d3d | 0x4100 => todo.push((data, depth + 1)),
                0x4000 => {
                    let start = data
                        .iter()
                        .position(|b| *b == 0)
                        .ok_or("Missing 3DS object name")?
                        + 1;
                    todo.push((&data[start..], depth + 1));
                    *out.objects.get_or_insert(0) += 1;
                }
                0x4110 | 0x4120 => record_list(id, data, out)?,
                0xafff => *out.materials.get_or_insert(0) += 1,
                _ => {}
            }
            stream = next;
        }
    }
    Ok(())
}

fn record_list(id: u16, data: &[u8], out: &mut Inventory) -> Result<()> {
    let n = u16::from_le_bytes(
        data.get(..2)
            .ok_or("Missing 3DS count")?
            .try_into()
            .unwrap(),
    );
    let (field, width) = if id == 0x4110 {
        (&mut out.vertices, 12)
    } else {
        (&mut out.faces, 8)
    };
    if usize::from(n) * width > data.len() - 2 {
        return Err("Truncated 3DS records".into());
    }
    *field.get_or_insert(0) += u64::from(n);
    Ok(())
}

fn usd(bytes: &[u8], out: &mut Inventory) -> Result<()> {
    if bytes.starts_with(b"PXR-USDC") && bytes.len() >= 32 {
        out.version = format!("{}.{}.{}", bytes[8], bytes[9], bytes[10]);
    } else {
        let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
        let version = text
            .lines()
            .next()
            .and_then(|line| line.strip_prefix("#usda "))
            .ok_or("Unknown USD layer")?;
        out.version = version.chars().take(24).collect();
        out.first_material = super::super::materials::usd(text).map(Box::new);
        let mut objects = 0;
        let mut materials = 0;
        for line in text.lines() {
            if let Some((k, v)) = line.split_once('=') {
                match k.trim() {
                    "upAxis" => {
                        out.up = match v.trim().trim_matches('"') {
                            "Y" => "Y",
                            "Z" => "Z",
                            _ => "",
                        }
                    }
                    "metersPerUnit" => {
                        if let Some(scale) = v
                            .trim()
                            .parse::<f64>()
                            .ok()
                            .filter(|n| n.is_finite() && *n > 0.)
                        {
                            out.units = match scale {
                                1. => "m".into(),
                                0.01 => "cm".into(),
                                0.001 => "mm".into(),
                                0.0254 => "in".into(),
                                n => format!("{n} m"),
                            };
                        }
                    }
                    _ => {}
                }
            }
            let mut words = line.split_ascii_whitespace();
            if words.next() != Some("def") {
                continue;
            }
            match words.next() {
                Some("Material") => materials += 1,
                Some(
                    "Mesh" | "Points" | "Cylinder" | "Sphere" | "Cube" | "Capsule" | "Cone"
                    | "BasisCurves",
                ) => objects += 1,
                _ => {}
            }
        }
        out.objects = (objects > 0).then_some(objects);
        out.materials = (materials > 0).then_some(materials);
    }
    Ok(())
}

fn vrml(bytes: &[u8], out: &mut Inventory) -> Result<()> {
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    if !text.starts_with("#VRML") {
        return Err("Invalid VRML signature".into());
    }
    let mut last = "";
    for line in text.lines() {
        for token in line
            .split('#')
            .next()
            .unwrap_or_default()
            .split_ascii_whitespace()
        {
            if token.starts_with('{') {
                match last {
                    "Shape" => *out.objects.get_or_insert(0) += 1,
                    "Material" => *out.materials.get_or_insert(0) += 1,
                    _ => {}
                }
            }
            last = token;
        }
    }
    Ok(())
}
