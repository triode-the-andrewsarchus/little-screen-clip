//! Text and binary DXF entities in world coordinates. Block references, dimensions,
//! raster attachments and script records never resolve external files.
mod binary;
mod blocks;
use super::{
    Mark, Vec3,
    import::{Geometry, Transform, number},
};
use std::{
    collections::BTreeSet,
    f32::consts::{PI, TAU},
};

pub(super) const MAX_INPUT: usize = 32 << 20;
const MAX_EDGES: usize = 250_000;
type Entity<'a> = [(i16, &'a str)];

pub(super) fn parse(bytes: &[u8]) -> Result<Geometry, String> {
    let text = decode(bytes)?;
    let mut drawing = Drawing {
        model: Geometry::default(),
        layers: BTreeSet::new(),
        skipped: 0,
        polyline: None,
        transform: Transform::IDENTITY,
        instances: 0,
        work: 0,
    };
    let mut blocks = blocks::Library::default();
    visit(&text, |record| blocks.push(record, &mut drawing))?;
    drawing.finish()
}

fn decode(bytes: &[u8]) -> Result<std::borrow::Cow<'_, str>, String> {
    if bytes.len() > MAX_INPUT {
        return Err("Expected a DXF under 32 MiB".into());
    }
    if bytes.starts_with(b"AutoCAD Binary DXF") {
        binary::decode(bytes).map(std::borrow::Cow::Owned)
    } else {
        Ok(String::from_utf8_lossy(bytes))
    }
}

fn visit<'a>(
    text: &'a str,
    mut entity: impl FnMut(&mut Vec<(i16, &'a str)>) -> Result<(), String>,
) -> Result<bool, String> {
    let mut lines = text.trim_start_matches('\u{feff}').lines().map(str::trim);
    let mut record = Vec::new();
    while let Some(code) = lines.next() {
        let code = code.parse::<i16>().map_err(|_| "Invalid DXF group code")?;
        let value = lines.next().ok_or("Incomplete DXF record")?;
        if code == 0 {
            entity(&mut record)?;
            record.clear();
            if value == "EOF" {
                return Ok(true);
            }
        }
        if record.len() >= 100_000 {
            return Err("Oversized DXF entity".into());
        }
        record.push((code, value));
    }
    Ok(false)
}

/// Drawing tables and paper-space layouts, without expanding blocks.
#[derive(Default)]
pub struct DxfInventory {
    pub layers: usize,
    pub sheets: usize,
    pub version: String,
    pub units: Option<&'static str>,
}

// Autodesk DXF HEADER, group 70 of $INSUNITS.
const UNITS: [&str; 25] = [
    "Unitless",
    "in",
    "ft",
    "mi",
    "mm",
    "cm",
    "m",
    "km",
    "µin",
    "mil",
    "yd",
    "Å",
    "nm",
    "µm",
    "dm",
    "dam",
    "hm",
    "Gm",
    "au",
    "ly",
    "pc",
    "US survey ft",
    "US survey in",
    "US survey yd",
    "US survey mi",
];

/// Read a text or binary drawing. No geometry or external assets are loaded.
///
/// # Errors
/// Returns an error for malformed, incomplete, oversized or cancelled input.
pub fn dxf_inventory(
    bytes: &[u8],
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<DxfInventory, String> {
    let mut info = DxfInventory::default();
    let mut layers = BTreeSet::new();
    let text = decode(bytes)?;
    let complete = visit(&text, |row| {
        crate::preview_cache::check_cancelled(cancel)?;
        if let Some((0, kind)) = row.first().copied() {
            match kind {
                "SECTION" if value(row, 2) == Some("HEADER") => info.header(row),
                "LAYOUT" if value(row, 1).is_some_and(|s| !s.eq_ignore_ascii_case("Model")) => {
                    info.sheets += 1
                }
                _ => (),
            }
            if let Some(layer) = value(row, if kind == "LAYER" { 2 } else { 8 }) {
                if layers.len() >= 65536 {
                    return Err("Too many DXF layers".into());
                }
                layers.insert(layer);
            }
        }
        Ok(())
    })?;
    if !complete {
        return Err("Missing DXF end of file".into());
    }
    info.layers = layers.len();
    Ok(info)
}

impl DxfInventory {
    fn header(&mut self, row: &Entity<'_>) {
        for pair in row.windows(2) {
            match pair {
                [(9, "$INSUNITS"), (70, id)] => {
                    self.units = id.parse::<usize>().ok().and_then(|i| UNITS.get(i).copied())
                }
                [(9, "$ACADVER"), (1, code)] => self.version = code.chars().take(40).collect(),
                _ => (),
            }
        }
    }
}

#[derive(Clone, Copy)]
struct Vertex {
    pos: Vec3,
    bulge: f32,
}
struct Polyline {
    vertices: Vec<Vertex>,
    closed: bool,
    color: Option<[u8; 3]>,
}

struct Drawing {
    model: Geometry,
    transform: Transform,
    instances: usize,
    work: usize,
    layers: BTreeSet<String>,
    skipped: usize,
    polyline: Option<Polyline>,
}

impl Drawing {
    fn entity(
        &mut self,
        row: &Entity<'_>,
        library: &blocks::Library<'_>,
        depth: usize,
    ) -> Result<(), String> {
        let Some((0, kind)) = row.first().copied() else {
            return Ok(());
        };
        self.work += row.len();
        if self.work > 3_000_000 {
            return Err("DXF expansion exceeds preview budget".into());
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
        if matches!(kind, "INSERT" | "DIMENSION") {
            return library.place(self, row, depth);
        }
        self.geometry(kind, row)
    }

    fn geometry(&mut self, kind: &str, row: &Entity<'_>) -> Result<(), String> {
        let color = color(row);
        match kind {
            "LINE" => self.mark(point(row, 0)?, Some(point(row, 1)?), color)?,
            "POINT" => self.mark(point(row, 0)?, None, color)?,
            "ELLIPSE" | "ARC" | "CIRCLE" => self.arc(row, color)?,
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
                    vertices.push(Vertex {
                        pos: point(row, 0)?,
                        bulge: number(value(row, 42).unwrap_or("0"))?,
                    });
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
        let at = |i| point(row, i).map(|p| self.transform.point(p));
        let (a, b, c) = (at(0)?, at(1)?, at(2)?);
        let tint = color.map(|[r, g, b]| [r as f32 / 255., g as f32 / 255., b as f32 / 255., 1.]);
        self.model.face([a, b, c], tint)?;
        if value(row, 13).is_some() {
            let d = at(3)?;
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
        self.model.details.marks.push(Mark {
            start: self.transform.point(start),
            end: end.map(|v| self.transform.point(v)),
            color,
        });
        Ok(())
    }
    fn poly(
        &mut self,
        vertices: &[Vertex],
        closed: bool,
        color: Option<[u8; 3]>,
    ) -> Result<(), String> {
        for pair in vertices.windows(2) {
            self.bulge(pair[0], pair[1].pos, color)?;
        }
        if closed && vertices.len() > 1 {
            self.bulge(vertices[vertices.len() - 1], vertices[0].pos, color)?;
        }
        Ok(())
    }
    fn bulge(&mut self, from: Vertex, to: Vec3, color: Option<[u8; 3]>) -> Result<(), String> {
        let b = from.bulge;
        let d = to - from.pos;
        if b.abs() < 1e-6 || d.x.hypot(d.y) < 1e-6 {
            return self.mark(from.pos, Some(to), color);
        }
        let center = from.pos + d.scale(0.5) + Vec3::new(-d.y, d.x, 0.).scale((1. / b - b) * 0.25);
        let start = from.pos - center;
        self.curve(
            4. * b.atan(),
            |t, angle| {
                if t == 0. {
                    return from.pos;
                }
                if t == 1. {
                    return to;
                }
                let (s, c) = angle.sin_cos();
                Vec3::new(
                    center.x + c * start.x - s * start.y,
                    center.y + s * start.x + c * start.y,
                    from.pos.z + t * d.z,
                )
            },
            color,
        )
    }
    fn curve(
        &mut self,
        span: f32,
        at: impl Fn(f32, f32) -> Vec3,
        color: Option<[u8; 3]>,
    ) -> Result<(), String> {
        let count = (span.abs() / (PI / 36.)).ceil().max(1.) as usize;
        let mut last = at(0., 0.);
        for i in 1..=count {
            let t = i as f32 / count as f32;
            let p = at(t, span * t);
            self.mark(last, Some(p), color)?;
            last = p;
        }
        Ok(())
    }
    fn arc(&mut self, row: &Entity<'_>, color: Option<[u8; 3]>) -> Result<(), String> {
        let origin = point(row, 0)?;
        let (major, ratio, from, to) = curve_axes(row)?;
        let minor = Vec3::new(-major.y, major.x, 0.).scale(ratio);
        let span = (to - from).rem_euclid(TAU);
        self.curve(
            if span < 1e-6 { TAU } else { span },
            |_, angle| {
                let (s, c) = (from + angle).sin_cos();
                origin + major.scale(c) + minor.scale(s)
            },
            color,
        )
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
            "Arcs, ellipses and polyline bulges sampled at up to 5°.",
        );
        self.model
            .details
            .add("Block instances", self.instances.to_string());
        Ok(self.model)
    }
}

// DXF ellipse parameters are radians, unlike ARC angles supplied in degrees.
fn curve_axes(row: &Entity<'_>) -> Result<(Vec3, f32, f32, f32), String> {
    let extent = number(value(row, 40).ok_or("Missing DXF radius or axis ratio")?)?;
    let read = |code, default| {
        value(row, code)
            .map(number)
            .transpose()
            .map(|v| v.unwrap_or(default))
    };
    if value(row, 0) == Some("ELLIPSE") {
        Ok((point(row, 1)?, extent, read(41, 0.)?, read(42, TAU)?))
    } else {
        Ok((
            Vec3::new(extent, 0., 0.),
            1.,
            read(50, 0.)?.to_radians(),
            read(51, 360.)?.to_radians(),
        ))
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
fn light_vertices(row: &Entity<'_>) -> Result<Vec<Vertex>, String> {
    let mut vertices = Vec::new();
    let mut x = None;
    let z = number(value(row, 38).unwrap_or("0"))?;
    for &(key, v) in row {
        match key {
            10 => x = Some(number(v)?),
            20 => vertices.push(Vertex {
                pos: Vec3::new(x.take().ok_or("Missing DXF X")?, number(v)?, z),
                bulge: 0.,
            }),
            42 => {
                vertices
                    .last_mut()
                    .ok_or("Missing DXF vertex for bulge")?
                    .bulge = number(v)?
            }
            _ => (),
        }
    }
    Ok(vertices)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn blocks_apply_base_point_scale_rotation_and_array_spacing() {
        let data=b"0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\nArm\n10\n1\n20\n0\n0\nLINE\n10\n1\n20\n0\n11\n3\n21\n0\n0\nENDBLK\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nINSERT\n2\nARM\n10\n10\n20\n7\n41\n2\n50\n90\n70\n2\n44\n6\n0\nENDSEC\n0\nEOF";
        let m = parse(data).unwrap().details.marks;
        assert_eq!(m.len(), 2);
        assert!((m[0].start - Vec3::new(10., 7., 0.)).length() < 0.001);
        assert!((m[1].end.unwrap() - Vec3::new(10., 17., 0.)).length() < 0.001);
    }
    #[test]
    fn rejects_recursive_blocks() {
        let data=b"0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\nA\n0\nINSERT\n2\nA\n10\n0\n20\n0\n0\nENDBLK\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nINSERT\n2\nA\n10\n0\n20\n0\n0\nENDSEC\n0\nEOF";
        assert!(parse(data).err().unwrap().contains("Recursive"));
    }
    #[test]
    fn bulges_preserve_direction_and_end_points() {
        let data=b"0\nSECTION\n2\nENTITIES\n0\nLWPOLYLINE\n10\n0\n20\n0\n42\n-1\n10\n10\n20\n0\n0\nENDSEC\n0\nEOF";
        let m = parse(data).unwrap().details.marks;
        assert_eq!(m.len(), 36);
        assert!((m[18].start.y - 5.).abs() < 0.001);
        assert_eq!(m[35].end, Some(Vec3::new(10., 0., 0.)));
    }
}
