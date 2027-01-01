use super::{Packet, Point, Wire};
use crate::inspection::arrays::color;

/// PointCloud predates PointCloud2 and stores a packed Point32 array before
/// the optional channel vectors. Reuse the same projection and point budget.
pub(super) fn legacy(r: &mut Wire<'_>, p: &mut Packet, edge: u32) -> Option<()> {
    let count = r.u32()?;
    let len = count.checked_mul(12)?;
    let mut layout = Layout {
        stride: 12,
        big: r.big_endian(),
        ..Default::default()
    };
    for (offset, name) in [(0, "x"), (4, "y"), (8, "z")] {
        layout.add(name, offset, 7);
    }
    layout.read(r.aligned(4, len as usize / 4)?, [count, 1, len], p, edge)
}

pub(super) fn organized(r: &mut Wire<'_>, p: &mut Packet, edge: u32) -> Option<()> {
    let height = r.u32()?;
    let width = r.u32()?;
    let mut layout = Layout::default();
    for _ in 0..r.count(128)? {
        let name = r.text()?;
        let offset = r.u32()?;
        let kind = r.byte()?;
        let count = r.u32()?;
        if count == 1 {
            layout.add(name, offset, kind);
        }
    }
    layout.big = r.byte()? != 0;
    layout.stride = r.u32()?;
    let row = r.u32()?;
    layout.read(r.sequence()?, [width, height, row], p, edge)
}

#[derive(Default)]
pub(super) struct Layout {
    xyz: [Option<Field>; 3],
    rgb: Option<Field>,
    intensity: Option<Field>,
    big: bool,
    pub stride: u32,
}
#[derive(Clone, Copy)]
struct Field {
    offset: usize,
    kind: u8,
}

impl Layout {
    pub(super) fn add(&mut self, name: &str, offset: u32, kind: u8) {
        let field = Some(Field {
            offset: offset as usize,
            kind,
        });
        match name {
            "x" => self.xyz[0] = field,
            "y" => self.xyz[1] = field,
            "z" => self.xyz[2] = field,
            "rgb" | "rgba" => self.rgb = field,
            "intensity" | "reflectivity" => self.intensity = field,
            _ => {}
        }
    }
    pub(super) fn read(
        &self,
        data: &[u8],
        [w, h, row]: [u32; 3],
        p: &mut Packet,
        edge: u32,
    ) -> Option<()> {
        if self.stride == 0
            || w.checked_mul(self.stride)? > row
            || h.checked_mul(row)? as usize > data.len()
        {
            return None;
        }
        let n = w.checked_mul(h)? as usize;
        if n == 0 {
            return None;
        }
        let mut points = Vec::new();
        for i in (0..n).step_by(n.div_ceil(point_limit(edge))) {
            let start = (i / w as usize) * row as usize + (i % w as usize) * self.stride as usize;
            let packet = data.get(start..start + self.stride as usize)?;
            if let Some(point) = self.point(packet) {
                points.push(point);
            }
        }
        p.note(&format!("{n} points · {} displayed", points.len()));
        p.field("Point count", n as u32);
        p.points(points);
        Some(())
    }
    fn point(&self, data: &[u8]) -> Option<Point> {
        let [x, y, z] = self.xyz;
        let number = |f: Field| f.value(data, self.big);
        let xyz = [
            number(x?)?,
            number(y?)?,
            if let Some(z) = z { number(z)? } else { 0. },
        ];
        if !xyz.iter().all(|v| v.is_finite() && v.abs() <= 1.0e18) {
            return None;
        }
        let rgb = if let Some(field) = self.rgb {
            let v = field.bytes::<4>(data, self.big)?;
            [v[2], v[1], v[0]]
        } else {
            let intensity = self
                .intensity
                .and_then(number)
                .map(|v| if v > 1. { v / 255. } else { v });
            let level = intensity.unwrap_or_else(|| 0.5 + xyz[2].atan() / std::f32::consts::PI);
            let [r, g, b, _] = color(level.clamp(0., 1.));
            [r, g, b]
        };
        Some(Point { xyz, color: rgb })
    }
}
impl Field {
    fn bytes<const N: usize>(&self, data: &[u8], big: bool) -> Option<[u8; N]> {
        let mut bytes = *data.get(self.offset..)?.first_chunk::<N>()?;
        if big {
            bytes.reverse()
        }
        Some(bytes)
    }
    fn value(self, data: &[u8], big: bool) -> Option<f32> {
        Some(match self.kind {
            1 => *data.get(self.offset)? as i8 as f32,
            2 => *data.get(self.offset)? as f32,
            3 => i16::from_le_bytes(self.bytes(data, big)?) as f32,
            4 => u16::from_le_bytes(self.bytes(data, big)?) as f32,
            5 => i32::from_le_bytes(self.bytes(data, big)?) as f32,
            6 => u32::from_le_bytes(self.bytes(data, big)?) as f32,
            7 => f32::from_le_bytes(self.bytes(data, big)?),
            8 => f64::from_le_bytes(self.bytes(data, big)?) as f32,
            9 => half::f16::from_le_bytes(self.bytes(data, big)?).to_f32(),
            _ => return None,
        })
    }
}

pub(super) fn laser(r: &mut Wire<'_>, p: &mut Packet, edge: u32) -> Option<()> {
    let start = r.f32()?;
    r.f32()?;
    let delta = r.f32()?;
    r.aligned(4, 2)?;
    let min = r.f32()?;
    let max = r.f32()?;
    let count = r.count(1 << 20)?;
    let mut points = vec![];
    let mut closest = f32::INFINITY;
    for i in 0..count {
        let d = r.f32()?;
        if !d.is_finite() || !(min.max(f32::MIN_POSITIVE)..=max).contains(&d) {
            continue;
        }
        closest = closest.min(d);
        if i % count.div_ceil(point_limit(edge)) != 0 {
            continue;
        }
        let (sin, cos) = (start + delta * i as f32).sin_cos();
        if !sin.is_finite() {
            return None;
        }
        points.push(Point {
            xyz: [cos * d, sin * d, 0.],
            color: [89, 207, 202],
        });
    }
    p.field("Nearest (m)", closest);
    p.note(&format!("{count} ranges"));
    p.points(points);
    Some(())
}

fn point_limit(edge: u32) -> usize {
    if edge <= 256 { 2048 } else { 12000 }
}
