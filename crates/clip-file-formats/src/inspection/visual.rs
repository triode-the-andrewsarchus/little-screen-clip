//! Predecoded image assets shared between strips, Files and focused Canvas cards.
mod font;
mod metrics;
mod preset;
mod profile;
mod program;
mod tuning;
pub use program::Pad;
pub use tuning::{Scale, recognizes_scale};
mod texture;

use super::{Inspection, Report, Visual, bytes};
use little_clip_core::ImageThumbnail;
use std::{
    fs::File,
    sync::atomic::{AtomicBool, Ordering},
};

pub use font::{BitmapFont, Glyph};
pub use profile::{ColorDiagram, Profile};
pub use texture::{Mip, Texture};

type Result<T> = std::result::Result<T, String>;

pub struct Asset {
    pub kind: Kind,
    pub generation: u64,
}

pub enum Kind {
    Texture(Texture),
    Font(Vec<BitmapFont>),
    Metrics(Vec<(usize, f32)>),
    Profile(Box<Profile>),
    Waves(Vec<Vec<f32>>),
    Scale(Scale),
    Pads(Vec<Pad>),
}

impl Asset {
    pub fn heap_bytes(&self) -> usize {
        size_of::<Self>()
            + match &self.kind {
                Kind::Texture(t) => t.heap_bytes(),
                Kind::Font(f) => {
                    f.capacity() * size_of::<BitmapFont>()
                        + f.iter().map(BitmapFont::heap_bytes).sum::<usize>()
                }
                Kind::Metrics(m) => m.capacity() * size_of::<(usize, f32)>(),
                Kind::Profile(_) => size_of::<Profile>(),
                Kind::Scale(s) => s.cents.capacity() * size_of::<f64>(),
                Kind::Pads(p) => {
                    p.capacity() * size_of::<Pad>()
                        + p.iter().map(|pad| pad.name.capacity()).sum::<usize>()
                }
                Kind::Waves(w) => {
                    w.capacity() * size_of::<Vec<f32>>()
                        + w.iter()
                            .map(|r| r.capacity() * size_of::<f32>())
                            .sum::<usize>()
                }
            }
    }
}

pub(super) fn read(file: &mut File, ext: &str, token: &AtomicBool) -> Result<Inspection> {
    let mut report = Report::new(ext.to_uppercase());
    let mut image = None;
    let kind = match ext {
        "icc" | "icm" => Kind::Profile(Box::new(profile::read(
            &bytes(file, 8 << 20)?,
            &mut report,
        )?)),
        "sysx" | "vstpreset" | "vcvm" | "vcvs" => {
            preset::read(&bytes(file, 16 << 20)?, ext, &mut report, token)?;
            return Ok(Inspection { report, image });
        }
        "wt" => Kind::Waves(preset::waves(&bytes(file, 16 << 20)?, &mut report, token)?),
        "afm" | "pfm" => Kind::Metrics(metrics::read(
            &bytes(file, 8 << 20)?,
            ext,
            &mut report,
            token,
        )?),
        "fnt" | "fon" | "psf" | "psfu" | "bdf" | "pcf" | "psf.gz" | "pcf.gz" | "psfu.gz" => {
            Kind::Font(font::faces(
                &bytes(file, 16 << 20)?,
                ext,
                &mut report,
                token,
            )?)
        }
        _ => {
            let texture = texture::read(&bytes(file, 128 << 20)?, ext, &mut report, token)?;
            image = texture.thumbnail();
            Kind::Texture(texture)
        }
    };
    Ok(asset(report, image, kind))
}

pub(super) fn instrument(file: &mut File, ext: &str, token: &AtomicBool) -> Result<Inspection> {
    let mut report = Report::default();
    let data = bytes(file, 2 << 20)?;
    let kind = if ext == "pgm" {
        let pads = program::read(&data, &mut report, token)?;
        if pads.is_empty() {
            return Ok(Inspection {
                report,
                image: None,
            });
        }
        Kind::Pads(pads)
    } else {
        Kind::Scale(tuning::read(&data, &mut report, token)?)
    };
    Ok(asset(report, None, kind))
}

fn asset(mut report: Report, image: Option<super::ImageThumbnail>, kind: Kind) -> Inspection {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let asset = Asset {
        kind,
        generation: NEXT.fetch_add(1, Ordering::Relaxed),
    };
    report.visual = Visual::Asset(Box::new(asset));
    Inspection { report, image }
}

fn check(token: &AtomicBool) -> Result<()> {
    if token.load(Ordering::Relaxed) {
        Err("Asset preview cancelled".into())
    } else {
        Ok(())
    }
}

fn at<const N: usize>(bytes: &[u8], offset: usize) -> Result<[u8; N]> {
    bytes
        .get(offset..)
        .and_then(|s| s.first_chunk())
        .copied()
        .ok_or_else(|| "Truncated asset header".into())
}
fn word(bytes: &[u8], offset: usize) -> Result<usize> {
    Ok(u16::from_le_bytes(at(bytes, offset)?) as usize)
}
fn dword(bytes: &[u8], offset: usize) -> Result<usize> {
    Ok(u32::from_le_bytes(at(bytes, offset)?) as usize)
}
