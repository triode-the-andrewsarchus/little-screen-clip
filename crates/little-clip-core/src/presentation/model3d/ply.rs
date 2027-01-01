//! Read individual PLY records so temporary property maps stay bounded.
use super::{
    Mark, Vec3,
    import::{Geometry, MAX_FACETS, MAX_VERTICES, coordinate},
};
use ply_rs_bw::{
    parser::{Parser, Reader},
    ply::{DefaultElement, ElementDef, Encoding, Property, PropertyType, ScalarType},
};
use std::io::Read;

const MAX_LINE: usize = 64 << 10;

fn header(data: &mut &[u8]) -> Result<ply_rs_bw::ply::Header, String> {
    let parser = Parser::<DefaultElement>::new();
    let mut reader = Reader::new(data.take(MAX_LINE as u64));
    parser.read_header(&mut reader).map_err(|e| e.to_string())
}

pub(super) fn inventory(mut bytes: &[u8], out: &mut super::Inventory) -> Result<(), String> {
    let h = header(&mut bytes)?;
    let vertices = h.elements.get("vertex").ok_or("Missing PLY vertices")?;
    let faces = h.elements.get("face").map(|f| f.count as u64);
    let packed = h.elements.contains_key("chunk");
    if packed || vertices.properties.contains_key("f_dc_0") {
        out.format = "Gaussian PLY";
        out.points = Some(vertices.count as u64);
        out.splat_packed = Some(packed);
        let n = if packed {
            h.elements
                .get("sh")
                .map(|e| e.properties.len())
                .unwrap_or_default()
        } else {
            vertices
                .properties
                .keys()
                .filter(|s| s.starts_with("f_rest_"))
                .count()
        };
        out.sh_degree = match n {
            0 => Some(0),
            9 => Some(1),
            24 => Some(2),
            45 => Some(3),
            _ => None,
        };
    } else if faces.unwrap_or_default() == 0 {
        out.format = "Point cloud PLY";
        out.points = Some(vertices.count as u64);
    } else {
        out.vertices = Some(vertices.count as u64);
        out.faces = faces;
        out.colors = Some(vertices.properties.contains_key("red"));
    }
    Ok(())
}

pub(super) fn parse(bytes: &[u8]) -> Result<Geometry, String> {
    let parser = Parser::<DefaultElement>::new();
    let mut data = bytes;
    let header = header(&mut data)?;
    let vertex = header
        .elements
        .get("vertex")
        .ok_or("Missing PLY vertices")?;
    if header.elements.contains_key("chunk") || vertex.properties.contains_key("f_dc_0") {
        return Err("Use the Gaussian scene reader for this PLY".into());
    }
    let mut mesh = Geometry::default();
    let mut vertices = Vec::new();
    // Keep local mesh placements intact for robot parts and other assemblies.
    let mut origin = header
        .elements
        .get("face")
        .filter(|f| f.count > 0)
        .map(|_| glam::DVec3::ZERO);
    let mut remaining = MAX_VERTICES + MAX_FACETS;
    for (kind, def) in &header.elements {
        validate(def)?;
        remaining = remaining
            .checked_sub(def.count)
            .ok_or("Too many PLY elements")?;
        for _ in 0..def.count {
            let row = record(&parser, &mut data, def, header.encoding)?;
            match kind.as_str() {
                "vertex" => vertices.push(point(&row, &mut origin)?),
                "face" => face(&mut mesh, &vertices, &row)?,
                _ => (),
            }
        }
    }
    if let Some(offset) = origin.filter(|p| *p != glam::DVec3::ZERO) {
        mesh.details.add("Local origin", offset.to_string());
    }
    mesh.details.add("Vertices", vertices.len().to_string());
    if mesh.triangles.is_empty() {
        mesh.details.marks = vertices;
    }
    Ok(mesh)
}

fn validate(def: &ElementDef) -> Result<(), String> {
    if def.count > MAX_VERTICES || def.properties.is_empty() || def.properties.len() > 128 {
        return Err("Invalid PLY element or property count".into());
    }
    for p in def.properties.values() {
        if let PropertyType::List(count, _) = &p.data_type
            && !matches!(count, ScalarType::UChar | ScalarType::UShort)
        {
            return Err("Unsupported PLY list size type".into());
        }
    }
    Ok(())
}

fn record(
    parser: &Parser<DefaultElement>,
    bytes: &mut &[u8],
    def: &ElementDef,
    encoding: Encoding,
) -> Result<DefaultElement, String> {
    match encoding {
        Encoding::Ascii => {
            let n = bytes
                .iter()
                .take(MAX_LINE)
                .position(|&b| b == b'\n')
                .unwrap_or(bytes.len());
            if n >= MAX_LINE || n == 0 {
                return Err("Empty or oversized PLY row".into());
            }
            let line = std::str::from_utf8(&bytes[..n]).map_err(|_| "Invalid PLY text")?;
            *bytes = &bytes[(n + 1).min(bytes.len())..];
            parser.read_ascii_element(line.trim(), def)
        }
        Encoding::BinaryLittleEndian => parser.read_little_endian_element(bytes, def),
        Encoding::BinaryBigEndian => parser.read_big_endian_element(bytes, def),
    }
    .map_err(|e| e.to_string())
}

fn rgb(row: &DefaultElement) -> Option<[u8; 3]> {
    let channel = |key| row.get(key).and_then(Property::to_u8_color_lossy);
    Some([channel("red")?, channel("green")?, channel("blue")?])
}
fn point(row: &DefaultElement, origin: &mut Option<glam::DVec3>) -> Result<Mark, String> {
    let axis = |key| match row.get(key) {
        Some(Property::Double(v)) => Ok(*v),
        Some(Property::Int(v)) => Ok(f64::from(*v)),
        Some(Property::UInt(v)) => Ok(f64::from(*v)),
        other => other
            .and_then(Property::to_f32_lossy)
            .map(f64::from)
            .ok_or("Missing PLY coordinate"),
    };
    let p = glam::DVec3::new(axis("x")?, axis("y")?, axis("z")?);
    let [x, y, z] = (p - *origin.get_or_insert(p)).as_vec3().to_array();
    Ok(Mark {
        start: Vec3::new(coordinate(x)?, coordinate(y)?, coordinate(z)?),
        end: None,
        color: rgb(row),
    })
}
fn face(mesh: &mut Geometry, vertices: &[Mark], row: &DefaultElement) -> Result<(), String> {
    let indices = row
        .get("vertex_indices")
        .or_else(|| row.get("vertex_index"))
        .and_then(Property::to_u32_list)
        .filter(|v| (3..=4096).contains(&v.len()))
        .ok_or("Invalid PLY face indices")?;
    let vertex = |i: u32| vertices.get(i as usize).ok_or("Invalid PLY vertex index");
    let a = vertex(indices[0])?;
    let color = rgb(row);
    for pair in indices[1..].windows(2) {
        let b = vertex(pair[0])?;
        let c = vertex(pair[1])?;
        let tint = color
            .map(|[r, g, b]| [r as f32 / 255., g as f32 / 255., b as f32 / 255., 1.])
            .or_else(|| Some(average(a.color?, b.color?, c.color?)));
        mesh.face([a.start, b.start, c.start], tint)?;
    }
    Ok(())
}
fn average(a: [u8; 3], b: [u8; 3], c: [u8; 3]) -> [f32; 4] {
    let avg = |i: usize| (a[i] as f32 + b[i] as f32 + c[i] as f32) / (255. * 3.);
    [avg(0), avg(1), avg(2), 1.]
}

#[test]
fn doubles_are_centered_before_conversion() {
    let data = parse(b"ply\nformat ascii 1.0\nelement vertex 3\nproperty double x\nproperty double y\nproperty double z\nend_header\n4000000 0 0\n4000000.05 0 0\n4000000.10 0 0\n").unwrap();
    for (mark, x) in data.details.marks.iter().zip([0., 0.05, 0.1]) {
        assert!((mark.start.x - x).abs() < 1e-6);
    }
}
