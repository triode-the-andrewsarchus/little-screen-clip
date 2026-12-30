//! Native PADS paths. See Pomelo's pomelo-import PADS routes and owners.
//! Cells encode consecutive runs along a preferred axis. The joins between
//! runs are themselves copper. No connections are inferred from pin locations.
use super::{
    AtomicBool, Drawing, Point, Sections, UNIT, arc_path, check_cancelled, footprints, mm, pair,
    word,
};
use std::collections::{HashMap, HashSet};

type Cell = [u8; 12];

pub(super) fn draw(
    s: &Sections<'_>,
    origin: Point,
    out: &mut Drawing,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let traces = traces(s, origin, out, cancel);
    check_cancelled(cancel, "PADS routing cancelled")?;
    // Junctions are independent of the route node pages.
    traces.and(vias(s, origin, out, cancel))
}

// These are saved handles, never process pointers. Within a page the in-memory
// stride was 56 bytes even though only 12 bytes per node were serialized.
fn node_pages(s: &Sections<'_>) -> Result<Vec<[usize; 3]>, String> {
    let counts = s.data[25]
        .get(180..188)
        .ok_or("Missing PADS route page counts")?
        .as_chunks::<2>()
        .0;
    let n = |i: usize| usize::from(u16::from_le_bytes(counts[i]));
    let start = n(0) + n(1) + n(2);
    let pages = s
        .records::<12>(26)?
        .get(start..start + n(3))
        .ok_or("Invalid PADS route page span")?;
    let mut cursor = 0;
    let mut ranges = Vec::new();
    for page in pages {
        let [base, end, index] = [0, 4, 8].map(|at| word(page, at));
        if index != cursor || end <= base || !(end - base).is_multiple_of(56) {
            return Err("Invalid PADS route handle range".into());
        }
        ranges.push([base, end, index]);
        cursor = cursor
            .checked_add((end - base) / 56)
            .ok_or("PADS route page overflow")?;
    }
    ranges.sort_unstable();
    if cursor < s.count(61) || ranges.windows(2).any(|p| p[0][1] > p[1][0]) {
        return Err("Inconsistent PADS route node pages".into());
    }
    Ok(ranges)
}

fn node_index(ranges: &[[usize; 3]], handle: usize) -> Option<usize> {
    let pos = ranges.partition_point(|[base, _, _]| *base <= handle);
    let [base, end, index] = ranges[pos.checked_sub(1)?];
    (handle < end && (handle - base).is_multiple_of(56)).then(|| index + (handle - base) / 56)
}

struct Layer {
    name: String,
    horizontal: bool,
    count: usize,
}

fn layer_info(s: &Sections<'_>, source: usize, count: usize) -> Result<Layer, String> {
    let name = s.layer_name(source).ok_or("Invalid PADS routing layer")?;
    let data = s.data[69];
    let bytes = data
        .len()
        .checked_sub(12)
        .ok_or("Missing PADS layer header")?;
    let stride = bytes
        .checked_div(s.count(69))
        .ok_or("No PADS layer records")?;
    if !matches!(stride, 128 | 136 | 152) || stride * s.count(69) != bytes || source >= s.count(69)
    {
        return Err("Invalid PADS layer table".into());
    }
    let at = source * stride;
    if word(data, at + 8) != 1 || word(data, at + 44) > 4 {
        return Err("Unrecognized PADS copper layer".into());
    }
    Ok(Layer {
        name,
        horizontal: word(data, at + 44) == 1,
        count,
    })
}

// Only nodes with the path bit contribute a record to section 62.
fn path_count(
    group: &[[u8; 4]],
    pages: &[[usize; 3]],
    nodes: &mut [Option<bool>],
    cancel: &AtomicBool,
) -> Result<usize, String> {
    let mut count = 0;
    for (j, entry) in group.iter().enumerate() {
        if j.is_multiple_of(512) {
            check_cancelled(cancel, "PADS routing cancelled")?;
        }
        let handle = word(entry, 0);
        if handle == 0 {
            continue;
        }
        let is_path = node_index(pages, handle)
            .and_then(|i| nodes.get_mut(i))
            .and_then(Option::take)
            .ok_or("Missing or repeated PADS route node")?;
        if is_path {
            count += 1;
        }
    }
    Ok(count)
}

fn layers(s: &Sections<'_>, cancel: &AtomicBool) -> Result<Vec<Layer>, String> {
    let pages = node_pages(s)?;
    let mut nodes: Vec<_> = s
        .records::<12>(61)?
        .iter()
        .map(|node| Some(word(node, 8) & 0x800000 != 0))
        .collect();
    let order = s.records::<2>(63)?;
    let counts = s.records::<4>(27)?;
    let mut refs = s.records::<4>(29)?;
    if order.len() != counts.len() || order.len() > 256 {
        return Err("Invalid PADS routing layer count".into());
    }
    let mut seen = HashSet::new();
    let mut layers = Vec::new();
    for (count, &layer) in counts.iter().zip(order) {
        let source = usize::from(u16::from_le_bytes(layer)) + 1;
        if !seen.insert(source) {
            return Err("Duplicate PADS routing layer".into());
        }
        let (group, tail) = refs
            .split_at_checked(word(count, 0))
            .ok_or("Truncated PADS route references")?;
        refs = tail;
        let count = path_count(group, &pages, &mut nodes, cancel)?;
        layers.push(layer_info(s, source, count)?);
    }
    if !refs.is_empty() || layers.iter().map(|l| l.count).sum::<usize>() != s.count(62) {
        return Err("PADS route layer associations do not match paths".into());
    }
    Ok(layers)
}

// Validate all spans before emitting even the first trace. A wrong count
// would otherwise shift the coordinates of every following path.
fn route_tables<'a>(
    s: &Sections<'a>,
) -> Result<(std::slice::ChunksExact<'a, u8>, &'a [Cell]), String> {
    let paths = s.rows(62, &[36, 48]).ok_or("Invalid PADS path table")?;
    let cells = s.records::<12>(64)?;
    let total = paths
        .clone()
        .try_fold(0usize, |n, path| n.checked_add(word(path, 20)));
    if total != Some(cells.len()) {
        return Err("PADS route coordinate count mismatch".into());
    }
    Ok((paths, cells))
}

fn traces(
    s: &Sections<'_>,
    origin: Point,
    out: &mut Drawing,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let (mut paths, mut cells) = route_tables(s)?;
    if paths.len() == 0 {
        out.details
            .push(("Routed copper".into(), "No saved paths".into()));
        return Ok(());
    }
    let mut segments = 0;
    let mut arcs = 0;
    let mut skipped = 0;
    for layer in layers(s, cancel)? {
        // Both known strides store quarter-width, style and count at 4/16/20.
        for path in paths.by_ref().take(layer.count) {
            check_cancelled(cancel, "PADS routing cancelled")?;
            let (run, rest) = cells.split_at(word(path, 20));
            cells = rest;
            let width = f64::from(word(path, 4) as i32) * 4. * UNIT;
            let flags = word(path, 16);
            // Exclude non-copper obstacles.
            if width <= 0. || flags & 0x1000 != 0 {
                continue;
            }
            if flags & 0x100 != 0 {
                let Ok(points) = arc(run, origin, layer.horizontal) else {
                    skipped += 1;
                    continue;
                };
                for pair in points.windows(2) {
                    out.line(&layer.name, pair[0], pair[1], width);
                }
                arcs += 1;
            } else {
                segments += straight(run, &layer, origin, width, out, cancel)?;
            }
        }
    }
    out.details.push((
        "Routed copper".into(),
        format!("{segments} segments · {arcs} arcs"),
    ));
    if skipped > 0 {
        out.notes
            .push(format!("{skipped} unsupported route arcs omitted."));
    }
    Ok(())
}

fn endpoints(cell: &Cell, origin: Point, horizontal: bool) -> [Point; 2] {
    let [a, b] = pair(cell, 0);
    let c = f64::from(word(cell, 8) as i32);
    [a, c].map(|x| mm(if horizontal { [x, b] } else { [b, x] }, origin))
}

fn straight(
    run: &[Cell],
    layer: &Layer,
    origin: Point,
    width: f64,
    out: &mut Drawing,
    cancel: &AtomicBool,
) -> Result<usize, String> {
    let mut last = None;
    let mut segments = 0;
    for (index, cell) in run.iter().enumerate() {
        if index.is_multiple_of(512) {
            check_cancelled(cancel, "PADS routing cancelled")?;
        }
        for point in endpoints(cell, origin, layer.horizontal) {
            if let Some(a) = last.replace(point)
                && a != point
            {
                out.line(&layer.name, a, point, width);
                segments += 1;
            }
        }
    }
    Ok(segments)
}

// In LCORE_4 the middle cells carry opposite corners and signed angles
// in 1/1,800,000 degrees. The first and last cells are point endpoints.
fn arc(run: &[Cell], origin: Point, horizontal: bool) -> Result<Vec<Point>, String> {
    let [start, min, max, end] = run else {
        return Err("Unsupported PADS route arc".into());
    };
    let [a, low, high, b] =
        [start, min, max, end].map(|cell| endpoints(cell, origin, horizontal)[0]);
    let center = [0, 1].map(|axis| (low[axis] + high[axis]) / 2.);
    let diameter = high[0] - low[0];
    if diameter <= 0.
        || (diameter - (high[1] - low[1])).abs() > 0.01
        || ((a[0] - center[0]).hypot(a[1] - center[1]) - diameter / 2.).abs() > 0.01
    {
        return Err("Invalid PADS route arc bounds".into());
    }
    let sweep = f64::from(word(max, 8) as i32) / 180_000.;
    arc_path(center, a, b, sweep.round() as i16)
}

fn vias(
    s: &Sections<'_>,
    origin: Point,
    out: &mut Drawing,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let entries = s.rows(60, &[48, 64]).ok_or("Invalid PADS junction table")?;
    let mut seen = HashSet::new();
    let mut sizes = HashMap::new();
    let mut count = 0;
    let mut skipped = 0;
    for (i, row) in entries.enumerate() {
        if i.is_multiple_of(256) {
            check_cancelled(cancel, "PADS vias cancelled")?;
        }
        if row[27] != 14
            || row[31] != 23
            || row[32] & 2 == 0
            || !seen.insert((&row[..8], &row[24..30]))
        {
            continue;
        }
        let decal = word(row, 24) & 0xff_ffff;
        let net = usize::from(u16::from_le_bytes([row[28], row[29]]));
        if decal >= s.count(14) || net >= s.count(23) {
            return Err("Invalid PADS via reference".into());
        }
        let Some((outer, hole, square)) = *sizes
            .entry(decal)
            .or_insert_with(|| footprints::via_dimensions(s, decal))
        else {
            skipped += 1;
            continue;
        };
        let center = mm(pair(row, 0), origin);
        let r = outer / 2.;
        if square {
            let [x, y] = center;
            out.polygon(
                "Vias",
                &[
                    [x - r, y - r],
                    [x + r, y - r],
                    [x + r, y + r],
                    [x - r, y + r],
                ],
            );
        } else {
            out.circle("Vias", center, r, true);
        }
        if hole > 0. {
            out.circle("Drills", center, hole / 2., true);
        }
        count += 1;
    }
    out.details.push(("Vias".into(), count.to_string()));
    if skipped > 0 {
        out.notes.push(format!(
            "{skipped} vias omitted due to unsupported padstacks."
        ));
    }
    Ok(())
}

#[cfg(test)]
#[path = "routing_tests.rs"]
mod tests;
