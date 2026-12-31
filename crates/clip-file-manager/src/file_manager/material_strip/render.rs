use super::{Library, Material, Request};
use crate::{file_manager::media::PreviewData, icons::Icon};
use little_clip_core::{ImageThumbnail, eda::CompanionScope};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Use the same bounded library and sphere jobs for the strip and the
/// first tab of the full viewer. A failed probe leaves the editor available.
pub(in crate::file_manager) fn inspect(
    path: &std::path::Path,
    scope: CompanionScope,
    token: &AtomicBool,
) -> Option<PreviewData> {
    let mut data = library(path, scope, token).ok()?;
    let count = data.materials()?.len();
    if count == 0 {
        return None;
    }
    data.detail = format!(
        "Wavefront materials · {}",
        path.file_name()?.to_string_lossy()
    );
    if matches!(scope, CompanionScope::SourceOnly) {
        data.text = "Source only · external textures omitted".into();
    }
    Some(data)
}

fn library(
    path: &std::path::Path,
    scope: CompanionScope,
    token: &AtomicBool,
) -> Result<PreviewData, String> {
    use little_clip_core::model3d::materials;
    let (file, source) = crate::file_source::ReadCheck::default().open(path, None, token)?;
    let local_path = matches!(scope, CompanionScope::Local).then_some(path);
    let materials = materials::read(&file, local_path)?;
    source.check_file(&file)?;
    source.check()?;
    if token.load(Ordering::Relaxed) {
        return Err("Preview cancelled".into());
    }
    let library: Library = Arc::new(materials.into_iter().map(Arc::new).collect());
    let mut data = PreviewData::new(
        String::new(),
        format!("{} materials", library.len()),
        Icon::Palette,
    );
    data.payload = crate::file_manager::media::PreviewPayload::Materials(library);
    Ok(data)
}

impl Request {
    pub(in crate::file_manager) fn load(self, token: &AtomicBool) -> PreviewData {
        let mut data = PreviewData::new(String::new(), String::new(), Icon::Palette);
        match self {
            Self::Library(path) => match library(&path, CompanionScope::Local, token) {
                Ok(data) => return data,
                Err(error) => data.detail = error,
            },
            Self::Sphere { material, edge } => {
                let (detail, missing) = details(&material);
                data.detail = detail;
                if missing > 0 {
                    data.text = format!("{missing} missing texture references");
                }
                data.image = sphere(&material, edge, token);
            }
        }
        data
    }
}

fn details(material: &Material) -> (String, usize) {
    let diffuse = super::hex(material.diffuse);
    let specular = super::hex(material.specular);
    let mut details = format!(
        "{}\nDiffuse {diffuse} · Specular {specular}\nShininess {:.0} · Opacity {:.0}% · IOR {:.2}",
        material.name.chars().take(60).collect::<String>(),
        material.shininess,
        material.opacity * 100.0,
        material.optical_density,
    );
    let mut missing = 0;
    for texture in &material.textures {
        let status = if texture.available() {
            ""
        } else {
            missing += 1;
            " (missing)"
        };
        details.push_str(&format!(
            "\n{}: {}{status}",
            texture.kind,
            texture.name.chars().take(48).collect::<String>()
        ));
    }
    (details, missing)
}

fn sphere(material: &Material, edge: u32, token: &AtomicBool) -> Option<ImageThumbnail> {
    let edge = edge.clamp(32, 768);
    let mut pixels = vec![0; edge as usize * edge as usize * 4];
    for y in 0..edge {
        if token.load(Ordering::Relaxed) {
            return None;
        }
        let ny = 1.0 - (y as f32 + 0.5) / edge as f32 * 2.0;
        for x in 0..edge {
            let nx = (x as f32 + 0.5) / edge as f32 * 2.0 - 1.0;
            let radius = nx * nx + ny * ny;
            let checker = if ((x * 12 / edge) + (y * 12 / edge)).is_multiple_of(2) {
                0.24
            } else {
                0.30
            };
            let mut rgb = [checker; 3];
            if radius < 0.90 * 0.90 {
                let nx = nx / 0.90;
                let ny = ny / 0.90;
                let nz = (1.0 - nx * nx - ny * ny).max(0.0).sqrt();
                let diffuse = (-nx * 0.45 + ny * 0.65 + nz * 0.61).max(0.0);
                let highlight = (-nx * 0.25 + ny * 0.36 + nz * 0.90)
                    .clamp(0.0, 1.0)
                    .powf(material.shininess.max(1.0));
                for (channel, component) in rgb.iter_mut().enumerate() {
                    let lit = (material.diffuse[channel] * (0.18 + 0.74 * diffuse)
                        + material.specular[channel] * highlight * 0.85)
                        .clamp(0.0, 1.0);
                    (*component) = lit * material.opacity + checker * (1.0 - material.opacity);
                }
            }
            let offset = ((y * edge + x) * 4) as usize;
            pixels[offset..offset + 3].copy_from_slice(&rgb.map(|value| (value * 255.0) as u8));
            pixels[offset + 3] = 255;
        }
    }
    Some(ImageThumbnail {
        width: edge,
        height: edge,
        premultiplied_rgba: pixels,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scoped_overview_keeps_colors_without_probing_restricted_siblings() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("colors.mtl");
        std::fs::write(&path, "newmtl sky\nKd 0.1 0.5 1.0\nmap_Kd tile.png\n").unwrap();
        let read = |scope| {
            inspect(&path, scope, &false.into())
                .unwrap()
                .materials()
                .unwrap()[0]
                .clone()
        };
        let local = read(CompanionScope::Local);
        let scoped = read(CompanionScope::SourceOnly);
        assert_eq!(details(&local).1, 1);
        assert_eq!(local.diffuse, scoped.diffuse);
        assert!(details(&scoped).0.contains("#1A80FF"));
        assert!(scoped.textures.is_empty());
    }
}
