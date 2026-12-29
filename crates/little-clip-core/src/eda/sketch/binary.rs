//! Read the raw-DEFLATE GH_IO archive tree. Each typed item must be
//! understood well enough to skip it. Never scan opaque payloads for names.
use super::{CANCELLED, check_cancelled, graph::Chunk};
use std::sync::atomic::AtomicBool;
use uuid::Uuid;

pub(super) fn parse<'a>(bytes: &'a [u8], cancel: &AtomicBool) -> Result<Chunk<'a>, String> {
    let mut reader = Reader {
        bytes,
        remaining: 240_000,
        cancel,
    };
    let root = reader.chunk(0)?;
    if root.kind != "Root" || !reader.bytes.is_empty() {
        return Err("Invalid Grasshopper archive boundary".into());
    }
    Ok(root)
}

struct Reader<'a, 'b> {
    bytes: &'a [u8],
    remaining: usize,
    cancel: &'b AtomicBool,
}

impl<'a> Reader<'a, '_> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        let (head, tail) = self
            .bytes
            .split_at_checked(n)
            .ok_or("Truncated Grasshopper data")?;
        self.bytes = tail;
        Ok(head)
    }

    fn word(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }

    fn text(&mut self) -> Result<&'a str, String> {
        let mut count = 0;
        for shift in [0, 7, 14, 21] {
            let b = self.take(1)?[0];
            count |= usize::from(b & 127) << shift;
            if b < 128 {
                return std::str::from_utf8(self.take(count)?)
                    .map_err(|_| "Invalid Grasshopper string".into());
            }
        }
        Err("Excessive Grasshopper string length".into())
    }

    fn chunk(&mut self, depth: usize) -> Result<Chunk<'a>, String> {
        check_cancelled(self.cancel, CANCELLED)?;
        if depth >= 48 {
            return Err("Grasshopper chunk nesting limit exceeded".into());
        }
        let mut node = Chunk {
            kind: self.text()?,
            ..Default::default()
        };
        self.take(4)?; // sibling index
        let items = self.word()? as usize;
        let children = self.word()? as usize;
        self.remaining = self
            .remaining
            .checked_sub(items.saturating_add(children))
            .ok_or("Too many Grasshopper items")?;
        for _ in 0..items {
            let name = self.text()?;
            self.take(4)?;
            let code = self.word()?;
            self.item(&mut node, name, code)?;
        }
        for _ in 0..children {
            node.children.push(self.chunk(depth + 1)?);
        }
        Ok(node)
    }

    fn item(&mut self, node: &mut Chunk<'a>, name: &str, code: u32) -> Result<(), String> {
        match code {
            9 => node.guid(
                name,
                Uuid::from_bytes_le(self.take(16)?.try_into().unwrap()),
            ),
            10 => {
                let value = self.text()?;
                if name == "Name" {
                    node.name = value;
                }
            }
            34 | 35 if name == "Bounds" => {
                let mut bounds = [0.; 4];
                for v in &mut bounds {
                    let value = self.word()?;
                    *v = if code == 35 {
                        f64::from(f32::from_bits(value))
                    } else {
                        f64::from(value as i32)
                    };
                }
                node.bounds = Some(bounds);
            }
            20 | 21 | 37 => {
                let len = self.word()? as usize;
                self.take(len.saturating_mul(if code == 21 { 8 } else { 1 }))?;
            }
            _ => {
                self.take(fixed_width(code)?)?;
            }
        }
        Ok(())
    }
}

// GH_IO primitive types. Unknown lengths are fatal to archive alignment.
fn fixed_width(code: u32) -> Result<usize, String> {
    match code {
        1 | 2 => Ok(1),
        3 | 5 | 36 => Ok(4),
        4 | 6 | 8 | 30..=33 => Ok(8),
        80 => Ok(12),
        7 | 34 | 35 | 50 | 60 => Ok(16),
        51 => Ok(24),
        52 => Ok(32),
        53 => Ok(48),
        72 => Ok(72),
        _ => Err(format!("Unsupported Grasshopper binary item type {code}")),
    }
}
