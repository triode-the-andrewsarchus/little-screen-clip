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

/// The caller selects individual attributes from a closed set. There is
/// deliberately no raw-tag or private-element query.
#[derive(Clone, Copy, PartialEq, Eq, Ord, PartialOrd)]
pub struct DicomColumn(Tag);

impl DicomColumn {
    pub const MODALITY: Self = Self(tags::MODALITY);
    pub const THICKNESS: Self = Self(tags::SLICE_THICKNESS);
    pub const MAKER: Self = Self(tags::MANUFACTURER);
    pub const MODEL: Self = Self(tags::MANUFACTURER_MODEL_NAME);
    pub const FIELD_STRENGTH: Self = Self(tags::MAGNETIC_FIELD_STRENGTH);
    pub const KVP: Self = Self(tags::KVP);
    pub const TUBE_CURRENT: Self = Self(tags::X_RAY_TUBE_CURRENT);
    pub const PATIENT_ID: Self = Self(tags::PATIENT_ID);
    pub const SEX: Self = Self(tags::PATIENT_SEX);
    pub const AGE: Self = Self(tags::PATIENT_AGE);
    pub const STUDY_DATE: Self = Self(tags::STUDY_DATE);
    pub const STUDY_TIME: Self = Self(tags::STUDY_TIME);
    pub const STUDY: Self = Self(tags::STUDY_DESCRIPTION);
    pub const SERIES: Self = Self(tags::SERIES_DESCRIPTION);
    pub const BODY_PART: Self = Self(tags::BODY_PART_EXAMINED);
    pub const CONTRAST: Self = Self(tags::CONTRAST_BOLUS_AGENT);
}

/// Header-only inventory of the same first series selected by the viewer.
/// May contain identifying information when explicitly requested.
pub struct DicomInfo {
    pub geometry: super::Geometry,
    values: std::collections::BTreeMap<DicomColumn, String>,
}

impl DicomInfo {
    pub fn get(&self, column: DicomColumn) -> Option<&str> {
        self.values.get(&column).map(String::as_str)
    }
}

pub fn inventory(
    file: &File,
    root: Option<&DocumentResources>,
    cancel: &AtomicBool,
    columns: &[DicomColumn],
) -> Result<DicomInfo, String> {
    check(cancel)?;
    let (geometry, a) = if let Some(root) = root {
        let mut groups = series::groups(root, cancel)?.0;
        let group = groups.first_mut().ok_or("No readable DICOM series")?;
        let geometry = if group.len() > 1
            && let Ok(space) = series::order(group)
        {
            let f = group[0].image.format;
            super::Geometry::new([f.width, f.height, group.len()], 1, space)?
        } else {
            single_geometry(&group[0].image)?
        };
        if columns.is_empty() {
            return Ok(DicomInfo {
                geometry,
                values: Default::default(),
            });
        }
        check(cancel)?;
        (geometry, group[0].attributes(root, columns)?)
    } else {
        let image = Image::with_columns(file, columns)?;
        (single_geometry(&image)?, image.a)
    };
    let values = columns
        .iter()
        .filter_map(|&column| Some((column, a.text(column.0)?.to_owned())))
        .collect();
    Ok(DicomInfo { geometry, values })
}

fn single_geometry(info: &Image) -> Result<super::Geometry, String> {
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
