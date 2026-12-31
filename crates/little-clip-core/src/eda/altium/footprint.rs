//! Saved Altium 5/6 footprint primitives. Coordinates are in 1/10000 mil.
use super::{Drawing, arc, check_cancelled, frame, short_text, take};
use std::sync::atomic::AtomicBool;

const UNIT: f64 = 0.0254 / 10000.;
type Point = [f64; 2];

pub(super) struct Primitive<'a>(&'a [u8]);
impl<'a> Primitive<'a> {
    pub(super) fn read(data: &mut &'a [u8]) -> Result<(u8, Self), String> {
        let kind = take(data, 1)?[0];
        let (_, mut record) = frame(data)?;
        if kind == 2 {
            // Pad name, three auxiliary records, top geometry, then stack details.
            for _ in 0..4 {
                record = frame(data)?.1;
            }
            frame(data)?;
        }
        Ok((kind, Self(record)))
    }

    pub(super) fn board_layer(&self, kind: u8) -> Option<&'static str> {
        let layer = *self.0.first()?;
        match (kind, layer) {
            (2, 1) => Some("Top pads"),
            (2, 32) => Some("Bottom pads"),
            (2, 74) => Some("Through pads"),
            (3, _) => Some("Vias"),
            (_, 1) => Some("Top copper"),
            (_, 32) => Some("Bottom copper"),
            (_, 2..=31) => Some("Inner copper"),
            (_, 33) => Some("Top silk"),
            (_, 34) => Some("Bottom silk"),
            _ => None,
        }
    }

    fn field<const N: usize>(&self, index: usize) -> Result<[u8; N], String> {
        self.0
            .get(index..index + N)
            .and_then(|data| data.try_into().ok())
            .ok_or_else(|| "Truncated Altium footprint primitive".into())
    }
    fn mm(&self, index: usize) -> Result<f64, String> {
        Ok(f64::from(i32::from_le_bytes(self.field(index)?)) * UNIT)
    }
    fn point(&self, index: usize) -> Result<Point, String> {
        Ok([self.mm(index)?, self.mm(index + 4)?])
    }
    fn angle(&self, index: usize) -> Result<f64, String> {
        let angle = f64::from_le_bytes(self.field(index)?);
        if !angle.is_finite() {
            return Err("Invalid Altium angle".into());
        }
        Ok(angle)
    }

    fn layer(&self) -> &'static str {
        match self.0.first() {
            Some(1) => "Top copper",
            Some(32) => "Bottom copper",
            Some(33) => "Top overlay",
            Some(34) => "Bottom overlay",
            Some(56) => "Keep-out",
            Some(74) => "Multilayer",
            _ => "Other layers",
        }
    }

    fn fill(&self, out: &mut Drawing, layer: &str, a: Point) -> Result<(), String> {
        let b = self.point(21)?;
        let center = [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5];
        land(
            out,
            layer,
            center,
            [b[0] - a[0], b[1] - a[1]],
            self.angle(29)?,
            false,
        );
        Ok(())
    }

    pub(super) fn render(&self, out: &mut Drawing, kind: u8, layer: &str) -> Result<(), String> {
        let a = self.point(13)?;
        match kind {
            1 => arc(
                out,
                layer,
                a,
                self.mm(21)?,
                self.angle(25)?,
                self.angle(33)?,
                self.mm(41)?,
            ),
            2 => {
                let size = self.point(21)?;
                let round = self.0.get(49) == Some(&1);
                land(out, layer, a, size, self.angle(52)?, round);
                out.circle("Drills", a, self.mm(45)? * 0.5, false);
            }
            3 => {
                out.circle("Vias", a, self.mm(21)? * 0.5, true);
                out.circle("Drills", a, self.mm(25)? * 0.5, false);
            }
            4 => out.line(layer, a, self.point(21)?, self.mm(29)?),
            6 => self.fill(out, layer, a)?,
            _ => {}
        }
        Ok(())
    }
}

fn land(out: &mut Drawing, layer: &str, [x, y]: Point, [w, h]: Point, angle: f64, round: bool) {
    let (s, c) = angle.to_radians().sin_cos();
    let rotate = |[dx, dy]: Point| [x + c * dx - s * dy, y + s * dx + c * dy];
    let (w, h) = (w * 0.5, h * 0.5);
    if round {
        let points: Vec<_> = (0..24)
            .map(|i| {
                let (s, c) = (f64::from(i) * std::f64::consts::TAU / 24.).sin_cos();
                rotate([w * c, h * s])
            })
            .collect();
        out.polygon(layer, &points);
    } else {
        out.polygon(layer, &[[-w, -h], [w, -h], [w, h], [-w, h]].map(rotate));
    }
}

pub(super) fn decode(
    out: &mut Drawing,
    mut data: &[u8],
    cancel: &AtomicBool,
) -> Result<(), String> {
    let (_, mut header) = frame(&mut data)?;
    let name = short_text(&mut header)?;
    if name.is_empty() || !header.is_empty() {
        return Err("Invalid footprint name".into());
    }
    out.title = name.into_owned();
    let mut count = 0usize;
    while !data.is_empty() {
        if count.is_multiple_of(128) {
            check_cancelled(cancel, "Footprint preview cancelled")?;
        }
        count += 1;
        if count > 100_000 {
            return Err("Footprint exceeds the primitive budget".into());
        }
        primitive(out, &mut data)?;
    }
    Ok(())
}

fn primitive(out: &mut Drawing, data: &mut &[u8]) -> Result<(), String> {
    let (kind, object) = Primitive::read(data)?;
    match kind {
        1..=4 | 6 => object.render(out, kind, object.layer())?,
        5 => {
            let (_, mut text) = frame(data)?;
            out.label("Text", object.point(13)?, &short_text(&mut text)?);
        }
        11 | 12 => {}
        _ => return Err(format!("Unsupported Altium footprint primitive {kind}")),
    }
    Ok(())
}
