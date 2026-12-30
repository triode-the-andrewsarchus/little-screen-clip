//! ETW buffers. Keep the recording's own timestamp ticks. Provider payloads
//! are opaque and no host manifest or message DLL is loaded.
use super::{events::Trace, *};

pub(super) fn recognizes(data: &[u8]) -> bool {
    matches!(data.get(74..76), Some([1 | 2, 0xc0])) && u32le(data, 0).is_ok_and(|n| n >= 104)
}
fn extra(data: &mut &[u8], high: &mut Option<usize>) -> Result<usize> {
    let nibble = if let Some(n) = high.take() {
        n
    } else {
        let b = data.first().copied().ok_or("Missing XPRESS length")? as usize;
        *data = &data[1..];
        *high = Some(b >> 4);
        b & 15
    };
    if nibble < 15 {
        return Ok(nibble + 7);
    }
    let (&length, tail) = data.split_first().ok_or("Short XPRESS length")?;
    *data = tail;
    if length < 255 {
        return Ok(22 + length as usize);
    }
    let mut n = u16le(data, 0)? as usize;
    *data = &data[2..];
    if n == 0 {
        n = u32le(data, 0)? as usize;
        *data = &data[4..];
    }
    if n < 22 {
        return Err("Invalid XPRESS length".into());
    }
    Ok(n)
}
fn decompress(mut input: &[u8], size: usize) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(size);
    let mut high = None;
    while out.len() < size {
        let flags = u32le(input, 0)?;
        input = &input[4..];
        for bit in (0..32).rev() {
            if out.len() == size {
                break;
            }
            if flags & (1 << bit) == 0 {
                let (&byte, tail) = input.split_first().ok_or("Missing XPRESS literal")?;
                out.push(byte);
                input = tail;
            } else {
                let pair = u16le(input, 0)? as usize;
                input = &input[2..];
                let distance = 1 + (pair >> 3);
                let len = 3 + if pair & 7 == 7 {
                    extra(&mut input, &mut high)?
                } else {
                    pair & 7
                };
                if distance > out.len() || len > size - out.len() {
                    return Err("Invalid XPRESS back-reference".into());
                }
                for _ in 0..len {
                    out.push(out[out.len() - distance]);
                }
            }
        }
    }
    Ok(out)
}
fn system_name(group: u8, code: u8) -> String {
    match (group, code) {
        (0, 0) => "Trace header".into(),
        (5, 36) => "Thread switch".into(),
        (15, 46) => "CPU sample".into(),
        (15, 50 | 67) => "ISR".into(),
        (15, 66 | 68 | 69) => "DPC".into(),
        _ => format!("Group {group} · opcode {code}"),
    }
}
fn event(trace: &mut Trace, record: &[u8], kind: u8, cpu: u16) -> Result<()> {
    let system = matches!(kind, 1..=4 | 16 | 17);
    let perf = matches!(kind, 16 | 17);
    let ticks = u64le(record, if perf { 8 } else { 16 })?;
    let track = if perf {
        format!("CPU {cpu}")
    } else {
        format!(
            "PID {} · TID {} · CPU {cpu}",
            u32le(record, 12)?,
            u32le(record, 8)?
        )
    };
    let (name, detail) = if system {
        (
            system_name(record[7], record[6]),
            format!("Group {} · opcode {}", record[7], record[6]),
        )
    } else {
        let provider = part(record, 24, 16)?;
        let guid = format!(
            "{:08x}-{:04x}-{:04x}-{:02x}{:02x}-{:012x}",
            u32le(provider, 0)?,
            u16le(provider, 4)?,
            u16le(provider, 6)?,
            provider[8],
            provider[9],
            u64::from_be_bytes(number(provider, 8)?) & 0xffffffffffff
        );
        let id = u16le(record, if matches!(kind, 18 | 19) { 40 } else { 4 })?;
        (
            format!("{guid} · {id}"),
            format!("Provider {guid}\nEvent ID {id}"),
        )
    };
    trace.push(
        track.into(),
        name.into(),
        ticks as f64,
        None,
        format!("{detail} · {} bytes · tick {ticks}", record.len()),
    );
    Ok(())
}
fn records(mut buf: &[u8], trace: &mut Trace, cpu: u16) -> Result<()> {
    while buf.len() >= 8 && !trace.full() {
        let kind = buf[2];
        let size_at = match kind {
            1..=4 | 16 | 17 => 4,
            10 | 11 | 18..=21 => 0,
            _ => {
                trace.partial = true;
                break;
            }
        };
        let n = u16le(buf, size_at)? as usize;
        if n < 8 {
            return Err("Invalid ETW record length".into());
        }
        event(trace, part(buf, 0, n)?, kind, cpu)?;
        buf = buf.get(n.next_multiple_of(8)..).unwrap_or_default();
    }
    Ok(())
}
fn read_buffer<'a>(data: &'a [u8], trace: &mut Trace, budget: &mut usize) -> Result<&'a [u8]> {
    let n = u32le(data, 0)? as usize;
    let used = u32le(data, 4)? as usize;
    let compressed = u16le(data, 52)? & 64 != 0;
    let cpu = u16le(data, 40)?;
    if n < 72 || !(72..=4 << 20).contains(&used) || used > *budget {
        return Err("Invalid ETW buffer extent or limit".into());
    }
    let raw = part(data, 72, n - 72)?;
    if compressed {
        records(&decompress(raw, used - 72)?, trace, cpu)?;
    } else {
        records(part(raw, 0, used - 72)?, trace, cpu)?;
    }
    *budget -= used;
    Ok(&data[n..])
}
pub(super) fn parse(mut data: &[u8], cancel: &AtomicBool) -> Result<Report> {
    let mut trace = Trace::default();
    let mut budget = MAX_BYTES;
    while !data.is_empty() {
        check(cancel)?;
        data = read_buffer(data, &mut trace, &mut budget)?;
        if trace.full() {
            trace.partial = true;
            break;
        }
    }
    trace.finish("Windows ETL", "ticks", cancel)
}
