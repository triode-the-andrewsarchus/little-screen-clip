//! Line-oriented Intel HEX and Motorola S-records.
use super::{AtomicBool, Image, Result, check};

#[derive(Default)]
struct Records {
    image: Image,
    base: u64,
    segmented: bool,
    data_count: usize,
    counted: bool,
    terminated: bool,
}

pub(super) fn decode(data: &[u8], intel: bool, cancel: &AtomicBool) -> Result<Image> {
    let mut records = Records::default();
    let data = data.strip_prefix(b"\xef\xbb\xbf").unwrap_or(data);
    let separator = if data.contains(&b'\n') { b'\n' } else { b'\r' };
    let name = if intel {
        "Intel HEX"
    } else {
        "Motorola S-record"
    };
    for (index, line) in data.split(|byte| *byte == separator).enumerate() {
        check(cancel)?;
        let line = line.trim_ascii();
        if line.is_empty() {
            continue;
        }
        records
            .line(line, intel)
            .map_err(|e| format!("{name} line {} · {e}", index + 1))?;
        records.image.records += 1;
    }
    if !records.terminated {
        return Err(format!("{name} is missing its termination record"));
    }
    records.image.normalize(cancel)?;
    records.image.notes.push((
        "Records",
        format!("{} data · all checksums valid", records.data_count),
    ));
    Ok(records.image)
}

// Intel uses a two's complement checksum and Motorola uses a one's complement.
fn unpack<'a>(raw: &[u8], buffer: &'a mut [u8; 260], expected: u8) -> Result<&'a [u8]> {
    let (pairs, rest) = raw.as_chunks::<2>();
    if !rest.is_empty() || !(2..=buffer.len()).contains(&pairs.len()) {
        return Err("Invalid record length".into());
    }
    let mut sum = 0u8;
    for (out, &[high, low]) in buffer.iter_mut().zip(pairs) {
        let high = char::from(high).to_digit(16).ok_or("Invalid hex digit")?;
        let low = char::from(low).to_digit(16).ok_or("Invalid hex digit")?;
        *out = ((high << 4) | low) as u8;
        sum = sum.wrapping_add(*out);
    }
    if sum != expected {
        return Err("Checksum mismatch".into());
    }
    Ok(&buffer[..pairs.len() - 1])
}

fn number(bytes: &[u8]) -> u64 {
    bytes
        .iter()
        .fold(0, |acc, byte| (acc << 8) | u64::from(*byte))
}

impl Records {
    fn line(&mut self, line: &[u8], intel: bool) -> Result<()> {
        if self.terminated {
            return Err("Unexpected record after termination".into());
        }
        let mut buffer = [0; 260];
        match line {
            [b':', raw @ ..] if intel => self.intel(unpack(raw, &mut buffer, 0)?),
            [b'S' | b's', kind, raw @ ..] if !intel => {
                self.motorola(*kind, unpack(raw, &mut buffer, 255)?)
            }
            _ => Err("Invalid record prefix".into()),
        }
    }

    fn intel(&mut self, record: &[u8]) -> Result<()> {
        let &[count, hi, lo, kind, ref data @ ..] = record else {
            return Err("Truncated Intel HEX record".into());
        };
        if count as usize != data.len() {
            return Err("Data length disagrees with byte count".into());
        }
        let offset = u64::from(u16::from_be_bytes([hi, lo]));
        if kind != 0 && offset != 0 {
            return Err("Nonzero offset in control record".into());
        }
        match (kind, count) {
            (0, _) => self.intel_data(offset, data)?,
            (1, 0) => self.terminated = true,
            (2 | 4, 2) => {
                self.segmented = kind == 2;
                self.base = number(data) << if self.segmented { 4 } else { 16 };
            }
            (3 | 5, 4) => {
                if self.image.entry.is_some() {
                    return Err("Multiple start address records".into());
                }
                self.image.entry = Some(if kind == 3 {
                    (number(&data[..2]) << 4) + number(&data[2..])
                } else {
                    number(data)
                });
            }
            _ => return Err(format!("Invalid record type {kind:02X} or length")),
        }
        Ok(())
    }

    fn intel_data(&mut self, offset: u64, data: &[u8]) -> Result<()> {
        self.data_count += 1;
        let start = self.base + offset;
        // Segment offsets wrap at 64 KiB. Linear addresses wrap at 4 GiB.
        let (limit, origin) = if self.segmented {
            (self.base + 65536, self.base)
        } else {
            (1 << 32, 0)
        };
        let length = (limit - start).min(data.len() as u64) as usize;
        self.image.append(start, &data[..length])?;
        self.image.append(origin, &data[length..])
    }

    fn motorola(&mut self, kind: u8, record: &[u8]) -> Result<()> {
        let width = match kind {
            b'0' | b'1' | b'5' | b'9' => 2,
            b'2' | b'6' | b'8' => 3,
            b'3' | b'7' => 4,
            _ => return Err("Unknown S-record type".into()),
        };
        // The byte count includes the checksum but excludes itself.
        if record[0] as usize != record.len() || record.len() <= width {
            return Err("Invalid S-record byte count".into());
        }
        let address = number(&record[1..=width]);
        let data = &record[width + 1..];
        if kind >= b'5' && !data.is_empty() {
            return Err("Unexpected data in control record".into());
        }
        self.s_record(kind, address, data, width)
    }

    fn s_record(&mut self, kind: u8, address: u64, data: &[u8], width: usize) -> Result<()> {
        match kind {
            b'0' if self.image.records == 0 => {
                let header = String::from_utf8_lossy(data)
                    .trim_end_matches('\0')
                    .escape_debug()
                    .to_string();
                self.image.notes.push(("S0 header", header));
            }
            b'1'..=b'3' if !self.counted => {
                if address + data.len() as u64 > 1u64 << (width * 8) {
                    return Err("Data exceeds the S-record address width".into());
                }
                self.image.append(address, data)?;
                self.data_count += 1;
            }
            b'5' | b'6' if !self.counted => {
                if address != self.data_count as u64 {
                    return Err(format!(
                        "Expected {address} data records, found {}",
                        self.data_count
                    ));
                }
                self.counted = true;
            }
            b'7'..=b'9' => {
                self.image.entry = Some(address);
                self.terminated = true;
            }
            _ => return Err("Unexpected S-record order".into()),
        }
        Ok(())
    }
}
