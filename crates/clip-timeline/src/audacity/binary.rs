//! Field order follows ProjectSerializer.cpp in Audacity 3.7 and 4.0.
//! All string lengths in the stream count bytes, even with wide characters.
use super::{Arc, AtomicBool, Element, MAX_ATTRS, MAX_DEPTH, MAX_NODES, Result, check};
use std::collections::BTreeMap;

const TRUNCATED: &str = "Truncated Audacity binary XML";
const ENCODING: &str = "Invalid Audacity character encoding";
const STRUCTURE: &str = "Malformed or over-complex Audacity document";

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        let (value, rest) = self.0.split_at_checked(n).ok_or(TRUNCATED)?;
        self.0 = rest;
        Ok(value)
    }

    fn fixed<const N: usize>(&mut self) -> Result<[u8; N]> {
        self.take(N)?.try_into().map_err(|_| TRUNCATED.into())
    }

    fn width(&mut self) -> Result<u8> {
        match self.fixed::<1>()?[0] {
            width @ (1 | 2 | 4) => Ok(width),
            _ => Err(ENCODING.into()),
        }
    }

    fn id(&mut self) -> Result<u16> {
        Ok(u16::from_le_bytes(self.fixed()?))
    }

    fn blob(&mut self) -> Result<&'a [u8]> {
        let len = u32::from_le_bytes(self.fixed()?) as usize;
        self.take(len)
    }

    fn value(&mut self, kind: u8, width: u8) -> Result<String> {
        let value = match kind {
            3 => string(self.blob()?, width)?,
            4 | 6 => i32::from_le_bytes(self.fixed()?).to_string(),
            5 => self.fixed::<1>()?[0].to_string(),
            7 => i64::from_le_bytes(self.fixed()?).to_string(),
            8 => u32::from_le_bytes(self.fixed()?).to_string(),
            9 => f32::from_le_bytes(self.fixed()?).to_string(),
            10 => f64::from_le_bytes(self.fixed()?).to_string(),
            _ => return Err(STRUCTURE.into()),
        };
        if matches!(kind, 9 | 10) {
            self.take(4)?;
        } // Display precision
        Ok(value)
    }
}

fn string(bytes: &[u8], width: u8) -> Result<String> {
    match width {
        1 => std::str::from_utf8(bytes)
            .map(str::to_owned)
            .map_err(|_| ENCODING.into()),
        2 if bytes.len().is_multiple_of(2) => {
            let units = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(u16::from_le_bytes);
            char::decode_utf16(units)
                .collect::<std::result::Result<_, _>>()
                .map_err(|_| ENCODING.into())
        }
        4 if bytes.len().is_multiple_of(4) => bytes
            .as_chunks::<4>()
            .0
            .iter()
            .copied()
            .map(|unit| char::from_u32(u32::from_le_bytes(unit)).ok_or_else(|| ENCODING.into()))
            .collect(),
        _ => Err(ENCODING.into()),
    }
}

#[derive(Default)]
struct Names {
    width: u8,
    table: BTreeMap<u16, Arc<str>>,
}

impl Names {
    fn get(&self, input: &mut Input<'_>) -> Result<Arc<str>> {
        self.table
            .get(&input.id()?)
            .cloned()
            .ok_or_else(|| "Unknown name in Audacity dictionary".into())
    }
    fn define(&mut self, input: &mut Input<'_>) -> Result<()> {
        let id = input.id()?;
        let bytes = input.id()? as usize;
        if bytes == 0 || bytes > 1024 {
            return Err(STRUCTURE.into());
        }
        let name = string(input.take(bytes)?, self.width)?;
        self.table.insert(id, name.into());
        Ok(())
    }
}

#[derive(Default)]
struct Tree {
    current: Vec<Element>,
    root: Option<Element>,
    count: usize,
}

impl Tree {
    fn start(&mut self, tag: Arc<str>) -> Result<()> {
        self.count += 1;
        if self.current.len() >= MAX_DEPTH || self.count > MAX_NODES || self.root.is_some() {
            return Err(STRUCTURE.into());
        }
        self.current.push(Element {
            tag,
            attrs: Vec::new(),
            children: Vec::new(),
        });
        Ok(())
    }
    fn end(&mut self, tag: &str) -> Result<()> {
        let node = self.current.pop().ok_or(STRUCTURE)?;
        if node.tag.as_ref() != tag {
            return Err("Mismatched Audacity closing tag".into());
        }
        if let Some(parent) = self.current.last_mut() {
            parent.children.push(node);
        } else {
            self.root = Some(node);
        }
        Ok(())
    }
    fn attr(&mut self, key: Arc<str>, value: String) -> Result<()> {
        let current = self.current.last_mut().ok_or(STRUCTURE)?;
        if current.attrs.len() >= MAX_ATTRS {
            return Err(STRUCTURE.into());
        }
        current.attrs.push((key, value));
        Ok(())
    }
}

#[derive(Default)]
struct Decoder {
    names: Names,
    scopes: Vec<Names>,
    tree: Tree,
}

impl Decoder {
    fn push_dictionary(&mut self) -> Result<()> {
        if self.scopes.len() >= MAX_DEPTH {
            return Err(STRUCTURE.into());
        }
        let local = Names {
            width: self.names.width,
            ..Names::default()
        };
        self.scopes.push(std::mem::replace(&mut self.names, local));
        Ok(())
    }

    fn field(&mut self, kind: u8, input: &mut Input<'_>) -> Result<()> {
        match kind {
            0 => self.names.width = input.width()?,
            1 => return self.tree.start(self.names.get(input)?),
            2 => return self.tree.end(&self.names.get(input)?),
            3..=10 => {
                return self
                    .tree
                    .attr(self.names.get(input)?, input.value(kind, self.names.width)?);
            }
            // XML header, character data and named, opaque AUP4 effect
            // state are length-prefixed. Skip them without interpreting them.
            11 | 12 | 16 => {
                if kind == 16 {
                    self.names.get(input)?;
                }
                input.blob()?;
            }
            13 => return self.push_dictionary(),
            14 => self.names = self.scopes.pop().ok_or(STRUCTURE)?,
            15 => return self.names.define(input),
            _ => {
                return Err(format!(
                    "Unexpected binary field {kind} in Audacity project"
                ));
            }
        }
        Ok(())
    }
}

pub(super) fn read(dict: &[u8], doc: &[u8], cancel: &AtomicBool) -> Result<Element> {
    let mut decoder = Decoder::default();
    let mut budget = 1_200_000usize;
    for bytes in [dict, doc] {
        let mut input = Input(bytes);
        while !input.0.is_empty() {
            if budget.is_multiple_of(1024) {
                check(cancel)?;
            }
            budget = budget.checked_sub(1).ok_or(STRUCTURE)?;
            decoder.field(input.fixed::<1>()?[0], &mut input)?;
        }
    }
    check(cancel)?;
    if !decoder.scopes.is_empty() || !decoder.tree.current.is_empty() {
        return Err(TRUNCATED.into());
    }
    decoder.tree.root.ok_or_else(|| STRUCTURE.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    const DICT: &[u8] = b"\0\x01\x0f\0\0\x07\0project\x0f\x01\0\x04\0rate";

    #[test]
    fn typed_attributes_and_scoped_dictionary() {
        let mut doc = b"\x01\0\0\x0a\x01\0".to_vec();
        doc.extend(48000f64.to_le_bytes());
        doc.extend([8, 0, 0, 0]);
        doc.extend(b"\x0d\x0f\0\0\x04\0tags\x01\0\0\x10\0\0\x02\0\0\0\xff\0\x02\0\0\x0e\x02\0\0");
        let root = read(DICT, &doc, &false.into()).unwrap();
        assert_eq!(root.attr("rate"), Some("48000"));
        assert_eq!(root.named("tags").count(), 1);
        for i in 0..doc.len() {
            assert!(read(DICT, &doc[..i], &false.into()).is_err());
        }
    }
    #[test]
    fn later_mixer_value_replaces_display_attribute() {
        let mut doc = b"\x01\0\0\x04\x01\0".to_vec();
        doc.extend(20i32.to_le_bytes());
        doc.extend(b"\x0a\x01\0");
        doc.extend(1f64.to_le_bytes());
        doc.extend([8, 0, 0, 0, 2, 0, 0]);
        assert_eq!(
            read(DICT, &doc, &false.into()).unwrap().attr("rate"),
            Some("1")
        );
    }

    #[test]
    fn wide_text_and_invalid_lengths() {
        let s = "Δ 𝄢";
        let utf16 = s
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        let utf32 = s
            .chars()
            .flat_map(|c| u32::from(c).to_le_bytes())
            .collect::<Vec<_>>();
        assert_eq!(string(&utf16, 2).unwrap(), s);
        assert_eq!(string(&utf32, 4).unwrap(), s);
        assert!(string(&utf32[1..], 4).is_err());
        assert!(read(DICT, b"\x01\0\0\x03\x01\0\xff\xff\xff\xff", &false.into()).is_err());
        assert!(read(DICT, b"\x01\0\0\x02\0\0", &true.into()).is_err());
    }
}
