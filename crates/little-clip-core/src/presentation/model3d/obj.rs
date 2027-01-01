//! Read Wavefront meshes directly from bounded memory. Only the guarded
//! document directory may resolve mtllib directives, including on cache hits.
mod direct;
use super::{
    Dependencies, MODEL_CACHE, Model3d, ModelCacheIdentity, ModelFormat, Triangle,
    geometry_to_triangles,
    inputs::{MAX_RESOURCES, MAX_SOURCE},
    materials, pinned_revision,
};
use crate::kernel_interface::DocumentResources;
pub(super) use direct::indexed;
use std::{
    cell::Cell,
    collections::HashMap,
    io::ErrorKind,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

pub(super) fn current_identity(
    path: &Path,
    source: &super::FileRevision,
) -> Option<ModelCacheIdentity> {
    let identity = {
        let guard = MODEL_CACHE.lock().unwrap_or_else(|p| p.into_inner());
        let entry = guard.as_ref()?.entries.get(path)?;
        (&entry.identity.source == source).then(|| entry.identity.clone())?
    };
    let directory = DocumentResources::new(path).ok()?;
    for (name, stamp) in &identity.dependencies {
        match directory.pin(name) {
            Ok(file) if stamp.as_ref() == Some(&pinned_revision(&file)?) => {}
            Err(e) if stamp.is_none() && e.kind() == ErrorKind::NotFound => {}
            _ => return None,
        }
    }
    Some(identity)
}

pub(super) fn libraries(bytes: &[u8]) -> Result<Vec<PathBuf>, String> {
    if bytes.len() > MAX_SOURCE {
        return Err("OBJ exceeds the 512 MiB import limit".into());
    }
    let text = std::str::from_utf8(bytes).map_err(|e| e.to_string())?;
    let mut names = Vec::new();
    for line in text.split_inclusive('\n') {
        if line.len() > 1024 * 1024 {
            return Err("OBJ exceeds the material discovery read limit".into());
        }
        let line = line.trim_start();
        if line.starts_with("mtllib") && line.split_whitespace().next() == Some("mtllib") {
            add_library(&mut names, line[6..].trim())?;
        }
    }
    Ok(names)
}

fn add_library(names: &mut Vec<PathBuf>, name: &str) -> Result<(), String> {
    if names.len() >= MAX_RESOURCES {
        return Err("OBJ exceeds the 4096-material-reference limit".into());
    }
    names.push(
        DocumentResources::relative(name)
            .map_err(|e| e.to_string())?
            .to_owned(),
    );
    Ok(())
}

#[derive(Default)]
struct Libraries {
    order: Vec<PathBuf>,
    by_path: HashMap<PathBuf, Vec<materials::Material>>,
    colors: HashMap<String, [f32; 4]>,
    dependencies: Dependencies,
}

impl Libraries {
    fn open(path: &Path, order: Vec<PathBuf>) -> Result<Self, String> {
        let directory = DocumentResources::new(path).map_err(|e| e.to_string())?;
        let mut result = Self::default();
        let mut remaining = 64 << 20;
        for name in &order {
            if !result.by_path.contains_key(name) {
                let (data, revision) = read_library(&directory, name)?;
                result.dependencies.push((name.clone(), revision));
                result.by_path.insert(name.clone(), data);
            }
            for material in &result.by_path[name] {
                // Bound expanded material names, even for thousands of repeated declarations.
                remaining = usize::checked_sub(
                    remaining,
                    size_of::<tobj::Material>() + material.name.len(),
                )
                .ok_or("OBJ exceeds the expanded material budget")?;
                result.colors.insert(material.name.clone(), material.rgba());
            }
        }
        result.order = order;
        Ok(result)
    }

    // tobj requests libraries in declaration order. Its filename tokenizer
    // treats tabs and leading spaces differently. Never open its path argument.
    fn declared(&self, index: usize) -> tobj::MTLLoadResult {
        let name = self
            .order
            .get(index)
            .ok_or(tobj::LoadError::OpenFileFailed)?;
        let names = self.by_path[name].iter().map(|m| &m.name);
        let materials = names
            .clone()
            .map(|name| tobj::Material {
                name: name.clone(),
                ..Default::default()
            })
            .collect();
        let by_name = names
            .cloned()
            .enumerate()
            .map(|(i, name)| (name, i))
            .collect();
        Ok((materials, by_name))
    }
}

fn read_library(
    directory: &DocumentResources,
    name: &Path,
) -> Result<(Vec<materials::Material>, Option<super::FileRevision>), String> {
    let file = match directory.open(name) {
        Ok(file) => file,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok((Vec::new(), None)),
        Err(e) => return Err(e.to_string()),
    };
    let stamp = pinned_revision(&file).ok_or("Invalid OBJ material resource")?;
    if stamp.len > MAX_SOURCE as u64 {
        return Err("Model resource exceeds the 512 MiB import limit".into());
    }
    // Bad or unsupported material libraries leave the geometry visible.
    let colors = materials::parse(&file)
        .unwrap_or_default()
        .into_iter()
        .map(|m| materials::convert(m, None))
        .collect();
    if pinned_revision(&file).as_ref() != Some(&stamp) {
        return Err("OBJ material changed during import".into());
    }
    Ok((colors, Some(stamp)))
}

pub(super) fn parse(
    bytes: &[u8],
    path: Option<&Path>,
    name: String,
    token: &AtomicBool,
) -> Result<(Model3d, Dependencies), String> {
    let direct = if (128 << 10..=96 << 20).contains(&bytes.len()) {
        direct::Source::read(bytes, token)
    } else {
        None
    };
    let order = match &direct {
        Some(source) => source.libraries()?,
        None => libraries(bytes)?,
    };
    // A byte-only import has no authority to open siblings in a temporary directory.
    let resources = match path {
        Some(path) => Libraries::open(path, order)?,
        None => Libraries::default(),
    };
    if token.load(Ordering::Relaxed) {
        return Err("Model loading cancelled".into());
    }
    let triangles = match direct.and_then(|source| source.triangles(&resources, token)) {
        Some(triangles) => triangles,
        None if token.load(Ordering::Relaxed) => return Err("Model loading cancelled".into()),
        None => decode(bytes, &resources)?,
    };
    let model = Model3d::build_mesh(name, ModelFormat::Obj, triangles)?;
    Ok((model, resources.dependencies))
}

fn decode(mut bytes: &[u8], resources: &Libraries) -> Result<Vec<Triangle>, String> {
    let next = Cell::new(0);
    let options = tobj::LoadOptions {
        triangulate: true,
        single_index: true,
        ..Default::default()
    };
    let (models, materials) = tobj::load_obj_buf(&mut bytes, &options, |_| {
        let index = next.get();
        next.set(index + 1);
        resources.declared(index)
    })
    .map_err(|e| format!("Failed to parse OBJ file: {e}"))?;
    let materials = materials.unwrap_or_default();
    let mut triangles = Vec::new();
    for model in models {
        let mesh = model.mesh;
        let color = mesh
            .material_id
            .and_then(|i| materials.get(i))
            .and_then(|m| resources.colors.get(&m.name))
            .copied();
        let mut geometry = scenix_mesh::Geometry {
            positions: mesh
                .positions
                .as_chunks::<3>()
                .0
                .iter()
                .map(|&[x, y, z]| scenix_math::Vec3::new(x, y, z))
                .collect(),
            normals: mesh
                .normals
                .as_chunks::<3>()
                .0
                .iter()
                .map(|&[x, y, z]| scenix_math::Vec3::new(x, y, z).normalize())
                .collect(),
            uvs: mesh
                .texcoords
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&[u, v]| scenix_math::Vec2::new(u, v))
                .collect(),
            indices: mesh.indices,
            ..Default::default()
        };
        geometry
            .validate()
            .map_err(|e| format!("Invalid OBJ geometry: {e:?}"))?;
        if geometry.normals.is_empty() {
            geometry.compute_normals();
        }
        triangles.extend(geometry_to_triangles(&geometry, color));
    }
    Ok(triangles)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, sync::Arc};

    const FACE: &str = "v 0 0 0\nv 1 0 0\nv 0 1 0\nusemtl Red\nf 1 2 3\n";

    #[test]
    fn obj_resources_stay_pinned_and_missing_materials_remain_optional() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("mesh.obj");
        let library = temp.path().join("colors with spaces.mtl");
        let text = format!("  mtllib\tcolors with spaces.mtl\r\n{FACE}");
        fs::write(&path, &text).unwrap();
        let missing = Model3d::load_cached(&path).unwrap();
        assert_eq!(missing.triangles[0].color, None);
        assert!(Arc::ptr_eq(&missing, &Model3d::load_cached(&path).unwrap()));
        fs::write(&library, "newmtl Red\nKd 1 0 0\n").unwrap();
        let red = Model3d::load_cached(&path).unwrap();
        assert_eq!(red.triangles[0].color, Some([1., 0., 0., 1.]));
        assert!(!Arc::ptr_eq(&missing, &red));
        let input = Libraries::open(&path, libraries(text.as_bytes()).unwrap()).unwrap();
        fs::rename(&library, temp.path().join("original.mtl")).unwrap();
        std::os::unix::fs::symlink("/dev/null", &library).unwrap();
        let mesh = decode(text.as_bytes(), &input).unwrap();
        assert_eq!(mesh.len(), 1);
        assert_eq!(mesh[0].color, red.triangles[0].color);
        assert!(Model3d::load_cached(&path).is_err());
        fs::remove_file(&library).unwrap();
        assert_eq!(
            Model3d::load_cached(&path).unwrap().triangles[0].color,
            None
        );
    }

    #[test]
    fn obj_material_name_overrides_follow_original_library_order() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("mesh.obj");
        fs::write(temp.path().join("first.mtl"), "newmtl Red\nKd 1 0 0\n").unwrap();
        fs::write(temp.path().join("second.mtl"), "newmtl Red\nKd 0 1 0\n").unwrap();
        fs::write(
            &path,
            format!("mtllib first.mtl\nmtllib second.mtl\nmtllib first.mtl\n{FACE}"),
        )
        .unwrap();
        let red = Model3d::load_cached(&path).unwrap();
        assert_eq!(red.triangles[0].color, Some([1., 0., 0., 1.]));
        let next = temp.path().join("updated");
        fs::write(&next, "newmtl Red\nKd 0 0 1\n").unwrap();
        fs::rename(next, temp.path().join("first.mtl")).unwrap();
        assert_eq!(
            Model3d::load_cached(&path).unwrap().triangles[0].color,
            Some([0., 0., 1., 1.])
        );
    }

    #[test]
    fn obj_bytes_preserve_name_and_have_no_resource_directory() {
        let text = format!("mtllib colors.mtl\n{FACE}");
        let model = Model3d::load_bytes(text.as_bytes(), "obj", "named".into()).unwrap();
        assert_eq!(model.name, "named");
        assert_eq!(model.triangles[0].color, None);
        assert!(Model3d::load_bytes(b"mtllib ../unsafe\n", "obj", "named".into()).is_err());
    }
}

#[cfg(test)]
mod direct_tests {
    use super::*;

    const HEAD: &str = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nvn 0 0 -1\nvn 0 1 0\n";
    const QUAD: &str = "f 1//1 2//1 3//1 4//1\n";

    #[test]
    fn direct_reader_matches_reference_across_blocks_and_material_changes() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("mesh.obj");
        std::fs::write(
            directory.path().join("palette one.mtl"),
            "newmtl red\nKd 1 0 0\nnewmtl green\nKd 0 1 0\n",
        )
        .unwrap();
        let text = format!(
            "mtllib palette one.mtl\n{HEAD}usemtl red\no first\n{}g second\nusemtl green\n{}f 3//2 2//1 2//1",
            QUAD.repeat(18000),
            "f 1//1 2//1 3//2\r\n".repeat(20000)
        );
        let input = text.as_bytes();
        let token = AtomicBool::new(false);
        let data = direct::Source::read(input, &token).unwrap();
        let names = data.libraries().unwrap();
        assert_eq!(names, libraries(input).unwrap());
        let resources = Libraries::open(&path, names).unwrap();
        let expected = decode(input, &resources).unwrap();
        assert_eq!(expected.len(), 56001);
        let actual = data.triangles(&resources, &token).unwrap();
        assert!(actual == expected);
        assert_eq!(actual[35999].color, Some([1., 0., 0., 1.]));
        assert_eq!(actual[36000].color, Some([0., 1., 0., 1.]));
        token.store(true, Ordering::Relaxed);
        assert!(data.triangles(&resources, &token).is_none());
        assert!(direct::Source::read(input, &token).is_none());
    }

    #[test]
    fn direct_reader_validates_indices_and_defers_other_syntax() {
        let token = AtomicBool::new(false);
        let resources = Libraries::default();
        let direct = |text: &str| {
            direct::Source::read(text.as_bytes(), &token)?.triangles(&resources, &token)
        };
        let uv = format!("{HEAD}vt 0 0\nvt 1 0\nvt 1 1\nf 1/1/1 2/2/2 3/3/1");
        assert_eq!(
            direct(&uv).unwrap(),
            decode(uv.as_bytes(), &resources).unwrap()
        );
        for face in [
            "1//1 0//1 3//1",
            "1//1 2//9 3//1",
            "9//1 2//1 3//1",
            "1/9/1 2/1/1 3/1/1",
            "1//1 2//1",
            "1 2 3",
            "-5//1 -2//1 -1//1",
            "1//1 2//1 3//1 4//1 1//-3",
            "-2147483648//1 -2//1 -1//1",
            "1//1 2//1 3//1 4//1 1//0",
        ] {
            assert!(direct(&format!("{HEAD}f {face}")).is_none(), "{face}");
        }
        let relative = format!("{HEAD}{}f -3//1 -2//1 -1//1", QUAD.repeat(7000));
        assert!(direct(&relative).is_some());
        let (model, _) = parse(relative.as_bytes(), None, "relative".into(), &token).unwrap();
        assert!(model.triangles == decode(relative.as_bytes(), &resources).unwrap());
    }

    #[test]
    fn relative_indices_use_declarations_at_each_polygon_across_blocks() {
        let token = AtomicBool::new(false);
        let resources = Libraries::default();
        let mut text = format!("{HEAD}vt 1 0\nvt 0 1\n");
        for i in 0..4000 {
            // Vary the declarations inside each block. Interleaving a new
            // position, UV and normal shifts all three reference points.
            text.push_str(&format!(
                "  v {} 2 3\r\n\tvt 1 1\nvn 1 0 0\nf -5/-1/-2 2/1/-1 -3/-2/2 -2/-3/-3 -1/2/1\n",
                i + 2
            ));
        }
        let plain = "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nv 0 2 1\nf -5 2 -3 4 -1";
        for input in [text.as_bytes(), plain.as_bytes()] {
            let data = direct::Source::read(input, &token).unwrap();
            let actual = data.triangles(&resources, &token).unwrap();
            assert!(actual == decode(input, &resources).unwrap());
        }
        // A later declaration cannot make an earlier negative index legal.
        let late = format!("{HEAD}f -5//1 -3//1 -2//1\nv 0 2 1\n");
        assert!(direct::Source::read(late.as_bytes(), &token).is_none());
    }

    #[test]
    fn direct_reader_checks_all_corner_domains_before_expansion() {
        let token = AtomicBool::new(false);
        let prefix = format!("{HEAD}vt 1 1\n{}", "f 1/1/1 2/1/1 3/1/2\n".repeat(9000));
        let gap = "# no declarations\n".repeat(8000);
        for tail in [
            "f 1 2 3",
            "f 1//1 2//1 3//1",
            "f 1/1 2/1 3/1",
            "f 1/1/1 2/1/1 3/1/2 4/2/2",
            "f 1/1/1 2/1/1 3/1/4294967295",
            "f 1/1/1 2/1/1 3/1/",
            "f 1/1/1 2/1/1 3/1/2/",
        ] {
            let input = format!("{prefix}{gap}{tail}");
            assert!(
                direct::Source::read(input.as_bytes(), &token).is_none(),
                "{tail}"
            );
        }
        let input = format!("{prefix}{gap}usemtl red\nusemtl green\nf 1/1/1 2/1/1 3/1/2 4/1/1");
        let resources = Libraries::default();
        let data = direct::Source::read(input.as_bytes(), &token).unwrap();
        let mesh = data.triangles(&resources, &token).unwrap();
        assert!(mesh == decode(input.as_bytes(), &resources).unwrap());
    }

    #[test]
    fn generated_normals_follow_objects_materials_and_uv_seams() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("part.obj");
        let mtl = PathBuf::from("part.mtl");
        std::fs::write(
            dir.path().join(&mtl),
            "newmtl red\nKd 1 0 0\nnewmtl green\nKd 0 1 0\n",
        )
        .unwrap();
        let resources = Libraries::open(&path, vec![mtl]).unwrap();
        let head = "mtllib part.mtl\nv 0 0 0\nv 1 0 0\nv 0 1 0\nv 0 0 1\nv 2 1 0\n";
        // Degenerate faces pick up the first corner's generated vertex normal.
        // This exposes accidental smoothing across a seam or between objects.
        let plain = "f 1 2 3\nf 1 1 2\nf 4 2 1 5\n";
        let sample = format!(
            "{head}o part\nusemtl red\n{}usemtl red\nf 1 1 1\ng rim\nf 1 4 2\nf 1 1 2\nusemtl green\nf 1 2 3\nf 1 1 2\nusemtl unknown\nf 1 4 3\nf 1 1 2\n",
            plain.repeat(11_000)
        );
        let seam = format!(
            "{head}vt 0 0\nvt 1 0\nvt 1 1\nvt 0 1\nf 1/1 2/2 3/3\nf 1/4 4/2 3/3\nf 1/4 1/4 3/3\nf 1/1 1/1 2/2\n"
        );
        let mut fan = format!("{head}{}", "vt 1 1\n".repeat(64));
        for i in (1..=64).chain((1..=64).rev()) {
            let end = if i % 2 == 0 { 3 } else { 4 };
            fan.push_str(&format!("f 1/{i} 2/1 {end}/1\nf 1/{i} 1/{i} 2/1\n"));
        }
        for input in [sample.as_bytes(), seam.as_bytes(), fan.as_bytes()] {
            let token = AtomicBool::new(false);
            let direct = direct::Source::read(input, &token).unwrap();
            let actual = direct.triangles(&resources, &token).unwrap();
            assert_eq!(actual, decode(input, &resources).unwrap());
            assert!(direct.triangles(&resources, &true.into()).is_none());
        }
    }

    #[test]
    fn generated_normals_reject_bad_corner_indices_and_unsupported_faces() {
        let token = AtomicBool::new(false);
        for face in [
            "0 2 3",
            "1 2 4",
            "-4 2 3",
            "1 2 3 1 -4",
            "1/-2 2/1 3/1",
            "1 2",
            "1/1 2/1 3/2",
            "1/1 2 3/1",
            "1//1 2//1 3//1",
        ] {
            let uv = if face.contains('/') { "vt 0 0\n" } else { "" };
            let data = format!("v 0 0 0\nv 1 0 0\nv 0 1 0\n{uv}f {face}");
            let direct = direct::Source::read(data.as_bytes(), &token);
            assert!(
                direct
                    .and_then(|d| d.triangles(&Libraries::default(), &token))
                    .is_none(),
                "{face}"
            );
        }
    }

    #[test]
    fn direct_reader_cannot_bypass_material_confinement() {
        let text = format!("{HEAD}mtllib ../outside.mtl\n{}", QUAD.repeat(7000));
        let error = Model3d::load_bytes(text.as_bytes(), "obj", "guard".into()).unwrap_err();
        assert!(error.contains("document directory"));
    }
}
