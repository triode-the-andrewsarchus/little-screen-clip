//! X11 portable compiled fonts. Table fields use the table's native byte
//! order, but the directory and each format word are always little endian.
use super::*;

struct Table<'a> {
    data: &'a [u8],
    format: usize,
}

impl<'a> Table<'a> {
    fn get(directory: &'a [u8], kind: usize) -> Result<Self> {
        let count = dword(directory, 4)?;
        if count > 256 {
            return Err("Too many PCF tables".into());
        }
        for index in 0..count {
            let entry = 8 + index * 16;
            if dword(directory, entry)? != kind {
                continue;
            }
            let size = dword(directory, entry + 8)?;
            let offset = dword(directory, entry + 12)?;
            let data = directory
                .get(offset..offset + size)
                .ok_or("Truncated PCF table")?;
            return Ok(Self {
                data,
                format: dword(data, 0)?,
            });
        }
        Err("Missing PCF glyph table".into())
    }

    fn short(&self, offset: usize) -> Result<usize> {
        let value = word(self.data, offset)? as u16;
        Ok(if self.format & 4 == 0 {
            value
        } else {
            value.swap_bytes()
        } as usize)
    }

    fn long(&self, offset: usize) -> Result<usize> {
        let value = dword(self.data, offset)? as u32;
        Ok(if self.format & 4 == 0 {
            value
        } else {
            value.swap_bytes()
        } as usize)
    }

    fn properties(&self, info: &mut FontInfo) -> Result<()> {
        // Nine-byte records are followed by a four-byte-aligned string pool.
        let count = self.long(4)?;
        if count > self.data.len() / 9 {
            return Err("Invalid PCF properties".into());
        }
        let offset = (8 + count * 9).next_multiple_of(4);
        let size = self.long(offset)?;
        let pool = self
            .data
            .get(offset + 4..)
            .and_then(|s| s.get(..size))
            .ok_or("Truncated PCF strings")?;
        let string = |pos: usize| {
            let field = pool.get(pos..)?;
            let end = field.iter().take(512).position(|&b| b == 0)?;
            std::str::from_utf8(&field[..end]).ok()
        };
        for i in 0..count.min(256) {
            let pos = 8 + i * 9;
            let Some(name) = string(self.long(pos)?) else {
                continue;
            };
            let value = self.long(pos + 5)?;
            if self.data[pos + 4] != 0 {
                if let Some(text) = string(value) {
                    info.property(name, text)
                }
            } else if name == "PIXEL_SIZE" {
                info.height = Some(value)
            }
        }
        Ok(())
    }

    fn metric_count(&self) -> Result<usize> {
        if self.format & 0x100 != 0 {
            self.short(4)
        } else {
            self.long(4)
        }
    }

    fn metric(&self, index: usize) -> Result<[i32; 5]> {
        let mut fields = [0; 5];
        for (i, field) in fields.iter_mut().enumerate() {
            *field = if self.format & 0x100 != 0 {
                i32::from(
                    *self
                        .data
                        .get(6 + 5 * index + i)
                        .ok_or("Short PCF metrics")?,
                ) - 128
            } else {
                self.short(8 + 12 * index + 2 * i)? as i16 as i32
            };
        }
        let [left, right, advance, above, below] = fields;
        Ok([right - left, above + below, advance, left, above])
    }

    fn bitmap(&self, index: usize, metrics: [i32; 5], atlas: &mut Atlas) -> Result<Glyph> {
        let [w, h, ..] = metrics;
        if !(0..=256).contains(&w) || !(0..=256).contains(&h) {
            return Err("Invalid PCF glyph bounds".into());
        }
        let stride = (w as usize)
            .div_ceil(8)
            .next_multiple_of(1 << (self.format & 3));
        let start = 24 + 4 * self.long(4)? + self.long(8 + 4 * index)?;
        let mut bitmap = self
            .data
            .get(start..start + h as usize * stride)
            .ok_or("Short PCF bitmap")?
            .to_vec();
        let byte_msb = self.format & 4 != 0;
        let bit_msb = self.format & 8 != 0;
        if byte_msb != bit_msb {
            let unit = 1 << ((self.format >> 4) & 3);
            for bytes in bitmap.chunks_exact_mut(unit) {
                bytes.reverse();
            }
        }
        if !bit_msb {
            for byte in &mut bitmap {
                *byte = byte.reverse_bits();
            }
        }
        atlas.glyph(metrics, stride, &bitmap)
    }

    fn encoding(&self, glyphs: &[Glyph], atlas: &mut Atlas) -> Result<()> {
        let (low, high) = (self.short(4)?, self.short(6)?);
        let (first, last) = (self.short(8)?, self.short(10)?);
        if low > high || first > last || high > 255 || last > 255 {
            return Err("Unsupported PCF character set".into());
        }
        let mut offset = 14;
        for row in first..=last {
            for column in low..=high {
                let glyph = self.short(offset)?;
                offset += 2;
                if glyph != 65535 {
                    let g = glyphs.get(glyph).ok_or("Invalid PCF glyph number")?;
                    atlas.map((row * 256 + column) as u32, *g)?;
                }
            }
        }
        Ok(())
    }
}

fn metrics(data: &[u8]) -> Result<Table<'_>> {
    if !data.starts_with(b"\x01fcp") {
        return Err("Invalid PCF signature".into());
    }
    Table::get(data, 4)
}

pub(super) fn info(data: &[u8]) -> Result<FontInfo> {
    let glyphs = metrics(data)?.metric_count()?;
    let mut info = FontInfo {
        glyphs: Some(glyphs),
        ..Default::default()
    };
    if let Ok(table) = Table::get(data, 1) {
        table.properties(&mut info)?;
    }
    Ok(info)
}

pub(super) fn read(data: &[u8], token: &AtomicBool) -> Result<Atlas> {
    let metrics = metrics(data)?;
    let bitmaps = Table::get(data, 8)?;
    let encoding = Table::get(data, 32)?;
    let count = bitmaps.long(4)?;
    if count > MAX_GLYPHS || count != metrics.metric_count()? {
        return Err("Mismatched PCF counts".into());
    }
    let mut atlas = Atlas::default();
    let mut glyphs = Vec::with_capacity(count);
    for i in 0..count {
        check(token)?;
        glyphs.push(bitmaps.bitmap(i, metrics.metric(i)?, &mut atlas)?);
    }
    encoding.encoding(&glyphs, &mut atlas)?;
    Ok(atlas)
}

#[test]
fn compressed_metrics_and_lsb_pixels() {
    // One glyph for A. Three pixels, LSB first, with an advance of four.
    let mut bytes = include_bytes!("../../../../tests/fixtures/tiny.pcf").to_vec();
    let parsed = read(&bytes, &AtomicBool::new(false)).unwrap();
    assert_eq!(parsed.glyphs[&65].advance, 4);
    assert_eq!(&parsed.mask[..3], &[255, 0, 255]);
    bytes.pop();
    assert!(read(&bytes, &AtomicBool::new(false)).is_err());
}
