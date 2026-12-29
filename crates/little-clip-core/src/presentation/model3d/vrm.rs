//! VRM 0.x/1.x rest geometry. Read only embedded GLB data and passive metadata.
use super::{
    Details, Vec3,
    import::{Geometry, MAX_FACETS, MAX_VERTICES, Transform},
};
use serde_json::Value;

pub(super) fn parse(bytes: &[u8]) -> Result<Geometry, String> {
    let glb = gltf::binary::Glb::from_slice(bytes).map_err(|e| e.to_string())?;
    if glb.json.len() > 16 << 20 {
        return Err("Oversized VRM metadata".into());
    }
    let bin = glb.bin.ok_or("Missing VRM buffer")?;
    let json: Value = serde_json::from_slice(&glb.json).map_err(|e| e.to_string())?;
    let mut output = Geometry::default();
    metadata(&json, &mut output.details)?;
    let gltf = document(json)?;
    let mut remaining = MAX_VERTICES;
    let scene = gltf
        .default_scene()
        .or_else(|| gltf.scenes().next())
        .ok_or("Missing VRM scene")?;
    let mut seen = std::collections::HashSet::new();
    let mut queue: Vec<_> = scene
        .nodes()
        .map(|node| (node, Transform::IDENTITY))
        .collect();
    while let Some((node, parent)) = queue.pop() {
        if !seen.insert(node.index()) || seen.len() > 32_768 {
            return Err("Invalid VRM node hierarchy".into());
        }
        let matrix = node.transform().matrix();
        let transform = parent.compose(Transform(matrix.map(|[x, y, z, _]| Vec3::new(x, y, z))));
        queue.extend(node.children().map(|child| (child, transform)));
        if let Some(mesh) = node.mesh() {
            for primitive in mesh
                .primitives()
                .filter(|p| p.mode() == gltf::mesh::Mode::Triangles)
            {
                import_faces(&mut output, primitive, &bin, transform, &mut remaining)?;
            }
        }
    }
    Ok(output)
}

fn document(mut json: Value) -> Result<gltf::Document, String> {
    if let Some(required) = json
        .get_mut("extensionsRequired")
        .and_then(Value::as_array_mut)
    {
        required.retain(|k| {
            !matches!(
                k.as_str(),
                Some(
                    "VRMC_vrm"
                        | "VRM"
                        | "VRMC_materials_mtoon"
                        | "VRMC_springBone"
                        | "VRMC_node_constraint"
                )
            )
        });
    }
    let root: gltf::json::Root = serde_json::from_value(json).map_err(|e| e.to_string())?;
    // gltf-json validates POSITION bounds by indexing the accessor table first.
    for mesh in &root.meshes {
        for primitive in &mesh.primitives {
            if primitive
                .attributes
                .values()
                .any(|id| id.value() >= root.accessors.len())
            {
                return Err("Invalid VRM attribute reference".into());
            }
        }
    }
    gltf::Document::from_json(root).map_err(|e| e.to_string())
}

// The glTF reader assumes a nonempty, tightly typed range and computes its
// offsets unchecked. Sparse expression targets aren't needed for a rest pose.
fn validate(accessor: &gltf::Accessor<'_>, bytes: usize) -> Result<(), String> {
    let view = accessor.view().ok_or("Missing VRM view")?;
    let size = accessor.size();
    let stride = view.stride().unwrap_or(size);
    if accessor.sparse().is_some() || accessor.count() == 0 || !(size..=252).contains(&stride) {
        return Err("Unsupported VRM geometry accessor".into());
    }
    let span = (accessor.count() - 1)
        .checked_mul(stride)
        .and_then(|span| span.checked_add(size))
        .and_then(|span| accessor.offset().checked_add(span))
        .ok_or("Invalid VRM accessor length")?;
    if span > view.length()
        || view
            .offset()
            .checked_add(view.length())
            .is_none_or(|end| end > bytes)
    {
        return Err("VRM accessor outside its buffer".into());
    }
    Ok(())
}

fn import_faces(
    output: &mut Geometry,
    primitive: gltf::Primitive<'_>,
    bin: &[u8],
    transform: Transform,
    remaining: &mut usize,
) -> Result<(), String> {
    use gltf::accessor::{DataType, Dimensions};
    let reader = primitive.reader(|buffer| {
        (buffer.index() == 0 && matches!(buffer.source(), gltf::buffer::Source::Bin)).then_some(bin)
    });
    let positions = primitive
        .get(&gltf::Semantic::Positions)
        .ok_or("Missing VRM positions")?;
    validate(&positions, bin.len())?;
    if positions.data_type() != DataType::F32 || positions.dimensions() != Dimensions::Vec3 {
        return Err("Invalid VRM position type".into());
    }
    *remaining = remaining
        .checked_sub(positions.count())
        .ok_or("VRM vertex limit exceeded")?;
    let vertices: Vec<_> = reader
        .read_positions()
        .ok_or("Missing embedded VRM positions")?
        .map(|[x, y, z]| transform.point(Vec3::new(x, y, z)))
        .collect();
    let indices = indices(&primitive, bin, vertices.len())?;
    let color = primitive
        .material()
        .pbr_metallic_roughness()
        .base_color_factor();
    let vertex = |i: u32| {
        vertices
            .get(i as usize)
            .copied()
            .ok_or("Invalid VRM vertex index")
    };
    for &[a, b, c] in indices.as_chunks::<3>().0 {
        output.face([vertex(a)?, vertex(b)?, vertex(c)?], Some(color))?;
    }
    Ok(())
}

fn indices(primitive: &gltf::Primitive<'_>, bin: &[u8], count: usize) -> Result<Vec<u32>, String> {
    use gltf::accessor::{DataType, Dimensions};
    let indices: Vec<u32> = if let Some(accessor) = primitive.indices() {
        validate(&accessor, bin.len())?;
        if !matches!(
            accessor.data_type(),
            DataType::U8 | DataType::U16 | DataType::U32
        ) || accessor.dimensions() != Dimensions::Scalar
            || accessor.count() > MAX_FACETS * 3
        {
            return Err("Invalid VRM indices".into());
        }
        primitive
            .reader(|buffer| {
                (buffer.index() == 0 && matches!(buffer.source(), gltf::buffer::Source::Bin))
                    .then_some(bin)
            })
            .read_indices()
            .ok_or("Missing VRM indices")?
            .into_u32()
            .collect()
    } else {
        (0..count as u32).collect()
    };
    if !indices.len().is_multiple_of(3) {
        return Err("Incomplete VRM triangle".into());
    }
    Ok(indices)
}
fn metadata(json: &Value, details: &mut Details) -> Result<(), String> {
    let ext = &json["extensions"];
    let avatar = ext
        .get("VRMC_vrm")
        .or_else(|| ext.get("VRM"))
        .ok_or("Missing VRM avatar extension")?;
    let meta = &avatar["meta"];
    if !meta.is_object() {
        return Err("Missing VRM avatar metadata".into());
    }
    for (key, label) in [
        ("name", "Avatar"),
        ("title", "Avatar"),
        ("author", "Author"),
        ("version", "Version"),
        ("licenseName", "License"),
        ("licenseUrl", "License URL"),
        ("avatarPermission", "Usage"),
        ("commercialUsage", "Commercial use"),
    ] {
        if let Some(value) = meta[key].as_str() {
            details.add(label, value);
        }
    }
    if let Some(authors) = meta["authors"].as_array() {
        for name in authors.iter().take(12).filter_map(Value::as_str) {
            details.add("Author", name);
        }
    }
    let bones = &avatar["humanoid"]["humanBones"];
    details.add("Humanoid bones", count(bones).to_string());
    let expressions = &avatar["expressions"];
    let total = count(&expressions["preset"])
        + count(&expressions["custom"])
        + count(&avatar["blendShapeMaster"]["blendShapeGroups"]);
    details.add("Expressions", total.to_string());
    let springs = count(&ext["VRMC_springBone"]["springs"])
        + count(&avatar["secondaryAnimation"]["boneGroups"]);
    details.add("Spring groups", springs.to_string());
    details.add("Pose", "Static bind geometry");
    Ok(())
}
fn count(value: &Value) -> usize {
    match value {
        Value::Object(map) => map.len(),
        Value::Array(list) => list.len(),
        _ => 0,
    }
}
