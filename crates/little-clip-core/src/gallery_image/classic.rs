//! Bounded, data-only SGI and X11 image readers. Never preprocess or compile
//! the C declarations in an X bitmap or pixmap.
mod sgi;
#[cfg(test)]
mod tests;
mod xbm;
mod xpm;

use image::{ColorType, ImageDecoder, ImageError, ImageResult, hooks::GenericReader};
use std::{
    borrow::Cow,
    io::{Read, Seek, SeekFrom},
};

const PREFIX: usize = 64 << 10;
const XPM: &[u8] = b"/* XPM";
const XPM2: &[u8] = b"! XPM2";

/// Checks the image signature before claiming a shared filename extension.
/// Takes a lowercase extension and up to the first 64 KiB of the file.
pub fn recognizes(ext: &str, bytes: &[u8]) -> bool {
    let bytes = &bytes[..bytes.len().min(PREFIX)];
    match ext {
        "sgi" | "rgb" | "rgba" => sgi::header(bytes).is_some(),
        "pgm" => matches!(bytes, [b'P', b'2' | b'5', sep, ..] if sep.is_ascii_whitespace()),
        "xpm" => xpm::header(start(bytes)).is_some(),
        "xbm" => xbm::header(start(bytes)).is_some(),
        _ => false,
    }
}

// The image crate checks only the first 16 bytes for hook signatures.
// Borrow past the optional BOM and leading C comments without copying pixels.
fn start(bytes: &[u8]) -> &[u8] {
    let mut rest = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    while bytes.len() - rest.len() < PREFIX {
        rest = rest.trim_ascii_start();
        if rest.starts_with(XPM) {
            break;
        }
        if let Some(body) = rest.strip_prefix(b"/*") {
            let Some(i) = body.windows(2).position(|w| w == b"*/") else {
                break;
            };
            rest = &body[i + 2..];
        } else if let Some(body) = rest.strip_prefix(b"//") {
            let Some(i) = body.iter().position(|&b| b == b'\n') else {
                break;
            };
            rest = &body[i + 1..];
        } else {
            break;
        }
    }
    rest
}

pub(crate) fn source<'a>(bytes: &'a [u8], mime: Option<&str>) -> Cow<'a, [u8]> {
    if matches!(
        mime,
        None | Some("image/x-xpixmap" | "image/x-xbitmap" | "image/xbm" | "image/xpm")
    ) {
        let prefix = &bytes[..bytes.len().min(PREFIX)];
        let head = start(prefix);
        if head.starts_with(XPM)
            || head.starts_with(XPM2)
            || head.starts_with(b"#define")
            || head.starts_with(b"# define")
        {
            return Cow::Borrowed(&bytes[prefix.len() - head.len()..]);
        }
    }
    Cow::Borrowed(bytes)
}

pub(crate) fn register_decoding_hooks() {
    use image::hooks::{register_decoding_hook, register_format_detection_hook};
    for ext in ["sgi", "rgb", "rgba", "xpm", "xbm"] {
        register_decoding_hook(
            ext.into(),
            Box::new(|reader| Ok(Box::new(Decoder::new(reader)?))),
        );
    }
    for magic in [b"\x01\xda\0\x01\0", b"\x01\xda\0\x02\0"] {
        register_format_detection_hook("sgi".into(), magic, Some(b"\xff\xff\xfe\xff\xff"));
    }
    for magic in [XPM, XPM2] {
        register_format_detection_hook("xpm".into(), magic, None);
    }
    for magic in [b"#define".as_slice(), b"# define"] {
        register_format_detection_hook("xbm".into(), magic, None);
    }
}

struct Header {
    width: u32,
    height: u32,
    color: ColorType,
    layout: Layout,
}
enum Layout {
    Sgi { rle: bool },
    Bitmap { word: bool },
    Pixmap { colors: usize, cpp: usize },
}

struct Decoder<'a> {
    reader: GenericReader<'a>,
    len: usize,
    header: Header,
}
fn invalid() -> ImageError {
    ImageError::Decoding(image::error::DecodingError::new(
        image::error::ImageFormatHint::Name("SGI/X11".into()),
        "Invalid, oversized or unsupported image",
    ))
}
impl<'a> Decoder<'a> {
    fn new(mut reader: GenericReader<'a>) -> ImageResult<Self> {
        let len = reader.seek(SeekFrom::End(0))?;
        if len > crate::item::MAX_IMAGE_SOURCE_BYTES as u64 {
            return Err(invalid());
        }
        let len = len as usize;
        reader.rewind()?;
        let mut prefix = vec![0; len.min(512)];
        reader.read_exact(&mut prefix)?;
        if prefix.starts_with(b"\x01\xda") {
            if len < 512 {
                return Err(invalid());
            }
        } else if len > 512 {
            prefix.resize(len.min(PREFIX), 0);
            reader.read_exact(&mut prefix[512..])?;
        }
        let header = sgi::header(&prefix)
            .or_else(|| xbm::header(&prefix))
            .or_else(|| xpm::header(&prefix))
            .ok_or_else(invalid)?;
        let mut limits = crate::item::raster_preview_limits();
        if header.width == 0 || header.height == 0 {
            return Err(invalid());
        }
        limits.reserve_buffer(header.width, header.height, header.color)?;
        Ok(Self {
            reader,
            len,
            header,
        })
    }
}
impl ImageDecoder for Decoder<'_> {
    fn dimensions(&self) -> (u32, u32) {
        (self.header.width, self.header.height)
    }
    fn color_type(&self) -> ColorType {
        self.header.color
    }
    fn set_limits(&mut self, mut limits: image::Limits) -> ImageResult<()> {
        limits.check_support(&image::LimitSupport::default())?;
        limits.check_dimensions(self.header.width, self.header.height)?;
        limits.reserve(self.len as u64)?;
        let width = u64::from(self.header.width);
        match self.header.layout {
            Layout::Pixmap { colors, cpp } => {
                limits.reserve((colors * (cpp + 96)) as u64 + width * cpp as u64)
            }
            Layout::Sgi { rle: true } => limits.reserve(width * 2),
            _ => Ok(()),
        }
    }
    fn read_image(mut self, buf: &mut [u8]) -> ImageResult<()> {
        if self.total_bytes() != buf.len() as u64 {
            return Err(invalid());
        }
        self.reader.rewind()?;
        let mut data = vec![0; self.len];
        self.reader.read_exact(&mut data)?;
        match self.header.layout {
            Layout::Sgi { rle } => sgi::decode(&data, &self.header, rle, buf),
            Layout::Bitmap { word } => xbm::decode(&data, self.header.width as usize, word, buf),
            Layout::Pixmap { colors, cpp } => {
                xpm::decode(&data, self.header.width as usize, colors, cpp, buf)
            }
        }
        .ok_or_else(invalid)
    }
    fn read_image_boxed(self: Box<Self>, buf: &mut [u8]) -> ImageResult<()> {
        (*self).read_image(buf)
    }
}
