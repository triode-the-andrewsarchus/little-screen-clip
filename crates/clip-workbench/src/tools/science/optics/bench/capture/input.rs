use super::solve::{self, Map, Options, View};
use crate::tools::file_input::choose_file;
use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use image::{DynamicImage, ImageDecoder, Rgb32FImage, RgbaImage};
use little_clip_core::{
    file_source::read_file_snapshot,
    item::{image_reader, raster_preview_limits},
};
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

pub const ANGLES: [&str; 4] = ["0°", "45°", "90°", "135°"];
const SAMPLE: [&[u8]; 4] = [
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/optics/0.webp")),
    include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/assets/optics/45.webp"
    )),
    include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/assets/optics/90.webp"
    )),
    include_bytes!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/assets/optics/135.webp"
    )),
];
pub struct Shot {
    pub name: String,
    pub preview: [TextureHandle; 2],
    pub demo: bool,
    pub rgb: Rgb32FImage,
    size: [u32; 2],
}
pub type Shots = [Option<Arc<Shot>>; 4];
pub struct ResultImage {
    pub map: Arc<Map>,
    pub texture: TextureHandle,
    pub total: Arc<RgbaImage>,
}
pub enum Request {
    Demo,
    File(usize, Option<PathBuf>),
    Process,
}
pub struct Batch {
    pub shots: Shots,
    pub result: Option<ResultImage>,
    pub options: Options,
}
pub fn texture(ctx: &Context, image: &RgbaImage) -> TextureHandle {
    ctx.load_texture(
        "CPL",
        ColorImage::from_rgba_unmultiplied(
            [image.width() as usize, image.height() as usize],
            image,
        ),
        TextureOptions::LINEAR,
    )
}

fn decode(ctx: &Context, name: String, bytes: &[u8], demo: bool) -> Result<Arc<Shot>, String> {
    let mut reader = image_reader(bytes, None).map_err(|e| e.to_string())?;
    reader.limits(raster_preview_limits());
    let mut decoder = reader.into_decoder().map_err(|e| e.to_string())?;
    let (w, h) = decoder.dimensions();
    if w < 2 || h < 2 || u64::from(w) * u64::from(h) > 48_000_000 {
        return Err("Choose a photo up to 48 megapixels.".into());
    }
    let orientation = decoder.orientation().map_err(|e| e.to_string())?;
    let mut image = DynamicImage::from_decoder(decoder).map_err(|e| e.to_string())?;
    image.apply_orientation(orientation);
    let size = [image.width(), image.height()];
    if image.width() > 960 || image.height() > 640 {
        image = image.thumbnail(960, 640);
    }
    let mut thumb = image.thumbnail(152, 96).into_rgba8();
    let srgb = texture(ctx, &thumb);
    for p in thumb.pixels_mut() {
        for v in &mut p.0[..3] {
            *v = egui::ecolor::gamma_u8_from_linear_f32(f32::from(*v) / 255.);
        }
    }
    Ok(Arc::new(Shot {
        name,
        preview: [srgb, texture(ctx, &thumb)],
        demo,
        rgb: image.into_rgb32f(),
        size,
    }))
}
pub fn run(
    ctx: &Context,
    mut shots: Shots,
    mut options: Options,
    request: Request,
    cancel: &AtomicBool,
) -> Result<Option<Batch>, String> {
    match request {
        Request::Demo => {
            for (i, bytes) in SAMPLE.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    return Ok(None);
                }
                shots[i] = Some(decode(
                    ctx,
                    format!("Car window · {}", ANGLES[i]),
                    bytes,
                    true,
                )?);
            }
            options = Options {
                linear: true,
                ..Default::default()
            };
        }
        Request::File(i, path) => {
            let path = match path {
                Some(path) => path,
                None => {
                    let title = format!("--title=Open {} polarizer photo", ANGLES[i]);
                    let Some(path) = choose_file(
                        &[
                            &title,
                            "--file-filter=Images | *.jpg *.jpeg *.JPG *.JPEG *.png *.PNG *.tif *.tiff *.TIF *.TIFF *.webp",
                            "--file-filter=All files | *",
                        ],
                        cancel,
                    )?
                    else {
                        return Ok(None);
                    };
                    path
                }
            };
            let bytes = read_file_snapshot(&path, 128 * 1024 * 1024).map_err(|e| e.to_string())?;
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            shots[i] = Some(decode(ctx, name, &bytes, false)?);
        }
        Request::Process => {}
    }
    let result = match &shots {
        [Some(a), Some(b), Some(c), Some(d)] if [b, c, d].iter().all(|s| s.size == a.size) => {
            let map = solve::reconstruct([&a.rgb, &b.rgb, &c.rgb, &d.rgb], options, cancel)?;
            let total = Arc::new(map.image(View::Total, 0.));
            Some(ResultImage {
                texture: texture(ctx, &total),
                total,
                map: Arc::new(map),
            })
        }
        _ => None,
    };
    Ok(Some(Batch {
        shots,
        options,
        result,
    }))
}
