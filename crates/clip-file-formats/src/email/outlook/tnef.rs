//! TNEF attributes have independent lengths and checksums. Unknown attributes
//! are skippable. A property of unknown size terminates only its property list.
use super::*;

struct Input<'a>(&'a [u8]);

impl<'a> Input<'a> {
    fn envelope(bytes: &'a [u8]) -> Result<Self, String> {
        let payload = bytes
            .strip_prefix(&[0x78, 0x9f, 0x3e, 0x22])
            .and_then(|data| data.get(2..))
            .filter(|data| !data.is_empty())
            .ok_or("Invalid TNEF signature or header")?;
        Ok(Self(payload))
    }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        self.0.split_off(..n)
    }
    fn word(&mut self) -> Option<u16> {
        Some(u16::from_le_bytes(*self.take(2)?.first_chunk()?))
    }
    fn dword(&mut self) -> Option<u32> {
        Some(u32::from_le_bytes(*self.take(4)?.first_chunk()?))
    }
    fn sized(&mut self) -> Option<&'a [u8]> {
        let n = self.dword()? as usize;
        let value = self.take(n)?;
        self.take((4 - n % 4) % 4)?;
        Some(value)
    }
    fn attribute(&mut self) -> Option<(u8, u32, &'a [u8])> {
        let level = *self.0.split_off_first()?;
        let tag = self.dword()?;
        let len = self.dword()? as usize;
        let data = self.take(len)?;
        let checksum = self.word()?;
        if checksum
            != data
                .iter()
                .fold(0u16, |total, &v| total.wrapping_add(v as u16))
        {
            return None;
        }
        Some((level, tag, data))
    }
    fn named(&mut self) -> Option<()> {
        self.take(16)?;
        match self.dword()? {
            0 => {
                self.take(4)?;
            }
            1 => {
                self.sized()?;
            }
            _ => return None,
        }
        Some(())
    }

    fn value(&mut self, kind: u16) -> Option<&'a [u8]> {
        let base = kind & !0x1000;
        let multi = kind != base;
        if matches!(base, 0x0d | 0x1e | 0x1f | 0x102) {
            let n = self.dword()?;
            if n > 65536 {
                return None;
            }
            let mut first = &[][..];
            for i in 0..n {
                let data = self.sized()?;
                if i == 0 {
                    first = data;
                }
            }
            return Some(first);
        }
        let count = if multi { self.dword()? as usize } else { 1 };
        let width: usize = match base {
            0 | 1 => 0,
            2..=4 | 10 | 11 => 4,
            5..=7 | 20 | 64 => 8,
            72 => 16,
            _ => return None,
        };
        self.take(width.checked_mul(count)?)
    }

    fn properties(&mut self, fields: &mut Fields) -> Option<()> {
        let n = self.dword()?;
        if n > 8192 {
            return None;
        }
        for _ in 0..n {
            let kind = self.word()?;
            let id = self.word()?;
            if id >= 0x8000 {
                self.named()?;
            }
            let data = self.value(kind)?;
            if id == 0x3701 {
                fields.size = Some(data.len());
                fields.embedded = kind == 0x0d;
            } else if kind & 0x1000 == 0 && data.len() <= field_limit(id, kind).unwrap_or(16) {
                fields.insert(id, kind, data);
            }
        }
        Some(())
    }

    fn recipients(&mut self, recipients: &mut Vec<Fields>) -> Option<()> {
        let n = self.dword()? as usize;
        if n > MAX_PARTS - recipients.len() {
            return None;
        }
        for _ in 0..n {
            let mut recipient = Fields::default();
            self.properties(&mut recipient)?;
            recipients.push(recipient);
        }
        Some(())
    }
}

fn from(fields: &mut Fields, mut input: Input<'_>) -> Option<()> {
    if input.word()? != 4 {
        return None;
    }
    let _len = input.word()?;
    let name_len = input.word()? as usize;
    let addr_len = input.word()? as usize;
    fields.insert(0x0c1a, 0x1e, input.take(name_len)?);
    let address = input.take(addr_len)?;
    fields.insert(
        0x0c1f,
        0x1e,
        address.strip_prefix(b"SMTP:").unwrap_or(address),
    );
    Some(())
}

fn date(fields: &mut Fields, mut input: Input<'_>) -> Option<()> {
    let day = chrono::NaiveDate::from_ymd_opt(
        input.word()? as i32,
        input.word()? as u32,
        input.word()? as u32,
    )?;
    let time = day.and_hms_opt(
        input.word()? as u32,
        input.word()? as u32,
        input.word()? as u32,
    )?;
    let ticks = u64::try_from(time.and_utc().timestamp() + 11_644_473_600)
        .ok()?
        .checked_mul(10_000_000)?;
    fields.insert(0x0039, 64, &ticks.to_le_bytes());
    Some(())
}

fn message(env: &mut Envelope, tag: u32, data: &[u8]) -> Option<()> {
    let m = &mut env.message;
    match tag {
        0x069007 if data.len() >= 4 => m.insert(0x3ffd, 3, &data[..4]),
        0x008000 => from(m, Input(data))?,
        0x018004 => m.insert(0x37, 0x1e, data),
        0x038005 => date(m, Input(data))?,
        0x018009 => m.insert(0x1035, 0x1e, data),
        0x02800c => m.insert(0x1000, 0x1e, data),
        0x069003 => Input(data).properties(m)?,
        0x069004 => Input(data).recipients(&mut env.recipients)?,
        _ => (),
    }
    Some(())
}

fn attachment(fields: &mut Fields, tag: u32, data: &[u8]) -> Option<()> {
    match tag {
        0x06800f => fields.size = Some(data.len()),
        0x018010 => fields.insert(0x3704, 0x1e, data),
        0x069001 => fields.insert(0x3001, 0x1e, data),
        0x069005 => Input(data).properties(fields)?,
        _ => (),
    }
    Some(())
}

pub(super) fn read(bytes: &[u8], cancel: &AtomicBool) -> Result<Envelope, String> {
    let mut input = Input::envelope(bytes)?;
    let mut env = Envelope::default();
    let mut count = 0usize;
    while !input.0.is_empty() {
        count += 1;
        if count > 16384 || cancel.load(Ordering::Relaxed) {
            return Err("Cancelled or oversized TNEF envelope".into());
        }
        let (level, tag, body) = input
            .attribute()
            .ok_or("Truncated TNEF attribute or incorrect checksum")?;
        if level == 2 && tag == 0x069002 {
            if env.attachments.len() >= MAX_PARTS {
                return Err("Too many TNEF attachments".into());
            }
            env.attachments.push(Fields::default());
        }
        let decoded = match level {
            1 => message(&mut env, tag, body),
            2 => env
                .attachments
                .last_mut()
                .and_then(|a| attachment(a, tag, body)),
            _ => return Err("Invalid TNEF attribute level".into()),
        };
        if decoded.is_none() && env.problems.len() < 8 {
            env.problems.push(format!(
                "Some fields in TNEF attribute 0x{tag:08X} are unavailable."
            ));
        }
    }
    Ok(env)
}
