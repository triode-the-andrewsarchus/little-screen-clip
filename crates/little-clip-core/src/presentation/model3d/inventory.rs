//! Stored geometry counts only. Never import the scene, open a referenced file,
//! tessellate surfaces, sample a point stream, or use a rendered approximation.
mod containers;
mod fbx;
mod gltf;
mod markup;
mod meshes;
mod splats;
pub use splats::{SplatStats, splat_stats};

use super::{ModelFormat as Format, SceneFormat as Scene, lidar, ply, printing};
use crate::{file_source::read_held_snapshot, zip_content};
use std::{
    fs::File,
    os::unix::fs::FileExt,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

const MAX_INDEX: usize = 4 << 20;
type Result<T> = std::result::Result<T, String>;

/// Counts of source declarations. Mesh instancing does not expand the totals.
/// A missing value means the source does not provide a usable count within budget.
#[derive(Default)]
pub struct Inventory {
    pub format: &'static str,
    pub version: String,
    pub objects: Option<u64>,
    pub build_items: Option<u64>,
    pub print_settings: Vec<(String, String)>,
    pub vertices: Option<u64>,
    pub faces: Option<u64>,
    pub triangles: Option<u64>,
    pub nodes: Option<u64>,
    pub textures: Option<u64>,
    pub texture_bytes: Option<u64>,
    pub dimensions: Option<[f64; 3]>,
    pub units: String,
    pub topology: &'static str,
    pub up: &'static str,
    pub handed: &'static str,
    pub rigged: Option<bool>,
    pub clips: Option<u64>,
    pub duration_ms: Option<u64>,
    pub morphs: Option<u64>,
    pub colors: Option<bool>,
    pub uv_sets: Option<u64>,
    pub tangents: Option<bool>,
    pub lod: Option<u64>,
    pub points: Option<u64>,
    pub crs: Option<String>,
    pub first_returns: Option<u64>,
    pub splat_packed: Option<bool>,
    pub sh_degree: Option<u8>,
    pub materials: Option<u64>,
    pub first_material: Option<Box<super::materials::Appearance>>,
    pub cameras: Option<u64>,
    pub images: Option<u64>,
    pub scans: Option<u64>,
    pub joints: Option<u64>,
}

/// Read declared counts from an admitted, rewound source. The path is only a format hint.
///
/// # Errors
/// Returns an error for malformed indexes, unsupported containers or cancellation.
pub fn inventory(path: &Path, file: &mut File, cancel: &AtomicBool) -> Result<Inventory> {
    let kind = Format::from_path(path).ok_or("Missing 3D source format")?;
    let mut info = Inventory {
        format: kind.badge_label(),
        ..Default::default()
    };
    let size = file.metadata().map_err(err)?.len();
    if cancel.load(Ordering::Relaxed) {
        return Err("Geometry inventory cancelled".into());
    }
    match kind {
        Format::Las | Format::Laz => lidar::describe(file, cancel, &mut info)?,
        Format::E57 => lidar::scan_counts(file, cancel, &mut info)?,
        Format::Colmap => colmap(path, file, size, &mut info)?,
        Format::Ply => polygon(file, size, &mut info)?,
        Format::Gltf | Format::Vrm => gltf::read(file, size, cancel, &mut info)?,
        Format::Obj | Format::Stl => meshes::lines(kind, file, size, cancel, &mut info)?,
        Format::ThreeMf
        | Format::Amf
        | Format::Urdf
        | Format::Sdf
        | Format::Scene(Scene::Collada | Scene::X3d) => {
            // A 3MF mesh can exceed the XML inventory budget while the separately
            // stored slicer profile is small and complete.
            if let Err(error) = markup::read(kind, file, size, &mut info)
                && info.print_settings.is_empty()
            {
                return Err(error);
            }
        }
        _ => containers::read(kind, file, size, cancel, &mut info)?,
    }
    Ok(info)
}

fn err(e: std::io::Error) -> String {
    e.to_string()
}

fn range(file: &File, offset: u64, len: usize) -> Result<Vec<u8>> {
    let mut bytes = vec![0; len];
    file.read_exact_at(&mut bytes, offset).map_err(err)?;
    Ok(bytes)
}

fn polygon(file: &File, size: u64, out: &mut Inventory) -> Result<()> {
    let data = range(file, 0, size.min(64 << 10) as usize)?;
    ply::inventory(&data, out)
}

fn colmap(path: &Path, file: &File, size: u64, out: &mut Inventory) -> Result<()> {
    if !lidar::colmap_input(path, file) {
        return Err("Unrecognized COLMAP table".into());
    }
    let (field, label) = match path.file_stem().and_then(|s| s.to_str()) {
        Some("cameras") => (&mut out.cameras, "cameras"),
        Some("images") => (&mut out.images, "images"),
        _ => (&mut out.points, "points"),
    };
    if path.extension().is_some_and(|s| s == "bin") {
        let mut header = [0; 8];
        file.read_exact_at(&mut header, 0).map_err(err)?;
        *field = Some(u64::from_le_bytes(header));
    } else {
        let head = range(file, 0, size.min(8192) as usize)?;
        *field = declared_count(&head, label);
        if field.is_none() && size <= MAX_INDEX as u64 {
            let data = if size == head.len() as u64 {
                head
            } else {
                range(file, 0, size as usize)?
            };
            *field = Some(colmap_rows(&data, label == "images"));
        }
    }
    Ok(())
}

fn declared_count(head: &[u8], label: &str) -> Option<u64> {
    // Only complete comment lines before the first record can declare totals.
    for line in head.split_inclusive(|b| *b == b'\n') {
        let line = std::str::from_utf8(line.strip_suffix(b"\n")?).ok()?.trim();
        if line.is_empty() {
            continue;
        }
        let comment = line.strip_prefix('#')?.trim();
        if let Some(rest) = comment.strip_prefix("Number of ")
            && let Some(count) = rest.strip_prefix(label).and_then(|s| s.strip_prefix(':'))
        {
            return count.split(',').next()?.trim().parse().ok();
        }
    }
    None
}

fn colmap_rows(data: &[u8], images: bool) -> u64 {
    let mut lines = data.split(|b| *b == b'\n');
    let mut count = 0;
    while let Some(line) = lines.next() {
        let row = line.trim_ascii();
        if !row.is_empty() && !row.starts_with(b"#") {
            count += 1;
            if images {
                // The next line belongs to this camera pose, even when empty.
                lines.next();
            }
        }
    }
    count
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> Inventory {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/models")
            .join(name);
        inventory(&path, &mut File::open(&path).unwrap(), &false.into()).unwrap()
    }

    #[test]
    fn colmap_counts_use_complete_headers_and_skip_image_observations() {
        let header =
            b"# Number of cameras: 11\n# Number of images: 6, mean observations per image: 14\r\n";
        assert_eq!(declared_count(header, "images"), Some(6));
        assert_eq!(declared_count(header, "points"), None);
        assert_eq!(declared_count(b"# Number of points: 9", "points"), None);
        assert_eq!(
            declared_count(b"1 camera\n# Number of images: 40\n", "images"),
            None
        );
        assert_eq!(colmap_rows(b"# images\npose\n\npose\n1 2 3\n", true), 2);
    }

    #[test]
    fn face_and_point_counts_are_not_interchangeable() {
        let ply = fixture("face.ply");
        assert_eq!(
            (ply.vertices, ply.faces, ply.points),
            (Some(4), Some(1), None)
        );
        let cloud = fixture("cloud.ply");
        assert_eq!((cloud.vertices, cloud.faces), (None, None));
        assert!(cloud.points.unwrap() > 0);
        let scan = fixture("atrium.e57");
        assert!(scan.scans.unwrap() > 0 && scan.points.unwrap() > 0);
        let las = fixture("survey.las");
        assert!(las.points.unwrap() > 0);
        assert_eq!(las.points, fixture("survey.laz").points);
        assert_eq!(fixture("colmap/cameras.txt").cameras, Some(1));
        assert_eq!(fixture("colmap/images.txt").images, Some(9));
    }

    #[test]
    fn read_mesh_declarations_without_importing_or_triangulating() {
        for name in [
            "beacon.3ds",
            "beacon.dae",
            "flange.3mf",
            "plate.amf",
            "static.vrm",
        ] {
            let info = fixture(name);
            assert!(info.vertices.is_some_and(|v| v > 0), "{name}");
            assert!(info.faces.is_some_and(|f| f > 0), "{name}");
        }
        for name in ["beacon.x3d", "beacon.wrl"] {
            assert_eq!(fixture(name).objects, Some(3));
        }
        for name in ["lantern.usda", "lantern.usdz", "lantern.usdc"] {
            assert!(!fixture(name).version.is_empty(), "{name}");
        }
    }

    #[test]
    fn shared_position_accessors_and_external_buffers_stay_unexpanded() {
        use std::{io::Seek, io::Write};
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(br#"{"asset":{"version":"2.0"},"buffers":[{"uri":"missing.bin"}],"accessors":[{"count":4},{"count":6}],"meshes":[{"primitives":[{"attributes":{"POSITION":0},"indices":1},{"attributes":{"POSITION":0},"mode":5}]}]}"#).unwrap();
        file.rewind().unwrap();
        let gltf = inventory(Path::new("model.gltf"), &mut file, &false.into()).unwrap();
        assert_eq!((gltf.vertices, gltf.faces), (Some(4), Some(4)));
        file.set_len(10 << 20).unwrap();
        let obj = inventory(Path::new("model.obj"), &mut file, &false.into()).unwrap();
        assert_eq!((obj.vertices, obj.faces), (None, None));
    }
}
