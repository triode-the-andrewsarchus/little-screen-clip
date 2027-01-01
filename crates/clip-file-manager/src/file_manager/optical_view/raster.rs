//! A bounded set of exact samples for interactive readout. Overview pixels
//! use nearest-center decimation, so averaging cannot create a false phase.
use super::Target;
pub(super) use clip_optics::archive::preview::Pixel;
use clip_optics::archive::{
    self, Header, MaskFile, Media, Samples,
    preview::{self, Plane as View, color, source},
};
use egui::{Color32, ColorImage};
use std::{
    io::{Read, Seek},
    sync::atomic::{AtomicBool, Ordering},
};

const SIDE: usize = 768;

fn visible(view: View, target: Target, samples: Samples) -> bool {
    match target {
        Target::Viewer => true,
        Target::Canvas(_) => view == View::Light,
        Target::Strip => {
            matches!(view, View::Light | View::Phase(_))
                || view == View::Linear && samples == Samples::StokesRgb32
        }
    }
}

pub(super) struct Page {
    pub name: &'static str,
    pub hint: &'static str,
    pub image: ColorImage,
}

pub(super) struct Raster {
    pub header: Header,
    pub size: [usize; 2],
    pub pages: Vec<Page>,
    pub samples: Vec<Pixel>,
}

fn cancelled(token: &AtomicBool) -> Result<(), String> {
    if token.load(Ordering::Relaxed) {
        Err("Cancelled optical preview.".into())
    } else {
        Ok(())
    }
}

impl Raster {
    pub fn position(&self, i: usize) -> [usize; 2] {
        let [w, h] = self.size;
        [
            source(i % w, w, self.header.width),
            source(i / w, h, self.header.height),
        ]
    }

    pub fn validate_copy(bytes: &[u8], cancel: &AtomicBool) -> Result<(), String> {
        let (header, raw) = archive::unpack(bytes)?;
        let stride = header.samples.stride();
        for row in raw.chunks_exact(header.width as usize * stride) {
            cancelled(cancel)?;
            for pixel in row.chunks_exact(stride) {
                Pixel::read(&header, pixel)?;
            }
        }
        Ok(())
    }

    pub fn read(
        input: &mut (impl Read + Seek),
        length: u64,
        media: Media,
        target: Target,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let (header, size, samples) =
            preview::field(input, length, media, target.edge(SIDE), cancel)?;
        Self::new(header, size, samples, target, cancel)
    }

    pub fn mask(
        file: &MaskFile,
        rgba: &[u8],
        target: Target,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let (header, samples) = preview::reference_mask(file, rgba, cancel)?;
        Self::new(header, [256; 2], samples, target, cancel)
    }

    fn new(
        header: Header,
        size: [usize; 2],
        samples: Vec<Pixel>,
        target: Target,
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let peak = samples.iter().flat_map(|p| p.rgb()).fold(1e-30, f64::max);
        let mut pages = vec![];
        let mut push = |view: View, name, hint| -> Result<(), String> {
            if !visible(view, target, header.samples) {
                return Ok(());
            }
            cancelled(cancel)?;
            let pixels = samples
                .iter()
                .map(|p| {
                    let [r, g, b] = color(*p, view, peak);
                    Color32::from_rgb(r, g, b)
                })
                .collect();
            pages.push(Page {
                name,
                hint,
                image: ColorImage::new(size, pixels),
            });
            Ok(())
        };
        push(
            View::Light,
            "Intensity",
            "Linear power shown with sRGB display transfer, scaled to the preview peak.",
        )?;
        push(View::Log, "Log intensity", "Six decades of relative power.")?;
        if header.samples.is_field() {
            let hint = "Phase hue runs from 0 to 2π. Zero amplitude is black.";
            push(
                View::Phase(0),
                if header.samples == Samples::Jones64 {
                    "S phase"
                } else {
                    "Phase"
                },
                hint,
            )?;
            if header.samples == Samples::Jones64 {
                push(View::Phase(1), "P phase", hint)?;
            }
        }
        if matches!(header.samples, Samples::StokesRgb32 | Samples::Jones64) {
            push(
                View::Linear,
                "Orientation",
                "Hue gives linear orientation. Saturation gives DoLP.",
            )?;
            push(
                View::Circular,
                "Circular",
                "Orange is positive V, blue negative. Saturation gives |V|/I.",
            )?;
        }
        Ok(Self {
            header,
            size,
            pages,
            samples,
        })
    }
}
