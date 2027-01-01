//! Windows 2.x/3.x raster fonts and RT_FONT entries in NE libraries.
//! Resource offsets are shifted alignment units. FNT offsets are local bytes.
use super::*;

fn font_entries(data: &[u8]) -> Result<Vec<&[u8]>> {
    if data.starts_with(b"MZ") {
        resources(data)
    } else {
        Ok(vec![data])
    }
}

pub(super) fn info(data: &[u8], ext: &str) -> Result<FontInfo> {
    let entries = font_entries(data)?;
    let data = if ext == "pfm" {
        if word(data, 0)? != 0x100 || word(data, 117)? != 30 {
            return Err("Invalid printer font header".into());
        }
        data
    } else {
        entries
            .iter()
            .find_map(|entry| Strike::parse(entry).ok())
            .ok_or("Missing raster font header")?
            .data
    };
    Ok(FontInfo {
        family: family(data)?,
        style: if data[80] != 0 { "Italic" } else { "Regular" }.into(),
        weight: Some(word(data, 83)?).filter(|&v| v != 0),
        height: Some(word(data, 88)?).filter(|&v| v != 0 && ext != "pfm"),
        glyphs: data[96].checked_sub(data[95]).map(|n| usize::from(n) + 1),
        faces: Some(entries.len()),
        ..Default::default()
    })
}

pub(super) fn read(
    data: &[u8],
    report: &mut Report,
    token: &AtomicBool,
) -> Result<Vec<BitmapFont>> {
    let entries = font_entries(data)?;
    let mut faces = Vec::new();
    let mut pixels = 0;
    let mut error = "No raster fonts found".to_string();
    for entry in entries {
        check(token)?;
        match strike(entry, token) {
            Ok(font) => {
                pixels += font.mask.len();
                if pixels > MAX_PIXELS {
                    report.limited = true;
                    break;
                }
                report.row(
                    &font.label,
                    format!("{} glyphs", font.glyphs.len()),
                    format!(
                        "Ascent {} px · descent {} px · Windows character set {}",
                        font.ascent, font.descent, entry[85]
                    ),
                );
                faces.push(font);
            }
            Err(reason) => {
                report.limited = true;
                error = reason;
            }
        }
    }
    check(token)?;
    let first = faces.first().ok_or(error)?;
    report.title = format!("Windows bitmap font · {}", first.label);
    report.summary = format!(
        "{} raster sizes · {} glyph mappings in the first size",
        faces.len(),
        first.glyphs.len()
    );
    Ok(faces)
}

fn directory(data: &[u8]) -> Result<(&[u8], usize)> {
    let ne = dword(data, 60)?;
    if data.get(ne..ne + 2) != Some(b"NE") {
        return Err("Expected an NE font library".into());
    }
    let table = ne + word(data, ne + 36)?;
    let end = ne + word(data, ne + 38)?;
    let bytes = data
        .get(table..end)
        .ok_or("Truncated NE resource directory")?;
    let shift = word(bytes, 0)?;
    if shift > 16 {
        return Err("Invalid font alignment".into());
    }
    Ok((bytes, shift))
}

fn resources(data: &[u8]) -> Result<Vec<&[u8]>> {
    let (bytes, shift) = directory(data)?;
    let mut pos = 2;
    let mut faces = Vec::new();
    loop {
        let kind = word(bytes, pos)?;
        if kind == 0 {
            return Ok(faces);
        }
        let count = word(bytes, pos + 2)?;
        pos += 8;
        let rows = bytes
            .get(pos..pos + 12 * count)
            .ok_or("Truncated NE entries")?;
        pos += rows.len();
        if kind != 0x8008 {
            continue;
        }
        if faces.len() + count > 128 {
            return Err("Too many font resources".into());
        }
        for entry in rows.as_chunks::<12>().0 {
            let start = word(entry, 0)? << shift;
            let len = word(entry, 2)? << shift;
            faces.push(
                data.get(start..)
                    .and_then(|s| s.get(..len))
                    .ok_or("Truncated font resource")?,
            );
        }
    }
}

struct Strike<'a> {
    data: &'a [u8],
    base: usize,
    step: usize,
    height: usize,
    ascent: usize,
    bits: usize,
}
impl<'a> Strike<'a> {
    fn parse(data: &'a [u8]) -> Result<Self> {
        let (base, step) = match word(data, 0)? {
            0x200 => (118, 4),
            0x300 => (148, 6),
            _ => return Err("Unsupported Windows font version".into()),
        };
        let data = data
            .get(..dword(data, 2)?)
            .filter(|d| d.len() >= base)
            .ok_or("Truncated FNT header")?;
        if word(data, 66)? & 1 != 0 {
            return Err("Vector FNT is unsupported".into());
        }
        let height = word(data, 88)?;
        let ascent = word(data, 74)?;
        let (first, last) = (data[95], data[96]);
        if !(1..=256).contains(&height) || ascent > height || first > last {
            return Err("Invalid FNT dimensions".into());
        }
        let bits = dword(data, 113)?;
        if bits < base + (usize::from(last - first) + 1) * step {
            return Err("Invalid FNT bitmap offset".into());
        }
        Ok(Self {
            data,
            base,
            step,
            height,
            ascent,
            bits,
        })
    }

    fn insert(&self, code: u8, atlas: &mut Atlas) -> Result<()> {
        let (data, height, ascent) = (self.data, self.height, self.ascent);
        let at = self.base + usize::from(code - self.data[95]) * self.step;
        let width = word(data, at)?;
        if width == 0 {
            return Ok(());
        }
        let start = if self.step == 4 {
            word(data, at + 2)?
        } else {
            dword(data, at + 2)?
        };
        if start < self.bits {
            return Err("Invalid glyph offset".into());
        }
        let bits = transpose(data, start, width, height)?;
        let glyph = atlas.glyph(
            [width as i32, height as i32, width as i32, 0, ascent as i32],
            width.div_ceil(8),
            &bits,
        )?;
        atlas.map(unicode(data[85], code), glyph)?;
        Ok(())
    }
}

fn strike(data: &[u8], token: &AtomicBool) -> Result<BitmapFont> {
    let header = Strike::parse(data)?;
    let data = header.data;
    let height = header.height;
    let mut atlas = Atlas::default();
    for code in data[95]..=data[96] {
        check(token)?;
        header.insert(code, &mut atlas)?;
    }
    let mut font = atlas.finish()?;
    let name = family(data)?;
    font.label = format!("{name} · {height} px · {} pt", word(data, 68)?);
    Ok(font)
}

fn family(data: &[u8]) -> Result<String> {
    let offset = dword(data, 105)?;
    if offset == 0 {
        return Ok(String::new());
    }
    let name = data.get(offset..).ok_or("Missing face name")?;
    Ok(name
        .iter()
        .take(128)
        .take_while(|&&b| b != 0)
        .copied()
        .map(char::from)
        .collect())
}

fn transpose(data: &[u8], start: usize, width: usize, height: usize) -> Result<Vec<u8>> {
    if width > 256 {
        return Err("Wide FNT glyph".into());
    }
    let stride = width.div_ceil(8);
    let src = data
        .get(start..)
        .and_then(|s| s.get(..stride * height))
        .ok_or("Truncated FNT glyph")?;
    let mut bits = vec![0; src.len()];
    for (i, b) in src.iter().enumerate() {
        bits[(i % height) * stride + i / height] = *b;
    }
    Ok(bits)
}

fn unicode(charset: u8, code: u8) -> u32 {
    use encoding_rs::*;
    let encoding = match charset {
        0 | 1 => WINDOWS_1252,
        161 => WINDOWS_1253,
        162 => WINDOWS_1254,
        177 => WINDOWS_1255,
        178 => WINDOWS_1256,
        186 => WINDOWS_1257,
        204 => WINDOWS_1251,
        222 => WINDOWS_874,
        238 => WINDOWS_1250,
        _ => return code as u32,
    };
    encoding
        .decode_without_bom_handling_and_without_replacement(&[code])
        .and_then(|s| s.chars().next())
        .map_or(code as u32, u32::from)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glyph(version: u8) -> Vec<u8> {
        let mut bytes = vec![0; 170];
        bytes[1] = version;
        bytes[2] = 170;
        bytes[74] = 2;
        bytes[88] = 2;
        bytes[95] = 65;
        bytes[96] = 65;
        bytes[105] = 164;
        bytes[113] = 160;
        let table = if version == 2 { 118 } else { 148 };
        bytes[table] = 9;
        bytes[table + 2] = 160;
        bytes[160..164].copy_from_slice(&[0x80, 0x40, 0x80, 0]);
        bytes[164..168].copy_from_slice(b"Pier");
        bytes
    }

    #[test]
    fn fnt_column_bytes_become_row_major_glyphs() {
        for version in [2, 3] {
            let mut bytes = glyph(version);
            let font = strike(&bytes, &AtomicBool::new(false)).unwrap();
            assert_eq!(font.mask[0], 255);
            assert_eq!(font.mask[8], 255);
            assert_eq!(font.mask[WIDTH + 1], 255);
            assert_eq!(font.mask[WIDTH + 8], 0);
            assert_eq!(font.glyphs[&65].advance, 9);
            bytes[66] = 1;
            assert!(strike(&bytes, &AtomicBool::new(false)).is_err());
        }
    }

    #[test]
    fn multiple_ne_resources_use_their_own_glyph_offsets() {
        let mut data = vec![0; 160];
        data[..2].copy_from_slice(b"MZ");
        data[60] = 64;
        data[64..66].copy_from_slice(b"NE");
        data[100] = 48;
        data[102] = 84;
        data[112] = 1;
        data[114..117].copy_from_slice(&[8, 0x80, 2]);
        for (offset, version) in [(122, 2), (134, 3)] {
            data[offset] = (data.len() / 2) as u8;
            data[offset + 2] = 85;
            data.extend(glyph(version));
        }
        let fonts = read(&data, &mut Report::default(), &AtomicBool::new(false)).unwrap();
        assert_eq!(fonts.len(), 2);
        assert_eq!(fonts[0].mask, fonts[1].mask);
        data[112] = 31;
        assert!(resources(&data).is_err());
    }
}
