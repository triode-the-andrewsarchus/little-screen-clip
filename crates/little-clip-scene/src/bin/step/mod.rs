//! Small solid STEP parts, in a disposable, resource-limited worker.
//! Only publish complete closed solids. Use the same binary STL reply as DRAW.
#![forbid(unsafe_code)]
use little_clip_core::model3d::{STEP_WORKER_INPUT, Vec3};
use std::io::{self, Read, Write};
use stl_io::{Normal, Triangle, Vertex};

pub(super) fn convert() -> Result<(), String> {
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take((STEP_WORKER_INPUT + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    write_mesh(&bytes, io::stdout().lock())
}

fn write_mesh(bytes: &[u8], mut output: impl Write) -> Result<(), String> {
    if bytes.len() > STEP_WORKER_INPUT {
        return Err("STEP part exceeds the native reader limit".into());
    }
    let options = stepmesh::Options {
        linear_deflection: 0.05,
        max_triangles: Some(super::scene::MAX_FACES),
        ..Default::default()
    };
    let part = stepmesh::read_step(bytes, &options).map_err(|e| e.to_string())?;
    let count = part.solids.iter().map(|s| s.triangles.len()).sum::<usize>();
    if !(1..=super::scene::MAX_FACES).contains(&count) {
        return Err("Invalid solid triangle count".into());
    }
    let mut triangles = Vec::with_capacity(count);
    for solid in part.solids {
        for face in solid.triangles {
            let [a, b, c] = face.map(|i| {
                let [x, y, z] = solid.positions[i as usize];
                Vec3::new(x as f32, y as f32, z as f32)
            });
            let n = (b - a).cross(c - a).normalize();
            triangles.push(Triangle {
                normal: Normal::new([n.x, n.y, n.z]),
                vertices: [a, b, c].map(|v| Vertex::new([v.x, v.y, v.z])),
            });
        }
    }
    stl_io::write_stl(&mut output, triangles.into_iter()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failed_step_imports_publish_no_partial_geometry() {
        let mut output = Vec::new();
        for source in [
            b"ISO-10303-21;HEADER;ENDSEC;DATA;".as_slice(),
            &vec![0; STEP_WORKER_INPUT + 1],
        ] {
            assert!(write_mesh(source, &mut output).is_err());
            assert!(output.is_empty());
        }
    }
}
