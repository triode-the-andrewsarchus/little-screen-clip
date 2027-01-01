//! Plain Sprint Layout 6. Record structure follows sergey-raevskiy/xlay's
//! lay6.h and musawirali/lay6-viewer. All distances are 0.1 µm.
use super::{AtomicBool, Drawing, check_cancelled, count, take};
const LAYERS: [&str; 8] = [
    "Other",
    "Top copper",
    "Top silk",
    "Bottom copper",
    "Bottom silk",
    "Inner 1",
    "Inner 2",
    "Outline",
];

fn block<'a>(src: &mut &'a [u8], width: usize) -> Result<&'a [u8], String> {
    let n = count(src)?;
    take(
        src,
        n.checked_mul(width).ok_or("Invalid Sprint block length")?,
    )
}
fn point(bytes: &[u8]) -> [f64; 2] {
    let mm = |b: &[u8]| f64::from(f32::from_le_bytes(b.try_into().unwrap())) / 10000.;
    [mm(&bytes[..4]), mm(&bytes[4..8])]
}

fn object(src: &mut &[u8], out: &mut Drawing, child: bool) -> Result<(), String> {
    let header = take(src, 77)?;
    let layer = LAYERS
        .get(usize::from(header[22]))
        .copied()
        .unwrap_or("Other");
    let pos = point(&header[1..9]);
    let [radius, inner] = point(&header[9..17]);
    let width = f64::from(u32::from_le_bytes(header[17..21].try_into().unwrap()));
    let mut label = &[][..];
    if !child {
        label = block(src, 1)?;
        block(src, 1)?; // marker
        block(src, 4)?; // group IDs
    }
    match header[0] {
        5 => {
            if width == 0. || width >= 359900. {
                out.circle(layer, pos, (radius + inner) * 0.5, false)
            }
        }
        7 => {
            text(src, out, child, layer, pos, label, header[23] == 1)?;
        }
        kind => {
            let raw = block(src, 8)?;
            if raw.len() > 8 * 100_000 {
                return Err("Oversized Sprint path".into());
            }
            let points = raw
                .as_chunks::<8>()
                .0
                .iter()
                .map(|p| point(p))
                .collect::<Vec<_>>();
            match kind {
                2 => {
                    out.circle(layer, pos, radius, true);
                    out.circle("Drills", pos, inner, true);
                }
                4 | 8 => out.polygon(layer, &points),
                6 => {
                    for segment in points.windows(2) {
                        out.line(layer, segment[0], segment[1], width / 10000.)
                    }
                }
                _ => return Err("Unknown Sprint object type".into()),
            }
        }
    }
    Ok(())
}

fn text(
    src: &mut &[u8],
    out: &mut Drawing,
    child: bool,
    layer: &str,
    pos: [f64; 2],
    label: &[u8],
    component: bool,
) -> Result<(), String> {
    if child {
        return Err("Nested Sprint text".into());
    }
    let n = count(src)?;
    if n > 8192 {
        return Err("Oversized Sprint glyph list".into());
    }
    if n == 0 {
        out.label(
            layer,
            pos,
            &encoding_rs::WINDOWS_1251
                .decode(&label[..label.len().min(96)])
                .0,
        )
    }
    for _ in 0..n {
        object(src, out, true)?
    }
    if component {
        take(src, 17)?;
        block(src, 1)?;
        block(src, 1)?;
        take(src, 1)?;
    }
    Ok(())
}

pub(in crate::eda) fn header(src: &mut &[u8]) -> Result<(usize, String, usize), String> {
    take(src, 4)?;
    let boards = count(src)?;
    let header = take(src, 530)?;
    let n = count(src)?;
    if boards == 0 || header[0] > 30 || n > 100_000 {
        return Err("Invalid Sprint Layout board header".into());
    }
    let name = encoding_rs::WINDOWS_1251
        .decode(&header[1..1 + usize::from(header[0])])
        .0
        .into_owned();
    Ok((boards, name, n))
}

pub(super) fn board(bytes: &[u8], out: &mut Drawing, cancel: &AtomicBool) -> Result<(), String> {
    let mut src = bytes;
    let (boards, name, n) = header(&mut src)?;
    out.details.push(("Board".into(), name));
    out.details.push(("Boards".into(), boards.to_string()));
    out.details.push(("Objects".into(), n.to_string()));
    for _ in 0..n {
        check_cancelled(cancel, "Sprint Layout cancelled")?;
        object(&mut src, out, false)?;
    }
    out.notes.push("First board only. Through-hole pads are rounded. Partial arcs, copper clearances, thermal reliefs and connectivity are omitted.".into());
    Ok(())
}
