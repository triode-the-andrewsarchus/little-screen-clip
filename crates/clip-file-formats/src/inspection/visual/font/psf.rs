use super::*;

struct Layout {
    offset: usize,
    count: usize,
    width: usize,
    height: usize,
    size: usize,
    table: bool,
    legacy: bool,
}
impl Layout {
    fn parse(data: &[u8]) -> Result<Self> {
        match data {
            [0x36, 0x04, mode, height, ..] => Ok(Self {
                offset: 4,
                count: if mode & 1 == 0 { 256 } else { 512 },
                width: 8,
                height: *height as usize,
                size: *height as usize,
                table: mode & 6 != 0,
                legacy: true,
            }),
            [0x72, 0xb5, 0x4a, 0x86, ..] if dword(data, 4)? == 0 && dword(data, 8)? >= 32 => {
                Ok(Self {
                    offset: dword(data, 8)?,
                    count: dword(data, 16)?,
                    width: dword(data, 28)?,
                    height: dword(data, 24)?,
                    size: dword(data, 20)?,
                    table: dword(data, 12)? & 1 != 0,
                    legacy: false,
                })
            }
            _ => Err("Expected a PSF1 or PSF2 console font".into()),
        }
    }
    fn split<'a>(&self, data: &'a [u8]) -> Result<(&'a [u8], &'a [u8])> {
        if !(1..=MAX_GLYPHS).contains(&self.count)
            || !(1..=256).contains(&self.width)
            || !(1..=256).contains(&self.height)
            || self.size != self.height * self.width.div_ceil(8)
        {
            return Err("Invalid PSF size".into());
        }
        let end = self.offset + self.count * self.size;
        let bits = data.get(self.offset..end).ok_or("Truncated PSF bitmaps")?;
        Ok((bits, &data[end..]))
    }
}

pub(super) fn info(data: &[u8]) -> Result<FontInfo> {
    let h = Layout::parse(data)?;
    h.split(data)?;
    Ok(FontInfo {
        glyphs: Some(h.count),
        height: Some(h.height),
        ..Default::default()
    })
}
pub(super) fn read(data: &[u8], report: &mut Report, token: &AtomicBool) -> Result<Atlas> {
    let h = Layout::parse(data)?;
    let (bits, mut table) = h.split(data)?;
    let mut atlas = Atlas::default();
    let metrics = [
        h.width as i32,
        h.height as i32,
        h.width as i32,
        0,
        h.height as i32,
    ];
    for (i, bitmap) in bits.chunks_exact(h.size).enumerate() {
        check(token)?;
        let glyph = atlas.glyph(metrics, h.width.div_ceil(8), bitmap)?;
        if h.table {
            if h.legacy {
                unicode16(&mut atlas, glyph, &mut table)?;
            } else {
                unicode8(&mut atlas, glyph, &mut table)?;
            }
        } else {
            atlas.map(i as u32, glyph)?;
        }
    }
    report.row(
        "Character set",
        if h.table {
            "Unicode mapping"
        } else {
            "Glyph indices"
        },
        format!("{} stored glyphs", h.count),
    );
    Ok(atlas)
}

fn unicode16(atlas: &mut Atlas, glyph: Glyph, table: &mut &[u8]) -> Result<()> {
    let mut sequence = false;
    loop {
        let code = word(table, 0)?;
        *table = &table[2..];
        match code {
            0xffff => return Ok(()),
            0xfffe => sequence = true,
            _ if !sequence => atlas.map(code as u32, glyph)?,
            _ => (),
        }
    }
}

fn unicode8(atlas: &mut Atlas, glyph: Glyph, table: &mut &[u8]) -> Result<()> {
    let end = table
        .iter()
        .position(|b| *b == 255)
        .ok_or("Truncated PSF Unicode mapping")?;
    let entry = &table[..end];
    *table = &table[end + 1..];
    let text = entry.split(|b| *b == 254).next().unwrap_or_default();
    for c in std::str::from_utf8(text)
        .map_err(|_| "Invalid PSF mapping")?
        .chars()
    {
        atlas.map(c as u32, glyph)?;
    }
    Ok(())
}

#[test]
fn unicode_aliases_share_a_psf2_glyph() {
    let mut psf: Vec<_> = [0x864ab572u32, 0, 32, 1, 1, 1, 1, 8]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    psf.extend([0xff, 65, 97, 254, 66, 67, 255]);
    let atlas = read(&psf, &mut Report::default(), &AtomicBool::new(false)).unwrap();
    assert_eq!(atlas.glyphs.len(), 2);
    assert_eq!(atlas.glyphs[&65].x, atlas.glyphs[&97].x);
    assert!(!atlas.glyphs.contains_key(&66));
}
