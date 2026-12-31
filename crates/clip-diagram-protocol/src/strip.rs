//! A private, versioned alternative to embedding PNG bytes as JSON integers.
//! The SVG is still used on zoom. D2 already has a PNG, and older workers
//! can also return the original JSON response to a new host.
use super::*;
use little_clip_core::ImageThumbnail;

const MAGIC: &[u8; 4] = b"LCD\x01";

pub struct Strip {
    pub image: ImageThumbnail,
    pub svg: String,
    pub warnings: Vec<String>,
}

/// Render a passive strip with the same isolation and budgets as [render_strip].
///
/// # Errors
/// A cancelled request, worker failure or malformed surface is an error.
pub fn render(format: Format, source: &str, cancelled: &AtomicBool) -> Result<Strip, String> {
    let bytes = invoke(format, source, None, None, Mode::Pixels, cancelled)?;
    if cancelled.load(Ordering::Relaxed) {
        return Err("Diagram preview cancelled".into());
    }
    decode(&bytes, format)
}

fn pixel_bytes(meta: &Rendered, format: Format) -> Result<usize, String> {
    meta.validate(format)?;
    if !meta.png.is_empty() {
        return Err("Unexpected encoded diagram in a strip surface".into());
    }
    // validate caps dimensions at 1536 x 1024, including on 32-bit hosts.
    Ok((meta.width * meta.height * 4) as usize)
}

/// Frame the output of an opted-in worker as magic, header length, JSON
/// metadata and one zstd frame of premultiplied RGBA8 pixels.
///
/// # Errors
/// Rejects invalid metadata, inconsistent dimensions or oversized replies.
pub fn encode(format: Format, meta: &Rendered, pixels: &[u8]) -> Result<Vec<u8>, String> {
    if pixel_bytes(meta, format)? != pixels.len() {
        return Err("Diagram raster length mismatch".into());
    }
    let mut data = Vec::with_capacity(meta.svg.len() + 512);
    data.extend_from_slice(MAGIC);
    data.extend_from_slice(&[0; 4]);
    serde_json::to_writer(&mut data, meta).map_err(|e| e.to_string())?;
    let n = data.len() - 8;
    if n > MAX_OUTPUT - 8 {
        return Err("Oversized diagram metadata".into());
    }
    data[4..8].copy_from_slice(&(n as u32).to_le_bytes());
    let compressed = zstd::bulk::compress(pixels, -3).map_err(|e| e.to_string())?;
    if data.len() + compressed.len() > MAX_OUTPUT {
        return Err("Oversized diagram strip".into());
    }
    data.extend_from_slice(&compressed);
    Ok(data)
}

fn decode(bytes: &[u8], format: Format) -> Result<Strip, String> {
    if bytes.len() > MAX_OUTPUT {
        return Err("Oversized diagram strip".into());
    }
    let Some(body) = bytes.strip_prefix(MAGIC) else {
        return legacy(read_response(bytes, format, None)?);
    };
    let (size, body) = body
        .split_first_chunk::<4>()
        .ok_or("Incomplete diagram strip")?;
    let (header, frame) = body
        .split_at_checked(u32::from_le_bytes(*size) as usize)
        .ok_or("Truncated diagram metadata")?;
    let meta: Rendered = serde_json::from_slice(header).map_err(|e| e.to_string())?;
    let length = pixel_bytes(&meta, format)?;
    if zstd::zstd_safe::find_frame_compressed_size(frame) != Ok(frame.len()) {
        return Err("Invalid diagram pixel frame".into());
    }
    // Never allocate from a size in the compressed stream.
    let pixels = zstd::bulk::decompress(frame, length).map_err(|e| e.to_string())?;
    if pixels.len() != length {
        return Err("Incomplete diagram pixel data".into());
    }
    Ok(Strip {
        image: ImageThumbnail {
            width: meta.width,
            height: meta.height,
            premultiplied_rgba: pixels,
        },
        svg: meta.svg,
        warnings: meta.warnings,
    })
}

fn legacy(meta: Rendered) -> Result<Strip, String> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(WIDTH);
    limits.max_image_height = Some(HEIGHT);
    limits.max_alloc = Some(8 * 1024 * 1024);
    let image =
        ImageThumbnail::generate_with_limits(&meta.png, Some("image/png"), WIDTH, HEIGHT, limits)
            .ok_or("Diagram preview pixels unavailable")?;
    if (image.width, image.height) != (meta.width, meta.height) {
        return Err("Diagram preview dimensions disagree".into());
    }
    Ok(Strip {
        image,
        svg: meta.svg,
        warnings: meta.warnings,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    const PIXELS: [u8; 8] = [0, 2, 1, 3, 255, 128, 0, 255];
    const FORMAT: Format = Format::Blockdiag;

    fn meta() -> Rendered {
        Rendered {
            svg: "<svg/>".into(),
            png: vec![],
            width: 2,
            height: 1,
            warnings: vec!["message".into()],
            math: None,
            drawing: None,
            chart_frame: None,
        }
    }

    #[test]
    fn strips_keep_premultiplied_bytes_vectors_and_warnings() {
        let meta = meta();
        let bytes = encode(FORMAT, &meta, &PIXELS).unwrap();
        let strip = decode(&bytes, FORMAT).unwrap();
        assert_eq!((strip.image.width, strip.image.height), (2, 1));
        assert_eq!(strip.image.premultiplied_rgba, PIXELS);
        assert_eq!(strip.svg, meta.svg);
        assert_eq!(strip.warnings, meta.warnings);
        assert!(decode(&bytes, Format::Math).is_err());
    }

    #[test]
    fn packed_strips_require_valid_dimensions_and_one_complete_pixel_frame() {
        let meta = meta();
        assert!(encode(FORMAT, &meta, &PIXELS[..7]).is_err());
        let mut bytes = encode(FORMAT, &meta, &PIXELS).unwrap();
        for i in 0..bytes.len() {
            assert!(decode(&bytes[..i], FORMAT).is_err());
        }
        let offset = 8 + serde_json::to_vec(&meta).unwrap().len();
        bytes.extend_from_within(offset..);
        assert!(decode(&bytes, FORMAT).is_err());
        for n in [1, 7, 9, 64 << 10] {
            bytes.truncate(offset);
            bytes.extend(zstd::bulk::compress(&vec![0; n], 1).unwrap());
            assert!(decode(&bytes, FORMAT).is_err());
        }
        bytes[4..8].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode(&bytes, FORMAT).is_err());
        for width in [0, WIDTH + 1, u32::MAX] {
            let mut bad = meta.clone();
            bad.width = width;
            assert!(encode(FORMAT, &bad, &[]).is_err());
        }
    }

    #[test]
    fn legacy_worker_and_d2_json_still_decode_and_report_errors() {
        use image::ImageEncoder;
        let mut meta = meta();
        image::codecs::png::PngEncoder::new(&mut meta.png)
            .write_image(&PIXELS, 2, 1, image::ExtendedColorType::Rgba8)
            .unwrap();
        let response = |r: &Rendered| serde_json::to_vec(&Result::<_, String>::Ok(r)).unwrap();
        let strip = decode(&response(&meta), Format::D2).unwrap();
        assert_eq!(strip.svg, meta.svg);
        assert_eq!(&strip.image.premultiplied_rgba[4..], &PIXELS[4..]);
        assert!(encode(FORMAT, &meta, &PIXELS).is_err());
        meta.width = 1;
        assert!(decode(&response(&meta), FORMAT).is_err());
        assert_eq!(
            decode(br#"{"Err":"bad graph"}"#, FORMAT).err().as_deref(),
            Some("bad graph")
        );
    }
}
