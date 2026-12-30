//! Record-level ACIS/ASM inspection only. Local point coordinates may have
//! unapplied body transformations and cannot bound a curved face.
use super::{Preview, cancelled};
use std::sync::atomic::AtomicBool;

const COUNTS: &[(&[u8], &str)] = &[
    (b"body", "Bodies"),
    (b"lump", "Lumps"),
    (b"shell", "Shells"),
    (b"face", "Faces"),
    (b"edge", "Edges"),
    (b"vertex", "Vertices"),
    (b"point", "Points"),
    (b"transform", "Transforms"),
];

#[derive(Default)]
struct Records {
    total: usize,
    counts: [usize; COUNTS.len()],
    bounds: Option<[[f64; 3]; 2]>,
}

impl Records {
    fn count(&mut self, name: &[u8], point: Option<[f64; 3]>) {
        self.total += 1;
        if let Some(i) = COUNTS.iter().position(|(key, _)| *key == name) {
            self.counts[i] += 1;
        }
        if let Some(xyz) = point.filter(|a| a.iter().all(|x| x.is_finite())) {
            let [lo, hi] = self.bounds.get_or_insert([xyz; 2]);
            for i in 0..3 {
                lo[i] = lo[i].min(xyz[i]);
                hi[i] = hi[i].max(xyz[i]);
            }
        }
    }
}

struct Header<'a> {
    version: u32,
    names: [&'a [u8]; 3],
    scale: f64,
    tolerance: f64,
}

pub(super) fn detect(mut data: &[u8], binary: bool) -> bool {
    header(&mut data, binary).is_some()
}

pub(super) fn inspect(
    view: &mut Preview,
    mut data: &[u8],
    binary: bool,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let h = header(&mut data, binary).ok_or("Bad ACIS header")?;
    view.details
        .push(("File version".into(), h.version.to_string()));
    for (label, name) in ["Product", "Kernel", "Created"].iter().zip(h.names) {
        let text = String::from_utf8_lossy(name);
        if !text.trim().is_empty() {
            view.details
                .push(((*label).into(), text.chars().take(192).collect()))
        }
    }
    if h.scale > 0. {
        view.details
            .push(("Millimetres per unit".into(), h.scale.to_string()));
    }
    view.details
        .push(("Resolution".into(), format!("{:e}", h.tolerance)));
    let mut records = Records::default();
    if binary {
        sab(data, &mut records, cancel)?;
    } else {
        sat(data, &mut records, cancel)?;
    }
    if records.counts.iter().all(|&n| n == 0) {
        return Err("No ACIS model entities".into());
    }
    view.details
        .push(("Records".into(), records.total.to_string()));
    for ((_, label), count) in COUNTS.iter().zip(records.counts) {
        if count > 0 {
            view.details.push(((*label).into(), count.to_string()));
        }
    }
    if let Some([lo, hi]) = records.bounds {
        for (i, axis) in ["X", "Y", "Z"].iter().enumerate() {
            view.details.push((
                format!("Point {axis}"),
                format!("{:.6} – {:.6}", lo[i], hi[i]),
            ));
        }
        view.notes.push("Ranges cover stored local points before transforms. Curved surfaces can extend beyond them.".into());
    }
    view.notes
        .push("Record inspection only. No surface reconstruction or modelling history.".into());
    Ok(())
}

fn header<'a>(data: &mut &'a [u8], binary: bool) -> Option<Header<'a>> {
    let h = if binary {
        binary_header(data)?
    } else {
        text_header(data)?
    };
    ((100..=100000).contains(&h.version) && h.scale.is_finite() && h.tolerance.is_finite())
        .then_some(h)
}

fn header_numbers<T: std::str::FromStr + Default + Copy, const N: usize>(
    line: &[u8],
) -> Option<[T; N]> {
    let mut words = std::str::from_utf8(line).ok()?.split_ascii_whitespace();
    let mut out = [T::default(); N];
    for n in &mut out {
        *n = words.next()?.parse().ok()?;
    }
    words.next().is_none().then_some(out)
}

fn text_header<'a>(data: &mut &'a [u8]) -> Option<Header<'a>> {
    let mut lines = data.splitn(4, |&b| b == b'\n');
    let [version, _, _, _] = header_numbers::<u32, 4>(lines.next()?)?;
    let mut line = lines.next()?;
    let mut names: [&[u8]; 3] = [&[]; 3];
    for name in &mut names {
        line = line.trim_ascii_start();
        let pos = line.iter().position(|&b| b == b' ')?;
        let n = std::str::from_utf8(&line[..pos])
            .ok()?
            .trim_start_matches('@')
            .parse()
            .ok()?;
        line = &line[pos + 1..];
        *name = line.split_off(..n)?;
    }
    let [scale, tolerance, _] = header_numbers::<f64, 3>(lines.next()?)?;
    *data = lines.next()?;
    Some(Header {
        version,
        names,
        scale,
        tolerance,
    })
}

fn binary_header<'a>(data: &mut &'a [u8]) -> Option<Header<'a>> {
    *data = data
        .strip_prefix(b"ACIS BinaryFile")
        .or_else(|| data.strip_prefix(b"ASM BinaryFile4"))?;
    let version = u32::from_le_bytes(data.split_off(..16)?.first_chunk().copied()?);
    let mut names: [&[u8]; 3] = [&[]; 3];
    for name in &mut names {
        if *data.split_off_first()? != 7 {
            return None;
        }
        let n = *data.split_off_first()? as usize;
        *name = data.split_off(..n)?;
    }
    let [scale, tolerance, _] = sab_vector(data, true)?;
    Some(Header {
        version,
        names,
        scale,
        tolerance,
    })
}

// A counted literal may contain a record terminator. Skip its content using
// its byte count, even for inputs in a legacy character encoding.
fn sat_record<'a>(data: &mut &'a [u8]) -> Option<&'a [u8]> {
    let original = *data;
    while let Some(i) = data.iter().position(|b| matches!(b, b'#' | b'@')) {
        *data = &data[i..];
        let at = original.len() - data.len();
        if *data.split_off_first()? == b'#' {
            return Some(&original[..at]);
        }
        if at > 0 && !original[at - 1].is_ascii_whitespace() {
            continue;
        }
        let end = data.iter().take(10).position(u8::is_ascii_whitespace)?;
        let count = std::str::from_utf8(&data[..end])
            .ok()?
            .parse::<usize>()
            .ok()?;
        data.split_off(..end + 1 + count)?;
    }
    None
}

fn sat(mut data: &[u8], records: &mut Records, cancel: &AtomicBool) -> Result<(), String> {
    data = data.trim_ascii_start();
    // A modern SAT may have an additional translator information line.
    if data.starts_with(b"T @") || data.starts_with(b"F ") {
        let line = data
            .iter()
            .position(|&b| b == b'\n')
            .ok_or("Truncated SAT options")?;
        data = &data[line + 1..];
    }
    loop {
        cancelled(cancel)?;
        data = data.trim_ascii_start();
        if [
            b"End-of-ACIS-data".as_slice(),
            b"End-of-ASM-data",
            b"Begin-of-ACIS-History-data",
        ]
        .iter()
        .any(|s| data.starts_with(s))
        {
            return Ok(());
        }
        let record = sat_record(&mut data).ok_or("Truncated SAT entity")?;
        let mut words = record
            .split(u8::is_ascii_whitespace)
            .filter(|w| !w.is_empty());
        let name = words
            .find(|word| !word.starts_with(b"-"))
            .ok_or("Missing SAT entity name")?;
        let point = if name == b"point" {
            let mut numbers = words
                .rev()
                .map(|w| std::str::from_utf8(w).ok()?.parse::<f64>().ok());
            match (numbers.next(), numbers.next(), numbers.next()) {
                (Some(Some(z)), Some(Some(y)), Some(Some(x))) => Some([x, y, z]),
                _ => None,
            }
        } else {
            None
        };
        records.count(name, point);
    }
}

fn sab(mut data: &[u8], records: &mut Records, cancel: &AtomicBool) -> Result<(), String> {
    loop {
        cancelled(cancel)?;
        let mut name = Vec::new();
        loop {
            let tag = data.split_off_first().ok_or("Missing SAB entity")?;
            if !matches!(tag, 13 | 14) || name.len() > 256 {
                return Err("Bad SAB entity tag".into());
            }
            let n = *data.split_off_first().ok_or("Missing SAB entity name")? as usize;
            name.extend_from_slice(data.split_off(..n).ok_or("Truncated SAB name")?);
            if *tag == 13 {
                break;
            }
            name.push(b'-');
        }
        if matches!(
            name.as_slice(),
            b"End-of-ACIS-data" | b"End-of-ASM-data" | b"Begin-of-ACIS-History-data"
        ) {
            return Ok(());
        }
        let point = sab_fields(&mut data).ok_or("Unsupported or truncated SAB field")?;
        records.count(&name, point.filter(|_| name == b"point"));
    }
}

fn sab_fields(data: &mut &[u8]) -> Option<Option<[f64; 3]>> {
    let mut point = None;
    loop {
        let n = match *data.split_off_first()? {
            4 | 12 | 21 => 4,
            6 | 23 => 8,
            7 | 13 | 14 => *data.split_off_first()? as usize,
            10 | 11 | 15 | 16 => 0,
            17 => return Some(point),
            18 => u32::from_le_bytes(data.split_off(..4)?.try_into().ok()?) as usize,
            19 => {
                point = Some(sab_vector(data, false)?);
                continue;
            }
            20 => 24,
            _ => return None,
        };
        data.split_off(..n)?;
    }
}

fn sab_vector(data: &mut &[u8], tagged: bool) -> Option<[f64; 3]> {
    let mut numbers = [0.; 3];
    for value in &mut numbers {
        if tagged && *data.split_off_first()? != 6 {
            return None;
        }
        *value = f64::from_le_bytes(data.split_off(..8)?.try_into().ok()?);
    }
    Some(numbers)
}
