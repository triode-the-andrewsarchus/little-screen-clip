//! Passive DICOM image datasets. Single-file reads need no external paths.
//! Files can additionally provide a pinned directory to group local slices.
mod frames;
mod header;
mod image;
mod jpeg;
mod rle;
pub(super) mod series;

use super::{AtomicBool, DocumentResources, File, Plan, Study, Volume, check, data::Buffer};
use dicom_core::Tag;
use dicom_dictionary_std::tags;
use frames::Frames;
use header::Syntax;
use image::{Color, Format, Image};
use little_clip_core::file_source::FileSource;

pub(super) fn read(
    file: &File,
    root: Option<&DocumentResources>,
    strip: bool,
    cancel: &AtomicBool,
) -> Result<Study, String> {
    let info = Image::read(file)?;
    let limit = if strip { 768 * 1024 } else { 24 << 20 };
    if !strip
        && info.frames == 1
        && info.a.text(tags::SERIES_INSTANCE_UID).is_some()
        && let Some(dir) = root
    {
        return series::including(dir, file, info, limit, cancel);
    }
    let volume = single(&info, file, limit, strip, cancel)?;
    Ok(Study {
        volumes: vec![volume],
        partial: false,
    })
}

pub(super) fn geometry(
    file: &File,
    root: Option<&DocumentResources>,
    cancel: &AtomicBool,
) -> Result<super::Geometry, String> {
    let image;
    let mut groups;
    let info = if let Some(root) = root {
        groups = series::groups(root, cancel)?.0;
        let group = groups.first_mut().ok_or("No readable DICOM series")?;
        if group.len() > 1
            && let Ok(space) = series::order(group)
        {
            let f = group[0].image.format;
            return super::Geometry::new([f.width, f.height, group.len()], 1, space);
        }
        &group[0].image
    } else {
        image = Image::read(file)?;
        &image
    };
    let (size, time, stack) = dimensions(info);
    super::Geometry::new(size, time, stack.unwrap_or(info.space))
}

fn dimensions(info: &Image) -> ([usize; 3], usize, Option<super::Space>) {
    let stack = info.stack_space();
    let (depth, time) = if stack.is_some() {
        (info.frames, 1)
    } else {
        (1, info.frames)
    };
    ([info.format.width, info.format.height, depth], time, stack)
}

fn single(
    info: &Image,
    file: &File,
    limit: usize,
    strip: bool,
    cancel: &AtomicBool,
) -> Result<Volume, String> {
    let f = info.format;
    let (size, time, stack) = dimensions(info);
    let spatial = stack.is_some();
    let plan = Plan::new(size, time, strip, limit)?;
    let frames = Frames::read(file, info)?;
    let mut pixels = Buffer::new(&plan, f.rgb());
    let mut budget = Budget::new(strip);
    for t in 0..plan.frames {
        for z in 0..plan.size[2] {
            let index = if spatial {
                plan.source(2, z)
            } else {
                plan.frame(t)
            };
            let bytes = budget.frame(file, info, &frames, index, cancel)?;
            append(info, &bytes, &plan, &mut pixels, cancel)?;
        }
    }
    finish(info, plan, stack.unwrap_or(info.space), pixels)
}

fn finish(info: &Image, plan: Plan, space: super::Space, pixels: Buffer) -> Result<Volume, String> {
    let f = info.format;
    let name = format!(
        "{} · {} bit{}",
        info.name(),
        f.bits,
        if f.rgb() {
            " RGB"
        } else if f.signed {
            " signed"
        } else {
            ""
        }
    );
    let mut v = Volume::new(name, plan, space, pixels.values)?;
    v.inverted = f.color == Color::White;
    v.rgb = pixels.rgb;
    v.labels = f.packed || info.name() == "SEG";
    if let Some(window) = info.window() {
        v.window = window;
    }
    Ok(v)
}

struct Budget(usize);
impl Budget {
    fn new(strip: bool) -> Self {
        Self(if strip { 384 << 20 } else { 1 << 30 })
    }

    fn frame(
        &mut self,
        file: &File,
        info: &Image,
        frames: &Frames,
        index: usize,
        cancel: &AtomicBool,
    ) -> Result<Vec<u8>, String> {
        check(cancel)?;
        let f = info.format;
        let n = f.len() * f.kind.size() * f.components();
        self.0 = self
            .0
            .checked_sub(n)
            .ok_or("DICOM decoded data limit exceeded")?;
        frames.frame(file, info, index)
    }
}

fn append(
    im: &Image,
    data: &[u8],
    plan: &Plan,
    pixels: &mut Buffer,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let f = im.format;
    let little = im.a.syntax != Syntax::Big;
    for y in 0..plan.size[1] {
        check(cancel)?;
        let row = plan.source(1, y) * f.width;
        for x in 0..plan.size[0] {
            let i = row + plan.source(0, x);
            if f.rgb() {
                let rgb = color(data, f, i, little, im.a.syntax).ok_or("Incomplete color pixel")?;
                pixels.color(rgb);
            } else {
                let v = f.sample(data, i, little).ok_or("Missing DICOM sample")?;
                pixels.values.push(f.calibrated(v));
            }
        }
    }
    Ok(())
}

fn color(data: &[u8], f: Format, index: usize, little: bool, syntax: Syntax) -> Option<[u8; 3]> {
    let native = matches!(syntax, Syntax::Big | Syntax::Implicit | Syntax::Little);
    let offsets = if f.color == Color::Packed422 && native {
        let k = index / 2 * 4;
        [k + index % 2, k + 2, k + 3]
    } else if f.planar && native {
        [index, index + f.len(), index + 2 * f.len()]
    } else {
        [index * 3, index * 3 + 1, index * 3 + 2]
    };
    let [r, g, b] = offsets.map(|i| f.sample(data, i, little).map(|v| f.channel(v)));
    let (r, g, b) = (r?, g?, b?);
    if matches!(f.color, Color::Ybr | Color::Packed422) && syntax != Syntax::Jpeg {
        let (y, cb, cr) = (r as f32, g as f32 - 128., b as f32 - 128.);
        Some(
            [
                y + 1.402 * cr,
                y - 0.344136 * cb - 0.714136 * cr,
                y + 1.772 * cb,
            ]
            .map(|n| n.round() as u8),
        )
    } else {
        Some([r, g, b])
    }
}
