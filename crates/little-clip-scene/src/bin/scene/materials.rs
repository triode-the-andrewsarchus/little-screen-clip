use super::Header;
use image::{ImageDecoder, ImageReader, RgbaImage, imageops};
use little_clip_core::model3d::Atlas;
use std::{
    collections::HashMap,
    path::{Component, Path, PathBuf},
};

pub(crate) struct Material {
    pub color: [f32; 3],
    pub tile: Option<[u32; 2]>,
}

#[derive(Default)]
pub(crate) struct Maps {
    tiles: HashMap<String, [u32; 2]>,
    pub image: Option<RgbaImage>,
    pub coords: Vec<[f32; 6]>,
}

impl Maps {
    pub fn tile(&mut self, header: &mut Header, source: &str) -> Option<[u32; 2]> {
        self.tile_from(header, source, || picture(source))
    }

    pub fn tile_from(
        &mut self,
        header: &mut Header,
        source: &str,
        load: impl FnOnce() -> Option<RgbaImage>,
    ) -> Option<[u32; 2]> {
        if let Some(tile) = self.tiles.get(source) {
            return Some(*tile);
        }
        let slot = self.tiles.len() as u32;
        if slot >= 16 {
            return None;
        }
        let Some(image) = load() else {
            header.detail("Unavailable texture", source);
            return None;
        };
        let grid = self.image.get_or_insert_with(|| {
            RgbaImage::from_pixel(
                Atlas::EDGE as u32,
                Atlas::EDGE as u32,
                image::Rgba([255; 4]),
            )
        });
        // Four by four tiles with the same two-pixel gutter as the USD importer.
        let tile = [slot % 4 * 256 + 2, slot / 4 * 256 + 2];
        imageops::replace(grid, &image, tile[0].into(), tile[1].into());
        self.tiles.insert(source.into(), tile);
        header.detail(
            "Diffuse map",
            source.strip_prefix("/asset/").unwrap_or(source),
        );
        Some(tile)
    }

    pub fn color(&mut self, material: &Material, uv: Option<[[f32; 2]; 3]>) -> [f32; 3] {
        let Some(image) = &self.image else {
            return material.color;
        };
        let (Some(tile), Some(uv)) = (material.tile, uv) else {
            self.coords.push([0.; 6]);
            return material.color;
        };
        // Wrap an entire face together. Clipping each vertex modulo one
        // would collapse faces that touch the far edge of a texture.
        let mut coords = [0.; 6];
        let mut sample = [0; 2];
        for axis in 0..2 {
            let values = uv.map(|point| point[axis]);
            let origin = values.into_iter().fold(f32::INFINITY, f32::min).floor();
            let mut sum = 0.;
            for (i, v) in values.into_iter().enumerate() {
                let t = if axis == 0 {
                    v - origin
                } else {
                    1. - (v - origin)
                };
                let pixel = t.clamp(0., 1.) * 251. + tile[axis] as f32 + 0.5;
                coords[i * 2 + axis] = pixel / Atlas::EDGE as f32;
                sum += pixel;
            }
            sample[axis] = (sum / 3.) as u32;
        }
        self.coords.push(coords);
        let [r, g, b, _] = image.get_pixel(sample[0], sample[1]).0;
        [r, g, b].map(|v| f32::from(v) / 255.)
    }
}

fn asset_path(source: &str) -> Option<PathBuf> {
    let decoded = percent_encoding::percent_decode_str(source)
        .decode_utf8()
        .ok()?;
    let relative = Path::new(decoded.strip_prefix("/asset/").unwrap_or(&decoded));
    if !relative
        .components()
        .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
    {
        return None;
    }
    Some(Path::new("/asset").join(relative))
}

fn picture(source: &str) -> Option<RgbaImage> {
    let path = asset_path(source)?;
    let metadata = path.symlink_metadata().ok()?;
    if !metadata.is_file() || metadata.len() > 16 << 20 {
        return None;
    }
    decode_picture(ImageReader::open(path).ok()?)
}

pub(crate) fn picture_bytes(bytes: &[u8]) -> Option<RgbaImage> {
    decode_picture(ImageReader::new(std::io::Cursor::new(bytes)))
}

fn decode_picture(reader: ImageReader<impl std::io::BufRead + std::io::Seek>) -> Option<RgbaImage> {
    let reader = reader.with_guessed_format().ok()?;
    let decoder = reader.into_decoder().ok()?;
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 16_777_216 {
        return None;
    }
    let image = image::DynamicImage::from_decoder(decoder)
        .ok()?
        .into_rgba8();
    Some(resize_tile(image))
}

fn resize_tile(mut image: RgbaImage) -> RgbaImage {
    // Filtering straight RGBA lets hidden colors bleed through cutouts.
    clip_kernels::pixels::premultiply(&mut image);
    // image resamples vertically first. The 16 MP input cap guarantees
    // at most 4096 × 252 float pixels of scratch in this orientation.
    let wide = image.width() > 4096;
    if wide {
        image = imageops::rotate90(&image);
    }
    let mut tile = imageops::resize(&image, 252, 252, imageops::FilterType::CatmullRom);
    clip_kernels::pixels::unpremultiply(&mut tile);
    if wide {
        imageops::rotate270(&tile)
    } else {
        tile
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transparent_green_does_not_tint_a_red_cutout_or_flip_a_wide_map() {
        for w in [2, 8192] {
            let src = RgbaImage::from_fn(w, 2, |x, _| {
                image::Rgba(if x < w / 2 {
                    [255, 0, 0, 255]
                } else {
                    [0, 255, 0, 0]
                })
            });
            let tile = resize_tile(src);
            assert_eq!(tile.get_pixel(0, 120).0, [255, 0, 0, 255]);
            assert_eq!(tile.get_pixel(251, 120).0, [0; 4]);
            assert!(tile.pixels().all(|p| p[1] == 0 && p[2] == 0));
        }
    }

    #[test]
    fn texture_paths_stay_in_the_staged_directory_after_decoding() {
        for path in [
            "/dev/null",
            "../image.png",
            "%2e%2e%2fsecret.png",
            "/asset/../image.jpg",
            "/asset//etc/issue",
        ] {
            assert!(asset_path(path).is_none(), "{path}");
        }
        assert_eq!(
            asset_path("maps/red%20paint.jpg"),
            Some("/asset/maps/red paint.jpg".into())
        );
    }

    #[test]
    fn late_atlas_preserves_the_first_untextured_faces() {
        let mut scene = crate::scene::Scene::new("model", &[]).unwrap();
        let mut material = Material {
            color: [0.5; 3],
            tile: None,
        };
        scene.triangle([[0.; 3]; 3], &material, None).unwrap();
        assert!(scene.maps.coords.is_empty());
        scene.maps.image = Some(RgbaImage::new(1024, 1024));
        material.tile = Some([2, 2]);
        scene
            .triangle([[1.; 3]; 3], &material, Some([[0.; 2]; 3]))
            .unwrap();
        assert_eq!(scene.maps.coords.len(), 2);
        assert_eq!(scene.maps.coords[0], [0.; 6]);
        assert_ne!(scene.maps.coords[1], [0.; 6]);
    }

    #[test]
    fn atlas_samples_the_centroid_and_preserves_opposite_edges() {
        let mut image = RgbaImage::new(1024, 1024);
        image.put_pixel(86, 169, image::Rgba([0, 255, 0, 255]));
        let mut maps = Maps {
            image: Some(image),
            ..Maps::default()
        };
        let material = Material {
            color: [0.; 3],
            tile: Some([2, 2]),
        };
        let uv = [[2., 0.], [3., 0.], [2., 1.]];
        assert_eq!(maps.color(&material, Some(uv)), [0., 1., 0.]);
        assert!(maps.coords[0][0] < maps.coords[0][2]);
        assert!(maps.coords[0][1] > maps.coords[0][5]);
        assert_eq!(maps.color(&material, None), material.color);
        assert_eq!(maps.coords[1], [0.; 6]);
    }
}
