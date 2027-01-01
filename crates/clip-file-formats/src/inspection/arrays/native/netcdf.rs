//! NetCDF classic and 64-bit offset (CDF-1/2). Never guess the meaning of
//! packed, unsigned or range-limited variables. Those need netCDF4's masking
//! and scale rules, as do the HDF5 and CDF-5 variants.
use super::{AtomicBool, Dataset, Kind, Ordering, Packet, count, select};
use std::collections::HashSet;

struct Header<'a> {
    data: &'a [u8],
    wide: bool,
}

#[derive(Default)]
struct Attributes {
    text: String,
    coverage: std::collections::BTreeMap<String, String>,
    units: String,
    fill: Option<f64>,
    missing: Option<f64>,
}

impl Attributes {
    fn insert(&mut self, key: &str, tag: usize, n: usize, bytes: &[u8]) -> Option<()> {
        let text = match (tag, n) {
            (2, 0..=256) => std::str::from_utf8(bytes)
                .ok()?
                .trim_end_matches('\0')
                .trim()
                .to_owned(),
            (_, 1) => {
                let v = number(tag)?.0.value(bytes, 0, false)?;
                match key {
                    "_FillValue" => self.fill = Some(v),
                    "missing_value" => self.missing = Some(v),
                    _ => {}
                }
                v.to_string()
            }
            _ => return None,
        };
        if super::super::COVERAGE_KEYS.contains(&key) {
            self.coverage.insert(key.into(), text.clone());
        }
        if key == "units" {
            self.units.clone_from(&text);
        }
        if !self.text.is_empty() {
            self.text.push('\n');
        }
        self.text.push_str(&format!("{key} = {text}"));
        Some(())
    }
}

struct Variable {
    offset: usize,
    size: usize,
    record: bool,
    kind: Kind,
    fill: Option<f64>,
    missing: Option<f64>,
}

fn number(tag: usize) -> Option<(Kind, &'static str, Option<f64>)> {
    let fill = f32::from_bits(0x7cf00000) as f64;
    Some(match tag {
        // netCDF4 does not implicitly mask byte variables.
        1 => (Kind::I8, "int8", None),
        2 => (Kind::U8, "|S1", None),
        3 => (Kind::I16, "int16", Some(-32767.)),
        4 => (Kind::I32, "int32", Some(-2147483647.)),
        5 => (Kind::F32, "float32", Some(fill)),
        6 => (Kind::F64, "float64", Some(fill)),
        _ => return None,
    })
}

impl<'a> Header<'a> {
    fn take(&mut self, size: usize) -> Option<&'a [u8]> {
        let (value, tail) = self
            .data
            .split_at_checked(size.checked_next_multiple_of(4)?)?;
        self.data = tail;
        Some(&value[..size])
    }

    fn word(&mut self) -> Option<usize> {
        Some(u32::from_be_bytes(self.take(4)?.try_into().ok()?) as usize)
    }

    fn list(&mut self, tag: usize, limit: usize) -> Option<usize> {
        let (actual, n) = (self.word()?, self.word()?);
        ((actual == tag || (actual == 0 && n == 0)) && n <= limit).then_some(n)
    }

    fn name(&mut self) -> Option<&'a str> {
        let len = self.word()?;
        if !(1..=128).contains(&len) {
            return None;
        }
        std::str::from_utf8(self.take(len)?).ok()
    }

    fn attributes(&mut self) -> Option<Attributes> {
        let mut attrs = Attributes::default();
        for _ in 0..self.list(12, 24)? {
            let key = self.name()?;
            if matches!(
                key,
                "scale_factor"
                    | "add_offset"
                    | "_Unsigned"
                    | "valid_range"
                    | "valid_min"
                    | "valid_max"
            ) {
                return None;
            }
            let tag = self.word()?;
            let (kind, _, _) = number(tag)?;
            let n = self.word()?;
            let bytes = self.take(n.checked_mul(kind.size())?)?;
            if tag == 2 && matches!(key, "_FillValue" | "missing_value") {
                return None;
            }
            attrs.insert(key, tag, n, bytes)?;
        }
        Some(attrs)
    }

    fn dimensions(&mut self) -> Option<Vec<(&'a str, usize)>> {
        let mut dimensions = Vec::new();
        let mut unlimited = false;
        let mut names = HashSet::new();
        for _ in 0..self.list(10, 512)? {
            let name = self.name()?;
            let len = self.word()?;
            if !names.insert(name) || (len == 0 && unlimited) {
                return None;
            }
            unlimited |= len == 0;
            dimensions.push((name, len));
        }
        Some(dimensions)
    }

    fn variables(
        &mut self,
        dims: &[(&str, usize)],
        records: usize,
        cancel: &AtomicBool,
    ) -> Option<Vec<(Dataset, Variable)>> {
        let before = self.data.len();
        let mut fields = Vec::new();
        let mut names = HashSet::new();
        for _ in 0..self.list(11, 512)? {
            if cancel.load(Ordering::Relaxed) || before - self.data.len() > 512 << 10 {
                return None;
            }
            let item = self.variable(dims, records)?;
            if !names.insert(item.0.name.clone()) {
                return None;
            }
            fields.push(item);
        }
        Some(fields)
    }

    fn shape(
        &mut self,
        dims: &[(&str, usize)],
        records: usize,
    ) -> Option<(Vec<String>, Vec<usize>, bool)> {
        let rank = self.word()?;
        if rank > 32 {
            return None;
        }
        let mut axes = Vec::with_capacity(rank);
        let mut shape = Vec::with_capacity(rank);
        let mut record = false;
        for axis in 0..rank {
            let &(label, n) = dims.get(self.word()?)?;
            if n == 0 && axis != 0 {
                return None;
            }
            record |= n == 0;
            axes.push(label.chars().take(48).collect());
            shape.push(if n == 0 { records } else { n });
        }
        Some((axes, shape, record))
    }

    fn extent(&mut self, shape: &[usize], kind: Kind) -> Option<(usize, usize)> {
        let size = count(shape)?.checked_mul(kind.size())?;
        if self.word()? != size.checked_next_multiple_of(4)? {
            return None;
        }
        let offset = if self.wide {
            usize::try_from(u64::from_be_bytes(self.take(8)?.try_into().ok()?)).ok()?
        } else {
            self.word()?
        };
        Some((offset, size))
    }

    fn variable(&mut self, dims: &[(&str, usize)], records: usize) -> Option<(Dataset, Variable)> {
        let name = format!("/{}", self.name()?);
        let (axes, shape, record) = self.shape(dims, records)?;
        let attrs = self.attributes()?;
        let (kind, dtype, default) = number(self.word()?)?;
        let (offset, size) = self.extent(&shape[usize::from(record)..], kind)?;
        let field = Dataset {
            name,
            axes,
            numeric: kind != Kind::U8 && !shape.contains(&0),
            shape,
            dtype: dtype.into(),
            units: attrs.units,
            compression: "None".into(),
            coverage: attrs.coverage,
            detail: attrs.text,
            ..Default::default()
        };
        let data = Variable {
            offset,
            size,
            record,
            kind,
            fill: attrs.fill.or(default),
            missing: attrs.missing,
        };
        Some((field, data))
    }
}

// The record section must start after all fixed-size variables.
fn fixed_end(fields: &[(Dataset, Variable)], start: usize) -> Option<usize> {
    let mut end = start;
    for (_, var) in fields.iter().filter(|(_, v)| !v.record) {
        if var.offset < end || !var.offset.is_multiple_of(4) {
            return None;
        }
        end = var.offset.checked_add(var.size)?;
    }
    Some(end)
}

// The header records padded sizes, but a lone byte/short record variable
// has no padding between its successive slabs.
fn layout(
    fields: &[(Dataset, Variable)],
    start: usize,
    len: usize,
    records: usize,
) -> Option<usize> {
    let end = fixed_end(fields, start).filter(|&n| n <= len)?;
    let mut variables = fields
        .iter()
        .map(|(_, v)| v)
        .filter(|v| v.record)
        .peekable();
    let Some(first) = variables.next() else {
        return Some(0);
    };
    if first.offset < end || !first.offset.is_multiple_of(4) {
        return None;
    }
    let mut stride = first.size;
    if variables.peek().is_some() {
        stride = stride.checked_next_multiple_of(4)?;
        for next in variables {
            if first.offset.checked_add(stride)? != next.offset {
                return None;
            }
            stride = stride.checked_add(next.size.checked_next_multiple_of(4)?)?;
        }
    }
    let last = first.offset.checked_add(stride.checked_mul(records)?)?;
    (last <= len).then_some(stride)
}

impl Variable {
    fn sample(&self, bytes: &[u8], shape: &[usize], idx: &[usize], stride: usize) -> Option<f64> {
        let (record, first) = if self.record {
            (*idx.first()?, 1)
        } else {
            (0, 0)
        };
        let offset = idx[first..]
            .iter()
            .zip(&shape[first..])
            .fold(0, |p, (i, n)| p * n + i);
        let data = bytes.get(self.offset.checked_add(record.checked_mul(stride)?)?..)?;
        let value = self.kind.value(data, offset, false)?;
        Some(if self.fill == Some(value) || self.missing == Some(value) {
            f64::NAN
        } else {
            value
        })
    }
}

pub(super) fn read(
    bytes: &[u8],
    selection: Option<(usize, &[usize])>,
    cancel: &AtomicBool,
) -> Option<Packet> {
    let (magic, data) = bytes.split_at_checked(4)?;
    let (wide, title) = match magic {
        b"CDF\x01" => (false, "NETCDF3_CLASSIC"),
        b"CDF\x02" => (true, "NETCDF3_64BIT_OFFSET"),
        _ => return None,
    };
    let mut header = Header { data, wide };
    let records = header.word()?;
    let dims = header.dimensions()?;
    let global = header.attributes()?;
    let fields = header.variables(&dims, records, cancel)?;
    let stride = layout(
        &fields,
        bytes.len() - header.data.len(),
        bytes.len(),
        records,
    )?;
    let (mut packet, selected) = select(fields, selection)?;
    if let Some(first) = packet.items.first_mut() {
        for (k, v) in global.coverage {
            first.coverage.entry(k).or_insert(v);
        }
    }
    let Some(super::Selection {
        source: var,
        slice,
        row,
    }) = selected
    else {
        return Some(packet);
    };
    let dimensions = dims
        .iter()
        .map(|&(label, n)| format!("{label} [{}]", if n == 0 { records } else { n }))
        .collect::<Vec<_>>()
        .join(", ");
    packet.title = format!("NetCDF · {title}");
    packet.info = format!("Dimensions · {dimensions}\n{}", global.text)
        .trim()
        .chars()
        .take(8192)
        .collect();
    let shape = &packet.items[row].shape;
    packet.plane = Some(slice.plane(cancel, |index| var.sample(bytes, shape, index, stride))?);
    Some(packet)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn single_short_record_uses_unpadded_stride_and_masks_fill_values() {
        // CDF-2, one i16 field with two slabs of three readings.
        let mut bytes = Vec::new();
        for word in [
            0x43444602_u32,
            2,
            10,
            2,
            1,
            u32::from(b't') << 24,
            0,
            1,
            u32::from(b'x') << 24,
            3,
            0,
            0,
            11,
            1,
            1,
            u32::from(b'y') << 24,
            2,
            0,
            1,
            0,
            0,
            3,
            8,
            0,
            100,
        ] {
            bytes.extend(word.to_be_bytes());
        }
        assert_eq!(bytes.len(), 100);
        for n in [-10_i16, 1, 2, 3, -32767, 5] {
            bytes.extend(n.to_be_bytes());
        }
        let token = AtomicBool::new(false);
        let packet = read(&bytes, Some((0, &[])), &token).unwrap();
        assert_eq!(packet.items[0].axes, ["t", "x"]);
        let plane = packet.plane.unwrap();
        assert_eq!(
            plane.values,
            [Some(-10.), Some(1.), Some(2.), Some(3.), None, Some(5.)]
        );
        for end in 0..bytes.len() {
            assert!(read(&bytes[..end], Some((0, &[])), &token).is_none());
        }
        bytes[99] = 96;
        assert!(read(&bytes, Some((0, &[])), &token).is_none());
    }

    #[test]
    fn interleaved_offsets_and_unsupported_mask_rules_are_checked() {
        let var = |offset, size| {
            (
                Dataset::default(),
                Variable {
                    offset,
                    size,
                    record: true,
                    kind: Kind::I16,
                    fill: None,
                    missing: None,
                },
            )
        };
        assert_eq!(layout(&[var(24, 6), var(32, 2)], 24, 48, 2), Some(12));
        assert!(layout(&[var(24, 6), var(30, 2)], 24, 48, 2).is_none());
        let mut header = Header {
            data: b"\0\0\0\x0c\0\0\0\x01\0\0\0\x0cscale_factor\0\0\0\x04\0\0\0\x01\0\0\0\x02",
            wide: false,
        };
        assert!(header.attributes().is_none());
    }
}
