//! The byte strings (including pieces and binary file roots) borrow the
//! bounded source buffer. Only allocate nodes, never a declared string length.
use super::{AtomicBool, Ordering, Result};
use std::collections::BTreeMap;

pub(super) type Dict<'a> = BTreeMap<&'a [u8], Value<'a>>;
pub(super) enum Value<'a> {
    // Preserve the original encoding, including dictionary key order, for
    // the BitTorrent info hashes. Re-encoding the sorted map can change them.
    Dict(Dict<'a>, &'a [u8]),
    List(Vec<Value<'a>>),
    Bytes(&'a [u8]),
    Integer(i64),
}

impl<'a> Value<'a> {
    pub fn dict(&self) -> Result<&Dict<'a>> {
        if let Self::Dict(m, _) = self {
            Ok(m)
        } else {
            Err("Expected dictionary".into())
        }
    }
    pub fn list(&self) -> Result<&[Self]> {
        if let Self::List(l) = self {
            Ok(l)
        } else {
            Err("Expected list".into())
        }
    }
    pub fn bytes(&self) -> Result<&'a [u8]> {
        if let Self::Bytes(b) = self {
            Ok(b)
        } else {
            Err("Expected byte string".into())
        }
    }
    pub fn integer(&self) -> Result<i64> {
        if let Self::Integer(i) = self {
            Ok(*i)
        } else {
            Err("Expected integer".into())
        }
    }
    pub fn text(&self) -> Result<String> {
        let b = self.bytes()?;
        if b.len() > 4096 {
            return Err("Oversized torrent field".into());
        }
        Ok(String::from_utf8_lossy(b).into_owned())
    }
}

struct Parser<'a, 'c> {
    rest: &'a [u8],
    remaining: usize,
    cancel: &'c AtomicBool,
}

impl<'a> Parser<'a, '_> {
    fn number(&mut self, end: u8) -> Result<i64> {
        let n = self
            .rest
            .iter()
            .take(21)
            .position(|&b| b == end)
            .ok_or("Invalid bencoded number")?;
        let text = std::str::from_utf8(&self.rest[..n]).map_err(|_| "Invalid digits")?;
        let number = text.parse::<i64>().map_err(|_| "Bad bencoded integer")?;
        if number.to_string() != text {
            return Err("Noncanonical bencoded integer".into());
        }
        self.rest = &self.rest[n + 1..];
        Ok(number)
    }
    fn bytes(&mut self) -> Result<&'a [u8]> {
        let size = usize::try_from(self.number(b':')?).map_err(|_| "Negative length")?;
        let (data, rest) = self
            .rest
            .split_at_checked(size)
            .ok_or("Truncated byte string")?;
        self.rest = rest;
        Ok(data)
    }
    fn value(&mut self, depth: usize) -> Result<Value<'a>> {
        if depth > 48 || self.remaining == 0 || self.cancel.load(Ordering::Relaxed) {
            return Err("Torrent preview cancelled or too complex".into());
        }
        self.remaining -= 1;
        match self.rest.first() {
            Some(b'd') => {
                let start = self.rest;
                self.rest = &self.rest[1..];
                let mut map = Dict::new();
                while !self.rest.starts_with(b"e") {
                    let key = self.bytes()?;
                    if map.insert(key, self.value(depth + 1)?).is_some() {
                        return Err("Duplicate torrent dictionary key".into());
                    }
                }
                self.rest = &self.rest[1..];
                Ok(Value::Dict(map, &start[..start.len() - self.rest.len()]))
            }
            Some(b'l') => {
                self.rest = &self.rest[1..];
                let mut list = Vec::new();
                while !self.rest.starts_with(b"e") {
                    list.push(self.value(depth + 1)?);
                }
                self.rest = &self.rest[1..];
                Ok(Value::List(list))
            }
            Some(b'i') => {
                self.rest = &self.rest[1..];
                Ok(Value::Integer(self.number(b'e')?))
            }
            Some(b'0'..=b'9') => self.bytes().map(Value::Bytes),
            _ => Err("Malformed torrent dictionary".into()),
        }
    }
}

pub(super) fn parse<'a>(data: &'a [u8], cancel: &AtomicBool) -> Result<Value<'a>> {
    let mut parser = Parser {
        rest: data,
        remaining: 120_000,
        cancel,
    };
    let value = parser.value(0)?;
    if !parser.rest.is_empty() {
        return Err("Trailing torrent data".into());
    }
    Ok(value)
}
