use super::{Format, Header, Level, Result, dword, word};

pub(super) fn ktx2(data: &[u8]) -> Result<(Header, Vec<Level<'_>>)> {
    let reader = ktx2::Reader::new(data).map_err(|e| format!("Invalid KTX2 header: {e:?}"))?;
    let raw = reader.header();
    let (h, scheme) = ktx2_header(raw)?;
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

pub(super) fn ktx2_header(raw: ktx2::Header) -> Result<(Header, u32)> {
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
    };
    h.validate()?;
    Ok((h, scheme))
}

pub(super) fn ktx_header(data: &[u8]) -> Result<(Header, usize, bool)> {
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
    };
    h.validate()?;
    Ok((h, 64 + keys, faces == 6 && layers == 0))
}

pub(super) fn ktx(data: &[u8]) -> Result<(Header, Vec<Level<'_>>)> {
    let (h, mut offset, ordinary_cube) = ktx_header(data)?;
    let mut levels = Vec::new();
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

pub(super) fn vtf_header(data: &[u8]) -> Result<(Header, usize)> {
    let minor = dword(data, 8)?;
    if !data.starts_with(b"VTF\0\x07\0\0\0") || minor > 5 {
        return Err("Expected a Valve Texture Format v7 file".into());
    }
    if minor >= 2 && word(data, 63)? > 1 {
        return Err("Volume VTF textures are unsupported".into());
    }
    let pixel_format = dword(data, 52)?;
    let h = Header {
        width: word(data, 16)?,
        height: word(data, 18)?,
        layers: word(data, 24)?,
        faces: vtf_faces(data, minor)?,
        levels: *data.get(56).ok_or("Missing VTF mip count")? as usize,
        format: Format::valve(pixel_format),
        encoding: format!("VTF format {pixel_format}"),
        padded: false,
        frames: true,
    };
    h.validate()?;
    Ok((h, vtf_offset(data, minor)?))
}
pub(super) fn valve(data: &[u8]) -> Result<(Header, Vec<Level<'_>>)> {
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

fn vtf_offset(data: &[u8], minor: usize) -> Result<usize> {
    let header = dword(data, 12)?;
    if header < 64 || header > data.len() {
        return Err("Invalid VTF header size".into());
    }
    if minor >= 3 {
        let count = dword(data, 68)?;
        if count > 4096 || header < 80 + 8 * count {
            return Err("Invalid VTF dictionary".into());
        }
        if count > 0 {
            let entry = data[80..80 + count * 8]
                .as_chunks::<8>()
                .0
                .iter()
                .find(|s| s.starts_with(&[0x30, 0, 0, 0]))
                .ok_or("No VTF high-resolution resource")?;
            let offset = dword(entry, 4)?;
            if offset < header {
                return Err("Invalid VTF resource offset".into());
            }
            return Ok(offset);
        }
    }
    let rows = usize::from(data[61]).div_ceil(4);
    let cols = usize::from(data[62]).div_ceil(4);
    if rows * cols != 0 && dword(data, 57)? != 13 {
        return Err("Unsupported VTF low-resolution format".into());
    }
    Ok(header + rows * cols * 8)
}
