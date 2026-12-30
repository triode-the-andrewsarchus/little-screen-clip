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

pub(super) fn read(data: &[u8], token: &AtomicBool) -> Result<Atlas> {
    if !data.starts_with(b"\x01fcp") {
        return Err("Invalid PCF signature".into());
    }
    let metrics = Table::get(data, 4)?;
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
    let mut bytes = vec![0; 56];
    bytes[..4].copy_from_slice(b"\x01fcp");
    bytes[4] = 3;
    let metrics = vec![0, 1, 0, 0, 1, 0, 128, 131, 132, 129, 128];
    let mut bitmap = vec![0; 28];
    bitmap[4] = 1;
    bitmap[12] = 1;
    bitmap.push(5);
    let encoding = vec![0, 0, 0, 0, 65, 0, 65, 0, 0, 0, 0, 0, 65, 0, 0, 0];
    for (i, (kind, table)) in [(4, metrics), (8, bitmap), (32, encoding)]
        .into_iter()
        .enumerate()
    {
        let off = 8 + i * 16;
        bytes[off] = kind;
        bytes[off + 8] = table.len() as u8;
        bytes[off + 12] = bytes.len() as u8;
        bytes.extend(table);
    }
    let parsed = read(&bytes, &AtomicBool::new(false)).unwrap();
    assert_eq!(parsed.glyphs[&65].advance, 4);
    assert_eq!(&parsed.mask[..3], &[255, 0, 255]);
    bytes.pop();
    assert!(read(&bytes, &AtomicBool::new(false)).is_err());
}
