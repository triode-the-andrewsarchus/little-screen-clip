use super::{
    File, Tag,
    header::{Attributes, Syntax},
    tags,
};
use crate::inspection::medical::{Kind, Space, Window};
use glam::Vec3;

const LPS: Vec3 = Vec3::new(-1., -1., 1.);
pub(super) const FRAME_LIMIT: usize = 32 << 20;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Color {
    White,
    Black,
    Rgb,
    Ybr,
    Packed422,
}

#[derive(Clone, Copy)]
pub(super) struct Format {
    pub width: usize,
    pub height: usize,
    pub kind: Kind,
    pub bits: u32,
    pub shift: u32,
    pub signed: bool,
    pub packed: bool,
    pub planar: bool,
    pub color: Color,
    pub scale: [f64; 2],
}

impl Format {
    fn parse(a: &Attributes) -> Result<Self, String> {
        let width = usize::from(a.short(tags::COLUMNS).unwrap_or_default());
        let height = usize::from(a.short(tags::ROWS).unwrap_or_default());
        let (kind, packed) = storage(a)?;
        let (bits, shift) = bits(a, kind, packed)?;
        let color = color(a)?;
        let format = Self {
            width,
            height,
            kind,
            bits,
            shift,
            packed,
            color,
            signed: a.short(tags::PIXEL_REPRESENTATION) == Some(1),
            planar: a.short(tags::PLANAR_CONFIGURATION) == Some(1),
            scale: [
                a.number(tags::RESCALE_SLOPE).unwrap_or(1.),
                a.number(tags::RESCALE_INTERCEPT).unwrap_or(0.),
            ],
        };
        if format.rgb()
            && (format.signed || format.bits > 32 || matches!(kind, Kind::F32 | Kind::F64))
        {
            return Err("Unsupported DICOM color samples".into());
        }
        if !format.scale.iter().all(|x| x.is_finite()) || format.scale[0] == 0. {
            return Err("Invalid DICOM rescale parameters".into());
        }
        if !(1..=16384).contains(&width)
            || !(1..=16384).contains(&height)
            || format.len() * format.components() * kind.size() > FRAME_LIMIT
            || format.len() > 16 << 20
        {
            return Err("DICOM image exceeds preview dimensions".into());
        }
        Ok(format)
    }

    pub fn len(self) -> usize {
        self.width * self.height
    }
    pub fn rgb(self) -> bool {
        !matches!(self.color, Color::White | Color::Black)
    }
    pub fn components(self) -> usize {
        if self.rgb() { 3 } else { 1 }
    }

    fn integer(self, raw: u32) -> f64 {
        // Shift the high stored bit to bit 31 before sign extension. Ignore
        // embedded overlay bits and unused padding outside the stored word.
        let left = 32 - self.bits;
        let kept = (raw >> self.shift) << left;
        if self.signed {
            ((kept as i32) >> left) as f64
        } else {
            (kept >> left) as f64
        }
    }

    pub fn sample(self, bytes: &[u8], index: usize, little: bool) -> Option<f64> {
        let n = self.kind.value(bytes, index, little)?;
        if matches!(self.kind, Kind::F32 | Kind::F64) {
            Some(n)
        } else {
            Some(self.integer(n as u32))
        }
    }

    pub fn calibrated(self, sample: f64) -> f32 {
        sample.mul_add(self.scale[0], self.scale[1]) as f32
    }

    pub fn channel(self, unsigned: f64) -> u8 {
        let max = (1u64 << self.bits) - 1;
        (unsigned * 255. / max as f64).round() as u8
    }
}

fn color(a: &Attributes) -> Result<Color, String> {
    let n = a.short(tags::SAMPLES_PER_PIXEL).unwrap_or(1);
    match (n, a.text(tags::PHOTOMETRIC_INTERPRETATION)) {
        (1, Some("MONOCHROME1")) => Ok(Color::White),
        (1, Some("MONOCHROME2") | None) => Ok(Color::Black),
        (3, Some("RGB" | "YBR_RCT" | "YBR_ICT")) => Ok(Color::Rgb),
        (3, Some("YBR_FULL")) => Ok(Color::Ybr),
        (3, Some("YBR_FULL_422")) => Ok(Color::Packed422),
        _ => Err("Unsupported DICOM color interpretation".into()),
    }
}

fn storage(a: &Attributes) -> Result<(Kind, bool), String> {
    match (a.pixel_tag, a.short(tags::BITS_ALLOCATED)) {
        (tags::FLOAT_PIXEL_DATA, _) => Ok((Kind::F32, false)),
        (tags::DOUBLE_FLOAT_PIXEL_DATA, _) => Ok((Kind::F64, false)),
        (_, Some(1)) => Ok((Kind::U8, true)),
        (_, Some(8)) => Ok((Kind::U8, false)),
        (_, Some(16)) => Ok((Kind::U16, false)),
        (_, Some(32)) => Ok((Kind::U32, false)),
        _ => Err("Unsupported DICOM sample type".into()),
    }
}

fn bits(a: &Attributes, kind: Kind, packed: bool) -> Result<(u32, u32), String> {
    let allocated = if packed { 1 } else { kind.size() as u32 * 8 };
    if matches!(kind, Kind::F32 | Kind::F64) {
        return Ok((allocated, 0));
    }
    let bits = a.short(tags::BITS_STORED).map_or(allocated, u32::from);
    let end = a.short(tags::HIGH_BIT).map_or(bits, |v| u32::from(v) + 1);
    if bits == 0 || end > allocated || bits > end {
        return Err("Invalid stored bit range".into());
    }
    Ok((bits, end - bits))
}

pub(super) struct Image {
    pub a: Attributes,
    pub format: Format,
    pub frames: usize,
    pub space: Space,
    pub positioned: bool,
    pub oriented: bool,
}

impl Image {
    pub fn read(file: &File) -> Result<Self, String> {
        Self::with_columns(file, &[])
    }

    pub(super) fn with_columns(
        file: &File,
        columns: &[super::DicomColumn],
    ) -> Result<Self, String> {
        let a = super::header::read(file, columns)?;
        let format = Format::parse(&a)?;
        let frames = a.number(tags::NUMBER_OF_FRAMES).unwrap_or(1);
        if !(1..=65536).contains(&frames) {
            return Err("Invalid DICOM frame count".into());
        }
        let (space, positioned, oriented) = space(&a)?;
        Ok(Self {
            a,
            format,
            frames,
            space,
            positioned,
            oriented,
        })
    }

    /// Multi-frame images are not always spatial stacks. When offsets are
    /// irregular or ambiguous, expose the frames individually.
    pub fn stack_space(&self) -> Option<Space> {
        if self.frames < 2 || !self.oriented {
            return None;
        }
        let mut space = self.space;
        let step = if let Some(values) = self.a.text(tags::GRID_FRAME_OFFSET_VECTOR) {
            let offsets: Vec<f32> = values
                .split('\\')
                .map(|s| s.trim().parse())
                .collect::<Result<_, _>>()
                .ok()?;
            if offsets.len() != self.frames || !offsets.iter().all(|x| x.is_finite()) {
                return None;
            }
            // A nonzero first value is only defined for absolute axial Z.
            if offsets[0] != 0.
                && (offsets[0] != space.origin.z
                    || self.a.decimals(tags::IMAGE_ORIENTATION_PATIENT)
                        != Some([1., 0., 0., 0., 1., 0.]))
            {
                return None;
            }
            let step = offsets[1] - offsets[0];
            if offsets
                .windows(2)
                .any(|p| (p[1] - p[0] - step).abs() > 0.001 * step.abs())
            {
                return None;
            }
            step
        } else {
            self.a.number::<f32>(tags::SPACING_BETWEEN_SLICES)?
        };
        space.axes[2] = space.axes[2].normalize() * step;
        space.valid().then_some(space)
    }

    pub fn compressed(&self) -> bool {
        !matches!(
            self.a.syntax,
            Syntax::Big | Syntax::Little | Syntax::Implicit
        )
    }

    pub fn name(&self) -> &str {
        match self.a.text(tags::MODALITY) {
            Some(
                name @ ("CT" | "MR" | "US" | "DX" | "MG" | "CR" | "NM" | "PT" | "XA" | "RTDOSE"
                | "SEG" | "SC" | "OT"),
            ) => name,
            _ => "DICOM",
        }
    }

    pub fn window(&self) -> Option<Window> {
        let c: f32 = self.a.number(tags::WINDOW_CENTER)?;
        let w: f32 = self.a.number(tags::WINDOW_WIDTH)?;
        let (center, width) = match self.a.text(tags::VOILUT_FUNCTION).unwrap_or("LINEAR") {
            "LINEAR" if w >= 1. => (c - 0.5, w - 1.),
            "LINEAR_EXACT" if w > 0. => (c, w),
            _ => return None,
        };
        let low = center - width / 2.;
        let high = center + width / 2.;
        (low.is_finite() && high.is_finite()).then_some(Window { low, high })
    }

    pub fn identifier(&self, key: Tag) -> &str {
        self.a.text(key).unwrap_or_default()
    }
}

fn space(a: &Attributes) -> Result<(Space, bool, bool), String> {
    let spacing = a.decimals::<2>(tags::PIXEL_SPACING);
    let [h, w] = spacing.unwrap_or([1., 1.]);
    let d = a
        .number::<f32>(tags::SPACING_BETWEEN_SLICES)
        .or_else(|| a.number(tags::SLICE_THICKNESS))
        .unwrap_or(1.)
        .abs();
    let pos = a.decimals(tags::IMAGE_POSITION_PATIENT);
    let (x, y, oriented) =
        if let Some([x, y, z, u, v, w]) = a.decimals(tags::IMAGE_ORIENTATION_PATIENT) {
            let col = Vec3::new(x, y, z) * LPS;
            let row = Vec3::new(u, v, w) * LPS;
            if col.dot(row).abs() > 0.02 {
                return Err("Invalid DICOM orientation".into());
            }
            (col.normalize_or_zero(), row.normalize_or_zero(), true)
        } else {
            (Vec3::X, Vec3::Y, false)
        };
    let mm = spacing.is_some_and(|[dy, dx]| dx > 0. && dy > 0.);
    let axes = [
        x * if mm { w } else { 1. },
        y * if mm { h } else { 1. },
        x.cross(y).normalize_or_zero() * if d > 0. { d } else { 1. },
    ];
    let mut space = Space {
        axes,
        origin: Vec3::from_array(pos.unwrap_or_default()) * LPS,
        mm,
        anatomical: oriented,
    };
    if !oriented {
        // With no anatomical orientation a DICOM image is a raster, stored top to bottom.
        space.axes[1] *= -1.;
    }
    if !space.valid() {
        return Err("Invalid DICOM spatial calibration".into());
    }
    Ok((space, pos.is_some(), oriented))
}
