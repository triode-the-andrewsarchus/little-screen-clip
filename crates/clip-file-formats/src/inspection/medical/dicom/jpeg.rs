//! Reject conflicting sizes before asking a codec to allocate its output.
use super::image::{Color, FRAME_LIMIT, Format};

fn dimensions(format: Format, w: usize, h: usize, channels: usize) -> Result<(), String> {
    if [w, h, channels] != [format.width, format.height, format.components()]
        || format.kind.size() > 2
    {
        return Err("Compressed frame disagrees with DICOM image geometry".into());
    }
    Ok(())
}

pub(super) fn decode(data: &[u8], f: Format) -> Result<Vec<u8>, String> {
    use jpeg_decoder::{Decoder, PixelFormat};
    let mut reader = Decoder::new(data);
    reader.set_max_decoding_buffer_size(FRAME_LIMIT);
    if f.color == Color::Rgb {
        reader.set_color_transform(jpeg_decoder::ColorTransform::RGB);
    }
    reader.read_info().map_err(|e| e.to_string())?;
    let info = reader.info().ok_or("Missing JPEG frame header")?;
    let (components, width) = match info.pixel_format {
        PixelFormat::L8 => (1, 1),
        PixelFormat::L16 => (1, 2),
        PixelFormat::RGB24 => (3, 1),
        _ => return Err("Unsupported JPEG color layout".into()),
    };
    dimensions(f, info.width.into(), info.height.into(), components)?;
    if width != f.kind.size() {
        return Err("JPEG sample size does not match DICOM metadata".into());
    }
    let mut output = reader.decode().map_err(|e| e.to_string())?;
    if cfg!(target_endian = "big") && width == 2 {
        for bytes in output.as_chunks_mut::<2>().0 {
            bytes.reverse();
        }
    }
    Ok(output)
}

pub(super) fn ls(data: &[u8], f: Format) -> Result<Vec<u8>, String> {
    let h = jpegls::read_header(data).map_err(|e| e.to_string())?;
    dimensions(
        f,
        h.width as usize,
        h.height as usize,
        h.component_ids.len(),
    )?;
    if u32::from(h.bits_per_sample) != f.bits {
        return Err("Unexpected JPEG-LS precision".into());
    }
    let options = jpegls::DecodeImageOptions {
        max_decoded_bytes: FRAME_LIMIT,
    };
    let decoded = jpegls::decode_image_with_options(data, &options).map_err(|e| e.to_string())?;
    interleave(f, |i, c| decoded.samples.get(c * f.len() + i).copied())
}

pub(super) fn wavelet(data: &[u8], f: Format) -> Result<Vec<u8>, String> {
    use hayro_jpeg2000::{DecodeSettings, DecoderContext, Image};
    // DICOM encapsulates a bare codestream, not a JP2 box hierarchy. Its SIZ
    // marker records the signedness which the image decoder normalizes away.
    let head = data
        .first_chunk::<43>()
        .ok_or("Short JPEG 2000 codestream")?;
    if !head.starts_with(&[0xff, 0x4f, 0xff, 0x51])
        || usize::from(u16::from_be_bytes([head[40], head[41]])) != f.components()
    {
        return Err("Invalid JPEG 2000 components".into());
    }
    let img = Image::new(
        data,
        &DecodeSettings {
            strict: true,
            ..Default::default()
        },
    )
    .map_err(|e| e.to_string())?;
    dimensions(
        f,
        img.width() as usize,
        img.height() as usize,
        img.color_space().num_channels().into(),
    )?;
    if u32::from(img.original_bit_depth()) != f.bits {
        return Err("JPEG 2000 precision mismatch".into());
    }
    let mut ctx = DecoderContext::default();
    let raster = img.decode(&mut ctx).map_err(|e| e.to_string())?;
    let components = raster.components();
    let max = ((1u32 << f.bits) - 1) as f32;
    interleave(f, |i, c| {
        let n = components.get(c)?.samples().get(i)?.round().clamp(0., max) as i32;
        let signed = data.get(42 + c * 3)? & 128 != 0;
        let shift = if signed { 1 << (f.bits - 1) } else { 0 };
        Some((n - shift) as u16)
    })
}

fn interleave(f: Format, get: impl Fn(usize, usize) -> Option<u16>) -> Result<Vec<u8>, String> {
    let bytes = f.kind.size();
    let mut out = Vec::with_capacity(bytes * f.len() * f.components());
    for i in 0..f.len() {
        for c in 0..f.components() {
            let value = get(i, c).ok_or("Short compressed sample plane")?;
            out.extend_from_slice(&(value << f.shift).to_le_bytes()[..bytes]);
        }
    }
    Ok(out)
}
