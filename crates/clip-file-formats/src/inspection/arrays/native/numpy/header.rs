//! Parse the three literal fields in a NumPy header. Never evaluate Python
//! expressions or deserialize the pickle payload used for object arrays.
use super::{Element, Kind, TYPES};
use std::io::{self, Read};

pub(super) struct Header {
    pub offset: usize,
    pub shape: Vec<usize>,
    pub column_major: bool,
    pub dtype: String,
    pub element: Option<Element>,
}

pub(super) fn read(input: &mut impl Read) -> io::Result<Header> {
    let mut magic = [0; 8];
    input.read_exact(&mut magic)?;
    if &magic[..6] != b"\x93NUMPY" || !matches!(magic[6..], [1..=3, 0]) {
        return Err(io::Error::other("Unsupported NumPy signature or version"));
    }
    let width = if magic[6] == 1 { 2 } else { 4 };
    let mut size = [0; 4];
    input.read_exact(&mut size[..width])?;
    let length = u32::from_le_bytes(size) as usize;
    if !(1..=65536).contains(&length) {
        return Err(io::Error::other("Invalid or oversized NumPy header"));
    }
    let mut bytes = vec![0; length];
    input.read_exact(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes);
    parse(text.trim(), 8 + width + length).ok_or_else(|| io::Error::other("Invalid NumPy header"))
}

// Find delimiters outside of strings and nested tuples/lists. Structured
// descriptors may contain field names such as 'shape', brackets or commas.
fn field_end(s: &str) -> Option<usize> {
    let mut depth = 0u16;
    let mut quote = None;
    let mut bytes = s.bytes().enumerate();
    while let Some((i, c)) = bytes.next() {
        if let Some(q) = quote {
            if c == b'\\' {
                bytes.next()?;
            } else if c == q {
                quote = None;
            }
        } else {
            match c {
                b'\'' | b'"' => quote = Some(c),
                b'[' | b'(' | b'{' => depth = depth.checked_add(1)?,
                b']' | b')' | b'}' => depth = depth.checked_sub(1)?,
                b',' if depth == 0 => return Some(i),
                _ => (),
            }
        }
    }
    (depth == 0 && quote.is_none()).then_some(s.len())
}

fn string(s: &str) -> Option<&str> {
    let q = s.chars().next().filter(|c| matches!(c, '\'' | '"'))?;
    s.strip_prefix(q)?.strip_suffix(q)
}

fn dimensions(s: &str) -> Option<Vec<usize>> {
    let tuple = s.strip_prefix('(')?.strip_suffix(')')?.trim();
    let mut dims = Vec::new();
    for n in tuple.split_terminator(',') {
        let n = n.trim().trim_end_matches('L').parse::<usize>().ok()?;
        if dims.len() == 32 || n > 1 << 53 {
            return None;
        }
        dims.push(n);
    }
    Some(dims)
}

fn parse(s: &str, offset: usize) -> Option<Header> {
    let mut fields = s.strip_prefix('{')?.strip_suffix('}')?.trim();
    let (mut shape, mut column_major, mut desc) = (None, None, None);
    while !fields.is_empty() {
        let (key, rest) = fields.split_once(':')?;
        let (value, tail) = rest.split_at(field_end(rest)?);
        let value = value.trim();
        match string(key.trim())? {
            "descr" if desc.is_none() => desc = Some(value),
            "shape" if shape.is_none() => shape = Some(dimensions(value)?),
            "fortran_order" if column_major.is_none() => {
                column_major = Some(match value {
                    "True" => true,
                    "False" => false,
                    _ => return None,
                });
            }
            _ => return None,
        }
        fields = tail.strip_prefix(',').unwrap_or(tail).trim();
    }
    let descriptor = desc?;
    let code = string(descriptor).unwrap_or(descriptor);
    let element = Element::parse(code);
    let dtype = element.map_or_else(
        || {
            if descriptor.starts_with('[') {
                "structured record".into()
            } else {
                code.chars().take(96).collect()
            }
        },
        |e| format!("{} ({code})", e.name),
    );
    Some(Header {
        offset,
        shape: shape?,
        column_major: column_major?,
        dtype,
        element,
    })
}

impl Element {
    fn parse(code: &str) -> Option<Self> {
        let (order, scalar) = code.split_at_checked(1)?;
        let (kind, name) = match scalar {
            "b1" => (Kind::U8, "bool"),
            "f2" => (Kind::U16, "float16"),
            "c8" => (Kind::F32, "complex64"),
            "c16" => (Kind::F64, "complex128"),
            _ => {
                let (kind, _, name) = TYPES.into_iter().find(|(_, short, _)| scalar == *short)?;
                (kind, name)
            }
        };
        let little = match order {
            "<" => true,
            ">" => false,
            "=" => cfg!(target_endian = "little"),
            "|" if kind.size() == 1 => true,
            _ => return None,
        };
        Some(Self {
            kind,
            name,
            little,
            complex: scalar.starts_with('c'),
            half: scalar == "f2",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn literal_header_keys_are_order_independent_and_distinct() {
        let h = parse(
            r#"{"shape": (), 'descr': [('shape', '<i4'), ("x,)", '|O')], 'fortran_order': False}"#,
            0,
        )
        .unwrap();
        assert!(h.shape.is_empty() && h.element.is_none());
        assert!(
            parse(
                "{'shape': (1,), 'shape': (2,), 'descr': '<i4', 'fortran_order': False}",
                0
            )
            .is_none()
        );
        assert!(parse("{'shape': (-1,), 'descr': '|b1', 'fortran_order': True}", 0).is_none());
        assert!(
            parse("{'shape': (2,), 'descr': '|O', 'fortran_order': False}", 0)
                .unwrap()
                .element
                .is_none()
        );
    }
}
