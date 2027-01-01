//! A borrowed field cursor shared by pprof, Perfetto and sensor recordings.
//! Decode repeated messages incrementally instead of trusting counts.
use super::*;

fn varint(data: &mut &[u8]) -> Result<u64> {
    prost::encoding::decode_varint(data).map_err(|e| e.to_string())
}
fn take<'a>(data: &mut &'a [u8], n: usize) -> Result<&'a [u8]> {
    let (field, next) = data
        .split_at_checked(n)
        .ok_or("Truncated profile message")?;
    *data = next;
    Ok(field)
}
enum Value<'a> {
    Int(u64),
    Bytes(&'a [u8]),
}
pub(in crate::inspection) struct Message<'a>(Vec<(u32, Value<'a>)>);
impl<'a> Message<'a> {
    pub fn parse(data: &'a [u8]) -> Result<Self> {
        Self::bounded(data, 500_000)
    }
    pub fn bounded(mut data: &'a [u8], limit: usize) -> Result<Self> {
        let mut out = Vec::new();
        while !data.is_empty() {
            if out.len() >= limit {
                return Err("Profile message field limit".into());
            }
            let key = varint(&mut data)?;
            if !(8..=u32::MAX as u64).contains(&key) {
                return Err("Bad profile field key".into());
            }
            let value = match key & 7 {
                0 => Value::Int(varint(&mut data)?),
                1 => Value::Int(u64le(take(&mut data, 8)?, 0)?),
                2 => {
                    let n = usize::try_from(varint(&mut data)?)
                        .map_err(|_| "Profile length overflow")?;
                    Value::Bytes(take(&mut data, n)?)
                }
                5 => Value::Int(u32le(take(&mut data, 4)?, 0)? as u64),
                _ => return Err("Unsupported profile wire type".into()),
            };
            out.push(((key >> 3) as u32, value));
        }
        Ok(Self(out))
    }
    pub fn num(&self, key: u32) -> Option<u64> {
        self.0.iter().find_map(|(k, v)| match v {
            Value::Int(n) if *k == key => Some(*n),
            _ => None,
        })
    }
    pub fn all(&self, key: u32) -> impl Iterator<Item = &'a [u8]> + '_ {
        self.0.iter().filter_map(move |(k, v)| match v {
            Value::Bytes(b) if *k == key => Some(*b),
            _ => None,
        })
    }
    pub fn one(&self, key: u32) -> Option<&'a [u8]> {
        self.all(key).next()
    }
    pub fn text(&self, key: u32) -> Option<Arc<str>> {
        std::str::from_utf8(self.one(key)?).ok().map(label)
    }
    pub fn list(&self, key: u32, limit: usize) -> Result<Vec<u64>> {
        let mut out = vec![];
        for (k, v) in &self.0 {
            if *k != key {
                continue;
            }
            match v {
                Value::Int(n) => out.push(*n),
                &Value::Bytes(mut b) => {
                    while !b.is_empty() && out.len() <= limit {
                        out.push(varint(&mut b)?);
                    }
                }
            }
            if out.len() > limit {
                return Err("Profile list limit".into());
            }
        }
        Ok(out)
    }
}
