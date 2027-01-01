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
    let colors = swatches(ext, bytes)?;
    Ok(Preview::new(
        format!("{} · {} swatches", ext.to_ascii_uppercase(), colors.len()),
        Content::Swatches(colors),
    ))
}

pub fn swatches(ext: &str, bytes: &[u8]) -> Result<Vec<Swatch>, String> {
    let colors = match ext {
        "act" => act(bytes),
        "ase" => ase(bytes),
        "pal" if bytes.starts_with(b"RIFF") => riff(bytes),
        _ => text_palette(bytes),
    }
    .filter(|v| !v.is_empty())
    .ok_or("Invalid or unsupported palette")?;
    Ok(colors)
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

pub struct CubeHeader {
    pub title: String,
    pub n: usize,
    pub min: [f32; 3],
    pub max: [f32; 3],
}

struct Cube {
    header: CubeHeader,
    data: Vec<[f32; 3]>,
}

// Parse each number directly out of its row. The partial parser stops
// before a comment, but a suffix such as "0.2foo" must still be rejected.
fn triple(mut line: &str) -> Option<[f32; 3]> {
    let mut values = [0.; 3];
    for value in &mut values {
        line = line.trim_start();
        let (x, used) = fast_float2::parse_partial::<f32, _>(line).ok()?;
        line = &line[used..];
        if !x.is_finite()
            || line
                .chars()
                .next()
                .is_some_and(|c| !c.is_whitespace() && c != '#')
        {
            return None;
        }
        *value = x;
    }
    Some(values)
}

impl CubeHeader {
    fn empty() -> Self {
        Self {
            title: String::new(),
            n: 0,
            min: [0.; 3],
            max: [1.; 3],
        }
    }

    /// Read directives only. Stop at the first grid row even for a huge LUT.
    pub fn read(text: &str) -> Option<Self> {
        let mut header = Self::empty();
        for line in text.lines().map(str::trim_start) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if !line.starts_with(|c: char| c.is_ascii_uppercase()) {
                break;
            }
            header.directive(line)?;
        }
        header.valid().then_some(header)
    }
    fn valid(&self) -> bool {
        self.n > 0
            && (0..3).all(|i| self.min[i] < self.max[i] && (self.max[i] - self.min[i]).is_finite())
    }
    fn directive(&mut self, line: &str) -> Option<()> {
        let directive = line.split('#').next()?;
        let (key, rest) = directive
            .split_once(char::is_whitespace)
            .unwrap_or((directive, ""));
        match key {
            "TITLE" => self.title = rest.trim().trim_matches('"').chars().take(512).collect(),
            "LUT_3D_SIZE" => {
                self.n = rest
                    .split_whitespace()
                    .next()?
                    .parse()
                    .ok()
                    .filter(|n| (2..=129).contains(n))?
            }
            "DOMAIN_MIN" => self.min = triple(rest)?,
            "DOMAIN_MAX" => self.max = triple(rest)?,
            _ => return None,
        }
        Some(())
    }
}
impl Cube {
    fn parse(text: &str) -> Option<Self> {
        let mut lut = Self {
            header: CubeHeader::empty(),
            data: Vec::new(),
        };
        for line in text.lines().map(str::trim_start) {
            match line.as_bytes().first() {
                None | Some(b'#') => continue,
                Some(b'A'..=b'Z') => lut.header.directive(line)?,
                _ if lut.data.len() < lut.header.n.pow(3) => lut.data.push(triple(line)?),
                _ => return None,
            }
        }
        (lut.header.valid() && lut.data.len() == lut.header.n.pow(3)).then_some(lut)
    }

    // Chart inputs are 8-bit. Compute each channel's two offsets and
    // weights only once, preserving red-fastest .cube order.
    fn sampler(&self) -> impl Fn([u8; 3]) -> [u8; 3] + '_ {
        type Axis = [(usize, f32); 2];
        let table: [[Axis; 256]; 3] = std::array::from_fn(|i| {
            let stride = self.header.n.pow(i as u32);
            let span = self.header.max[i] - self.header.min[i];
            std::array::from_fn(|byte| {
                let x = ((byte as f32 / 255. - self.header.min[i]) / span).clamp(0., 1.)
                    * (self.header.n - 1) as f32;
                let low = x as usize;
                let high = (low + 1).min(self.header.n - 1);
                [(stride * low, 1. - x.fract()), (stride * high, x.fract())]
            })
        });
        move |[red, green, blue]| {
            let mut sum = [0.; 3];
            for (b, wb) in table[2][blue as usize] {
                for (g, wg) in table[1][green as usize] {
                    for (r, wr) in table[0][red as usize] {
                        let weight = wb * wg * wr;
                        for (channel, x) in sum.iter_mut().zip(self.data[b + g + r]) {
                            *channel += weight * x;
                        }
                    }
                }
            }
            sum.map(channel)
        }
    }
}

// A single texture carries both versions of the same photograph and chart.
// Build the source only once, off the UI thread. The LUT never changes the
// cached pixels, even when several files are being previewed concurrently.
const WIDTH: u32 = 384;
const PHOTO_HEIGHT: u32 = WIDTH * 3 / 4;
const RAMP_HEIGHT: u32 = PHOTO_HEIGHT / 2;
pub const PHOTO_FRACTION: f32 = PHOTO_HEIGHT as f32 / (PHOTO_HEIGHT + RAMP_HEIGHT) as f32;

fn reference_chart() -> image::RgbImage {
    const PHOTO: &[u8; (3 * WIDTH * PHOTO_HEIGHT) as usize] =
        include_bytes!(concat!(env!("OUT_DIR"), "/lut_reference.rgb"));
    let (pixels, _) = PHOTO.as_chunks::<3>();
    image::RgbImage::from_fn(WIDTH, PHOTO_HEIGHT + RAMP_HEIGHT, |x, y| {
        if y < PHOTO_HEIGHT {
            return image::Rgb(pixels[(y * WIDTH + x) as usize]);
        }
        let y = y - PHOTO_HEIGHT;
        let u = x as f32 / (WIDTH - 1) as f32;
        let v = y as f32 / (RAMP_HEIGHT - 1) as f32;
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
        image::Rgb(rgb.map(channel))
    })
}

pub(super) fn cube(text: &str) -> Result<Preview, String> {
    static REFERENCE: std::sync::LazyLock<image::RgbImage> =
        std::sync::LazyLock::new(reference_chart);
    let lut = Cube::parse(text).ok_or("Expected a complete 3D .cube table")?;
    let apply = lut.sampler();
    let source = &*REFERENCE;
    let mut chart = image::RgbaImage::new(WIDTH * 2, source.height());
    for (x, y, &image::Rgb(rgb)) in source.enumerate_pixels() {
        let [r, g, b] = rgb;
        chart.put_pixel(x, y, image::Rgba([r, g, b, 255]));
        let [r, g, b] = apply(rgb);
        chart.put_pixel(x + WIDTH, y, image::Rgba([r, g, b, 255]));
    }
    Ok(Preview {
        title: format!("3D LUT · {}³ · Original / graded", lut.header.n),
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
        let apply = c.sampler();
        for value in 0..=255 {
            let rgb = [value, 255 - value, value / 2];
            assert_eq!(apply(rgb), rgb);
        }
        assert!(Cube::parse("LUT_3D_SIZE 2\n1 1 1").is_none());
    }

    #[test]
    fn lookup_clamps_each_axis_and_accepts_comments_and_exponents() {
        let table = "TITLE \"unit\"\r\nLUT_3D_SIZE 2 # comment\n\
                     DOMAIN_MIN +2.5e-1 0 0\nDOMAIN_MAX .75 1 .5\n\
                     0 0 0#black\n1 0 0\n0\t1 0\n1 1 0\n0 0 1\n1 0 1\n0 1 1\n1 1 1";
        let cube = Cube::parse(table).unwrap();
        let apply = cube.sampler();
        assert_eq!(apply([0, 20, 255]), [0, 20, 255]);
        assert_eq!(apply([128, 127, 64]), [129, 127, 128]);
        assert_eq!(apply([255, 255, 0]), [255, 255, 0]);
        for bad in [
            "0-1 0",
            "0 NaN 1",
            "0 1 2foo",
            "1 0 1e",
            "1 0 1e500",
            "0 0#1",
        ] {
            assert!(triple(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn photograph_and_ramps_each_have_a_graded_copy() {
        let lut = "LUT_3D_SIZE 2\n1 0 0\n0 0 0\n1 1 0\n0 1 0\n1 0 1\n0 0 1\n1 1 1\n0 1 1";
        let chart = cube(lut).unwrap().image.unwrap();
        assert_eq!(chart.width, WIDTH * 2);
        assert_eq!(chart.height, PHOTO_HEIGHT + RAMP_HEIGHT);
        let mut distinct = std::collections::BTreeSet::new();
        let (pixels, tail) = chart.premultiplied_rgba.as_chunks::<4>();
        assert!(tail.is_empty());
        let (rows, tail) = pixels.as_chunks::<{ 2 * WIDTH as usize }>();
        assert!(tail.is_empty());
        assert_eq!(rows.len(), chart.height as usize);
        for (y, row) in rows.iter().enumerate() {
            let (input, output) = row.split_at(WIDTH as usize);
            for (before, after) in input.iter().zip(output) {
                assert_eq!(*after, [255 - before[0], before[1], before[2], 255]);
                if y < PHOTO_HEIGHT as usize && distinct.len() < 512 {
                    distinct.insert(before);
                }
            }
        }
        assert_eq!(distinct.len(), 512);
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
