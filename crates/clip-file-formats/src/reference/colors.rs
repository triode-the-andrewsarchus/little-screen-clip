use super::*;
use palette::{FromColor, Lab, Srgb};

pub struct Swatch {
    pub rgb: [u8; 3],
    pub name: String,
}
impl Swatch {
    fn new(rgb: [u8; 3], name: String) -> Self {
        let [r, g, b] = rgb;
        let name = if name.is_empty() {
            format!("#{r:02X}{g:02X}{b:02X}")
        } else {
            name
        };
        Self { rgb, name }
    }
}

pub(super) fn read(ext: &str, bytes: &[u8]) -> Result<Preview, String> {
    let colors = match ext {
        "act" => act(bytes),
        "ase" => ase(bytes),
        "pal" if bytes.starts_with(b"RIFF") => riff(bytes),
        _ => text_palette(bytes),
    }
    .filter(|v| !v.is_empty())
    .ok_or("Invalid or unsupported palette")?;
    Ok(Preview::new(
        format!("{} · {} swatches", ext.to_ascii_uppercase(), colors.len()),
        Content::Swatches(colors),
    ))
}
fn act(bytes: &[u8]) -> Option<Vec<Swatch>> {
    let n = match bytes.len() {
        768 => 256,
        772 => match u16::from_be_bytes([bytes[768], bytes[769]]) {
            0 => 256,
            v => usize::from(v),
        },
        _ => return None,
    };
    Some(
        bytes
            .get(..n.checked_mul(3)?)?
            .as_chunks::<3>()
            .0
            .iter()
            .map(|c| Swatch::new(*c, String::new()))
            .collect(),
    )
}
fn riff(bytes: &[u8]) -> Option<Vec<Swatch>> {
    if bytes.get(8..16)? != b"PAL data" {
        return None;
    }
    let n = usize::from(u16::from_le_bytes(bytes.get(22..24)?.try_into().ok()?));
    Some(
        bytes
            .get(24..24 + 4 * n)?
            .as_chunks::<4>()
            .0
            .iter()
            .take(4096)
            .map(|c| Swatch::new([c[0], c[1], c[2]], String::new()))
            .collect(),
    )
}
fn text_palette(bytes: &[u8]) -> Option<Vec<Swatch>> {
    let text = std::str::from_utf8(bytes)
        .ok()?
        .trim_start_matches('\u{feff}');
    if !text.starts_with("GIMP Palette") && !text.starts_with("JASC-PAL") {
        return None;
    }
    Some(
        text.lines()
            .filter_map(|line| {
                let mut s = line.split_whitespace();
                let c = [
                    s.next()?.parse().ok()?,
                    s.next()?.parse().ok()?,
                    s.next()?.parse().ok()?,
                ];
                Some(Swatch::new(
                    c,
                    s.take(20)
                        .collect::<Vec<_>>()
                        .join(" ")
                        .chars()
                        .take(96)
                        .collect(),
                ))
            })
            .take(4096)
            .collect(),
    )
}
fn take<const N: usize>(buf: &mut &[u8]) -> Option<[u8; N]> {
    buf.split_off(..N)?.try_into().ok()
}
fn ase(bytes: &[u8]) -> Option<Vec<Swatch>> {
    if !bytes.starts_with(b"ASEF") {
        return None;
    }
    let mut src = bytes.get(8..)?;
    let n = u32::from_be_bytes(take(&mut src)?);
    let mut colors = vec![];
    for _ in 0..n.min(4096) {
        let kind = u16::from_be_bytes(take(&mut src)?);
        let size = u32::from_be_bytes(take(&mut src)?) as usize;
        let mut data = src.split_off(..size)?;
        if kind != 1 {
            continue;
        }
        let n = usize::from(u16::from_be_bytes(take(&mut data)?));
        let name = char::decode_utf16(
            data.split_off(..n * 2)?
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_be_bytes(*b)),
        )
        .filter_map(Result::ok)
        .take_while(|&c| c != '\0')
        .take(96)
        .collect();
        if let Some(rgb) = adobe_color(data) {
            colors.push(Swatch::new(rgb, name));
        }
    }
    Some(colors)
}
fn adobe_color(mut data: &[u8]) -> Option<[u8; 3]> {
    let space = take::<4>(&mut data)?;
    let mut component = || {
        let value = f32::from_be_bytes(take(&mut data)?);
        value.is_finite().then_some(value)
    };
    let first = component()?;
    if &space == b"Gray" {
        return Some([channel(first); 3]);
    }
    let components = [first, component()?, component()?];
    let rgb = match &space {
        b"RGB " => components,
        b"CMYK" => {
            let k = component()?;
            components.map(|v| (1. - v) * (1. - k))
        }
        b"LAB " => {
            let [l, a, b] = components;
            let srgb: Srgb = Srgb::from_color(Lab::new(l * 100., a, b));
            [srgb.red, srgb.green, srgb.blue]
        }
        _ => return None,
    };
    Some(rgb.map(channel))
}
fn channel(x: f32) -> u8 {
    (x * 255.).round() as u8
}

struct Cube {
    n: usize,
    min: [f32; 3],
    max: [f32; 3],
    data: Vec<[f32; 3]>,
}
fn triple(mut parts: std::str::SplitWhitespace<'_>) -> Option<[f32; 3]> {
    let mut next = || parts.next()?.parse::<f32>().ok().filter(|v| v.is_finite());
    Some([next()?, next()?, next()?])
}
impl Cube {
    fn parse(text: &str) -> Option<Self> {
        let mut lut = Self {
            n: 0,
            min: [0.; 3],
            max: [1.; 3],
            data: vec![],
        };
        for line in text.lines() {
            let line = line.split('#').next()?.trim();
            let mut parts = line.split_whitespace();
            match parts.next() {
                None | Some("TITLE") => continue,
                Some("LUT_3D_SIZE") => {
                    lut.n = parts
                        .next()?
                        .parse()
                        .ok()
                        .filter(|n| (2..=129).contains(n))?
                }
                Some("DOMAIN_MIN") => lut.min = triple(parts)?,
                Some("DOMAIN_MAX") => lut.max = triple(parts)?,
                _ if lut.data.len() < lut.n.pow(3) => {
                    lut.data.push(triple(line.split_whitespace())?)
                }
                _ => return None,
            }
        }
        (lut.n > 0 && lut.data.len() == lut.n.pow(3) && (0..3).all(|i| lut.min[i] < lut.max[i]))
            .then_some(lut)
    }
    fn apply(&self, p: [f32; 3]) -> [f32; 3] {
        let index: [f32; 3] = std::array::from_fn(|i| {
            ((p[i] - self.min[i]) / (self.max[i] - self.min[i])).clamp(0., 1.) * (self.n - 1) as f32
        });
        let mut result = [0.; 3];
        for corner in 0..8 {
            let mut weight = 1.;
            let mut offset = 0;
            for i in (0..3).rev() {
                let high = corner >> i & 1;
                weight *= if high == 1 {
                    index[i].fract()
                } else {
                    1. - index[i].fract()
                };
                offset = offset * self.n + (index[i] as usize + high).min(self.n - 1);
            }
            for (sum, x) in result.iter_mut().zip(self.data[offset]) {
                *sum += weight * x
            }
        }
        result
    }
}
pub(super) fn cube(text: &str) -> Result<Preview, String> {
    let lut = Cube::parse(text).ok_or("Expected a complete 3D .cube table")?;
    // Both halves use the same reference: a full hue ramp, neutral steps and skin tones.
    let chart = image::RgbaImage::from_fn(768, 144, |x, y| {
        let u = (x % 384) as f32 / 383.;
        let v = y as f32 / 143.;
        let rgb = if y < 96 {
            [0., 4., 2.].map(|shift| {
                let hue = ((u * 6. + shift) % 6. - 3.).abs();
                ((hue - 1.).clamp(0., 1.) * (1. - v) + v) * 0.94
            })
        } else if y < 120 {
            [u; 3]
        } else {
            [u * 0.8 + 0.2, u * 0.74 + 0.11, u * 0.69 + 0.07]
        };
        let [r, g, b] = if x >= 384 { lut.apply(rgb) } else { rgb }.map(channel);
        image::Rgba([r, g, b, 255])
    });
    Ok(Preview {
        title: format!("3D LUT · {}³ · Original / graded", lut.n),
        content: Content::Chart,
        image: Some(ImageThumbnail::from_rgba(chart)),
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identity_preserves_fractional_coordinates() {
        let c =
            Cube::parse("LUT_3D_SIZE 2\n0 0 0\n1 0 0\n0 1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1")
                .unwrap();
        assert_eq!(c.apply([0.125, 0.75, 1.]), [0.125, 0.75, 1.]);
        assert!(Cube::parse("LUT_3D_SIZE 2\n1 1 1").is_none());
    }
    #[test]
    fn names_and_binary_limits() {
        assert_eq!(
            text_palette(b"GIMP Palette\n128 1 0 Rust").unwrap()[0].name,
            "Rust"
        );
        assert!(act(&[0; 768]).unwrap().len() == 256);
        assert!(ase(b"ASEF").is_none());
    }
}
