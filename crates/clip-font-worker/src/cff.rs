//! Emit one unhinted, name-keyed CFF1 face for the existing OpenType viewer.
//! Adobe Technical Notes 5176 (INDEX, Top DICT, charset) and 5177 (Type 2).
use read_fonts::model::glyph::outline::PathElement;
use write_fonts::ps::cff::v2::Index;

/// CFF1 and CFF2 share the INDEX offset encoding. Only the count width differs.
fn index(items: Vec<Vec<u8>>) -> Option<Vec<u8>> {
    let count = u16::try_from(items.len()).ok()?;
    let mut data = count.to_be_bytes().to_vec();
    if count != 0 {
        let packed = Index::from_items(items);
        data.push(packed.off_size);
        data.extend(packed.offsets);
        data.extend(packed.data);
    }
    Some(data)
}

pub(super) fn table(
    names: Vec<Vec<u8>>,
    outlines: Vec<Vec<u8>>,
    bounds: [i16; 4],
    units: u16,
) -> Option<Vec<u8>> {
    let count = u16::try_from(names.len()).ok()?;
    let names = index(names)?;
    let chars = index(outlines)?;
    let mut data = vec![1, 0, 4, 4];
    data.extend(index(vec![b"Preview".to_vec()])?);

    // The standard strings have SIDs 0..390. One consecutive range covers
    // every generated name except the implicit .notdef at glyph zero.
    let mut charset = vec![2];
    charset.extend(391_u16.to_be_bytes());
    charset.extend(count.checked_sub(1)?.to_be_bytes());
    let top = |start: u32| {
        let mut dict = Vec::new();
        for value in bounds {
            number(&mut dict, value);
        }
        dict.push(5); // FontBBox
        if units != 1000 {
            font_matrix(&mut dict, units);
        }
        let strings = start + charset.len() as u32;
        for (offset, operator) in [
            (start, 15),
            (strings, 17),
            (strings + chars.len() as u32, 18),
        ] {
            if operator == 18 {
                dict.push(139); // zero-length Private DICT
            }
            dict.push(29); // fixed-width offsets keep the dictionary size stable
            dict.extend(offset.to_be_bytes());
            dict.push(operator);
        }
        index(vec![dict])
    };
    let start = data.len() + top(0)?.len() + names.len() + 2;
    data.extend(top(start as u32)?);
    data.extend(names);
    data.extend([0, 0]); // no global subroutines
    data.extend(charset);
    data.extend(chars);
    Some(data)
}

/// A uniform 1/em scale keeps the CFF outlines aligned with the OpenType
/// metrics. DICT real operands use two decimal nibbles per byte (TN 5176 §4).
fn font_matrix(dict: &mut Vec<u8>, units: u16) {
    // All supported em sizes are 16..=16384. Fourteen fractional digits
    // represent every power-of-two reciprocal in that interval exactly.
    let scale = format!("{:.14}", 1.0 / f64::from(units));
    for _ in 0..2 {
        dict.extend([30, 0x0A]); // real, "0."
        for digits in scale.as_bytes()[2..].as_chunks::<2>().0 {
            dict.push((digits[0] - b'0') << 4 | (digits[1] - b'0'));
        }
        dict.extend([0xFF, 139, 139]); // end real, zero, zero
    }
    dict.extend([12, 7]); // FontMatrix
}

fn number(data: &mut Vec<u8>, value: i16) {
    if (-107..=107).contains(&value) {
        data.push((value + 139) as u8);
    } else {
        data.push(28);
        data.extend(value.to_be_bytes());
    }
}

fn point(x: f32, y: f32) -> Option<[i16; 2]> {
    // Round absolute points before differencing, so errors do not accumulate.
    let xy = [x, y].map(|v| (v + 0.5).floor());
    xy.iter()
        .all(|v| (-32768.0..32768.0).contains(v))
        .then(|| xy.map(|v| v as i16))
}

struct Pen<'a> {
    data: Vec<u8>,
    at: [i16; 2],
    bounds: &'a mut [i16; 4],
}

impl Pen<'_> {
    fn delta(&mut self, next: [i16; 2]) -> Option<()> {
        for (axis, n) in next.into_iter().enumerate() {
            number(&mut self.data, n.checked_sub(self.at[axis])?);
            self.bounds[axis] = self.bounds[axis].min(n);
            self.bounds[axis + 2] = self.bounds[axis + 2].max(n);
        }
        self.at = next;
        Some(())
    }

    fn curve(&mut self, first: [i16; 2], second: [i16; 2], end: [i16; 2]) -> Option<()> {
        // A cubic with both handles on its endpoints is a line.
        let straight = self.at == first && second == end;
        if !straight {
            self.delta(first)?;
            self.delta(second)?;
        }
        self.delta(end)?;
        self.data.push(if straight { 5 } else { 8 }); // rlineto or rrcurveto
        Some(())
    }
}

pub(super) fn charstring(
    width: u16,
    path: &[PathElement],
    bounds: &mut [i16; 4],
) -> Option<Vec<u8>> {
    let mut pen = Pen {
        data: Vec::new(),
        at: [0; 2],
        bounds,
    };
    number(&mut pen.data, i16::try_from(width).ok()?);
    for &segment in path {
        use PathElement::*;
        match segment {
            MoveTo { x, y } => {
                pen.delta(point(x, y)?)?;
                pen.data.push(21); // rmoveto
            }
            LineTo { x, y } => {
                pen.delta(point(x, y)?)?;
                pen.data.push(5); // rlineto
            }
            CurveTo {
                cx0,
                cy0,
                cx1,
                cy1,
                x,
                y,
            } => {
                pen.curve(point(cx0, cy0)?, point(cx1, cy1)?, point(x, y)?)?;
            }
            Close => (), // implicit at the next move or endchar
            QuadTo { .. } => return None,
        }
    }
    pen.data.push(14); // endchar
    (pen.data.len() <= u16::MAX as usize).then_some(pen.data)
}
