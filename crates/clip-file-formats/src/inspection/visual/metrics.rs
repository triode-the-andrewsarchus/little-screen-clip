//! Type 1 companion metrics. These contain no glyph drawings. Retain the
//! source's glyph names or byte codes instead of guessing a Unicode mapping.
use super::{AtomicBool, Report, Result, check, dword, word};

#[derive(Default)]
struct Metrics {
    widths: Vec<(usize, f32)>,
    pairs: usize,
}

pub(super) fn read(
    bytes: &[u8],
    ext: &str,
    report: &mut Report,
    token: &AtomicBool,
) -> Result<Vec<(usize, f32)>> {
    let mut metrics = Metrics::default();
    if ext == "afm" {
        metrics.ascii(bytes, report, token)?;
    } else {
        metrics.printer(bytes, report, token)?;
    }
    if metrics.widths.is_empty() && metrics.pairs == 0 {
        return Err("Missing character widths and pair metrics".into());
    }
    report.summary = format!(
        "{} advances · {} kerning pairs · metrics only, no outlines",
        metrics.widths.len(),
        metrics.pairs
    );
    Ok(metrics.widths)
}

impl Metrics {
    fn width(&mut self, report: &mut Report, name: String, value: f32, detail: &str) {
        if !value.is_finite() || value.abs() > 1e6 {
            report.limited = true;
            return;
        }
        if report.row(name, format!("{value} units"), detail) {
            self.widths.push((report.rows.len() - 1, value));
        }
    }

    fn ascii(&mut self, bytes: &[u8], report: &mut Report, token: &AtomicBool) -> Result<()> {
        if !bytes.starts_with(b"StartFontMetrics ") {
            return Err("Expected an AFM header".into());
        }
        let (source, _, _) = encoding_rs::WINDOWS_1252.decode(bytes);
        let mut inside = false;
        for line in source.lines().map(str::trim) {
            check(token)?;
            if line.len() > 8192 {
                report.limited = true;
                continue;
            }
            let Some((key, value)) = line.split_once(char::is_whitespace) else {
                if line == "EndCharMetrics" {
                    inside = false
                }
                continue;
            };
            match key {
                "StartCharMetrics" => inside = true,
                "C" | "CH" if inside => self.character(report, line),
                "KPX" | "KPY" | "KP" | "KPH" => self.kern(report, key, value),
                "FontName" | "FullName" | "FamilyName" | "Weight" | "Notice" | "Version"
                | "ItalicAngle" | "IsFixedPitch" | "FontBBox" | "EncodingScheme" | "Ascender"
                | "Descender" | "CapHeight" | "XHeight" | "UnderlinePosition"
                | "UnderlineThickness" => {
                    report.row(key, value.trim(), "AFM font property");
                }
                _ => {}
            }
            if report.rows.len() >= super::super::MAX_ROWS {
                report.limited = true;
                break;
            }
        }
        if let Some(row) = report.rows.iter().find(|r| r.name == "FontName") {
            report.title = format!("AFM · {}", row.value);
        }
        Ok(())
    }

    fn character(&mut self, report: &mut Report, line: &str) {
        let (mut name, mut code, mut advance) = (None, None, None);
        for field in line.split(';') {
            let mut parts = field.split_whitespace();
            match parts.next() {
                Some("N") => name = parts.next(),
                Some("C" | "CH") => code = parts.next(),
                Some("WX" | "W" | "W0X" | "W0") => {
                    advance = parts.next().and_then(|v| v.parse().ok())
                }
                _ => {}
            }
        }
        if let Some(w) = advance {
            self.width(
                report,
                format!("Advance · {}", name.or(code).unwrap_or("?")),
                w,
                line,
            );
        } else {
            report.limited = true
        }
    }

    fn kern(&mut self, report: &mut Report, key: &str, value: &str) {
        let mut fields = value.split_whitespace();
        if let (Some(a), Some(b), Some(v)) = (fields.next(), fields.next(), fields.next())
            && v.parse::<f32>().is_ok_and(f32::is_finite)
        {
            let delta = if let Some(y) = fields.next() {
                format!("{v}, {y}")
            } else {
                v.to_string()
            };
            self.pairs += usize::from(report.row(
                format!("{key} · {a} {b}"),
                delta,
                "Kerning adjustment in font units",
            ));
        }
    }

    fn printer(&mut self, bytes: &[u8], report: &mut Report, token: &AtomicBool) -> Result<()> {
        let data = bytes
            .get(..dword(bytes, 2)?)
            .filter(|d| d.len() >= 147)
            .ok_or("Invalid PFM file length")?;
        if word(data, 0)? != 0x100 || word(data, 117)? != 30 {
            return Err("Expected PFM extended metrics".into());
        }
        Self::printer_properties(data, report)?;
        self.printer_advances(data, report)?;
        let at = dword(data, 131)?;
        if at != 0 {
            self.pairs(data, at, report, token)?;
        }
        Ok(())
    }

    fn printer_properties(data: &[u8], report: &mut Report) -> Result<()> {
        let name = field(data, dword(data, 105)?)?;
        report.title = format!("PFM · {name}");
        report.row("FamilyName", name, "Windows font face");
        let driver = dword(data, 139)?;
        if driver != 0 {
            report.row("FontName", field(data, driver)?, "Driver name");
        }
        report.row("Weight", word(data, 83)?.to_string(), "Windows font weight");
        report.row(
            "Ascent",
            word(data, 74)?.to_string(),
            "Distance above baseline",
        );
        report.row(
            "Character set",
            data[85].to_string(),
            "Windows encoding identifier",
        );
        Ok(())
    }

    fn printer_advances(&mut self, data: &[u8], report: &mut Report) -> Result<()> {
        let table = dword(data, 123)?;
        let fixed = word(data, 86)?;
        if table == 0 && fixed == 0 {
            return Err("Missing PFM width table".into());
        }
        for code in data[95]..=data[96] {
            let w = if table == 0 {
                fixed
            } else {
                word(data, table + 2 * usize::from(code - data[95]))?
            };
            self.width(
                report,
                format!("Advance · 0x{code:02X}"),
                w as f32,
                "Character code in the font encoding",
            );
        }
        Ok(())
    }

    fn pairs(
        &mut self,
        data: &[u8],
        at: usize,
        report: &mut Report,
        token: &AtomicBool,
    ) -> Result<()> {
        let end = at + 2 + word(data, at)? * 4;
        let records = data.get(at + 2..end).ok_or("Truncated PFM kerning table")?;
        for pair in records.as_chunks::<4>().0 {
            check(token)?;
            let delta = i16::from_le_bytes([pair[2], pair[3]]);
            if !report.row(
                format!("KPX · 0x{:02X} 0x{:02X}", pair[0], pair[1]),
                delta.to_string(),
                "Kerning adjustment in font units",
            ) {
                break;
            }
            self.pairs += 1;
        }
        Ok(())
    }
}

fn field(data: &[u8], at: usize) -> Result<String> {
    let bytes = data.get(at..).ok_or("Invalid PFM string offset")?;
    let len = bytes
        .iter()
        .take(512)
        .position(|b| *b == 0)
        .ok_or("Missing PFM string terminator")?;
    Ok(encoding_rs::WINDOWS_1252
        .decode(&bytes[..len])
        .0
        .into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn afm_preserves_glyph_names_and_signed_kerning() {
        let bytes=b"StartFontMetrics 4.1\nFontName Pier\nStartCharMetrics 1\nCH <41> ; W0X 625 ; N A ; B 0 0 620 700 ;\nEndCharMetrics\nKPX A V -55\nEndFontMetrics";
        let mut report = Report::default();
        let widths = read(bytes, "afm", &mut report, &AtomicBool::new(false)).unwrap();
        assert_eq!(widths, [(1, 625.)]);
        assert_eq!(report.rows[1].name, "Advance · A");
        assert_eq!(report.rows[2].value, "-55");
        assert!(read(bytes, "afm", &mut report, &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn printer_widths_and_signed_pairs_validate_offsets() {
        let mut data = vec![0; 164];
        data[1] = 1;
        data[2] = 164;
        data[95] = 65;
        data[96] = 65;
        data[105] = 147;
        data[117] = 30;
        data[123] = 154;
        data[131] = 156;
        data[147..151].copy_from_slice(b"Pier");
        data[154..156].copy_from_slice(&560u16.to_le_bytes());
        data[156..162].copy_from_slice(&[1, 0, 65, 86, 236, 255]);
        let mut report = Report::default();
        let parse =
            |data: &[u8], report: &mut Report| read(data, "pfm", report, &AtomicBool::new(false));
        let widths = parse(&data, &mut report).unwrap();
        assert_eq!(widths[0].1, 560.);
        assert_eq!(report.rows.last().unwrap().value, "-20");
        data[131..135].fill(0xff);
        assert!(parse(&data, &mut report).is_err());
    }
}
