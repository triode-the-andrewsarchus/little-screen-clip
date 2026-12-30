//! PADS SDB component decals (sections 14–16), pad stacks (4) and
//! placement transforms (22). See Pomelo's pads/definitions.rs and owners.rs.
//! Terminal coordinates are relative to the part, including when the associated
//! drawing has a non-zero library editing origin. Do not add that origin.
use super::{
    AtomicBool, Drawing, Point, Sections, UNIT, arc_points, check_cancelled, mm, pair, word,
};

fn angle(bytes: &[u8], at: usize) -> f64 {
    (f64::from(word(bytes, at) as i32) / 1_800_000.).to_radians()
}

struct Placement {
    origin: Point,
    rotation: f64,
    bottom: bool,
}

impl Placement {
    fn point(&self, [x, y]: Point) -> Point {
        // Mirror the rotated X coordinate. Checked against section 60 junctions.
        let (s, c) = self.rotation.sin_cos();
        let dx = x * c - y * s;
        [
            self.origin[0] + if self.bottom { -dx } else { dx },
            self.origin[1] + x * s + y * c,
        ]
    }

    fn pads(&self) -> &'static str {
        if self.bottom {
            "Bottom pads"
        } else {
            "Top pads"
        }
    }

    fn draw_pins(
        &self,
        s: &Sections<'_>,
        fp: &[u8],
        out: &mut Drawing,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let pins = s
            .records::<36>(15)?
            .get(word(fp, 68)..)
            .and_then(|t| t.get(..word(fp, 72)))
            .ok_or("Invalid PADS terminal span")?;
        let ids =
            stack_ids(s.records::<8>(16)?, fp).ok_or("Invalid PADS terminal stack assignments")?;
        for (pin, id) in pins.iter().zip(ids) {
            check_cancelled(cancel, "PADS terminals cancelled")?;
            let pad = stack(s, id).ok_or("Missing PADS pad stack")?;
            pad.draw(self, mm(pair(pin, 0), [0.; 2]), out);
        }
        Ok(())
    }
}

fn decal<'a>(s: &Sections<'a>, id: usize) -> Option<&'a [u8]> {
    let row = s.rows(14, &[100, 112])?.nth(id)?;
    (word(row, 64) & 65535 == 65534).then_some(row)
}

// Ordinal zero gives the default stack. Overrides are one-based terminal
// ordinals, not the user-visible (potentially alphanumeric) pin names.
fn stack_ids(mapping: &[[u8; 8]], fp: &[u8]) -> Option<Vec<usize>> {
    let count = word(fp, 72);
    let entries = mapping.get(word(fp, 44)..)?.get(..word(fp, 88))?;
    if count > 65535 || entries.len() > count + 1 {
        return None;
    }
    let mut ids = vec![None; count + 1];
    for entry in entries {
        let slot = ids.get_mut(word(entry, 0))?;
        if slot.replace(word(entry, 4)).is_some() {
            return None;
        }
    }
    let default = ids[0];
    ids.into_iter().skip(1).map(|id| id.or(default)).collect()
}

struct Pad<'a> {
    row: &'a [u8],
    kind: u8,
    width: f64,
    drill: f64,
    tag: usize,
}

fn stack<'a>(s: &Sections<'a>, index: usize) -> Option<Pad<'a>> {
    let row = s.rows(4, &[52, 64])?.nth(index)?;
    let tag = if row.len() == 52 { 24 } else { 28 };
    let [width, drill] = mm(pair(row, 0), [0.; 2]);
    (row[tag] == 254 && width >= 0. && drill >= 0.).then_some(Pad {
        row,
        tag,
        kind: row[tag + 1],
        width,
        drill,
    })
}

pub(super) fn via_dimensions(s: &Sections<'_>, id: usize) -> Option<(f64, f64, bool)> {
    let fp = decal(s, id)?;
    if fp[92] & 1 == 0 || word(fp, 72) != 1 {
        return None;
    }
    let ids = stack_ids(s.records::<8>(16).ok()?, fp)?;
    let pad = stack(s, ids[0])?;
    matches!(pad.kind, 2 | 3).then_some((pad.width, pad.drill, pad.kind == 3))
}

impl Pad<'_> {
    // A finger rotates and shifts along its own long axis, before the
    // component transform. Ems4 and MC4 verify signed offset at +12.
    fn face(&self, pin: Point) -> (Placement, f64) {
        let [length, offset] = mm(pair(self.row, 8), [0.; 2]);
        let (length, shift, rotation) = if self.kind == 3 {
            (self.width, 0., 0.)
        } else {
            (length, offset, angle(self.row, self.tag - 8))
        };
        let (s, c) = rotation.sin_cos();
        (
            Placement {
                origin: [pin[0] + shift * c, pin[1] + shift * s],
                rotation,
                bottom: false,
            },
            length,
        )
    }

    fn draw(&self, placement: &Placement, pin: Point, out: &mut Drawing) {
        let center = placement.point(pin);
        let layer = if self.drill > 0. {
            "Through pads"
        } else {
            placement.pads()
        };
        if self.width > 0. && self.kind == 2 {
            out.circle(layer, center, self.width / 2., true);
        } else if self.width > 0. && matches!(self.kind, 0 | 1 | 3) {
            let (local, length) = self.face(pin);
            let at = |p| placement.point(local.point(p));
            if self.kind == 0 {
                capsule(out, layer, at, self.width, length);
            } else {
                let (x, y) = (length / 2., self.width / 2.);
                out.polygon(layer, &[[-x, -y], [x, -y], [x, y], [-x, y]].map(at));
            }
        }
        if self.drill > 0. {
            let flags = self.tag + 8;
            if word(self.row, flags) & 8 != 0 {
                let slot = Placement {
                    origin: pin,
                    rotation: angle(self.row, flags + 12),
                    bottom: false,
                };
                let length = word(self.row, flags + 8) as f64 * UNIT;
                capsule(
                    out,
                    "Drills",
                    |p| placement.point(slot.point(p)),
                    self.drill,
                    length,
                );
            } else {
                out.circle("Drills", center, self.drill / 2., true);
            }
        }
    }
}

fn capsule(out: &mut Drawing, layer: &str, at: impl Fn(Point) -> Point, width: f64, length: f64) {
    let r = (length - width) / 2.;
    if r > 0. {
        out.line(layer, at([-r, 0.]), at([r, 0.]), width);
    } else {
        out.circle(layer, at([0.; 2]), width / 2., true);
    }
}

struct Artwork<'a> {
    vertices: &'a [[u8; 12]],
    arcs: &'a [[u8; 20]],
    budget: usize,
}

impl Artwork<'_> {
    fn path(&mut self, vertices: &[[u8; 12]], base: usize) -> Result<Vec<Point>, String> {
        let point = |v: &[u8; 12]| mm(pair(v, 0), [0.; 2]);
        let mut points = Vec::with_capacity(vertices.len());
        for edge in vertices.windows(2) {
            let a = point(&edge[0]);
            let index = word(&edge[0], 8) as i32;
            if index < 0 {
                points.push(a);
                continue;
            }
            let arc = base
                .checked_add(index as usize)
                .and_then(|i| self.arcs.get(i))
                .ok_or("Missing PADS decal arc")?;
            let arc = arc_points(arc, [0.; 2], a, point(&edge[1]))?;
            self.budget = self
                .budget
                .checked_sub(arc.len())
                .ok_or("PADS decal arc limit")?;
            points.extend_from_slice(&arc[..arc.len() - 1]);
        }
        if let Some(last) = vertices.last() {
            points.push(point(last));
        }
        Ok(points)
    }

    fn draw(
        &mut self,
        s: &Sections<'_>,
        fp: &[u8],
        placement: &Placement,
        out: &mut Drawing,
    ) -> Result<(), String> {
        let owner = s
            .rows(10, &[100, 112])
            .and_then(|mut r| r.nth(word(fp, 76)))
            .ok_or("Missing PADS decal drawing")?;
        if owner[0] == 0 || word(owner, 96) & 65535 != 2 {
            return Ok(());
        }
        let mut pieces = s
            .rows(11, &[16, 20])
            .ok_or("Invalid PADS decal pieces")?
            .skip(word(owner, 76));
        let mut vertices = self
            .vertices
            .get(word(owner, 80)..)
            .ok_or("Invalid PADS decal offset")?;
        for _ in 0..word(owner, 92) {
            let piece = pieces.next().ok_or("Missing PADS decal piece")?;
            let n = word(piece, 4);
            self.budget = self
                .budget
                .checked_sub(n.max(1))
                .ok_or("PADS decal drawing limit")?;
            let (points, rest) = vertices
                .split_at_checked(n)
                .ok_or("Missing PADS decal vertices")?;
            vertices = rest;
            // OPEN, CLOSED, CIRCLE, and explicit front-side COPCLS lands.
            // Omit keepouts, attribute tags, and paste/mask copper copies.
            if !(matches!(piece[8], 0..=2) || piece[8] == 4 && piece[9] == 1) {
                continue;
            }
            let mut path = self.path(points, word(owner, 84))?;
            for v in &mut path {
                *v = placement.point(*v);
            }
            paint_piece(out, placement, piece, &path);
        }
        Ok(())
    }
}

fn paint_piece(out: &mut Drawing, placement: &Placement, piece: &[u8], path: &[Point]) {
    let layer = if placement.bottom {
        "Bottom silk"
    } else {
        "Top silk"
    };
    let width = word(piece, 0) as f64 * UNIT;
    match (piece[8], path) {
        (2, [a, b]) => {
            let center = [(a[0] + b[0]) / 2., (a[1] + b[1]) / 2.];
            let radius = (a[0] - b[0]).hypot(a[1] - b[1]) / 2.;
            out.circle(layer, center, radius, false);
        }
        (4, _) => out.polygon(placement.pads(), path),
        (0 | 1, _) => {
            for edge in path.windows(2) {
                out.line(layer, edge[0], edge[1], width);
            }
        }
        _ => {}
    }
}

pub(super) fn draw(
    s: &Sections<'_>,
    origin: Point,
    out: &mut Drawing,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let mut artwork = Artwork {
        vertices: s.records::<12>(12)?,
        arcs: s.records::<20>(13)?,
        budget: 100_000,
    };
    let mut count = 0usize;
    for part in s.rows(22, &[96, 112]).ok_or("Invalid PADS placements")? {
        check_cancelled(cancel, "PADS footprints cancelled")?;
        if part[0] == 0 || word(part, 48) & 65535 != 65534 {
            continue;
        }
        let placement = Placement {
            origin: mm(pair(part, 16), origin),
            rotation: angle(part, 24),
            bottom: part[28] & 1 != 0,
        };
        let fp = decal(s, word(part, 76)).ok_or("Invalid PADS footprint reference")?;
        count = count.saturating_add(word(fp, 72));
        if count > 100_000 {
            return Err("PADS terminal limit".into());
        }
        placement.draw_pins(s, fp, out, cancel)?;
        artwork.draw(s, fp, &placement, out)?;
    }
    out.details
        .push(("Footprint terminals".into(), count.to_string()));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_map_applies_one_based_overrides_and_rejects_invalid_ordinals() {
        let mut fp = [0u8; 112];
        fp[44] = 1;
        fp[72] = 3;
        fp[88] = 2;
        let mut mapping = [[0u8; 8]; 3];
        mapping[1][4] = 8;
        mapping[2][0] = 2;
        mapping[2][4] = 5;
        assert_eq!(stack_ids(&mapping, &fp).unwrap(), [8, 5, 8]);
        assert!(stack_ids(&mapping[..2], &fp).is_none());
        mapping[2][0] = 4;
        assert!(stack_ids(&mapping, &fp).is_none());
        mapping[2][0] = 0;
        assert!(stack_ids(&mapping, &fp).is_none());
    }

    #[test]
    fn signed_finger_offset_precedes_component_rotation_and_mirroring() {
        // MC4_PLUS_CSHAPE's 0508 lands have a -0.02 mm finger offset.
        let mut raw = [0u8; 64];
        raw[8..12].copy_from_slice(&600_000i32.to_le_bytes());
        raw[12..16].copy_from_slice(&(-30_000i32).to_le_bytes());
        raw[20..24].copy_from_slice(&162_000_000i32.to_le_bytes());
        let pad = Pad {
            row: &raw,
            kind: 1,
            width: 0.35,
            drill: 0.,
            tag: 28,
        };
        let part = Placement {
            origin: [3., 2.],
            rotation: std::f64::consts::FRAC_PI_2,
            bottom: true,
        };
        let (local, length) = pad.face([1., 0.5]);
        let [x, y] = part.point(local.point([length / 2., 0.]));
        assert!((x - 3.68).abs() < 1e-10);
        assert!((y - 3.).abs() < 1e-10);
    }

    #[test]
    fn square_via_uses_its_single_terminal_stack() {
        let mut directory = vec![0u8; 6 + 24 * 16];
        for index in [4, 14, 16] {
            directory[10 + 16 * index] = 1;
        }
        let mut stack = [0u8; 64];
        stack[..4].copy_from_slice(&609_600i32.to_le_bytes());
        stack[4..8].copy_from_slice(&304_800i32.to_le_bytes());
        stack[28] = 254;
        stack[29] = 3;
        let mut fp = [0u8; 112];
        fp[64..66].copy_from_slice(&65534u16.to_le_bytes());
        fp[72] = 1;
        fp[88] = 1;
        fp[92] = 33;
        let mut data = vec![&[][..]; 24];
        data[4] = &stack;
        data[14] = &fp;
        data[16] = &[0; 8];
        let s = Sections {
            directory: &directory,
            data,
        };
        let (width, drill, square) = via_dimensions(&s, 0).unwrap();
        assert!(square);
        assert!((width - 0.4064).abs() < 1e-10);
        assert!((drill - 0.2032).abs() < 1e-10);
        assert!(via_dimensions(&s, 1).is_none());
    }
}
