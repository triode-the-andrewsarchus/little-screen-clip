//! XY plans. BSP mesh indices are relative to the first vertex of each face.
//! Text maps are tokenized as data. No include or expression expansion.
use super::{AtomicBool, Ordering, Plan, Point};

const LIMIT: usize = 32768;

fn field(data: &[u8], at: usize) -> Option<usize> {
    Some(u32::from_le_bytes(*data.get(at..)?.first_chunk()?) as usize)
}

pub(super) fn bsp(row: usize, bytes: &[u8], token: &AtomicBool) -> Option<Plan> {
    if !bytes.starts_with(b"IBSP") || !matches!(field(bytes, 4)?, 46 | 47) {
        return None;
    }
    let verts = span(bytes, 8 + 10 * 8, bytes)?.as_chunks::<44>().0;
    let indices = span(bytes, 8 + 11 * 8, bytes)?.as_chunks::<4>().0;
    let faces = span(bytes, 8 + 13 * 8, bytes)?.as_chunks::<104>().0;
    let mut plan = Plan::new(row);
    let mut budget = LIMIT * 2;
    for face in faces {
        if token.load(Ordering::Relaxed) {
            return None;
        }
        if matches!(field(face, 8)?, 1 | 3) {
            let points = span(face, 12, verts)?;
            let refs = span(face, 20, indices)?;
            if !add_triangles(&mut plan, points, refs, &mut budget)? {
                break;
            }
        }
    }
    Some(plan)
}

// Both lump directories and face tables encode a zero-based offset and a count.
fn span<'a, T>(header: &[u8], at: usize, table: &'a [T]) -> Option<&'a [T]> {
    let start = field(header, at)?;
    table.get(start..start.checked_add(field(header, at + 4)?)?)
}

fn add_triangles(
    plan: &mut Plan,
    points: &[[u8; 44]],
    refs: &[[u8; 4]],
    budget: &mut usize,
) -> Option<bool> {
    let point = |i: [u8; 4]| -> Option<Point> {
        let p = points.get(u32::from_le_bytes(i) as usize)?;
        Some([
            f32::from_le_bytes(*p.first_chunk()?),
            f32::from_le_bytes(*p[4..].first_chunk()?),
        ])
    };
    for &[a, b, c] in refs.as_chunks::<3>().0 {
        triangle(plan, point(a)?, point(b)?, point(c)?)?;
        *budget -= 3;
        if *budget < 3 || plan.edges.len() >= LIMIT {
            return Some(false);
        }
    }
    Some(true)
}

fn triangle(plan: &mut Plan, a: Point, b: Point, c: Point) -> Option<()> {
    plan.edge(a, b)?;
    plan.edge(b, c)?;
    plan.edge(c, a)
}

fn tokens(bytes: &[u8]) -> Option<impl Iterator<Item = &str>> {
    use std::sync::LazyLock;
    static TOKENS: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(?s)/\*.*?\*/|//[^\n]*|"[^"]*"|[{}()]|[\w.+-]+"#).unwrap()
    });
    let text = std::str::from_utf8(bytes).ok()?;
    Some(
        TOKENS
            .find_iter(text)
            .map(|m| m.as_str())
            .filter(|s| !s.starts_with('/')),
    )
}

pub(super) fn proc(row: usize, bytes: &[u8], token: &AtomicBool) -> Option<Plan> {
    let mut words = tokens(bytes)?;
    if !words.next()?.starts_with("mapProcFile") {
        return None;
    }
    let mut plan = Plan::new(row);
    while let Some(word) = words.next() {
        if word != "model" {
            continue;
        }
        if words.next()? != "{" {
            return None;
        }
        let name = words.next()?;
        let n = words.next()?.parse::<usize>().ok()?;
        for _ in 0..n {
            if token.load(Ordering::Relaxed) {
                return None;
            }
            surface(&mut words, &mut plan, name.starts_with("\"_area"))?;
            if plan.edges.len() >= LIMIT {
                return Some(plan);
            }
        }
    }
    Some(plan)
}

fn surface<'a>(
    words: &mut impl Iterator<Item = &'a str>,
    plan: &mut Plan,
    world: bool,
) -> Option<()> {
    let (points, refs) = surface_points(words)?;
    let mut point = || points.get(words.next()?.parse::<usize>().ok()?).copied();
    for _ in 0..refs / 3 {
        let tri = [point()?, point()?, point()?];
        if world && plan.edges.len() < LIMIT {
            triangle(plan, tri[0], tri[1], tri[2])?;
        }
    }
    (words.next()? == "}").then_some(())
}

fn surface_points<'a>(words: &mut impl Iterator<Item = &'a str>) -> Option<(Vec<Point>, usize)> {
    if words.next()? != "{" {
        return None;
    }
    words.next()?; // material
    let n = words.next()?.parse::<usize>().ok()?;
    let refs = words.next()?.parse::<usize>().ok()?;
    if n > 131072 || !refs.is_multiple_of(3) {
        return None;
    }
    let mut points = Vec::new();
    for _ in 0..n {
        points.push(vertex(words)?);
    }
    Some((points, refs))
}

fn vertex<'a>(words: &mut impl Iterator<Item = &'a str>) -> Option<Point> {
    if words.next()? != "(" {
        return None;
    }
    let point = [words.next()?.parse().ok()?, words.next()?.parse().ok()?];
    // Skip elevation, UV and three normal components for this plan view.
    (words.nth(6)? == ")").then_some(point)
}

pub(super) fn textmap(row: usize, bytes: &[u8], token: &AtomicBool) -> Option<Plan> {
    let mut words = tokens(bytes)?;
    let mut plan = Plan::new(row);
    let mut points = Vec::new();
    let mut lines = Vec::new();
    while let Some(kind) = words.next() {
        if token.load(Ordering::Relaxed) {
            return None;
        }
        if !matches!(kind, "vertex" | "linedef") {
            continue;
        }
        if kind == "vertex" {
            points.push(pair(&mut words, ["x", "y"])?);
        } else if lines.len() < LIMIT {
            lines.push(pair::<usize>(&mut words, ["v1", "v2"])?);
        }
    }
    for [a, b] in lines {
        plan.edge(*points.get(a)?, *points.get(b)?)?;
    }
    Some(plan)
}

fn pair<'a, T: std::str::FromStr>(
    words: &mut impl Iterator<Item = &'a str>,
    keys: [&str; 2],
) -> Option<[T; 2]> {
    if words.next()? != "{" {
        return None;
    }
    let mut pair = ["", ""];
    loop {
        let word = words.next()?;
        if word == "}" {
            break;
        }
        if let Some(i) = keys.iter().position(|&k| k == word) {
            pair[i] = words.next()?;
        }
    }
    Some([pair[0].parse().ok()?, pair[1].parse().ok()?])
}
