//! Native binary PADS and EAGLE readers. Geometry is limited to revisions
//! exercised by paired public design samples. Binary strings never resolve
//! to a document, linked library or external file.
mod copper;
mod footprints;
mod routing;
mod sections;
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
        "pcb" if pads_directory(head).is_some() => Some("PADS binary PCB"),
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
pub(in crate::eda) fn eagle_metrics(
    bytes: &[u8],
    out: &mut crate::eda::Inventory,
) -> Result<(), String> {
    let rows = sheet_rows(bytes)?;
    out.version = format!("{}.{}", bytes[8], bytes[9]);
    out.components = Some(rows.iter().filter(|r| r[0] == 0x38).count());
    out.wires = Some(rows.iter().filter(|r| r[0] == 0x22 && r[3] == 91).count());
    out.nets = Some(rows.iter().filter(|r| r[0] == 0x1f).count());
    Ok(())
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

// PADS SDB. See Pomelo's pomelo-import/src/formats/pads. The paired
// MAIS_FC, Ems4_Rev2, LCORE and TMS1mmX19 ASCII exports confirm BASIC
// units after subtracting the saved origin. Bytes 4..6 are flags.
fn pads_directory(head: &[u8]) -> Option<usize> {
    if head.len() < 34 || !matches!(head[..4], [0, 255, _, 0x20]) {
        return None;
    }
    let count = word(head, 26);
    let size = word(head, 30);
    ((72..=256).contains(&count) && size == count * 16).then_some(size)
}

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
        let size = pads_directory(bytes).ok_or("Invalid PADS directory")?;
        let footer = bytes.len().checked_sub(46).ok_or("Missing PADS footer")?;
        let end = word(bytes, footer + 42);
        if &bytes[footer + 4..footer + 42] != b"{2FE18320-6448-11d1-A412-000000000000}"
            || end > footer
        {
            return Err("Invalid PADS footer".into());
        }
        let mut raw = &bytes[..end];
        let directory = take(&mut raw, 6 + size)?;
        let mut data = vec![&[][..]; size / 16];
        for (i, item) in data.iter_mut().enumerate().take(24).skip(2) {
            *item = take(&mut raw, word(directory, 14 + i * 16))?;
        }
        Ok(Self { directory, data })
    }
    fn rows(&self, index: usize, widths: &[usize]) -> Option<std::slice::ChunksExact<'a, u8>> {
        let count = self.count(index);
        let data = self.data[index];
        let width = widths
            .iter()
            .find(|&&w| count.checked_mul(w) == Some(data.len()))?;
        Some(data.chunks_exact(*width))
    }
    fn inventory(&self, out: &mut Drawing) {
        out.notes
            .push("Unverified PADS revision. Only the initial section directory is shown.".into());
        for (i, section) in self.data.iter().enumerate().skip(2) {
            if !section.is_empty() {
                let count = word(self.directory, 10 + i * 16);
                out.details.push((
                    format!("Section {i}"),
                    format!("{count} records · {} bytes", section.len()),
                ));
            }
        }
    }
    fn records<const N: usize>(&self, index: usize) -> Result<&'a [[u8; N]], String> {
        let (records, tail) = self.data[index].as_chunks::<N>();
        if !tail.is_empty() || records.len() != self.count(index) {
            return Err(format!("Invalid PADS section {index}"));
        }
        Ok(records)
    }
}

fn row_sizes(version: u16) -> Option<(&'static [usize], usize, usize)> {
    Some(match version {
        0x2011 => (&[84], 124, 24),
        0x2017 | 0x2019 | 0x2020..=0x2022 => (&[96], 144, 32),
        0x2024 => (&[96, 112], 416, 32),
        0x2025..=0x2027 => (&[112], 424, 32),
        _ => return None,
    })
}

pub(in crate::eda) fn pad_metrics(
    bytes: &[u8],
    out: &mut crate::eda::Inventory,
) -> Result<(), String> {
    let sections = Sections::open(bytes)?;
    let version = sections.version();
    out.version = format!("SDB 0x{version:04X}");
    if let Some((part_sizes, net_width, _)) = row_sizes(version) {
        out.components = sections.rows(22, part_sizes).map(|rows| rows.len());
        out.nets = sections.rows(23, &[net_width]).map(|rows| rows.len());
        out.copper = Some(sections.bottom()).filter(|n| (1..=64).contains(n));
    }
    Ok(())
}

pub(super) fn pads(bytes: &[u8], out: &mut Drawing, cancel: &AtomicBool) -> Result<(), String> {
    let mut s = Sections::open(bytes)?;
    let version = s.version();
    out.details
        .push(("PADS database".into(), format!("SDB 0x{version:04X}")));
    let Some((part_widths, net_width, net_name)) = row_sizes(version) else {
        s.inventory(out);
        return Ok(());
    };
    let origin = draw_board(&s, version, out, cancel)?;
    if let Some(origin) = origin {
        draw_layout(&mut s, bytes, origin, out, cancel)?;
    } else {
        out.notes.push(
            "Reference and net names only. This revision has no verified geometry decoder.".into(),
        );
    }
    if let Some(parts) = s.rows(22, part_widths) {
        out.title += &format!(" · {} placements", parts.len());
        placements(parts, origin, out, cancel)?;
    } else {
        out.notes
            .push("Unrecognized PADS placement record size.".into());
    }
    if let Some(nets) = s.rows(23, &[net_width]) {
        out.title += &format!(" · {} nets", nets.len());
        for net in nets.take(4096usize.saturating_sub(out.details.len())) {
            if let Some(name) = text(&net[net_name..net_name + 48]) {
                out.details.push(("Net".into(), name))
            }
        }
    } else {
        out.notes.push("Unrecognized PADS net record size.".into());
    }
    Ok(())
}

fn draw_layout<'a>(
    s: &mut Sections<'a>,
    bytes: &'a [u8],
    origin: Point,
    out: &mut Drawing,
    cancel: &AtomicBool,
) -> Result<(), String> {
    type Reader = fn(&Sections<'_>, Point, &mut Drawing, &AtomicBool) -> Result<(), String>;
    let layout = s.layout(bytes);
    let mut include = |name: &str, draw: Reader| -> Result<(), String> {
        if let Err(reason) = draw(s, origin, out, cancel) {
            check_cancelled(cancel, "PADS layout cancelled")?;
            out.notes.push(format!("{name} incomplete · {reason}"));
        }
        Ok(())
    };
    // Footprints only use the independently checked tables through section 22.
    // An unfamiliar or incomplete paged tail must not hide their artwork.
    include("Footprints", footprints::draw)?;
    if let Err(reason) = layout {
        out.notes
            .push(format!("Routing and pours unavailable · {reason}"));
    } else {
        include("Routing", routing::draw)?;
        include("Copper areas", copper::draw)?;
    }
    out.order_board_layers();
    Ok(())
}

fn draw_board(
    s: &Sections<'_>,
    version: u16,
    out: &mut Drawing,
    cancel: &AtomicBool,
) -> Result<Option<Point>, String> {
    if !matches!(version, 0x2021 | 0x2025..=0x2027) {
        return Ok(None);
    }
    let setup = s.data[3].get(..56).ok_or("Truncated PADS setup")?;
    let origin = pair(setup, 48);
    let result = if version == 0x2021 {
        outline::<100, 16>(s, origin, out, cancel)
    } else {
        outline::<112, 20>(s, origin, out, cancel)
    };
    if let Err(err) = result {
        check_cancelled(cancel, "PADS contour cancelled")?;
        out.notes.push(format!("Incomplete board outline · {err}"));
    }
    Ok(Some(origin))
}

fn placements(
    parts: std::slice::ChunksExact<'_, u8>,
    origin: Option<Point>,
    out: &mut Drawing,
    cancel: &AtomicBool,
) -> Result<(), String> {
    for part in parts {
        check_cancelled(cancel, "PADS placement cancelled")?;
        let Some(name) = text(&part[..16]) else {
            continue;
        };
        let side = if part[28] & 1 == 0 { "Top" } else { "Bottom" };
        if let Some(origin) = origin {
            let at = mm(pair(part, 16), origin);
            out.label(side, at, &name);
            if out.details.len() < 3072 {
                out.details
                    .push((name, format!("{side} · {:.3}, {:.3} mm", at[0], at[1])));
            }
        } else if out.details.len() < 3072 {
            out.details.push((name, side.into()));
        }
    }
    Ok(())
}

fn outline<const OWNER: usize, const PIECE: usize>(
    s: &Sections<'_>,
    origin: Point,
    out: &mut Drawing,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let pieces = s.records::<PIECE>(11)?;
    let vertices = s.records::<12>(12)?;
    let arcs = s.records::<20>(13)?;
    let mut budget = 100_000usize;
    for owner in s.records::<OWNER>(10)? {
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
            draw_outline(out, points, arcs, local, base, width, cancel)?;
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
    cancel: &AtomicBool,
) -> Result<(), String> {
    for (index, segment) in points.windows(2).enumerate() {
        if index.is_multiple_of(256) {
            check_cancelled(cancel, "PADS contour cancelled")?;
        }
        let [a, b] = [0, 1].map(|i| mm(pair(&segment[i], 0), local));
        let attribute = word(&segment[0], 8) as i32;
        if attribute < 0 {
            out.line("Board outline", a, b, width)
        } else {
            let arc = base
                .checked_add(attribute as usize)
                .and_then(|i| arcs.get(i))
                .ok_or("Missing PADS arc")?;
            for points in arc_points(arc, local, a, b)?.windows(2) {
                out.line("Board outline", points[0], points[1], width);
            }
        }
    }
    Ok(())
}

fn arc_points(arc: &[u8; 20], local: Point, a: Point, b: Point) -> Result<Vec<Point>, String> {
    let [xmin, ymin] = mm(pair(arc, 0), local);
    let [xmax, ymax] = mm(pair(arc, 8), local);
    let (cx, cy) = ((xmin + xmax) / 2., (ymin + ymax) / 2.);
    let radius = (xmax - xmin) / 2.;
    if radius <= 0.
        || (radius - (ymax - ymin) / 2.).abs() > 0.01
        || [a, b]
            .iter()
            .any(|[x, y]| ((x - cx).hypot(y - cy) - radius).abs() > 0.01)
    {
        return Err("Inconsistent PADS arc radius".into());
    }
    // The final two bytes store the signed sweep in tenths of a degree.
    arc_path([cx, cy], a, b, i16::from_le_bytes([arc[18], arc[19]]))
}

fn arc_path(center: Point, a: Point, b: Point, tenths: i16) -> Result<Vec<Point>, String> {
    if tenths.unsigned_abs() > 3600 {
        return Err("Invalid PADS arc sweep".into());
    }
    let expected = f64::from(tenths).to_radians() / 10.;
    super::super::drawing::arc_path(center, a, b, expected)
        .ok_or_else(|| "Invalid PADS arc endpoints".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    fn read(path: &str, bytes: &[u8]) -> Result<Drawing, String> {
        super::super::read(Path::new(path), bytes, &AtomicBool::new(false))?.finish(bytes)
    }

    #[test]
    fn pads_2027_probe_accepts_flags_and_requires_a_consistent_directory() {
        let mut head = [
            0, 0xff, 0x27, 0x20, 2, 0, 0, 0, 0, 0, 0xe6, 0x0a, 2, 0, 0, 0x0e, 0x10, 0, 0, 0, 0, 0,
            0, 0, 0, 0, 0x4b, 0, 0, 0, 0xb0, 4, 0, 0,
        ];
        assert_eq!(detect("pcb", &head), Some("PADS binary PCB"));
        assert!(detect("sch", &head).is_none());
        assert!(detect("pcb", &head[..33]).is_none());
        assert!(read("short.pcb", &head).is_err());
        head[26] -= 1;
        assert!(detect("pcb", &head).is_none());
    }

    fn board(version: u16, sections: u32, rows: &[(usize, u32, &[u8])]) -> Vec<u8> {
        let mut data = vec![0u8; 6 + 16 * sections as usize];
        data[..2].copy_from_slice(&[0, 255]);
        data[2..4].copy_from_slice(&version.to_le_bytes());
        data[26..30].copy_from_slice(&sections.to_le_bytes());
        data[30..34].copy_from_slice(&(sections * 16).to_le_bytes());
        for &(index, count, bytes) in rows {
            let at = 10 + index * 16;
            data[at..at + 4].copy_from_slice(&count.to_le_bytes());
            data[at + 4..at + 8].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
            data.extend_from_slice(bytes);
        }
        let size = data.len() as u32;
        data.extend_from_slice(b"\0\0\0\0{2FE18320-6448-11d1-A412-000000000000}");
        data.extend_from_slice(&size.to_le_bytes());
        data
    }

    #[test]
    fn pads_reads_old_and_new_record_widths_without_losing_placements() {
        let mut owner = [0; 112];
        owner[0] = b'D';
        owner[92] = 1;
        owner[96] = 1;
        let mut piece = [0; 20];
        piece[4] = 2;
        let mut vertices = [0; 24];
        vertices[8..12].fill(255);
        vertices[12..16].copy_from_slice(&3_000_000i32.to_le_bytes());
        let mut part = [0; 112];
        part[..2].copy_from_slice(b"U2");
        let mut net = [0; 424];
        net[32..35].copy_from_slice(b"GND");
        for (version, count, owner_size, piece_size, part_size, net_size) in [
            (0x2021, 74, 100, 16, 96, 144),
            (0x2025, 75, 112, 20, 112, 424),
            (0x2027, 75, 112, 20, 112, 424),
        ] {
            let data = board(
                version,
                count,
                &[
                    (2, 1, &[7; 48]),
                    (3, 1, &[0; 56]),
                    (10, 1, &owner[..owner_size]),
                    (11, 1, &piece[..piece_size]),
                    (12, 2, &vertices),
                    (22, 1, &part[..part_size]),
                    (23, 1, &net[..net_size]),
                ],
            );
            let mut info = crate::eda::Inventory::default();
            super::pad_metrics(&data, &mut info).unwrap();
            assert_eq!((info.components, info.nets), (Some(1), Some(1)));
            let drawing = read("board.PCB", &data).unwrap();
            assert_eq!(drawing.layers["Top"], 1);
            assert_eq!(drawing.layers["Board outline"], 1);
            assert_eq!(drawing.bounds, [0., 0., 2., 0.]);
            assert!(
                drawing
                    .details
                    .iter()
                    .any(|(k, v)| k == "Net" && v == "GND")
            );
        }
    }

    #[test]
    fn pads_2027_directory_reaches_physical_copper_and_preserves_placement_on_damage() {
        let mut control = [0; 188];
        control[186] = 1;
        let mut node = [0; 12];
        node[10] = 0x80;
        let mut path = [0; 48];
        path[4..8].copy_from_slice(&75_000u32.to_le_bytes());
        path[20] = 1;
        let mut cell = [0; 12];
        cell[8..12].copy_from_slice(&3_000_000i32.to_le_bytes());
        let mut layers = [0; 12 + 3 * 152];
        for start in [152, 304] {
            layers[start + 8] = 1;
        }
        layers[152 + 44] = 1;
        let mut part = [0; 112];
        part[..2].copy_from_slice(b"U1");
        part[48..50].copy_from_slice(&65534u16.to_le_bytes());
        let mut stack = [0; 64];
        stack[..4].copy_from_slice(&600_000i32.to_le_bytes());
        stack[28..30].copy_from_slice(&[254, 2]);
        let mut decal = [0; 112];
        decal[64..66].copy_from_slice(&65534u16.to_le_bytes());
        decal[72] = 1;
        decal[88] = 1;
        let data = &[
            (3, 1, &[0u8; 56][..]),
            (4, 1, &stack),
            (10, 1, &[0; 112]),
            (14, 1, &decal),
            (15, 1, &[0; 36]),
            (16, 1, &[0; 8]),
            (22, 1, &part),
            (25, 1, &control),
            (26, 1, &[112, 0, 0, 0, 168, 0, 0, 0, 0, 0, 0, 0]),
            (27, 2, &[1, 0, 0, 0, 0, 0, 0, 0]),
            (29, 1, &[112, 0, 0, 0]),
            (61, 1, &node),
            (62, 1, &path),
            (63, 2, &[0, 0, 1, 0]),
            (64, 1, &cell),
            (69, 3, &layers),
            (71, 1, &[0; 4]),
        ];
        let mut bytes = board(0x2027, 75, data);
        bytes[4] = 2;
        // The layer header is present on disk but excluded from its directory length.
        bytes[14 + 16 * 69] -= 12;
        let footer = bytes.split_off(bytes.len() - 46);
        bytes.extend_from_slice(b"\0\0\0\0\x08PowerSYS\0\0");
        let size = bytes.len() as u32;
        bytes.extend_from_slice(&footer[..42]);
        bytes.extend_from_slice(&size.to_le_bytes());
        let sheet = read("test.PCB", &bytes).unwrap();
        assert_eq!(sheet.layers["Top copper"], 1);
        assert_eq!(sheet.layers["Top"], 1);
        assert!(sheet.notes.is_empty(), "{:?}", sheet.notes);
        bytes[size as usize - 3] ^= 1;
        let sheet = read("test.PCB", &bytes).unwrap();
        assert!(!sheet.layers.contains_key("Top copper"));
        assert_eq!(sheet.layers["Top pads"], 1);
        assert_eq!(sheet.layers["Top"], 1);
        assert!(sheet.notes.iter().any(|v| v.contains("boundary mismatch")));
        bytes[14 + 16 * 41] = 2;
        assert!(
            read("test.PCB", &bytes)
                .unwrap()
                .notes
                .iter()
                .any(|v| v.contains("underflow"))
        );
    }

    #[test]
    fn pads_thumbnails_fit_the_outline_and_keep_off_board_parts_for_the_viewer() {
        let mut out = Drawing::new("PADS binary PCB", "panel".into(), "mm");
        out.rect("Board outline", [0., 0.], [20., 10.]);
        out.label("Top", [70., 75.], "U1");
        let sheet = out.finish(&[]).unwrap();
        assert_eq!(sheet.board_bounds, Some([0., -10., 20., 0.]));
        assert_eq!(sheet.bounds, [0., -75., 70., 0.]);
    }

    #[test]
    fn pads_unverified_layouts_show_only_checked_records() {
        let mut part = [0; 96];
        part[..2].copy_from_slice(b"U1");
        let old = board(0x2019, 74, &[(22, 1, &part)]);
        let drawing = read("old.pcb", &old).unwrap();
        assert_eq!(drawing.units, "rows");
        assert!(drawing.details.iter().any(|(k, _)| k == "U1"));
        let mut future = board(0x2028, 76, &[(22, 1, &part)]);
        let drawing = read("new.pcb", &future).unwrap();
        assert_eq!(drawing.units, "rows");
        assert!(drawing.details.iter().any(|(k, _)| k == "Section 22"));
        assert!(!drawing.details.iter().any(|(k, _)| k == "U1"));
        future[14 + 22 * 16..18 + 22 * 16].fill(255);
        assert!(read("new.pcb", &future).is_err());
    }

    #[test]
    fn pads_honours_the_signed_sweep_and_never_guesses_missing_arcs() {
        let mut drawing = Drawing::new("PADS binary PCB", "test".into(), "mm");
        let mut arc = [0; 20];
        for (coord, value) in arc.as_chunks_mut::<4>().0.iter_mut().zip([-1i32, -1, 1, 1]) {
            coord.copy_from_slice(&(value * 1_500_000).to_le_bytes());
        }
        arc[18..20].copy_from_slice(&(-2700i16).to_le_bytes());
        let mut vertices = [[0; 12]; 2];
        vertices[0][..4].copy_from_slice(&1_500_000i32.to_le_bytes());
        vertices[1][4..8].copy_from_slice(&1_500_000i32.to_le_bytes());
        let token = AtomicBool::new(false);
        assert!(draw_outline(&mut drawing, &vertices, &[], [0.; 2], 0, 0., &token).is_err());
        assert!(drawing.is_empty());
        draw_outline(&mut drawing, &vertices, &[arc], [0.; 2], 0, 0., &token).unwrap();
        let drawing = drawing.finish(&[]).unwrap();
        assert!(drawing.bounds[0] < -0.99);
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
        let mut setup = [0; 56];
        setup[48..52].copy_from_slice(&3_000_000i32.to_le_bytes());
        let mut part = [0; 112];
        part[..2].copy_from_slice(b"R1");
        part[16..20].copy_from_slice(&4_500_000i32.to_le_bytes());
        part[28] = 1;
        let mut data = board(0x2026, 75, &[(3, 1, &setup), (22, 1, &part)]);
        let board = read("X.pcb", &data).unwrap();
        assert_eq!(board.layers["Bottom"], 1);
        assert_eq!(board.bounds, [1., 0., 1., 0.]);
        data.pop();
        assert!(read("X.pcb", &data).is_err());
    }
}
