//! Small contact sheets of Wavefront material specimens and their texture maps.
use super::*;
use files::material_strip::Request;

pub(in crate::file_manager::canvas) fn specimens(
    file: &mut File,
    name: &Path,
    edge: u32,
    cancel: &AtomicBool,
    mut open: impl FnMut(&str) -> Option<File>,
) -> Option<ColorImage> {
    if file.metadata().ok()?.len() > 2 * 1024 * 1024 {
        return None;
    }
    let dir = tempfile::tempdir().ok()?;
    let path = dir.path().join(name.file_name()?);
    copy_source(file, &path, cancel)?;
    let data = Request::Library(path).load(cancel);
    let materials = data.materials()?;
    let mut samples = Vec::new();
    for material in materials.iter().take(4) {
        if samples.len() == 4 || cancel.load(Ordering::Relaxed) {
            break;
        }
        let sphere = Request::Sphere {
            material: material.clone(),
            edge,
        }
        .load(cancel)
        .image?;
        samples.push(sphere);
        for texture in &material.textures {
            if samples.len() == 4 || cancel.load(Ordering::Relaxed) {
                break;
            }
            if let Some(path) = texture.relative_path()
                && let Some(image) = texture_image(&name.parent()?.join(path), edge, &mut open)
            {
                samples.push(image);
            }
        }
    }
    let columns = samples.len().clamp(1, 2) as u32;
    let rows = (samples.len() as u32).div_ceil(columns);
    let size = edge / columns;
    let mut sheet = image::RgbaImage::new(columns * size, rows * size);
    for (i, sample) in samples.into_iter().enumerate() {
        let rgba =
            image::RgbaImage::from_raw(sample.width, sample.height, sample.premultiplied_rgba)?;
        let art = image::DynamicImage::ImageRgba8(rgba)
            .thumbnail(size, size)
            .into_rgba8();
        let x = (i as u32 % columns) * size + (size - art.width()) / 2;
        let y = (i as u32 / columns) * size + (size - art.height()) / 2;
        image::imageops::replace(&mut sheet, &art, i64::from(x), i64::from(y));
    }
    (rows != 0 && !cancel.load(Ordering::Relaxed)).then(|| {
        ColorImage::from_rgba_premultiplied(
            [sheet.width() as usize, sheet.height() as usize],
            &sheet,
        )
    })
}

fn texture_image(
    path: &Path,
    edge: u32,
    open: &mut impl FnMut(&str) -> Option<File>,
) -> Option<ImageThumbnail> {
    if !little_clip_core::item::is_image_path(path) {
        return None;
    }
    let file = open(path.to_str()?)?;
    let held = std::path::PathBuf::from(format!("/proc/self/fd/{}", file.as_raw_fd()));
    let bytes = crate::file_source::read_file_snapshot(&held, 16 * 1024 * 1024).ok()?;
    let mime = little_clip_core::item::guess_image_mime(path);
    ImageThumbnail::generate_with_limits(
        &bytes,
        Some(&mime),
        edge,
        edge,
        little_clip_core::item::raster_preview_limits(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn specimen_resolves_subdirectories_and_ignores_escape_paths() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tile.mtl");
        std::fs::write(
            &path,
            "newmtl sea\nKd 0.2 0.4 0.7\nmap_Kd tex/sea.png\nmap_Ks ../outside.png\n",
        )
        .unwrap();
        let art = dir.path().join("sea.png");
        image::RgbImage::from_pixel(4, 4, image::Rgb([255, 0, 0]))
            .save(&art)
            .unwrap();
        let image = specimens(
            &mut File::open(&path).unwrap(),
            Path::new("models/tile.mtl"),
            128,
            &AtomicBool::new(false),
            |name| {
                assert_eq!(name, "models/tex/sea.png");
                File::open(&art).ok()
            },
        )
        .unwrap();
        assert_eq!(image.resolution(), [128, 64]);
        assert_eq!(image[(96, 32)], egui::Color32::RED);
    }
}
