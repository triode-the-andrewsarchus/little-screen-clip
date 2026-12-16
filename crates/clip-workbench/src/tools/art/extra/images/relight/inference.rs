//! Only a downscaled in-memory copy crosses the worker boundary. Preserve the
//! original alpha and apply low-frequency light changes at source resolution.
use super::*;
use image::{ExtendedColorType, ImageEncoder, Rgb, Rgb32FImage, codecs::png::PngEncoder, imageops};
use little_clip_core::{CommandRequest, process::resolve_bundled_script};
use std::path::PathBuf;

pub(super) struct Lighting {
    pub settings: Settings,
    pub display: Arc<RgbaImage>,
    prediction: RgbaImage,
    gain: Rgb32FImage,
}

fn reduced(source: &RgbaImage, limit: u32) -> RgbaImage {
    let longest = source.width().max(source.height());
    if longest <= limit {
        return source.clone();
    }
    let size = |n: u32| ((n as f64 * limit as f64 / longest as f64).round() as u32).max(1);
    imageops::resize(
        source,
        size(source.width()),
        size(source.height()),
        imageops::Triangle,
    )
}

fn encode(prompt: &str, input: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut bytes = prompt
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .into_bytes();
    bytes.push(b'\n');
    PngEncoder::new(&mut bytes)
        .write_image(
            input,
            input.width(),
            input.height(),
            ExtendedColorType::Rgba8,
        )
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

fn predict(
    settings: &Settings,
    input: &RgbaImage,
    cancel: &AtomicBool,
) -> Result<RgbaImage, String> {
    let python = std::env::var_os("LITTLE_CLIP_RELIGHT_PYTHON")
        .map(PathBuf::from)
        .or_else(|| {
            Some(
                PathBuf::from(std::env::var_os("HOME")?)
                    .join(".local/share/little-screen-clip/relight/bin/python"),
            )
        })
        .filter(|p| p.is_file())
        .ok_or("Install the local IC-Light environment or set LITTLE_CLIP_RELIGHT_PYTHON.")?;
    let helper = resolve_bundled_script("clip_relight.py");
    if !helper.is_absolute() || !helper.is_file() {
        return Err("Cannot locate the bundled IC-Light helper".into());
    }
    let output = CommandRequest::new(python)
        .arg("-I")
        .arg(helper)
        .arg("--direction")
        .arg(DIRECTIONS[settings.direction].1)
        .arg("--steps")
        .arg(settings.steps.to_string())
        .arg("--seed")
        .arg(settings.seed.to_string())
        .env("OMP_NUM_THREADS", "4")
        .env("OPENBLAS_NUM_THREADS", "1")
        .stdin_bytes(encode(&settings.prompt, input)?)
        .max_output_bytes(5 * 1024 * 1024)
        .max_stderr_bytes(32 * 1024)
        .timeout(Duration::from_secs(240))
        .own_process_group()
        .die_with_parent()
        .run_cancellable(cancel)
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        let err = output.stderr_lossy();
        if err.contains("out of memory") || err.contains("OutOfMemoryError") {
            return Err("GPU memory full. Try Draft quality or free some GPU memory.".into());
        }
        return Err(err
            .lines()
            .rev()
            .map(str::trim)
            .find(|s| !s.is_empty())
            .unwrap_or("IC-Light stopped without returning an image.")
            .to_owned());
    }
    if output.stdout_truncated {
        return Err("IC-Light preview exceeded its output limit".into());
    }
    let result =
        super::super::super::super::palette::artwork::decode(&output.stdout, Some("image/png"))?;
    if input.dimensions() != result.dimensions() {
        return Err("IC-Light returned an unexpected image size".into());
    }
    Ok(result)
}

// Ratios are computed from softened sRGB, with a pedestal to avoid amplifying
// noise in deep shadows. The original high-frequency texture survives.
fn gains(base: &RgbaImage, prediction: &RgbaImage) -> Rgb32FImage {
    let sigma = (base.width().max(base.height()) as f32 / 90.).max(1.);
    let opaque = RgbaImage::from_fn(base.width(), base.height(), |x, y| {
        let mut p = *base.get_pixel(x, y);
        let a = p[3] as u32;
        for v in &mut p.0[..3] {
            *v = ((u32::from(*v) * a + 127 * (255 - a) + 127) / 255) as u8;
        }
        p[3] = 255;
        p
    });
    let prior = imageops::blur(&opaque, sigma);
    let after = imageops::blur(prediction, sigma);
    Rgb32FImage::from_fn(base.width(), base.height(), |x, y| {
        let a = prior.get_pixel(x, y);
        let b = after.get_pixel(x, y);
        Rgb(std::array::from_fn(|i| {
            ((f32::from(b[i]) + 20.) / (f32::from(a[i]) + 20.)).clamp(0.25, 4.)
        }))
    })
}

pub(super) fn generate(
    settings: Settings,
    source: Source,
    cancel: &AtomicBool,
) -> Result<Lighting, String> {
    let base = reduced(&source.0, QUALITY[settings.quality].1);
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    let prediction = predict(&settings, &base, cancel)?;
    let gain = gains(&base, &prediction);
    let display = if source.0.width().max(source.0.height()) > 2048 {
        Arc::new(reduced(&source.0, 2048))
    } else {
        source.0
    };
    Ok(Lighting {
        settings,
        display,
        prediction,
        gain,
    })
}

impl Lighting {
    pub fn apply(
        &self,
        source: &RgbaImage,
        mix: Mix,
        cancel: &AtomicBool,
    ) -> Result<RgbaImage, String> {
        let (w, h) = source.dimensions();
        let mut output = source.clone();
        if mix.amount == 0 {
            return Ok(output);
        }
        let amount = f32::from(mix.amount) * 0.01;
        // Sample the model at pixel centers. A full-frame floating-point resize
        // here would allocate another twelve bytes per source pixel before export.
        for (y, row) in output.rows_mut().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            let v = (y as f32 + 0.5) / h as f32;
            for (x, p) in row.enumerate() {
                if p[3] == 0 {
                    continue;
                }
                let u = (x as f32 + 0.5) / w as f32;
                let rgb: [f32; 3] = if mix.preserve {
                    let g =
                        imageops::sample_bilinear(&self.gain, u, v).ok_or("Invalid light map")?;
                    std::array::from_fn(|i| (f32::from(p[i]) + 20.) * g[i] - 20.)
                } else {
                    let m = imageops::sample_bilinear(&self.prediction, u, v)
                        .ok_or("Invalid model output")?;
                    std::array::from_fn(|i| f32::from(m[i]))
                };
                for i in 0..3 {
                    let original = f32::from(p[i]);
                    p[i] = (original + amount * (rgb[i] - original))
                        .round()
                        .clamp(0., 255.) as u8;
                }
            }
        }
        Ok(output)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_input_keeps_aspect_ratio_and_separates_the_prompt_from_the_png() {
        let source = RgbaImage::from_pixel(300, 700, Rgba([12, 30, 45, 220]));
        let image = reduced(&source, 350);
        assert_eq!(image.dimensions(), (150, 350));
        let encoded = encode("  lumière\n  du soir  ", &image).unwrap();
        let png = encoded
            .strip_prefix("lumière du soir\n".as_bytes())
            .unwrap();
        assert_eq!(image::load_from_memory(png).unwrap().into_rgba8(), image);
        assert_eq!(reduced(&image, 512), image);
    }

    #[test]
    #[ignore = "requires local IC-Light weights and a CUDA-capable PyTorch environment"]
    fn relight_bundled_photo_offline_and_mix_at_full_size() {
        let photo = Arc::new(Reference::Cat.image().unwrap());
        let settings = Settings {
            prompt: "Soft amber rim light from the back".to_owned(),
            quality: 0,
            steps: 6,
            seed: u32::MAX,
            ..Settings::default()
        };
        let cancel = AtomicBool::new(false);
        let light = generate(settings, Source(photo.clone()), &cancel).unwrap();
        assert_eq!(light.prediction.dimensions(), (384, 512));
        let result = light.apply(&photo, Mix::default(), &cancel).unwrap();
        assert_eq!(result.dimensions(), photo.dimensions());
        assert_ne!(result.as_raw(), photo.as_raw());
        assert!(
            result
                .pixels()
                .zip(photo.pixels())
                .all(|(a, b)| a[3] == b[3])
        );
    }

    #[test]
    fn mix_transfers_light_at_the_original_size_without_touching_alpha() {
        let source =
            RgbaImage::from_fn(9, 11, |x, _| Rgba([40 + x as u8, 90, 110, (x * 28) as u8]));
        let lighting = Lighting {
            settings: Settings::default(),
            display: Arc::new(source.clone()),
            prediction: RgbaImage::from_pixel(3, 2, Rgba([80, 120, 100, 255])),
            gain: Rgb32FImage::from_pixel(3, 2, Rgb([2., 1., 0.5])),
        };
        let token = AtomicBool::new(false);
        let render = |preserve, amount| {
            lighting
                .apply(&source, Mix { preserve, amount }, &token)
                .unwrap()
        };
        assert_eq!(render(true, 0), source);
        let shaded = render(true, 100);
        assert_eq!(shaded.dimensions(), source.dimensions());
        assert_eq!(shaded.get_pixel(0, 0), source.get_pixel(0, 0));
        assert_eq!(shaded.get_pixel(1, 0).0, [102, 90, 45, 28]);
        assert_eq!(render(false, 50).get_pixel(2, 8).0, [61, 105, 105, 56]);
        token.store(true, Ordering::Relaxed);
        assert!(lighting.apply(&source, Mix::default(), &token).is_err());
    }
}
