use super::{Catalog, File, mesh, texture, wad};
use image::ImageFormat;
use little_clip_core::zip_content::{archive_file, entry};
use std::io::Cursor;

struct Resource {
    row: usize,
    name: String,
    ext: String,
    size: usize,
    cost: usize,
}

pub(super) fn read(file: &File, c: &mut Catalog<'_>) -> Result<(), String> {
    let mut zip = archive_file(file.try_clone().map_err(|e| e.to_string())?, 2 << 30)?;
    let (maps, images) = directory(&mut zip, c)?;
    for map in maps {
        c.check()?;
        if c.reserve(map.cost, true) {
            match entry(&mut zip, &map.name, map.size) {
                Ok(bytes) => map.preview(bytes, c),
                Err(_) => c.report.rows[map.row].detail += "\nUnreadable map entry",
            }
        }
    }
    for image in images {
        c.check()?;
        if c.reserve(image.cost, false)
            && let Some(format) = ImageFormat::from_extension(&image.ext)
            && let Ok(bytes) = entry(&mut zip, &image.name, image.size)
        {
            texture::add(c, image.row, &bytes, texture::Encoding::Image(format), None);
        }
    }
    Ok(())
}

impl Resource {
    fn preview(&self, bytes: Vec<u8>, c: &mut Catalog<'_>) {
        if self.ext == "wad" {
            if wad::read(&mut Cursor::new(bytes), c).is_err() {
                c.report.rows[self.row].detail += "\nEmbedded WAD incomplete or unsupported";
            }
            return;
        }
        let (format, plan) = if self.ext == "proc" {
            (
                "PROC · world surfaces",
                mesh::proc(self.row, &bytes, c.token),
            )
        } else {
            ("BSP · mesh faces", mesh::bsp(self.row, &bytes, c.token))
        };
        if let Some(plan) = plan.filter(|p| !p.edges.is_empty()) {
            c.plan(self.row, format, plan)
        } else {
            c.report.rows[self.row].detail += "\nNo supported geometry found";
        }
    }
}

fn directory(
    zip: &mut zip::ZipArchive<File>,
    c: &mut Catalog<'_>,
) -> Result<(Vec<Resource>, Vec<Resource>), String> {
    let mut maps = Vec::new();
    let mut images = Vec::new();
    for i in 0..zip.len() {
        c.check()?;
        let member = zip.by_index_raw(i).map_err(|e| e.to_string())?;
        if !member.is_file() {
            continue;
        }
        let name = member.name().map_err(|e| e.to_string())?.into_owned();
        let ext = name
            .rsplit_once('.')
            .map(|(_, v)| v.to_ascii_lowercase())
            .unwrap_or_default();
        let size = member.size();
        let row = c.report.rows.len();
        let detail = format!(
            "{} packed bytes · {size} unpacked bytes",
            member.compressed_size()
        );
        let kind = c.kind(&ext);
        if !c
            .report
            .row(&name, format!("{kind} · {size} bytes"), detail)
        {
            break;
        }
        let cost = member.compressed_size().max(size);
        if cost > 16 << 20 {
            if matches!(kind, "Map" | "Texture") {
                c.report.limited = true;
            }
            continue;
        }
        let item = Resource {
            row,
            name,
            ext,
            size: size as usize,
            cost: cost as usize,
        };
        match kind {
            "Map" | "WAD" if item.ext != "map" => maps.push(item),
            "Texture" => images.push(item),
            _ => (),
        }
    }

    Ok((maps, images))
}

impl Catalog<'_> {
    pub(super) fn kind(&mut self, ext: &str) -> &'static str {
        let (label, count) = match ext {
            "wad" => return "WAD",
            "bsp" | "proc" | "map" => ("Map", &mut self.map_files),
            "md2" | "md3" | "md5mesh" | "md5" | "ase" | "lwo" | "obj" | "iqm" | "mdc" => {
                ("Model", &mut self.models)
            }
            "wav" | "ogg" | "flac" | "mp3" | "opus" | "mid" | "mus" | "it" | "xm" | "s3m"
            | "mod" => ("Sound", &mut self.sounds),
            "png" | "jpg" | "jpeg" | "tga" | "dds" | "webp" => ("Texture", &mut self.textures),
            _ => return "Resource",
        };
        *count += 1;
        label
    }
}
