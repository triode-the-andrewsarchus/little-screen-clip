//! Keep ordinary saved PNG and WebP images encoded. Only TIFF needs conversion
//! to cross the existing artwork protocol.
use super::Result;
use image::{
    DynamicImage, ImageEncoder,
    codecs::png::{CompressionType, FilterType, PngEncoder},
};
use std::io::Cursor;
use tiff::{
    ColorType,
    decoder::{Decoder, DecodingResult, Limits},
    tags::Tag,
};

pub fn prepare(data: Vec<u8>) -> Result<Option<Vec<u8>>> {
    if !data.starts_with(b"II*\0") && !data.starts_with(b"MM\0*") {
        return Ok(Some(data));
    }
    let mut image = match decode(&data) {
        Ok(Some(image)) => image,
        Ok(None) | Err(tiff::TiffError::UnsupportedError(_)) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    if image.width().max(image.height()) > 1440 {
        image = image.thumbnail(1440, 1440);
    }
    let mut png = Vec::new();
    PngEncoder::new_with_quality(&mut png, CompressionType::Fast, FilterType::NoFilter)
        .write_image(
            image.as_bytes(),
            image.width(),
            image.height(),
            image.color().into(),
        )?;
    Ok(Some(png))
}

fn decode(bytes: &[u8]) -> tiff::TiffResult<Option<DynamicImage>> {
    let mut limits = Limits::default();
    limits.decoding_buffer_size = 128 << 20;
    limits.intermediate_buffer_size = 32 << 20;
    let mut decoder = Decoder::new(Cursor::new(bytes))?.with_limits(limits);
    let (w, h) = decoder.dimensions()?;
    if w == 0 || h == 0 || u64::from(w) * u64::from(h) > 32 << 20 {
        return Err(tiff::TiffError::LimitsExceeded);
    }
    let color = decoder.colortype()?;
    if !matches!(color, ColorType::RGBA(8) | ColorType::RGB(8)) {
        return Ok(None);
    }
    for tag in [Tag::PlanarConfiguration, Tag::Orientation] {
        if decoder.find_tag_unsigned::<u16>(tag)?.unwrap_or(1) != 1 {
            return Ok(None);
        }
    }
    let associated = decoder
        .find_tag_unsigned_vec::<u16>(Tag::ExtraSamples)?
        .is_some_and(|tags| tags.first() == Some(&1));
    let DecodingResult::U8(mut data) = decoder.read_image()? else {
        return Ok(None);
    };
    if color == ColorType::RGBA(8) {
        if associated {
            clip_kernels::pixels::unpremultiply(&mut data);
        }
        Ok(image::RgbaImage::from_raw(w, h, data).map(DynamicImage::ImageRgba8))
    } else {
        Ok(image::RgbImage::from_raw(w, h, data).map(DynamicImage::ImageRgb8))
    }
}
