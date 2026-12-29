//! ASCII DXF entities in world coordinates. Block references, dimensions,
//! raster attachments and script records never resolve external files.
use super::{
    Mark, Vec3,
    import::{Geometry, number},
};
use std::{
    collections::BTreeSet,
    f32::consts::{PI, TAU},
};

pub(super) const MAX_INPUT: usize = 32 << 20;
const MAX_EDGES: usize = 250_000;
type Entity<'a> = [(i16, &'a str)];

pub(super) fn parse(bytes: &[u8]) -> Result<Geometry, String> {
    if bytes.len() > MAX_INPUT || bytes.starts_with(b"AutoCAD Binary DXF") {
        return Err("Expected an ASCII DXF under 32 MiB".into());
    }
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.trim_start_matches('\u{feff}').lines().map(str::trim);
    let mut drawing = Drawing::default();
    let mut record = Vec::new();
    while let Some(code) = lines.next() {
        let code = code.parse::<i16>().map_err(|_| "Invalid DXF group code")?;
        let value = lines.next().ok_or("Incomplete DXF record")?;
        if code == 0 {
            drawing.entity(&record)?;
            record.clear();
            if value == "EOF" {
                break;
            }
        }
        if record.len() >= 100_000 {
            return Err("Oversized DXF entity".into());
        }
        record.push((code, value));
    }
    drawing.finish()
}

struct Polyline {
    vertices: Vec<Vec3>,
    closed: bool,
    color: Option<[u8; 3]>,
}

#[derive(Default)]
struct Drawing {
    model: Geometry,
    active: bool,
    layers: BTreeSet<String>,
    skipped: usize,
    polyline: Option<Polyline>,
}

impl Drawing {
    fn entity(&mut self, row: &Entity<'_>) -> Result<(), String> {
        let Some((0, kind)) = row.first().copied() else {
            return Ok(());
        };
        if matches!(kind, "SECTION" | "ENDSEC") {
            self.active = kind == "SECTION" && value(row, 2) == Some("ENTITIES");
            return Ok(());
        }
        if !self.active {
            return Ok(());
        }
        if let Some(layer) = value(row, 8)
            && self.layers.len() < 256
        {
            self.layers.insert(layer.chars().take(96).collect());
        }
        if value(row, 60) == Some("1") {
            return Ok(());
        }
        if value(row, 230).is_some_and(|z| z.parse::<f32>().ok() != Some(1.)) {
            self.skipped += 1;
            return Ok(());
        }
        self.geometry(kind, row)
    }

    fn geometry(&mut self, kind: &str, row: &Entity<'_>) -> Result<(), String> {
        let color = color(row);
        match kind {
            "LINE" => self.mark(point(row, 0)?, Some(point(row, 1)?), color)?,
            "POINT" => self.mark(point(row, 0)?, None, color)?,
            "ARC" | "CIRCLE" => self.arc(row, color)?,
            "LWPOLYLINE" => self.poly(&light_vertices(row)?, closed(row), color)?,
            "POLYLINE" | "VERTEX" | "SEQEND" => self.polyline_record(kind, row)?,
            "3DFACE" | "SOLID" | "TRACE" => self.surface(row, kind, color)?,
            _ => self.skipped += 1,
        }
        Ok(())
    }

    fn polyline_record(&mut self, kind: &str, row: &Entity<'_>) -> Result<(), String> {
        match kind {
            "POLYLINE" => {
                self.polyline = Some(Polyline {
                    vertices: Vec::new(),
                    closed: closed(row),
                    color: color(row),
                })
            }
            "VERTEX" => {
                if let Some(Polyline { vertices, .. }) = &mut self.polyline {
                    if vertices.len() >= MAX_EDGES {
                        return Err("Oversized polyline".into());
                    }
                    vertices.push(point(row, 0)?);
                }
            }
            "SEQEND" => {
                if let Some(Polyline {
                    vertices,
                    closed,
                    color,
                }) = self.polyline.take()
                {
                    self.poly(&vertices, closed, color)?;
                }
            }
            _ => (),
        }
        Ok(())
    }

    fn surface(
        &mut self,
        row: &Entity<'_>,
        kind: &str,
        color: Option<[u8; 3]>,
    ) -> Result<(), String> {
        let (a, b, c) = (point(row, 0)?, point(row, 1)?, point(row, 2)?);
        let tint = color.map(|[r, g, b]| [r as f32 / 255., g as f32 / 255., b as f32 / 255., 1.]);
        self.model.face([a, b, c], tint)?;
        if value(row, 13).is_some() {
            let d = point(row, 3)?;
            if c != d {
                let second = if kind == "3DFACE" {
                    [a, c, d]
                } else {
                    [b, d, c]
                };
                self.model.face(second, tint)?;
            }
        }
        Ok(())
    }
    fn mark(
        &mut self,
        start: Vec3,
        end: Option<Vec3>,
        color: Option<[u8; 3]>,
    ) -> Result<(), String> {
        if self.model.details.marks.len() >= MAX_EDGES {
            return Err("Too many DXF segments".into());
        }
        self.model.details.marks.push(Mark { start, end, color });
        Ok(())
    }
    fn poly(
        &mut self,
        vertices: &[Vec3],
        closed: bool,
        color: Option<[u8; 3]>,
    ) -> Result<(), String> {
        for pair in vertices.windows(2) {
            self.mark(pair[0], Some(pair[1]), color)?;
        }
        if closed && vertices.len() > 2 {
            self.mark(vertices[vertices.len() - 1], Some(vertices[0]), color)?;
        }
        Ok(())
    }
    fn arc(&mut self, row: &Entity<'_>, color: Option<[u8; 3]>) -> Result<(), String> {
        let origin = point(row, 0)?;
        let radius = number(value(row, 40).ok_or("Missing DXF radius")?)?;
        let from = number(value(row, 50).unwrap_or("0"))?.to_radians();
        let to = number(value(row, 51).unwrap_or("360"))?.to_radians();
        let span = (to - from).rem_euclid(TAU);
        let span = if span < 1e-6 { TAU } else { span };
        let count = (span / (PI / 36.)).ceil() as usize;
        let at = |i: usize| {
            let angle = from + span * (i as f32) / (count as f32);
            origin + Vec3::new(radius * angle.cos(), radius * angle.sin(), 0.)
        };
        for i in 0..count {
            self.mark(at(i), Some(at(i + 1)), color)?;
        }
        Ok(())
    }

    fn finish(mut self) -> Result<Geometry, String> {
        if self.model.details.marks.is_empty() && self.model.triangles.is_empty() {
            return Err("No supported DXF entities".into());
        }
        self.model.details.add(
            "Layers",
            self.layers.into_iter().collect::<Vec<_>>().join(", "),
        );
        self.model
            .details
            .add("Skipped records", self.skipped.to_string());
        self.model.details.add(
            "Curves",
            "Arcs sampled every 5°. Polyline bulges shown as chords.",
        );
        Ok(self.model)
    }
}

fn value<'a>(row: &Entity<'a>, code: i16) -> Option<&'a str> {
    row.iter().find_map(|&(key, v)| (key == code).then_some(v))
}
fn closed(row: &Entity<'_>) -> bool {
    value(row, 70)
        .and_then(|v| v.parse::<i32>().ok())
        .is_some_and(|flags| flags & 1 != 0)
}
fn point(row: &Entity<'_>, offset: i16) -> Result<Vec3, String> {
    Ok(Vec3::new(
        number(value(row, 10 + offset).ok_or("Missing DXF X")?)?,
        number(value(row, 20 + offset).ok_or("Missing DXF Y")?)?,
        number(value(row, 30 + offset).unwrap_or("0"))?,
    ))
}
fn color(row: &Entity<'_>) -> Option<[u8; 3]> {
    if let Some(rgb) = value(row, 420).and_then(|v| v.parse::<u32>().ok()) {
        let [_, r, g, b] = rgb.to_be_bytes();
        return Some([r, g, b]);
    }
    match value(row, 62)? {
        "1" => Some([255, 50, 50]),
        "2" => Some([255, 224, 0]),
        "3" => Some([44, 210, 75]),
        "4" => Some([20, 210, 225]),
        "5" => Some([57, 118, 255]),
        "6" => Some([220, 51, 217]),
        _ => None,
    }
}
fn light_vertices(row: &Entity<'_>) -> Result<Vec<Vec3>, String> {
    let mut vertices = Vec::new();
    let mut x = None;
    let z = number(value(row, 38).unwrap_or("0"))?;
    for &(key, v) in row {
        match key {
            10 => x = Some(number(v)?),
            20 => vertices.push(Vec3::new(x.take().ok_or("Missing DXF X")?, number(v)?, z)),
            _ => (),
        }
    }
    Ok(vertices)
}
