//! Native PADS pours. The saved islands, cutouts and thermal spokes are
//! distinct from the design outlines. Never flood an unpoured boundary.
//! Section layout reference: Pomelo Desktop, pomelo-import/formats/pads.
use super::{
    AtomicBool, Drawing, Point, Sections, UNIT, arc_path, arc_points, check_cancelled, mm, pair,
    word,
};

const CANCELLED: &str = "PADS copper preview cancelled";
const LIMIT: &str = "PADS copper exceeds preview limits";
type Owner = [u8; 88];

struct Table<'a> {
    owners: &'a [Owner],
    pieces: &'a [[u8; 16]],
    vertices: &'a [[u8; 8]],
    arcs: &'a [[u8; 16]],
    claimed: Vec<bool>,
    origin: Point,
    remaining: usize,
    cancel: &'a AtomicBool,
}

pub(super) fn draw(
    s: &Sections<'_>,
    origin: Point,
    out: &mut Drawing,
    cancel: &AtomicBool,
) -> Result<(), String> {
    check_cancelled(cancel, CANCELLED)?;
    let mut table = Table::load(s, origin, cancel)?;
    let owners = table.owners;
    let mut zones = 0;
    let mut fills = 0;
    let mut voids = 0;
    for (i, owner) in owners.iter().enumerate() {
        if owner[87] != 50 {
            continue;
        }
        check_cancelled(cancel, CANCELLED)?;
        table.claimed[i] = true;
        let source = usize::from(table.piece(owner)?[13]);
        let islands = table.children(i, 16, &[51])?;
        let Some(side) = s.layer_name(source) else {
            continue;
        };
        zones += 1;
        let layer = format!("{} pour", side.trim_end_matches(" copper"));
        if islands.is_empty() {
            let ring = table.ring(i, source)?;
            out.closed_path(
                &format!("{layer} outlines"),
                &ring.points,
                false,
                ring.width,
            );
        }
        for island in islands {
            voids += table.island(island, source, &layer, out)?;
            fills += 1;
        }
    }
    if table.claimed.contains(&false) {
        out.notes
            .push("Unlinked PADS copper records omitted.".into());
    }
    if zones > 0 {
        out.details.push((
            "Copper pours".into(),
            format!("{zones} areas · {fills} saved islands · {voids} voids"),
        ));
        out.notes.push("Saved copper only. Unfilled pours show outlines. Clearances and connectivity are not recomputed.".into());
    }
    table.fixed(s, out)
}

fn local_origin(origin: Point, offset: Point) -> Point {
    [origin[0] - offset[0], origin[1] - offset[1]]
}

impl<'a> Table<'a> {
    fn load(s: &Sections<'a>, origin: Point, cancel: &'a AtomicBool) -> Result<Self, String> {
        let owners = s.records::<88>(52)?;
        if owners.len() > 50_000 {
            return Err(LIMIT.into());
        }
        Ok(Self {
            owners,
            pieces: s.records::<16>(53)?,
            vertices: s.records::<8>(54)?,
            arcs: s.records::<16>(55)?,
            claimed: vec![false; owners.len()],
            origin,
            remaining: 200_000,
            cancel,
        })
    }

    // A child chain terminates with the bitwise complement of the parent
    // index. An empty chain can also point to the parent itself. Claiming once
    // bounds all walks combined, including cycles and shared sublists.
    fn children(
        &mut self,
        parent: usize,
        field: usize,
        kinds: &[u8],
    ) -> Result<Vec<usize>, String> {
        let mut next = word(&self.owners[parent], field) as i32;
        let mut result = Vec::new();
        if next == parent as i32 {
            return Ok(result);
        }
        while let Ok(i) = usize::try_from(next) {
            check_cancelled(self.cancel, CANCELLED)?;
            let owner = self.owners.get(i).ok_or("Invalid PADS copper link")?;
            if self.claimed[i] || !kinds.contains(&owner[87]) {
                return Err("Cyclic or mistyped PADS copper link".into());
            }
            self.claimed[i] = true;
            result.push(i);
            next = word(owner, field) as i32;
        }
        if next != !(parent as i32) {
            return Err("Invalid PADS copper terminator".into());
        }
        Ok(result)
    }

    fn piece(&self, owner: &Owner) -> Result<&[u8; 16], String> {
        if word(owner, 64) != 1 {
            return Err("Unsupported multi-contour PADS owner".into());
        }
        self.pieces
            .get(word(owner, 0))
            .ok_or_else(|| "Missing PADS contour".into())
    }

    fn ring(&mut self, index: usize, source: usize) -> Result<Ring, String> {
        let owner = &self.owners[index];
        let piece = *self.piece(owner)?;
        let count = word(&piece, 0);
        let local = local_origin(self.origin, pair(owner, 24));
        if usize::from(piece[13]) != source || count < 2 {
            return Err("Invalid PADS copper layer or point count".into());
        }
        self.remaining = self.remaining.checked_sub(count).ok_or(LIMIT)?;
        let vertices = self
            .vertices
            .get(word(owner, 4)..)
            .and_then(|v| v.get(..count))
            .ok_or("Truncated PADS copper polygon")?;
        let arcs = self
            .arcs
            .get(word(owner, 8)..)
            .and_then(|a| a.get(..word(&piece, 4)))
            .ok_or("Truncated PADS copper arcs")?;
        let points = match piece[12] {
            50 => self.polygon(vertices, arcs, local)?,
            51 if count == 2 && arcs.is_empty() => {
                let [a, b] = [0, 1].map(|i| mm(pair(&vertices[i], 0), local));
                self.circle(a, b)?
            }
            _ => return Err("Unsupported PADS copper contour".into()),
        };
        Ok(Ring {
            points,
            width: word(&piece, 8) as f64 * UNIT,
        })
    }

    fn polygon(
        &mut self,
        vertices: &[[u8; 8]],
        arcs: &[[u8; 16]],
        local: Point,
    ) -> Result<Vec<Point>, String> {
        let mut points = vec![mm(pair(&vertices[0], 0), local)];
        let mut arcs = arcs.iter().peekable();
        for (i, vertex) in vertices[1..].iter().enumerate() {
            if i.is_multiple_of(256) {
                check_cancelled(self.cancel, CANCELLED)?;
            }
            let b = mm(pair(vertex, 0), local);
            if let Some(arc) = arcs.next_if(|a| word(&a[..], 8) == i) {
                let a = mm(pair(&vertices[i], 0), local);
                let center = mm(pair(arc, 0), local);
                let turn = i16::from_le_bytes([arc[14], arc[15]]);
                let curve = arc_path(center, a, b, turn)?;
                self.remaining = self.remaining.checked_sub(curve.len()).ok_or(LIMIT)?;
                points.extend_from_slice(&curve[1..]);
            } else {
                points.push(b);
            }
        }
        if arcs.next().is_some() || points.first() != points.last() || points.len() < 4 {
            return Err("Invalid PADS polygon closure or arc index".into());
        }
        Ok(points)
    }

    fn island(
        &mut self,
        index: usize,
        source: usize,
        layer: &str,
        out: &mut Drawing,
    ) -> Result<usize, String> {
        let outer = self.ring(index, source)?;
        let mut holes = Vec::new();
        for child in self.children(index, 12, &[52])? {
            holes.push(self.ring(child, source)?);
        }
        let count = holes.len();
        let mut path = Vec::new();
        outer.append(&mut path, false);
        for hole in &holes {
            hole.append(&mut path, true);
        }
        out.polygon(layer, &path);
        // Outlines are the centers of round copper strokes. Paint each
        // ring separately so the artificial joins never receive strokes.
        for ring in std::iter::once(&outer).chain(&holes) {
            if ring.width > 0. {
                out.closed_path(layer, &ring.points, false, ring.width);
            }
        }
        for spoke in self.children(index, 20, &[53, 54])? {
            self.thermal(spoke, source, layer, out)?;
        }
        Ok(count)
    }

    fn thermal(
        &mut self,
        index: usize,
        source: usize,
        layer: &str,
        out: &mut Drawing,
    ) -> Result<(), String> {
        let owner = &self.owners[index];
        let local = local_origin(self.origin, pair(owner, 24));
        let n = word(owner, 64);
        self.remaining = self.remaining.checked_sub(n).ok_or(LIMIT)?;
        let parts = self
            .pieces
            .get(word(owner, 0)..)
            .and_then(|p| p.get(..n))
            .ok_or("Invalid PADS thermal span")?;
        let mut vertices = self
            .vertices
            .get(word(owner, 4)..)
            .ok_or("Invalid PADS thermal offset")?;
        for piece in parts {
            check_cancelled(self.cancel, CANCELLED)?;
            if piece[12] != 52
                || usize::from(piece[13]) != source
                || word(piece, 0) != 2
                || word(piece, 4) != 0
            {
                return Err("Invalid PADS thermal piece".into());
            }
            let [a, b, rest @ ..] = vertices else {
                return Err("Truncated PADS thermal points".into());
            };
            vertices = rest;
            let width = word(piece, 8) as f64 * UNIT;
            if width > 0. {
                out.line(layer, mm(pair(a, 0), local), mm(pair(b, 0), local), width);
            }
        }
        Ok(())
    }
    fn circle(&mut self, a: Point, b: Point) -> Result<Vec<Point>, String> {
        let [x, y] = [(a[0] + b[0]) / 2., (a[1] + b[1]) / 2.];
        let radius = (a[0] - x).hypot(a[1] - y);
        if radius <= 0. {
            return Err("Invalid PADS circular contour".into());
        }
        // Limit chord error to about one micrometre on typical circular voids.
        let step = (1. - 0.001 / radius).max(-1.).acos();
        let count = (std::f64::consts::PI / step).ceil().clamp(20., 320.) as usize;
        self.remaining = self.remaining.checked_sub(count + 1).ok_or(LIMIT)?;
        let mut points = Vec::with_capacity(count + 1);
        for i in 0..count {
            let (sin, cos) = (std::f64::consts::TAU * i as f64 / count as f64).sin_cos();
            points.push([x + radius * cos, y + radius * sin]);
        }
        points.push(points[0]);
        Ok(points)
    }
}

struct Ring {
    points: Vec<Point>,
    width: f64,
}
impl Ring {
    fn append(&self, path: &mut Vec<Point>, hole: bool) {
        // Drawing polygons use nonzero winding. Traverse holes in reverse
        // orientation and retrace the bridge to the closed outer ring.
        let area = self
            .points
            .windows(2)
            .map(|p| p[0][0] * p[1][1] - p[0][1] * p[1][0])
            .sum::<f64>();
        if (area < 0.) == hole {
            path.extend_from_slice(&self.points);
        } else {
            path.extend(self.points.iter().rev().copied());
        }
        if hole {
            path.push(path[0]);
        }
    }
}

impl Table<'_> {
    // Fixed COPCLS and COPCIR shapes share the board's line tables.
    fn fixed(&mut self, s: &Sections<'_>, out: &mut Drawing) -> Result<(), String> {
        if s.version() < 0x2025 {
            return Ok(());
        }
        let pieces = s.records::<20>(11)?;
        let vertices = s.records::<12>(12)?;
        let arcs = s.records::<20>(13)?;
        for owner in s.records::<112>(10)? {
            check_cancelled(self.cancel, CANCELLED)?;
            if owner[0] == 0 || word(owner, 96) & 65535 != 3 || word(owner, 92) != 1 {
                continue;
            }
            let piece = pieces
                .get(word(owner, 76))
                .ok_or("Missing PADS copper artwork")?;
            let Some(layer) = s.layer_name(usize::from(piece[9])) else {
                continue;
            };
            if !matches!(piece[8], 4 | 7) {
                continue;
            }
            let v = vertices
                .get(word(owner, 80)..)
                .ok_or("Missing PADS artwork points")?;
            let local = local_origin(self.origin, pair(owner, 44));
            let path = self.fixed_path(piece, v, arcs, word(owner, 84), local)?;
            out.closed_path(&layer, &path, true, word(piece, 0) as f64 * UNIT);
        }
        Ok(())
    }
    fn fixed_path(
        &mut self,
        piece: &[u8; 20],
        vertices: &[[u8; 12]],
        arcs: &[[u8; 20]],
        base: usize,
        local: Point,
    ) -> Result<Vec<Point>, String> {
        let n = word(piece, 4);
        self.remaining = self.remaining.checked_sub(n.max(1)).ok_or(LIMIT)?;
        let points = vertices.get(..n).ok_or("Truncated PADS artwork span")?;
        if piece[8] == 7 {
            let [a, b] = points else {
                return Err("Invalid PADS copper circle".into());
            };
            return self.circle(mm(pair(a, 0), local), mm(pair(b, 0), local));
        }
        let mut path = Vec::new();
        for (i, point) in points.iter().enumerate() {
            if i.is_multiple_of(256) {
                check_cancelled(self.cancel, CANCELLED)?;
            }
            let a = mm(pair(point, 0), local);
            path.push(a);
            let index = word(point, 8) as i32;
            if index < 0 {
                continue;
            }
            let curve = base
                .checked_add(index as usize)
                .and_then(|i| arcs.get(i))
                .ok_or("Missing PADS copper arc")?;
            let b = points.get(i + 1).ok_or("Missing PADS arc endpoint")?;
            let edge = arc_points(curve, local, a, mm(pair(b, 0), local))?;
            self.remaining = self.remaining.checked_sub(edge.len()).ok_or(LIMIT)?;
            path.extend_from_slice(&edge[1..edge.len() - 1]);
        }
        if path.len() < 4 || path.first() != path.last() {
            return Err("Unclosed fixed PADS copper".into());
        }
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(row: &mut [u8], offset: usize, value: i32) {
        row[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
    }

    fn owners() -> [Owner; 4] {
        // Boundary → saved island → circular void and thermal.
        let mut rows = [[0; 88]; 4];
        for (index, row) in rows.iter_mut().enumerate() {
            row[87] = 50 + index as u8;
            put(row, 0, index as i32);
            put(row, 4, [0, 0, 5, 7][index]);
            put(row, 64, 1);
        }
        put(&mut rows[0], 16, 1);
        put(&mut rows[1], 16, -1);
        put(&mut rows[1], 12, 2);
        put(&mut rows[1], 20, 3);
        put(&mut rows[2], 12, -2);
        put(&mut rows[3], 20, -2);
        rows
    }

    fn render(rows: &[Owner], cancel: bool) -> Result<Drawing, String> {
        let mut pieces = [[0; 16]; 4];
        for (i, piece) in pieces.iter_mut().enumerate() {
            put(piece, 0, if i < 2 { 5 } else { 2 });
            put(piece, 8, 150_000);
            piece[12] = [50, 50, 51, 52][i];
            piece[13] = 2;
        }
        let vertices = [
            [0, 0],
            [6, 0],
            [6, 6],
            [0, 6],
            [0, 0],
            [2, 3],
            [4, 3],
            [3, 3],
            [5, 3],
        ]
        .map(|[x, y]| {
            let mut row = [0; 8];
            put(&mut row, 0, x * 1_500_000);
            put(&mut row, 4, y * 1_500_000);
            row
        });
        let mut directory = vec![0u8; 6 + 16 * 75];
        directory[2..4].copy_from_slice(&0x2027u16.to_le_bytes());
        let mut data = vec![&[][..]; 75];
        for (index, n, raw) in [
            (52, rows.len(), rows.as_flattened()),
            (53, 4, pieces.as_flattened()),
            (54, 9, vertices.as_flattened()),
            (63, 2, &[][..]),
        ] {
            put(&mut directory, 10 + 16 * index, n as i32);
            data[index] = raw;
        }
        let sections = Sections {
            directory: &directory,
            data,
        };
        let mut out = Drawing::new("PADS binary PCB", String::new(), "mm");
        draw(&sections, [0., 0.], &mut out, &AtomicBool::new(cancel))?;
        Ok(out)
    }

    #[test]
    fn native_pour_retains_saved_contours_void_and_spoke() {
        let rows = owners();
        let filled = render(&rows, false).unwrap();
        assert_eq!(filled.layers["Bottom pour"], 4);
        assert!(filled.notes.iter().all(|note| !note.contains("Unlinked")));
        let mut boundary = rows[0];
        put(&mut boundary, 16, 0);
        let outline = render(&[boundary], false).unwrap();
        assert_eq!(outline.layers["Bottom pour outlines"], 1);
        assert!(!outline.layers.contains_key("Bottom pour"));
    }

    #[test]
    fn native_pour_rejects_cycles_truncated_vertices_and_cancellation() {
        let mut cycle = owners();
        put(&mut cycle[2], 12, 2);
        assert!(render(&cycle, false).unwrap_err().contains("Cyclic"));
        let mut truncated = owners();
        put(&mut truncated[2], 4, 8);
        assert!(render(&truncated, false).is_err());
        assert!(render(&owners(), true).is_err());
    }

    #[test]
    fn same_winding_void_subtracts_from_the_island_without_a_filled_bridge() {
        let square = |a: f64, b: f64| Ring {
            points: vec![[a, a], [a, b], [b, b], [b, a], [a, a]],
            width: 0.,
        };
        let mut path = Vec::new();
        square(0., 6.).append(&mut path, false);
        square(2., 4.).append(&mut path, true);
        assert_eq!(path.first(), path.last());
        let area = path
            .windows(2)
            .map(|p| p[0][0] * p[1][1] - p[1][0] * p[0][1])
            .sum::<f64>()
            / 2.;
        assert_eq!(area, 32.);
    }
}
