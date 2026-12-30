use super::{Format, Header, Level, Result, VtfInfo, dword, word};

pub(super) fn ktx2(data: &[u8]) -> Result<(Header<'_>, Vec<Level<'_>>)> {
    let reader = ktx2::Reader::new(data).map_err(|e| format!("Invalid KTX2 header: {e:?}"))?;
    let raw = reader.header();
    if raw.pixel_depth > 1 {
        return Err("Volume KTX2 textures are unsupported".into());
    }
    let scheme = raw.supercompression_scheme.map_or(0, |v| v.value());
    let (format, encoding) = match raw.format {
        Some(format) => (Format::vk(format.value()), format!("{format:?}")),
        None if scheme == 1 => (Format::Other, "BasisLZ".into()),
        None => (Format::Other, "Custom DFD".into()),
    };
    let h = Header {
        width: raw.pixel_width as usize,
        height: raw.pixel_height.max(1) as usize,
        layers: raw.layer_count.max(1) as usize,
        faces: raw.face_count as usize,
        levels: raw.level_count.max(1) as usize,
        format,
        encoding,
        padded: false,
        frames: false,
        vtf: None,
    };
    h.validate()?;
    let mut levels = Vec::new();
    for index in 0..h.levels {
        let entry = ktx2::LevelIndex::from_bytes(&super::super::at(data, 80 + 24 * index)?);
        let size = h.layout(index).size * h.layers * h.faces;
        if size > 0 && scheme != 0 && entry.uncompressed_byte_length != size as u64 {
            return Err("Inconsistent KTX2 level length".into());
        }
        let offset = entry.byte_offset as usize;
        let encoded = data
            .get(offset..)
            .and_then(|bytes| bytes.get(..entry.byte_length as usize))
            .ok_or("Missing KTX2 level")?;
        levels.push(Level::Linear { encoded, scheme });
    }
    Ok((h, levels))
}

pub(super) fn ktx(data: &[u8]) -> Result<(Header<'_>, Vec<Level<'_>>)> {
    let words = data
        .get(12..64)
        .ok_or("Missing KTX header")?
        .as_chunks::<4>()
        .0;
    let [
        endian,
        ty,
        _,
        gl,
        internal,
        _,
        width,
        height,
        depth,
        layers,
        faces,
        levels,
        keys,
    ]: [usize; 13] = std::array::from_fn(|i| u32::from_le_bytes(words[i]) as usize);
    if !data.starts_with(b"\xabKTX 11\xbb\r\n\x1a\n") || endian != 0x04030201 {
        return Err("Expected little-endian KTX 1".into());
    }
    if depth > 1 {
        return Err("Volume KTX textures are unsupported".into());
    }
    let h = Header {
        width,
        height: height.max(1),
        layers: layers.max(1),
        faces,
        levels: levels.max(1),
        format: Format::gl(ty, gl, internal),
        encoding: format!("GL 0x{internal:04X}"),
        padded: true,
        frames: false,
        vtf: None,
    };
    h.validate()?;
    let mut offset = 64 + keys;
    let mut levels = Vec::new();
    let ordinary_cube = faces == 6 && layers == 0;
    for i in 0..h.levels {
        let size = dword(data, offset)?;
        offset += 4;
        let total = if ordinary_cube { size * 6 } else { size };
        let expected = h.layout(i).size * h.faces * h.layers;
        if expected > 0 && total != expected {
            return Err("Invalid KTX image size".into());
        }
        levels.push(Level::Linear {
            encoded: data.get(offset..offset + total).ok_or("Short KTX level")?,
            scheme: 0,
        });
        offset += total.next_multiple_of(4);
    }
    Ok((h, levels))
}

fn vtf_header(data: &[u8]) -> Result<(Header<'_>, usize)> {
    let minor = dword(data, 8)?;
    if !data.starts_with(b"VTF\0\x07\0\0\0") || minor > 5 {
        return Err("Expected a Valve Texture Format v7 file".into());
    }
    if minor >= 2 && word(data, 63)? > 1 {
        return Err("Volume VTF textures are unsupported".into());
    }
    let flags = dword(data, 20)? as u32;
    let pixel_format = dword(data, 52)? as u32;
    let low_res_format = dword(data, 57)? as u32;
    let low_res_width = usize::from(*data.get(61).ok_or("Missing VTF low-res width")?);
    let low_res_height = usize::from(*data.get(62).ok_or("Missing VTF low-res height")?);
    let (high_res_offset, low_res_bytes) =
        vtf_offsets(data, minor, low_res_format, low_res_width, low_res_height)?;
    let h = Header {
        width: word(data, 16)?,
        height: word(data, 18)?,
        layers: word(data, 24)?,
        faces: vtf_faces(data, minor)?,
        levels: *data.get(56).ok_or("Missing VTF mip count")? as usize,
        format: Format::valve(pixel_format as usize),
        encoding: format!("VTF format {pixel_format}"),
        padded: false,
        frames: true,
        vtf: Some(VtfInfo {
            minor,
            flags,
            low_res_format,
            low_res_width,
            low_res_height,
            low_res_bytes,
        }),
    };
    h.validate()?;
    Ok((h, high_res_offset))
}

pub(super) fn valve(data: &[u8]) -> Result<(Header<'_>, Vec<Level<'_>>)> {
    let (h, mut offset) = vtf_header(data)?;
    let mut levels = Vec::new();
    for i in (0..h.levels).rev() {
        let size = h.layout(i).size * h.layers * h.faces;
        let bytes = data.get(offset..offset + size).ok_or("Short VTF level")?;
        levels.push(Level::Linear {
            encoded: bytes,
            scheme: 0,
        });
        offset += size;
    }
    levels.reverse();
    Ok((h, levels))
}

fn vtf_faces(data: &[u8], minor: usize) -> Result<usize> {
    if dword(data, 20)? & 0x4000 == 0 {
        Ok(1)
    } else if minor < 5 && word(data, 26)? != 65535 {
        Ok(7)
    } else {
        Ok(6)
    }
}

fn vtf_offsets(
    data: &[u8],
    minor: usize,
    low_res_format: u32,
    low_res_width: usize,
    low_res_height: usize,
) -> Result<(usize, Option<&[u8]>)> {
    let header = dword(data, 12)?;
    if header < 64 || header > data.len() {
        return Err("Invalid VTF header size".into());
    }
    let cols = low_res_width.div_ceil(4);
    let rows = low_res_height.div_ceil(4);
    let low_size = rows * cols * 8;
    if minor >= 3 {
        let count = dword(data, 68)?;
        if count > 4096 || header < 80 + 8 * count {
            return Err("Invalid VTF dictionary".into());
        }
        if count > 0 {
            let entries = data[80..80 + count * 8].as_chunks::<8>().0;
            let entry = entries
                .iter()
                .find(|s| s.starts_with(&[0x30, 0, 0, 0]))
                .ok_or("No VTF high-resolution resource")?;
            let offset = dword(entry, 4)?;
            if offset < header {
                return Err("Invalid VTF resource offset".into());
            }
            let low_res_bytes = if low_size > 0 && low_res_format == 13 {
                entries
                    .iter()
                    .find(|s| s.starts_with(&[0x01, 0, 0, 0]))
                    .and_then(|e| dword(e, 4).ok())
                    .filter(|&off| off >= header)
                    .and_then(|off| data.get(off..off.checked_add(low_size)?))
            } else {
                None
            };
            return Ok((offset, low_res_bytes));
        }
    }
    if low_size != 0 && low_res_format != 13 {
        return Err("Unsupported VTF low-resolution format".into());
    }
    let low_res_bytes = (low_size > 0)
        .then(|| data.get(header..header.checked_add(low_size)?))
        .flatten();
    Ok((header + low_size, low_res_bytes))
}

pub(super) fn vtf_flag_names(flags: u32) -> Vec<&'static str> {
    const TABLE: &[(u32, &str)] = &[
        (0x0000_0001, "PointSample"),
        (0x0000_0002, "Trilinear"),
        (0x0000_0004, "ClampS"),
        (0x0000_0008, "ClampT"),
        (0x0000_0010, "Anisotropic"),
        (0x0000_0080, "Normal"),
        (0x0000_0100, "NoMip"),
        (0x0000_0200, "NoLod"),
        (0x0000_0400, "MinMip"),
        (0x0000_0800, "Procedural"),
        (0x0000_1000, "OneBitAlpha"),
        (0x0000_2000, "EightBitAlpha"),
        (0x0000_4000, "EnvMap"),
        (0x0000_8000, "RenderTarget"),
        (0x0001_0000, "DepthRenderTarget"),
        (0x0000_0040, "SRGB"),
        (0x0080_0000, "NoDepthBuffer"),
        (0x0200_0000, "ClampU"),
        (0x0400_0000, "VertexTexture"),
        (0x0800_0000, "SSBump"),
        (0x2000_0000, "Border"),
    ];
    TABLE
        .iter()
        .filter(|(bit, _)| flags & bit != 0)
        .map(|(_, name)| *name)
        .collect()
}
