//! Native binary PADS and EAGLE readers, limited to the record revisions
//! exercised by paired public design samples. Binary strings never resolve
//! to a document, linked library or external file.
use super::{AtomicBool, Drawing, check_cancelled, take};
type Point = [f64; 2];
type Row = [u8; 24];

fn word(data: &[u8], at: usize) -> usize {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize
}
fn pair(data: &[u8], at: usize) -> Point {
    [at, at + 4].map(|start| {
        f64::from(i32::from_le_bytes(
            data[start..start + 4].try_into().unwrap(),
        ))
    })
}
fn text(bytes: &[u8]) -> Option<String> {
    let n = bytes.iter().position(|v| *v == 0).unwrap_or(bytes.len());
    let data = &bytes[..n];
    if data.is_empty() || data.iter().any(|v| v.is_ascii_control()) {
        return None;
    }
    Some(encoding_rs::WINDOWS_1252.decode(data).0.into_owned())
}
pub(super) fn detect(suffix: &str, head: &[u8]) -> Option<&'static str> {
    match suffix {
        "pcb"
            if head.len() >= 34
                && head.starts_with(b"\x00\xff\x26\x20")
                && word(head, 26) == 75
                && word(head, 30) == 1200 =>
        {
            Some("PADS binary PCB")
        }
        "sch"
            if head.len() >= 48
                && matches!(head[..2], [16, 0 | 128])
                && matches!(head[8], 4..=5)
                && matches!(head[24], 17..=19)
                && (3..=500_000).contains(&word(head, 4)) =>
        {
            Some("Binary EAGLE schematic")
        }
        _ => None,
    }
}

// EAGLE 4/5 uses a flat array of 24-byte records with subtree counts.
// See https://fileformats.org/3d/cad/eagle/bin/ for the section table.
fn sheet_rows(bytes: &[u8]) -> Result<&[Row], String> {
    let count = word(bytes, 4);
    let rows = bytes
        .get(..count * 24)
        .ok_or("Truncated EAGLE drawing")?
        .as_chunks::<24>()
        .0;
    let header = rows
        .iter()
        .take(257)
        .position(|r| r[0] == 0x14)
        .ok_or("Missing EAGLE schematic")?;
    let libraries = word(&rows[header], 4);
    let sheets = word(&rows[header], 8);
    let start = header + 1 + libraries.min(count);
    let sheet = rows
        .get(start..)
        .and_then(|s| s.get(..sheets))
        .ok_or("Invalid EAGLE library or sheet span")?;
    let first = sheet
        .first()
        .filter(|r| r[0] == 0x1a)
        .ok_or("Missing EAGLE sheet")?;
    let plain = usize::from(u16::from_le_bytes([first[2], first[3]]));
    let n = [12, 16, 20]
        .into_iter()
        .try_fold(plain, |n, offset| n.checked_add(word(first, offset)))
        .ok_or("EAGLE record count overflow")?;
    sheet[1..]
        .get(..n)
        .ok_or_else(|| "Invalid EAGLE sheet length".into())
}
fn at(row: &Row, offset: usize) -> Point {
    pair(row, offset).map(|v| v / 10000.)
}
fn width(row: &Row, offset: usize) -> f64 {
    f64::from(u16::from_le_bytes([row[offset], row[offset + 1]])) / 5000.
}
pub(super) fn eagle(bytes: &[u8], out: &mut Drawing, cancel: &AtomicBool) -> Result<(), String> {
    let rows = sheet_rows(bytes)?;
    out.details
        .push(("EAGLE version".into(), format!("{}.{}", bytes[8], bytes[9])));
    let mut name = None;
    for (i, row) in rows.iter().enumerate() {
        if i.is_multiple_of(256) {
            check_cancelled(cancel, "EAGLE schematic cancelled")?
        }
        match row[0] {
            0x38 => {
                name = text(&row[11..16]);
                if let Some(reference) = &name
                    && out.details.len() < 4096
                {
                    out.details
                        .push((reference.clone(), text(&row[16..]).unwrap_or_default()));
                }
            }
            0x30 if row[12..14] != [0, 0] => {
                if let Some(reference) = &name {
                    out.label("Reference", at(row, 4), reference)
                }
            }
            0x1f if out.details.len() < 4096 => {
                if let Some(net) = text(&row[16..]) {
                    out.details.push(("Net".into(), net))
                }
            }
            _ => sheet_shape(row, out),
        }
    }
    out.notes.push("First sheet only. Straight wires, junctions, placed references and inline text. Library artwork, curves and indirect strings are omitted.".into());
    Ok(())
}

fn sheet_shape(row: &Row, out: &mut Drawing) {
    match row[0] {
        0x22 if row[23] == 0 => {
            let layer = match row[3] {
                91 => "Wires",
                92 => "Buses",
                _ => "Graphics",
            };
            out.line(layer, at(row, 4), at(row, 12), width(row, 20))
        }
        0x27 => out.circle("Junctions", at(row, 4), width(row, 12) / 2., true),
        0x31 => {
            if let Some(label) = text(&row[18..]) {
                out.label("Text", at(row, 4), &label)
            }
        }
        _ => {}
    }
}

// PADS SDB v0x2026. Physical section layout described by Pomelo's
// pomelo-import/src/formats/pads. LCORE_2 and LCORE_4 ASCII exports confirm
// part coordinates in BASIC units after subtracting the saved origin.
const UNIT: f64 = 1. / 1_500_000.;
fn mm(p: Point, origin: Point) -> Point {
    [(p[0] - origin[0]) * UNIT, (p[1] - origin[1]) * UNIT]
}
struct Sections<'a> {
    directory: &'a [u8],
    data: Vec<&'a [u8]>,
}
impl<'a> Sections<'a> {
    fn open(bytes: &'a [u8]) -> Result<Self, String> {
        let footer = bytes.len().checked_sub(46).ok_or("Missing PADS footer")?;
        if &bytes[footer + 4..footer + 42] != b"{2FE18320-6448-11d1-A412-000000000000}"
            || word(bytes, footer + 42) != footer
        {
            return Err("Invalid PADS footer".into());
        }
        let mut raw = &bytes[..footer];
        let directory = take(&mut raw, 1206)?;
        let mut data = vec![&[][..]; 24];
        for (i, item) in data.iter_mut().enumerate().skip(2) {
            *item = take(&mut raw, word(directory, 14 + i * 16))?;
        }
        Ok(Self { directory, data })
    }
    fn records<const N: usize>(&self, index: usize) -> Result<&'a [[u8; N]], String> {
        let (records, tail) = self.data[index].as_chunks::<N>();
        if !tail.is_empty() || records.len() != word(self.directory, 10 + index * 16) {
            return Err(format!("Invalid PADS section {index}"));
        }
        Ok(records)
    }
}

pub(super) fn pads(bytes: &[u8], out: &mut Drawing, cancel: &AtomicBool) -> Result<(), String> {
    let s = Sections::open(bytes)?;
    let setup = s.data[3].get(..56).ok_or("Truncated PADS setup")?;
    let origin = pair(setup, 48);
    let parts = s.records::<112>(22)?;
    let nets = s.records::<424>(23)?;
    out.title = format!(
        "{} · {} placements · {} nets",
        out.title,
        parts.len(),
        nets.len()
    );
    outline(&s, origin, out, cancel)?;
    for part in parts {
        check_cancelled(cancel, "PADS placement cancelled")?;
        let Some(name) = text(&part[..16]) else {
            continue;
        };
        let at = mm(pair(part, 16), origin);
        let side = if part[28] & 1 == 0 { "Top" } else { "Bottom" };
        out.label(side, at, &name);
        if out.details.len() < 3072 {
            out.details
                .push((name, format!("{side} · {:.3}, {:.3} mm", at[0], at[1])));
        }
    }
    for net in nets {
        if out.details.len() >= 4096 {
            break;
        }
        if let Some(name) = text(&net[32..80]) {
            out.details.push(("Net".into(), name))
        }
    }
    out.notes.push("PADS binary placement view. Saved board contours and component origins with net names. Footprint artwork, copper and routing are omitted.".into());
    Ok(())
}

fn outline(
    s: &Sections<'_>,
    origin: Point,
    out: &mut Drawing,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let pieces = s.records::<20>(11)?;
    let vertices = s.records::<12>(12)?;
    let arcs = s.records::<20>(13)?;
    let mut budget = 100_000usize;
    for owner in s.records::<112>(10)? {
        check_cancelled(cancel, "PADS contour cancelled")?;
        if owner[0] == 0 || word(owner, 96) & 65535 != 1 {
            continue;
        }
        let offset = pair(owner, 44);
        let local = [origin[0] - offset[0], origin[1] - offset[1]];
        let mut path = vertices
            .get(word(owner, 80)..)
            .ok_or("Invalid PADS contour offset")?;
        let list = pieces
            .get(word(owner, 76)..)
            .and_then(|p| p.get(..word(owner, 92)))
            .ok_or("Invalid PADS contour span")?;
        for piece in list {
            let n = word(piece, 4);
            budget = budget
                .checked_sub(n.max(1))
                .ok_or("PADS outline exceeds preview limit")?;
            let (points, tail) = path
                .split_at_checked(n)
                .ok_or("Truncated PADS vertex table")?;
            path = tail;
            let width = word(piece, 0) as f64 * UNIT;
            let base = word(owner, 84);
            draw_outline(out, points, arcs, local, base, width);
        }
    }
    Ok(())
}

fn draw_outline(
    out: &mut Drawing,
    points: &[[u8; 12]],
    arcs: &[[u8; 20]],
    local: Point,
    base: usize,
    width: f64,
) {
    for segment in points.windows(2) {
        let [a, b] = [0, 1].map(|i| mm(pair(&segment[i], 0), local));
        let arc = base
            .checked_add(word(&segment[0], 8))
            .and_then(|idx| arcs.get(idx));
        if let Some(arc) = arc {
            draw_arc(out, arc, local, a, b, width)
        } else {
            out.line("Board outline", a, b, width)
        }
    }
}

fn draw_arc(out: &mut Drawing, arc: &[u8; 20], local: Point, a: Point, b: Point, width: f64) {
    let [xmin, ymin] = mm(pair(arc, 0), local);
    let [xmax, ymax] = mm(pair(arc, 8), local);
    let (cx, cy) = ((xmin + xmax) / 2., (ymin + ymax) / 2.);
    let radius = (xmax - xmin) / 2.;
    if radius <= 0.
        || [a, b]
            .iter()
            .any(|[x, y]| ((x - cx).hypot(y - cy) - radius).abs() > 0.01)
    {
        return;
    }
    let theta = |[x, y]: Point| (y - cy).atan2(x - cx);
    let angle = theta(a);
    let diff = theta(b) - angle;
    let sweep = diff.sin().atan2(diff.cos());
    let steps = (sweep.abs() * 24.).ceil().max(1.) as usize;
    let mut prev = a;
    for i in 1..=steps {
        let phi = angle + sweep * i as f64 / steps as f64;
        let next = [cx + radius * phi.cos(), cy + radius * phi.sin()];
        out.line("Board outline", prev, next, width);
        prev = next;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    fn read(path: &str, bytes: &[u8]) -> Result<Drawing, String> {
        super::super::read(Path::new(path), bytes, &AtomicBool::new(false))?.finish(bytes)
    }
    #[test]
    fn eagle_skips_libraries_and_obeys_sheet_bounds() {
        let mut rows = [[0u8; 24]; 7];
        rows[0][0] = 16;
        rows[0][4] = 7;
        rows[0][8] = 5;
        rows[1][0] = 17;
        rows[2][0] = 0x14;
        rows[2][4] = 1;
        rows[2][8] = 3;
        for i in [3, 5, 6] {
            rows[i][0] = 0x22;
            rows[i][3] = 91;
            rows[i][12..16].copy_from_slice(&10000i32.to_le_bytes());
        }
        rows[4][0] = 0x1a;
        rows[4][20] = 1;
        let sheet = read("X.sch", rows.as_flattened()).unwrap();
        assert_eq!(sheet.layers["Wires"], 1);
        assert_eq!(sheet.bounds, [0., 0., 1., 0.]);
        rows[4][20] = 4;
        assert!(read("X.sch", rows.as_flattened()).is_err());
        assert!(read("X.pcb", rows.as_flattened()).is_err());
    }

    #[test]
    fn pads_checks_footer_and_uses_the_saved_origin() {
        let mut data = vec![0u8; 1206];
        data[..4].copy_from_slice(b"\x00\xff\x26\x20");
        for (tag, n, size) in [(1, 75u32, 1200u32), (3, 1, 56), (22, 1, 112)] {
            data[10 + tag * 16..14 + tag * 16].copy_from_slice(&n.to_le_bytes());
            data[14 + tag * 16..18 + tag * 16].copy_from_slice(&size.to_le_bytes());
        }
        let mut setup = [0; 56];
        setup[48..52].copy_from_slice(&3_000_000i32.to_le_bytes());
        data.extend(setup);
        let mut part = [0; 112];
        part[..2].copy_from_slice(b"R1");
        part[16..20].copy_from_slice(&4_500_000i32.to_le_bytes());
        part[28] = 1;
        data.extend(part);
        let size = data.len() as u32;
        data.extend_from_slice(b"\0\0\0\0{2FE18320-6448-11d1-A412-000000000000}");
        data.extend_from_slice(&size.to_le_bytes());
        let board = read("X.pcb", &data).unwrap();
        assert_eq!(board.layers["Bottom"], 1);
        assert_eq!(board.bounds, [1., 0., 1., 0.]);
        data.pop();
        assert!(read("X.pcb", &data).is_err());
    }
}
