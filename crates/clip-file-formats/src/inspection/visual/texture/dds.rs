//! Microsoft DDS, including the optional DX10 extension. The fixed-size
//! header is described at <https://learn.microsoft.com/windows/win32/direct3ddds/dds-header>.
//! Support 1D/2D arrays and complete cubes. A volume needs a different UI.
use super::super::{at, le32_at};
use super::{Format, Header, Level, Result, RgbaImage, dword};

#[derive(Clone, Copy)]
pub(super) enum Alpha {
    Straight,
    Premultiplied,
    Opaque,
}

impl Alpha {
    pub(super) fn apply(self, image: &mut RgbaImage) {
        match self {
            Self::Straight => (),
            Self::Premultiplied => clip_kernels::pixels::unpremultiply(image.as_mut()),
            Self::Opaque => {
                for pixel in image.pixels_mut() {
                    pixel[3] = 255;
                }
            }
        }
    }
}

/// Bit fields for uncompressed integer colors, in RGBA order.
#[derive(Clone, Copy)]
pub(super) struct Masks(u32, [u32; 4]);

impl Masks {
    pub(super) const RGB10A2: Self = Self(32, [0x3ff, 0xffc00, 0x3ff00000, 0xc0000000]);
    pub(super) const RGB565: Self = Self(16, [0xf800, 0x7e0, 0x1f, 0]);
    pub(super) const ARGB1555: Self = Self(16, [0x7c00, 0x3e0, 0x1f, 0x8000]);
    pub(super) const ARGB4444: Self = Self(16, [0xf00, 0xf0, 0xf, 0xf000]);

    pub(super) fn bytes(self) -> usize {
        (self.0 / 8) as usize
    }

    pub(super) fn name(self) -> String {
        let [r, g, b, a] = self.1.map(u32::count_ones);
        format!("{}-bit RGBA ({r}/{g}/{b}/{a})", self.0)
    }

    fn validate(self) -> Result<Self> {
        if !matches!(self.0, 8 | 16 | 24 | 32) {
            return Err("Unsupported DDS color depth".into());
        }
        let mut used = 0;
        for mask in self.1.into_iter().filter(|m| *m != 0) {
            let shifted = mask >> mask.trailing_zeros();
            if mask & used != 0
                || 32 - mask.leading_zeros() > self.0
                || shifted.trailing_ones() != shifted.count_ones()
            {
                return Err("Invalid DDS channel masks".into());
            }
            used |= mask;
        }
        Ok(self)
    }

    pub(super) fn decode(self, bytes: &[u8]) -> u32 {
        let mut word = [0; 4];
        word[..bytes.len()].copy_from_slice(bytes);
        let value = u32::from_le_bytes(word);
        let [r, g, b, a] = self.1.map(|mask| {
            if mask == 0 {
                return 255;
            }
            let shift = mask.trailing_zeros();
            let max = u64::from(mask >> shift);
            ((u64::from((value & mask) >> shift) * 255 + max / 2) / max) as u8
        });
        u32::from_le_bytes([b, g, r, a])
    }
}

fn uncompressed(data: &[u8], flags: usize) -> Result<Format> {
    let bits = le32_at(data, 88)?;
    let r = le32_at(data, 92)?;
    let g = le32_at(data, 96)?;
    let b = le32_at(data, 100)?;
    let a = le32_at(data, 104)?;
    let alpha = if flags & 1 != 0 { a } else { 0 };
    // DDPF_RGB, DDPF_LUMINANCE and DDPF_ALPHA use different channel rules.
    match (flags & 0x20042, bits, [r, g, b, alpha]) {
        (0x40, 24, [0xff, 0xff00, 0xff0000, 0]) => Ok(Format::Bytes("RGB")),
        (0x40, 24, [0xff0000, 0xff00, 0xff, 0]) => Ok(Format::Bytes("BGR")),
        (0x40, 32, [0xff, 0xff00, 0xff0000, 0xff000000]) => Ok(Format::Bytes("RGBA")),
        (0x40, 32, [0xff0000, 0xff00, 0xff, 0xff000000]) => Ok(Format::Bytes("BGRA")),
        (0x40, 32, [0xff0000, 0xff00, 0xff, 0]) => Ok(Format::Bytes("BGRX")),
        (0x40, _, masks) if r != 0 && g != 0 && b != 0 => {
            Ok(Format::Packed(Masks(bits, masks).validate()?))
        }
        (0x20000, 8, [0xff, 0, 0, 0]) => Ok(Format::Bytes("L")),
        (0x20000, 16, [0xff, 0, 0, 0xff00]) => Ok(Format::Bytes("LA")),
        (2, 8, _) => Ok(Format::Bytes("A")),
        _ => Ok(Format::Other),
    }
}

fn legacy(data: &[u8], h: &mut Header, flags: usize, code: &[u8; 4]) -> Result<Alpha> {
    let caps = dword(data, 112)?;
    if caps & 0xfe00 != 0 {
        if caps & 0xfe00 != 0xfe00 {
            return Err("Incomplete DDS cubemap face set".into());
        }
        h.faces = 6;
    }
    if flags & 4 == 0 {
        h.format = uncompressed(data, flags)?;
        h.encoding = format!("DDS · {} bits per pixel", dword(data, 88)?);
    } else {
        h.format = Format::fourcc(code);
        h.encoding = if code.iter().all(u8::is_ascii_graphic) {
            format!("DDS · {}", String::from_utf8_lossy(code))
        } else {
            format!("DDS · D3D format {}", u32::from_le_bytes(*code))
        };
        if matches!(code, b"DXT2" | b"DXT4") {
            return Ok(Alpha::Premultiplied);
        }
    }
    Ok(Alpha::Straight)
}

fn dx10(data: &[u8], h: &mut Header) -> Result<Alpha> {
    let format = dword(data, 128)?;
    let dimension = dword(data, 132)?;
    let cube = dword(data, 136)? & 4 != 0;
    if dimension != 3 && !(dimension == 2 && h.height == 1 && !cube) {
        return Err("Expected a 1D or 2D DDS texture".into());
    }
    h.layers = dword(data, 140)?;
    h.faces = if cube { 6 } else { 1 };
    h.format = Format::dxgi(format);
    h.encoding = format!("DDS DX10 · DXGI {format}");
    match dword(data, 144)? & 7 {
        0 | 1 => Ok(Alpha::Straight),
        2 => Ok(Alpha::Premultiplied),
        3 => Ok(Alpha::Opaque),
        _ => {
            h.format = Format::Other;
            h.encoding += " · custom alpha";
            Ok(Alpha::Straight)
        }
    }
}

fn base_header(data: &[u8]) -> Result<Header<'_>> {
    if !data.starts_with(b"DDS ") || dword(data, 4)? != 124 || dword(data, 76)? != 32 {
        return Err("Invalid DDS header".into());
    }
    if dword(data, 112)? & 0x200000 != 0 || dword(data, 24)? > 1 {
        return Err("Volume DDS textures are unsupported".into());
    }
    Ok(Header {
        height: dword(data, 12)?,
        width: dword(data, 16)?,
        layers: 1,
        faces: 1,
        levels: dword(data, 28)?.max(1),
        format: Format::Other,
        encoding: String::new(),
        padded: false,
        frames: false,
        vtf: None,
    })
}

fn header(data: &[u8]) -> Result<(Header<'_>, Alpha, &[u8])> {
    let mut h = base_header(data)?;
    let flags = dword(data, 80)?;
    let code = at::<4>(data, 84)?;
    let (alpha, start) = if flags & 4 != 0 && &code == b"DX10" {
        (dx10(data, &mut h)?, 148)
    } else {
        (legacy(data, &mut h, flags, &code)?, 128)
    };
    h.validate()?;
    if h.faces == 6 && h.width != h.height {
        return Err("Non-square DDS cubemap faces".into());
    }
    if h.levels > h.width.max(h.height).ilog2() as usize + 1 {
        return Err("Invalid DDS mip count".into());
    }
    Ok((h, alpha, data.get(start..).ok_or("Missing DDS header")?))
}

fn stride(h: &Header) -> Result<usize> {
    (0..h.levels)
        .try_fold(0usize, |n, i| n.checked_add(h.layout(i).size))
        .ok_or("DDS mip chain size overflow".into())
}

fn storage_size(h: &Header, stride: usize) -> Result<usize> {
    stride
        .checked_mul(h.layers)
        .and_then(|n| n.checked_mul(h.faces))
        .ok_or("DDS surface size overflow".into())
}

fn row_alignment(data: &[u8], h: &mut Header, available: usize) -> Result<()> {
    if h.format.layout().0 != 1 || dword(data, 8)? & 8 == 0 {
        return Ok(());
    }
    let pitch = dword(data, 20)?;
    let tight = h.layout(0).pitch;
    if pitch == 0 {
        return Ok(());
    }
    if pitch != tight.next_multiple_of(4) {
        if pitch != tight {
            return Err("Unsupported DDS row pitch".into());
        }
        return Ok(());
    }
    // Old writers often used DWORD rows. If the top row has both alignments
    // only select padding when the complete payload confirms it.
    h.padded = true;
    if pitch == tight && storage_size(h, stride(h)?)? != available {
        h.padded = false;
    }
    Ok(())
}

pub(super) fn parse(data: &[u8]) -> Result<(Header<'_>, Vec<Level<'_>>)> {
    let (mut h, alpha, pixels) = header(data)?;
    if matches!(h.format, Format::Other) {
        return Ok((h, Vec::new()));
    }
    row_alignment(data, &mut h, pixels.len())?;
    let stride = stride(&h)?;
    let size = storage_size(&h, stride)?;
    let pixels = pixels
        .get(..size)
        .ok_or("Truncated DDS surface or mip chain")?;
    let mut offset = 0;
    let mut levels = Vec::with_capacity(h.levels);
    for i in 0..h.levels {
        levels.push(Level::Chains {
            encoded: &pixels[offset..],
            stride,
            alpha,
        });
        offset += h.layout(i).size;
    }
    Ok((h, levels))
}
