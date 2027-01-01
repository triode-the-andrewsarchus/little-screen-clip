//! BIFF8 and BIFF12 directory, range and formula markers. No cell values,
//! formula tokens, embedded objects or macros need to be interpreted.
use super::Inventory;
use crate::compound::{self, u32_at};

fn word(data: &[u8], pos: usize) -> Option<usize> {
    Some(u16::from_le_bytes(*data.get(pos..)?.first_chunk()?) as usize)
}
fn var(data: &mut &[u8], max: usize) -> Option<usize> {
    let mut value = 0;
    for i in 0..max {
        let b = *data.split_off_first()?;
        value |= usize::from(b & 127) << (i * 7);
        if b < 128 {
            return Some(value);
        }
    }
    None
}

fn record<'a>(data: &mut &'a [u8], modern: bool) -> Option<(usize, &'a [u8])> {
    let (kind, size) = if modern {
        (var(data, 2)?, var(data, 4)?)
    } else {
        let h = data.split_off(..4)?;
        (word(h, 0)?, word(h, 2)?)
    };
    Some((kind, data.split_off(..size)?))
}

pub(super) fn legacy(bytes: &[u8]) -> Option<Inventory> {
    let mut ole = compound::Ole::open(std::io::Cursor::new(bytes)).ok()?;
    let book = compound::stream(&mut ole, "Workbook", 8 << 20)
        .or_else(|| compound::stream(&mut ole, "Book", 8 << 20))?;
    let mut input = &book[..];
    let mut offset = None;
    let mut out = Inventory::default();
    loop {
        let (kind, b) = record(&mut input, false)?;
        match kind {
            0x85 => {
                out.sheets += 1;
                if let Some(name) = biff_name(b) {
                    super::push_name(&mut out.names, Some(&name))
                }
                if offset.is_none() && b.get(4..6) == Some(&[0, 0]) {
                    offset = u32_at(b, 0);
                }
            }
            0x0a => break,
            0x2f => return None, // FilePass
            _ => {}
        }
    }
    if let Some(sheet) = offset.and_then(|p| book.get(p..)) {
        counts(sheet, false, &mut out);
    }
    Some(out)
}

fn biff_name(b: &[u8]) -> Option<String> {
    let length = usize::from(*b.get(6)?);
    let flags = *b.get(7)?;
    match flags {
        0 => Some(
            b.get(8..8 + length)?
                .iter()
                .copied()
                .map(char::from)
                .collect(),
        ),
        1 => compound::wide(b.get(8..)?, length),
        _ => None,
    }
}

fn bundle_name(b: &[u8]) -> Option<String> {
    let rel = u32_at(b, 8)?;
    let start = 12 + rel.checked_mul(2).filter(|&n| n <= 512)?;
    compound::wide(b.get(start + 4..)?, u32_at(b, start)?)
}

pub(super) fn directory(mut data: &[u8], names: &mut String) -> Option<(usize, Option<String>)> {
    let (mut count, mut id) = (0, None);
    loop {
        let (kind, b) = record(&mut data, true)?;
        if kind == 0x90 {
            return Some((count, id));
        }
        if kind == 0x9c {
            count += 1;
            if let Some(name) = bundle_name(b) {
                super::push_name(names, Some(&name))
            }
            if id.is_none() && u32_at(b, 0) == Some(0) {
                let len = u32_at(b, 8)?;
                if len <= 256 {
                    id = compound::wide(b.get(12..)?, len)
                }
            }
        }
    }
}

pub(super) fn counts(mut data: &[u8], modern: bool, out: &mut Inventory) -> Option<()> {
    let mut formulas = 0;
    loop {
        let (kind, b) = record(&mut data, modern)?;
        match (modern, kind) {
            (true, 0x94) => {
                out.rows = u32_at(b, 4)?.checked_sub(u32_at(b, 0)?)?.checked_add(1);
                out.columns = u32_at(b, 12)?.checked_sub(u32_at(b, 8)?)?.checked_add(1);
            }
            (false, 0x200) if b.len() == 14 => {
                out.rows = u32_at(b, 4)?.checked_sub(u32_at(b, 0)?);
                out.columns = word(b, 10)?.checked_sub(word(b, 8)?);
            }
            (true, 8..=11) | (false, 6) => formulas += 1,
            (true, 0x92) | (false, 0x0a) => break,
            _ => {}
        }
    }
    out.formulas = Some(formulas);
    Some(())
}
