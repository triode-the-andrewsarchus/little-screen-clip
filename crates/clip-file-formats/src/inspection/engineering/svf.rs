use super::{AtomicBool, File, Report, Visual, bytes, check};

const SCAN: &[&str] = &["SIR", "SDR", "HIR", "HDR", "TIR", "TDR"];
const CONTROL: &[&str] = &[
    "ENDDR",
    "ENDIR",
    "FREQUENCY",
    "PIO",
    "PIOMAP",
    "RUNTEST",
    "STATE",
    "TRST",
];

fn comment_start(line: &[u8]) -> usize {
    line.iter()
        .enumerate()
        .position(|(i, &b)| b == b'!' || (b == b'/' && line.get(i + 1) == Some(&b'/')))
        .unwrap_or(line.len())
}

pub(super) fn recognizes(text: &str) -> bool {
    let code = text
        .trim_start_matches('\u{feff}')
        .lines()
        .find_map(|line| {
            line[..comment_start(line.as_bytes())]
                .split_ascii_whitespace()
                .next()
        });
    code.is_some_and(|first| {
        let key = first.split([';', '(']).next().unwrap_or_default();
        SCAN.iter()
            .chain(CONTROL)
            .any(|cmd| key.eq_ignore_ascii_case(cmd))
    })
}

pub(super) fn read(file: &mut File, cancel: &AtomicBool) -> Result<Report, String> {
    // Replace comments before splitting statements. Both comment forms can
    // occur between operands of a multiline vector and can contain semicolons.
    let mut input = bytes(file, 32 << 20)?;
    for line in input.split_mut(|b| matches!(*b, b'\r' | b'\n')) {
        check(cancel)?;
        let start = comment_start(line);
        line[start..].fill(b' ');
    }
    let text = std::str::from_utf8(&input).map_err(|_| "Invalid SVF text")?;
    let mut report = Report::new("Serial Vector Format · JTAG");
    let mut bits = 0u64;
    let mut scans = 0usize;
    for command in text.trim_start_matches('\u{feff}').split_inclusive(';') {
        check(cancel)?;
        if command.trim().is_empty() {
            continue;
        }
        let command = command
            .strip_suffix(';')
            .ok_or("Unterminated SVF command")?
            .trim();
        let before = report.rows.len();
        if let Some(width) = add_command(&mut report, command, cancel)? {
            bits += u64::from(width);
            scans += 1;
        }
        if report.rows.len() == before {
            break;
        }
    }
    if report.rows.is_empty() {
        return Err("Empty SVF sequence".into());
    }
    report.visual = Visual::Timeline { unit: "command" };
    report.summary = format!(
        "{} commands · {scans} scans · {bits} SIR/SDR bits",
        report.rows.len()
    );
    Ok(report)
}

fn add_command(
    report: &mut Report,
    command: &str,
    cancel: &AtomicBool,
) -> Result<Option<u32>, String> {
    let (op, args) = operands(command)?;
    let index = report.rows.len();
    let (lane, scan_width) = if SCAN.contains(&op.as_str()) {
        let (width, fields) = scan(args, cancel)?;
        if width == 0 && op.starts_with('S') {
            return Err("An SVF scan needs a nonzero bit count".into());
        }
        if !report.row(&op, format!("{width} bits"), fields) {
            return Ok(None);
        }
        (
            usize::from(op.ends_with("DR")),
            op.starts_with('S').then_some(width),
        )
    } else {
        if !CONTROL.contains(&op.as_str()) || args.len() > 16_384 {
            return Err(format!("Unknown or oversized SVF command {op}"));
        }
        if !report.row(&op, args, format!("Command {}\n{command};", index + 1)) {
            return Ok(None);
        }
        (2, None)
    };
    report.span(lane, index as f64, (index + 1) as f64);
    Ok(scan_width)
}

fn operands(command: &str) -> Result<(String, &str), String> {
    let end = command
        .find(|c: char| c.is_ascii_whitespace() || c == '(')
        .unwrap_or(command.len());
    if end == 0 || end > 16 {
        return Err("Invalid SVF command".into());
    }
    let op = command[..end].to_ascii_uppercase();
    let args = command[end..].trim();
    if args.is_empty() && op != "FREQUENCY" {
        return Err(format!("Missing SVF operands for {op}"));
    }
    Ok((op, args))
}

// Width describes the scan itself. HIR/HDR and TIR/TDR set persistent
// headers/trailers and are not additional scans.
fn scan(args: &str, cancel: &AtomicBool) -> Result<(u32, String), String> {
    let mut words = args.splitn(2, char::is_whitespace);
    let width = words
        .next()
        .and_then(|w| w.parse().ok())
        .ok_or("Invalid SVF scan width")?;
    let mut fields = words.next().unwrap_or_default().trim();
    let mut display = Vec::new();
    let mut seen = Vec::new();
    while !fields.is_empty() {
        let (key, tail) = fields.split_once('(').ok_or("Missing SVF vector")?;
        let (value, rest) = tail.split_once(')').ok_or("Unterminated SVF vector")?;
        let name = ["TDI", "TDO", "MASK", "SMASK"]
            .into_iter()
            .find(|k| key.trim().eq_ignore_ascii_case(k))
            .ok_or("Unknown SVF scan parameter")?;
        if seen.contains(&name) {
            return Err(format!("Duplicate SVF scan parameter {name}"));
        }
        seen.push(name);
        let sample = vector(value, width, cancel)?;
        display.push(format!("{name} ({sample})"));
        fields = rest.trim_start();
    }
    Ok((width, display.join("\n")))
}

// Never allocate a bit array from an untrusted width. Validate the significant
// digits even when only the leading part of a long vector will be shown.
fn vector(text: &str, width: u32, cancel: &AtomicBool) -> Result<String, String> {
    let mut sample = String::new();
    let mut used = 0;
    let mut digits = 0;
    for (i, byte) in text.bytes().enumerate() {
        if i.is_multiple_of(65536) {
            check(cancel)?;
        }
        if byte.is_ascii_whitespace() {
            continue;
        }
        let nibble = (byte as char)
            .to_digit(16)
            .ok_or("Invalid hexadecimal SVF vector")?;
        used = if used == 0 {
            32 - nibble.leading_zeros()
        } else {
            used + 4
        };
        if used > width {
            return Err("SVF vector exceeds the scan width".into());
        }
        if digits < 96 {
            sample.push(byte as char);
        }
        digits += 1;
    }
    if digits == 0 {
        return Err("Empty SVF vector".into());
    }
    if digits > 96 {
        sample += &format!("… {digits} hex digits");
    }
    Ok(sample)
}
