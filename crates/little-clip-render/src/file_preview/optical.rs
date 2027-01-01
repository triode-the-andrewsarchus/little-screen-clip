//! Source-only optical previews with the same sampling and display transfer as Files.
use super::{Preview, Summary};
use clip_optics::{
    archive::{
        MaskFile, Media, Samples,
        bundle::{self, Entry, Role, Storage},
        preview::{self, Pixel, Plane, SampleGrid},
    },
    polarimetry::capture::Manifest,
};
use little_clip_core::{
    ImageThumbnail,
    file_source::{ReadCheck, read_held_snapshot},
};
use std::{
    io::{Read, Seek},
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

#[cfg(test)]
mod tests;

fn media(path: &Path) -> Option<Media> {
    Media::for_extension(path.extension()?.to_str()?)
}

pub(super) fn candidate(path: &Path) -> bool {
    media(path).is_some()
}

pub(super) fn load(path: &Path, cancel: &AtomicBool) -> Option<Preview> {
    let kind = media(path)?;
    let (mut file, source) = ReadCheck::default().open(path, None, cancel).ok()?;
    let length = file.metadata().ok()?.len();
    let view = match kind {
        Media::Field | Media::Stokes | Media::LightField => {
            let edge = if kind == Media::LightField { 320 } else { 152 };
            let (header, size, pixels) =
                preview::field(&mut file, length, kind, edge, cancel).ok()?;
            let diagnostic = (kind != Media::LightField)
                .then(|| diagnostic(header.samples, &pixels))
                .flatten();
            Preview::thumbnail(montage(size, &pixels, diagnostic, cancel)?)
        }
        Media::Capture => capture(&mut file, length, cancel)?,
        Media::Bench => bench(&mut file, length)?,
        Media::Mask => {
            let (bytes, _) = read_held_snapshot(&mut file, MaskFile::LIMIT).ok()?;
            mask(&bytes, cancel)?
        }
    };
    source.check_file(&file).ok()?;
    (!cancel.load(Ordering::Relaxed)).then_some(view)
}

fn diagnostic(samples: Samples, pixels: &[Pixel]) -> Option<Plane> {
    match samples {
        Samples::Scalar64 => Some(Plane::Phase(0)),
        Samples::Jones64 => {
            let [mut s, mut p] = [0.; 2];
            for pixel in pixels {
                if let Pixel::Wave([a, b]) = pixel {
                    s += a.norm_sqr();
                    p += b.norm_sqr();
                }
            }
            Some(Plane::Phase(usize::from(p > s)))
        }
        Samples::StokesRgb32 => Some(Plane::Linear),
        Samples::RadianceRgb32 => None,
    }
}

fn montage(
    [width, height]: [usize; 2],
    pixels: &[Pixel],
    diagnostic: Option<Plane>,
    cancel: &AtomicBool,
) -> Option<ImageThumbnail> {
    let peak = pixels.iter().flat_map(|p| p.rgb()).fold(1e-30, f64::max);
    let gap = usize::from(diagnostic.is_some()) * 3;
    let composed_width = width * (1 + usize::from(diagnostic.is_some())) + gap;
    let mut rgba = Vec::with_capacity(composed_width * height * 4);
    for row in pixels.chunks_exact(width) {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        for (index, plane) in [Some(Plane::Light), diagnostic]
            .into_iter()
            .flatten()
            .enumerate()
        {
            if index != 0 {
                rgba.resize(rgba.len() + gap * 4, 0);
            }
            for &pixel in row {
                let [r, g, b] = preview::color(pixel, plane, peak);
                rgba.extend_from_slice(&[r, g, b, 255]);
            }
        }
    }
    Some(ImageThumbnail {
        width: composed_width as u32,
        height: height as u32,
        premultiplied_rgba: rgba,
    })
}

fn mask(bytes: &[u8], cancel: &AtomicBool) -> Option<Preview> {
    let (file, rgba) = MaskFile::read(bytes, cancel).ok()?;
    if file.drawing.mask.preset.adaptive() {
        let mut summary = Summary::new("Optical mask", file.drawing.mask.preset.name());
        summary.row("Preview", "Needs an input spectrum");
        return Some(Preview::Summary(summary));
    }
    let (header, pixels) = preview::reference_mask(&file, rgba, cancel).ok()?;
    let view = diagnostic(header.samples, &pixels);
    let size = [header.width, header.height].map(|n| n as usize);
    let image = montage(size, &pixels, view, cancel)?;
    Some(Preview::thumbnail(image))
}

fn capture(input: &mut (impl Read + Seek), length: u64, cancel: &AtomicBool) -> Option<Preview> {
    let (manifest, offset) = Manifest::inspect(input, length).ok()?;
    let Some(frame) = manifest.exposures.iter().flatten().next() else {
        let mut summary = Summary::new("Optical capture", "Settings only");
        summary.row("Exposure slots", manifest.options.count.to_string());
        summary.row(
            "Fit",
            if manifest.options.full_stokes {
                "I/Q/U/V"
            } else {
                "I/Q/U"
            },
        );
        return Some(Preview::Summary(summary));
    };
    // Empty slots contribute no bytes, so the first occupied exposure starts at offset.
    let side = frame.size.into_iter().max()? as usize;
    let grid = SampleGrid {
        original: frame.size,
        shown: frame
            .size
            .map(|v| (v as usize * 320.min(side)).div_ceil(side)),
        offset,
        stride: frame.encoding.stride(),
    };
    let rgb = grid
        .read(input, cancel, |raw| {
            preview::exposure_rgb(frame.encoding, manifest.options.linear, raw)
        })
        .ok()?;
    let mut rgba = Vec::with_capacity(rgb.len() * 4);
    for [r, g, b] in rgb {
        rgba.extend_from_slice(&[r, g, b, 255]);
    }
    Some(Preview::thumbnail(ImageThumbnail {
        width: grid.shown[0] as u32,
        height: grid.shown[1] as u32,
        premultiplied_rgba: rgba,
    }))
}

fn bench(input: &mut impl Read, length: u64) -> Option<Preview> {
    let entries = bundle::inspect(input, length).ok()?;
    if let Some(Entry {
        role: Role::Preview,
        storage: Storage::Rgba {
            size: [width, height],
        },
    }) = entries.first()
    {
        let mut rgba = vec![0; *width as usize * *height as usize * 4];
        input.read_exact(&mut rgba).ok()?;
        let image = image::RgbaImage::from_raw(*width, *height, rgba)?;
        return Some(Preview::thumbnail(ImageThumbnail::from_rgba(image)));
    }
    let mut summary = Summary::new("Optical project", "Saved inputs");
    for entry in entries.iter().take(6) {
        let detail = match entry.storage {
            Storage::Layout { bytes } | Storage::Optical { bytes } => format!("{bytes} bytes"),
            Storage::Rgba { size: [w, h] } | Storage::Native { size: [w, h], .. } => {
                format!("{w} × {h}")
            }
        };
        summary.row(entry.role.label(), detail);
    }
    Some(Preview::Summary(summary))
}
