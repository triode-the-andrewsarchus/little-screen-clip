use super::*;
fn string(r: &mut Reader<'_>) -> R<String> {
    let n = r.u64()?;
    String::from_utf8(r.bytes(n, 1 << 20)?).map_err(|e| e.to_string())
}
fn array(r: &mut Reader<'_>, key: &str) -> R<String> {
    let ty = r.u32()? as usize;
    let n = r.u64()?;
    if ty == 8 && n <= 2_000_000 {
        if key == "tokenizer.ggml.tokens"
            && n > 0
            && let Some(stats) = r.stats.as_deref_mut()
        {
            stats.config.vocabulary = Some(n);
        }
        for _ in 0..n {
            let size = r.u64()?;
            r.skip(size)?;
        }
    } else {
        let width = [1u64, 1, 2, 2, 4, 4, 4, 1, 0, 0, 8, 8, 8]
            .get(ty)
            .copied()
            .filter(|x| *x > 0)
            .ok_or("Unsupported GGUF array")?;
        r.skip(width.checked_mul(n).ok_or("Invalid GGUF array length")?)?;
    }
    Ok(format!("{n} entries"))
}
fn value(r: &mut Reader<'_>, key: &str) -> R<String> {
    match r.u32()? {
        8 => string(r),
        9 => array(r, key),
        ty => scalar(r, ty),
    }
}
fn scalar(r: &mut Reader<'_>, ty: u32) -> R<String> {
    Ok(match ty {
        0 => r.raw::<1>()?[0].to_string(),
        1 => i8::from_le_bytes(r.raw()?).to_string(),
        2 => u16::from_le_bytes(r.raw()?).to_string(),
        3 => i16::from_le_bytes(r.raw()?).to_string(),
        4 => r.u32()?.to_string(),
        5 => i32::from_le_bytes(r.raw()?).to_string(),
        6 => f32::from_le_bytes(r.raw()?).to_string(),
        7 => (r.raw::<1>()?[0] != 0).to_string(),
        10 => r.u64()?.to_string(),
        11 => i64::from_le_bytes(r.raw()?).to_string(),
        12 => f64::from_le_bytes(r.raw()?).to_string(),
        _ => return Err("Unknown GGUF metadata type".into()),
    })
}
fn dtype(code: u32) -> String {
    match code {
        0 => "F32",
        1 => "F16",
        2 => "Q4_0",
        3 => "Q4_1",
        6 => "Q5_0",
        7 => "Q5_1",
        8 => "Q8_0",
        9 => "Q8_1",
        10 => "Q2_K",
        11 => "Q3_K",
        12 => "Q4_K",
        13 => "Q5_K",
        14 => "Q6_K",
        15 => "Q8_K",
        30 => "BF16",
        _ => return format!("GGML #{code}"),
    }
    .into()
}
pub(super) fn read(r: &mut Reader<'_>) -> R<Report> {
    if &r.raw::<4>()? != b"GGUF" || !matches!(r.u32()?, 2 | 3) {
        return Err("Expected little-endian GGUF v2 or v3".into());
    }
    let count = r.u64()?;
    let fields = r.u64()?;
    if count > 200_000 || fields > 65_536 {
        return Err("Oversized GGUF directory".into());
    }
    let mut report = Report::new(format!("GGUF · {count} tensors"));
    let (arch, context, alignment) = metadata(r, fields, &mut report)?;
    let (total, entries) = tensors(r, count, alignment, &mut report)?;
    let size = r.end.saturating_sub(r.position.next_multiple_of(alignment));
    if r.stats.is_some() {
        if entries.iter().any(|(start, _)| *start >= size) {
            return Err("GGUF tensor outside payload".into());
        }
    } else {
        ranges(&mut report, entries, size)?;
    }
    if let Some(stats) = r.stats.as_deref_mut() {
        stats.architecture = arch.clone()
    }
    report.summary = format!("{arch} · {total} parameters{context}");
    Ok(report)
}

fn metadata(r: &mut Reader<'_>, fields: u64, report: &mut Report) -> R<(String, String, u64)> {
    let mut arch = String::new();
    // Keys may precede general.architecture. Keep the small candidate
    // configurations separate so a vision encoder or draft model cannot
    // override the main transformer's counts.
    let mut configs = std::collections::BTreeMap::<String, Transformer>::new();
    let mut alignment = 32;
    for _ in 0..fields {
        let key = string(r)?;
        let s = value(r, &key)?;
        match key.as_str() {
            "general.architecture" => arch = s.clone(),
            "general.alignment" => {
                alignment = s
                    .parse::<u64>()
                    .ok()
                    .filter(|v| v.is_power_of_two() && *v <= 1 << 20)
                    .ok_or("Invalid GGUF alignment")?
            }
            _ => {
                if let Some((prefix, setting)) = key.split_once('.')
                    && prefix.len() <= 128
                    && (configs.len() < 64 || configs.contains_key(prefix))
                {
                    configs
                        .entry(prefix.to_owned())
                        .or_default()
                        .set(setting, &s);
                }
            }
        }
        if r.stats.is_none() {
            report.row(key, &s, "Model metadata");
        }
    }
    let mut config = configs.remove(&arch).unwrap_or_default();
    let context = config
        .context
        .map(|n| format!(" · context {n}"))
        .unwrap_or_default();
    if let Some(stats) = r.stats.as_deref_mut() {
        config.vocabulary = config.vocabulary.or(stats.config.vocabulary);
        stats.config = config;
    }
    Ok((arch, context, alignment))
}

type Offsets = Vec<(u64, usize)>;
fn tensors(
    r: &mut Reader<'_>,
    count: u64,
    alignment: u64,
    report: &mut Report,
) -> R<(u128, Offsets)> {
    let mut entries = Vec::new();
    let mut total = 0u128;
    for _ in 0..count {
        let name = string(r)?;
        let rank = r.u32()?;
        if !(1..=4).contains(&rank) {
            return Err("Unsupported GGUF tensor rank".into());
        }
        let shape = (0..rank).map(|_| r.u64()).collect::<R<Vec<_>>>()?;
        let n = parameters(&shape)?;
        total += u128::from(n);
        let ty = dtype(r.u32()?);
        let offset = r.u64()?;
        if !offset.is_multiple_of(alignment) {
            return Err("Invalid tensor alignment".into());
        }
        if let Some(stats) = r.stats.as_deref_mut() {
            stats.tensor(&ty, n);
            entries.push((offset, 0));
        } else if report.row(
            name,
            format!("{ty}  {shape:?}"),
            format!("Offset {offset} bytes from tensor area"),
        ) {
            entries.push((offset, report.rows.len() - 1));
        }
    }
    Ok((total, entries))
}
fn ranges(report: &mut Report, mut entries: Offsets, size: u64) -> R<()> {
    let (scale, unit) = payload_axis(size, true);
    entries.sort_unstable();
    for (i, &(at, index)) in entries.iter().enumerate() {
        let end = entries.get(i + 1).map_or(size, |e| e.0);
        if at >= size || end > size {
            return Err("GGUF tensor outside payload".into());
        }
        if !report.limited {
            report.rows[index].span = Some(Span {
                lane: i % 8,
                start: at as f64 / scale,
                end: end as f64 / scale,
            });
        }
    }
    if !report.limited && !entries.is_empty() {
        report.visual = Visual::Timeline { unit };
    }
    Ok(())
}
