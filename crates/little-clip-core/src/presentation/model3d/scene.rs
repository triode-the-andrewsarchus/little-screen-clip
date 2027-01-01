//! Static scenes imported in a disposable, offline namespace. Only the source
//! and explicitly referenced, individually admitted local maps are exposed.
use super::{import::Geometry, inputs, pinned_revision};
use crate::CommandRequest;
use regex::bytes::Regex;
use rustix::process::Resource;
use std::{
    collections::HashSet,
    fs::File,
    ops::Range,
    path::Path,
    sync::{
        LazyLock,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub(super) const INPUT: usize = 96 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum SceneFormat {
    Ifc,
    Collada,
    ThreeDs,
    X3d,
    Vrml,
    Usd,
    Usda,
    Usdc,
    Usdz,
    IfcZip,
    Rhino,
    SolidPart,
    SolidAssembly,
    Dgn,
    Jt,
    Blend,
}

impl SceneFormat {
    pub(super) fn badge(self) -> &'static str {
        match self {
            Self::Blend => "BLEND",
            Self::Dgn => "DGN",
            Self::Jt => "JT",
            Self::Ifc => "IFC",
            Self::IfcZip => "IFCZIP",
            Self::Rhino => "3DM",
            Self::SolidPart => "SLDPRT",
            Self::SolidAssembly => "SLDASM · cached parts",
            Self::Collada => "DAE",
            Self::ThreeDs => "3DS",
            Self::X3d => "X3D",
            Self::Vrml => "WRL",
            Self::Usd => "USD",
            Self::Usda => "USDA",
            Self::Usdc => "USDC",
            Self::Usdz => "USDZ",
        }
    }
    /// Validate converter-specific signatures before starting a helper.
    fn input(self, bytes: Vec<u8>, token: &AtomicBool) -> Result<(Vec<u8>, Self), String> {
        if bytes.is_empty() || bytes.len() > INPUT {
            return Err("Expected a nonempty scene up to 96 MiB".into());
        }
        const JT: &[&[u8]] = &[b"Version 9.5 ", b"Version 10.0 ", b"Version 10.3 "];
        match self {
            Self::Blend => crate::blend_image::scene_input(bytes, INPUT, token)
                .map(|bytes| (bytes, self))
                .map_err(|e| e.to_string()),
            Self::IfcZip => Ok((super::cad::unpack(&bytes, &["ifc"], INPUT)?, Self::Ifc)),
            Self::Dgn if !matches!(bytes.as_slice(), [0x08 | 0xc8, 0x09, 0xfe, 0x02, ..]) => {
                Err("Only MicroStation V7 DGN drawings are supported".into())
            }
            Self::Jt if !JT.iter().any(|prefix| bytes.starts_with(prefix)) => {
                Err("Only JT 9.5, 10.0 and 10.3 display meshes are supported".into())
            }
            _ => Ok((bytes, self)),
        }
    }

    fn decoder(self, request: CommandRequest) -> CommandRequest {
        let extension = match self {
            SceneFormat::SolidAssembly => "sldasm".to_owned(),
            _ => self.badge().to_ascii_lowercase(),
        };
        let path = format!("/asset/__preview__.{extension}");
        let request = request.args(["--ro-bind-data", "0", &path, "--chdir", "/asset"]);
        if (self.is_usd()
            || matches!(
                self,
                Self::Ifc | Self::Collada | Self::ThreeDs | Self::X3d | Self::Blend
            ))
            && let Some(worker) = super::model_worker("clip-scene-worker")
        {
            let request = request.arg("--ro-bind").arg(worker).arg("/scene").args([
                "--ro-bind",
                "/usr/bin/sh",
                "/shell",
                "--setenv",
                "RAYON_NUM_THREADS",
                "1",
                "--",
                "/shell",
                "-c",
                if self.is_usd() { USD } else { ASSIMP },
                "scene",
                &path,
            ]);
            return if self == Self::Ifc || self.is_usd() {
                request.arg(include_str!("scene.py"))
            } else {
                request
            };
        }
        let reader = if self == Self::Dgn {
            include_str!("dgn.py")
        } else {
            include_str!("scene.py")
        };
        request.args(["--", "/usr/bin/python3", "-IB", "-c", reader, &path])
    }

    pub(super) fn is_usd(self) -> bool {
        matches!(self, Self::Usd | Self::Usda | Self::Usdc | Self::Usdz)
    }
}

// Both commands run under the original sandbox, deadline and resource limits.
// $1 is a fixed /asset path. Only IFC supplies $2, the bundled specialist.
// A signal, malformed export or worker failure must not start a second reader.
const ASSIMP: &str = r#"
if /usr/bin/assimp export "$1" /tmp/converted.json -fassjson -tri >/dev/null; then
    /scene --assimp-v1 "$1" < /tmp/converted.json
    rc=$?
    [ "$rc" -eq 3 ] || exit "$rc"
else
    rc=$?
    [ "$rc" -lt 128 ] || exit "$rc"
fi
[ "$1" = /asset/__preview__.ifc ] || exit "$rc"
exec /usr/bin/python3 -IB -c "$2" "$1" --ifc-only
"#;

// Keep composition and uncommon USD features in the reference importer.
// Only the worker's explicit decline authorizes a second reader. Neither
// malformed geometry nor a crashed or cancelled import gets a fresh budget.
const USD: &str = r#"
/scene --usd-v1 "$1"
rc=$?
[ "$rc" -eq 3 ] || exit "$rc"
exec /usr/bin/python3 -IB -c "$2" "$1"
"#;

/// Optional diffuse atlas for the studio. Compact strips use the centroid
/// colors baked into the triangles by the same conversion.
#[derive(Clone, Debug)]
pub struct Atlas {
    pub rgba: Vec<u8>,
    pub uv: Vec<[[f32; 2]; 3]>,
}

impl Atlas {
    pub const EDGE: usize = 1024;
}

/// Contiguous scene subsets allow selection without reloading a large model.
#[derive(Debug, Clone, Default)]
pub struct Scene {
    pub groups: Vec<(String, Range<usize>)>,
    pub atlas: Option<Atlas>,
}

impl Scene {
    pub(super) fn retained_bytes(&self) -> usize {
        self.groups.capacity() * size_of::<(String, Range<usize>)>()
            + self.groups.iter().map(|(n, _)| n.capacity()).sum::<usize>()
            + self
                .atlas
                .as_ref()
                .map_or(0, |a| a.rgba.capacity() + a.uv.capacity() * 24)
    }
}

pub(super) fn load(
    name: String,
    bytes: Vec<u8>,
    format: SceneFormat,
    open: impl FnMut(&str) -> Option<File>,
    token: &AtomicBool,
) -> Result<super::Model3d, String> {
    let model_format = super::ModelFormat::Scene(format);
    let (bytes, format) = format.input(bytes, token)?;
    if rustix::process::geteuid().is_root() {
        return Err("Scene previews require an unprivileged session".into());
    }
    let names = resources(&bytes, format);
    // Bypass sharing even for a missing map. It may appear between requests,
    // or the same scene bytes may resolve different assets in another directory.
    if names.is_empty() {
        return super::Model3d::convert_standalone(name, bytes, model_format, token, |bytes| {
            convert(bytes, format, names, open, token)
        });
    }
    convert(bytes, format, names, open, token)?.mesh(name, model_format)
}

fn convert(
    bytes: Vec<u8>,
    format: SceneFormat,
    names: Vec<String>,
    mut open: impl FnMut(&str) -> Option<File>,
    token: &AtomicBool,
) -> Result<Geometry, String> {
    let mut request = sandbox(format);
    let mut pinned = Vec::new();
    let mut remaining = 48 << 20;
    for name in names {
        if token.load(Ordering::Relaxed) {
            return Err("Scene loading cancelled".into());
        }
        let Some(file) = open(&name) else { continue };
        let Some(revision) = pinned_revision(&file) else {
            continue;
        };
        if revision.len > (16 << 20) || revision.len > remaining {
            continue;
        }
        remaining -= revision.len;
        let (cmd, fd) = request.inherit_handle(&file).map_err(|e| e.to_string())?;
        request = cmd
            .arg("--ro-bind-fd")
            .arg(fd.to_string())
            .arg(format!("/asset/{name}"));
        pinned.push((file, revision));
    }
    let output = format
        .decoder(request)
        .stdin_bytes(bytes)
        .run_cancellable(token)
        .map_err(|e| format!("Isolated scene preview requires bubblewrap ({e})"))?;
    if pinned
        .iter()
        .any(|(file, rev)| pinned_revision(file).as_ref() != Some(rev))
    {
        return Err("Scene map changed during import".into());
    }
    if !output.status.success() || output.stdout_truncated {
        return Err(format!(
            "{} scene conversion failed. {}",
            format.badge(),
            output.stderr_lossy().trim()
        ));
    }
    if format == SceneFormat::Dgn {
        let mut drawing = super::dxf::parse(&output.stdout)?;
        drawing
            .details
            .add("Import", "MicroStation V7 · GDAL wireframe");
        return Ok(drawing);
    }
    decode(&output.stdout, token)
}

// Only small sources are worth reading again on cache hits. The offline
// importer sees just the resources selected by this same scan. Even a missing
// reference disables reuse, since a companion could be added at any time.
pub(super) fn check_standalone(ext: &str, input: &mut File, len: u64) -> Option<()> {
    const LIMIT: usize = 2 << 20;
    let super::ModelFormat::Scene(format) = super::ModelFormat::from_extension(ext)? else {
        return None;
    };
    if len > LIMIT as u64 {
        return None;
    }
    let bytes = inputs::bounded(input, LIMIT).ok()?;
    resources(&bytes, format).is_empty().then_some(())
}

fn resources(bytes: &[u8], format: SceneFormat) -> Vec<String> {
    static THREE_DS: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i-u)\x00\xa3....([^\x00]{1,255})\x00").unwrap());
    static URL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r#"(?i-u)\burl\s*=?[\s\["']{0,16}([^\x00"'<>]{1,512})["']"#).unwrap()
    });
    static INIT_FROM: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i-u)<init_from>\s*([^<]{1,512})</init_from>").unwrap());
    static LAYER: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?-u)@([^@\r\n]{1,512})@").unwrap());
    let pattern = match format {
        SceneFormat::ThreeDs => &THREE_DS,
        SceneFormat::X3d | SceneFormat::Vrml => &URL,
        SceneFormat::Collada => &INIT_FROM,
        SceneFormat::Usd | SceneFormat::Usda if bytes.starts_with(b"#usda") => &LAYER,
        _ => return vec![],
    };
    let mut seen = HashSet::new();
    pattern
        .captures_iter(bytes)
        .take(128)
        .filter_map(|captures| resource_name(&captures[1], format))
        .filter(|name| seen.insert(name.clone()))
        .take(16)
        .collect()
}

fn resource_name(value: &[u8], format: SceneFormat) -> Option<String> {
    let raw = std::str::from_utf8(value).ok()?.trim();
    let path = inputs::resource_path(raw).ok()?;
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    let layer = format.is_usd() && matches!(ext.as_str(), "usd" | "usda" | "usdc" | "usdz");
    let image = matches!(
        ext.as_str(),
        "png" | "jpg" | "jpeg" | "bmp" | "tga" | "webp"
    );
    let name = path
        .components()
        .filter(|c| !matches!(c, std::path::Component::CurDir))
        .collect::<std::path::PathBuf>();
    let name = name.to_str()?.to_owned();
    ((image || layer) && !name.starts_with("__preview__.usd")).then_some(name)
}

fn sandbox(format: SceneFormat) -> CommandRequest {
    let mut request = CommandRequest::helper("/usr/bin/bwrap")
        .preview_worker()
        .current_dir("/")
        .resource_limit(Resource::Cpu, 14)
        .resource_limit(Resource::As, 3 << 30)
        .resource_limit(Resource::Fsize, 96 << 20)
        .resource_limit(Resource::Core, 0)
        .timeout(Duration::from_secs(20))
        .max_output_bytes(76 << 20)
        .max_stderr_bytes(2048)
        .args([
            "--die-with-parent",
            "--unshare-user",
            "--unshare-all",
            "--disable-userns",
            "--cap-drop",
            "ALL",
            "--clearenv",
            "--dev",
            "/dev",
            "--dir",
            "/asset",
            "--size",
            "104857600",
            "--tmpfs",
            "/tmp",
            "--setenv",
            "HOME",
            "/tmp",
            "--setenv",
            "LC_ALL",
            "C.UTF-8",
            "--setenv",
            "PXR_WORK_THREAD_LIMIT",
            "1",
            "--setenv",
            "OPENBLAS_NUM_THREADS",
            "1",
            "--setenv",
            "OMP_NUM_THREADS",
            "1",
            "--setenv",
            "VTK_SMP_MAX_THREADS",
            "1",
        ]);
    for dir in [
        "/usr/lib",
        "/usr/lib64",
        "/lib",
        "/lib64",
        "/usr/bin/python3",
        "/etc/ld.so.cache",
    ] {
        request = request.args(["--ro-bind-try", dir, dir]);
    }
    let dedicated_reader = matches!(
        format,
        SceneFormat::Rhino | SceneFormat::SolidPart | SceneFormat::SolidAssembly | SceneFormat::Dgn
    );
    if (dedicated_reader || matches!(format, SceneFormat::Ifc | SceneFormat::Jt))
        && let Some(dir) = crate::process::build_resource("cad-tools/packages")
    {
        request = request.arg("--ro-bind").arg(dir).arg("/cad-packages");
    }
    if !dedicated_reader && !format.is_usd() && format != SceneFormat::Vrml {
        request = request.args(["--ro-bind-try", "/usr/bin/assimp", "/usr/bin/assimp"]);
    }
    if format.is_usd() && Path::new("/usr/lib/libjemalloc.so.2").is_file() {
        request = request.args(["--setenv", "LD_PRELOAD", "/usr/lib/libjemalloc.so.2"]);
    }
    if let Some(dir) = crate::process::python_packages() {
        request = request.arg("--ro-bind").arg(dir).arg("/packages");
    }
    request
}

#[derive(serde::Deserialize)]
struct Header {
    properties: Vec<(String, String)>,
    count: usize,
    groups: Vec<(String, usize, usize)>,
    textured: bool,
}

fn floats<const N: usize>(bytes: &[u8]) -> [f32; N] {
    let parts = bytes.as_chunks::<4>().0;
    std::array::from_fn(|i| f32::from_le_bytes(parts[i]))
}

fn decode(bytes: &[u8], token: &AtomicBool) -> Result<Geometry, String> {
    let end = bytes
        .iter()
        .take(128 << 10)
        .position(|&b| b == b'\n')
        .ok_or("Missing scene metadata")?;
    let header: Header = serde_json::from_slice(&bytes[..end]).map_err(|e| e.to_string())?;
    if !(1..=super::import::MAX_FACETS).contains(&header.count) || header.groups.len() > 512 {
        return Err("Invalid scene size".into());
    }
    let mut scene = Scene::default();
    let mut data = Geometry::default();
    for (label, value) in header.properties {
        data.details.add(&label, value);
    }
    for (name, start, end) in header.groups {
        if start >= end || end > header.count {
            return Err("Invalid scene group".into());
        }
        scene.groups.push((name, start..end));
    }
    let (faces, maps) = bytes[end + 1..]
        .split_at_checked(header.count * 48)
        .ok_or("Truncated scene geometry")?;
    read_faces(&mut data, faces, token)?;
    if header.textured {
        scene.atlas = Some(read_maps(maps, header.count)?);
    } else if !maps.is_empty() {
        return Err("Unexpected scene payload".into());
    }
    data.details.scene = Some(Box::new(scene));
    Ok(data)
}

fn read_faces(data: &mut Geometry, faces: &[u8], token: &AtomicBool) -> Result<(), String> {
    data.triangles.reserve(faces.len() / 48);
    for face in faces.as_chunks::<48>().0 {
        if token.load(Ordering::Relaxed) {
            return Err("Scene loading cancelled".into());
        }
        let [ax, ay, az, bx, by, bz, cx, cy, cz, r, g, b] = floats(face);
        let color = [r, g, b, 1.];
        if !color.iter().all(|v| (0.0..=1.).contains(v)) {
            return Err("Invalid scene color".into());
        }
        use super::Vec3;
        data.face(
            [
                Vec3::new(ax, ay, az),
                Vec3::new(bx, by, bz),
                Vec3::new(cx, cy, cz),
            ],
            Some(color),
        )?;
    }
    Ok(())
}

fn read_maps(maps: &[u8], count: usize) -> Result<Atlas, String> {
    let (rgba, coords) = maps
        .split_at_checked(Atlas::EDGE * Atlas::EDGE * 4)
        .ok_or("Missing scene atlas")?;
    if coords.len() != count * 24 {
        return Err("Incomplete scene UV map".into());
    }
    let mut uv = Vec::with_capacity(count);
    for face in coords.as_chunks::<24>().0 {
        let points: [f32; 6] = floats(face);
        if !points.iter().all(|v| (0.0..=1.).contains(v)) {
            return Err("Invalid scene UV".into());
        }
        let [a, b, c, d, e, f] = points;
        uv.push([[a, b], [c, d], [e, f]]);
    }
    Ok(Atlas {
        rgba: rgba.to_vec(),
        uv,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model3d::{Model3d, ModelFormat};

    fn model(name: &str) -> Model3d {
        Model3d::load_file(
            Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/models")
                .join(name),
        )
        .unwrap_or_else(|e| panic!("{name}: {e}"))
    }

    #[test]
    fn texture_discovery_rejects_escaped_and_unsupported_paths() {
        let references = br#"#usda 1.0
            @../map.png@ @%2e%2e/file.jpg@ @/dev/null@ @http://example.com/outside.webp@
            @maps/copper.png@ @./maps/copper.png@ @secret.pdf@ @layer.usdc@"#;
        assert_eq!(
            resources(references, SceneFormat::Usda),
            ["maps/copper.png", "layer.usdc"]
        );
        assert_eq!(
            resources(b"<init_from>tile.png</init_from>", SceneFormat::Collada),
            ["tile.png"]
        );
        assert_eq!(
            resources(
                b"\x00\xa3\x0f\x00\x00\x00tile.jpg\x00",
                SceneFormat::ThreeDs
            ),
            ["tile.jpg"]
        );
        assert!(resources(b"@source.png@", SceneFormat::Usdc).is_empty());
        assert!(resources(references, SceneFormat::Blend).is_empty());
        assert!(resources(b"url='materials/diffuse.png'", SceneFormat::Blend).is_empty());
    }

    #[test]
    fn scene_wire_format_rejects_misleading_geometry() {
        let cancel = AtomicBool::new(false);
        let mut message = br#"{"properties":[],"count":1,"groups":[["Deck",0,1]],"textured":false}
"#
        .to_vec();
        assert!(decode(&message, &cancel).is_err());
        message.extend([0; 48]);
        assert_eq!(decode(&message, &cancel).unwrap().triangles.len(), 1);
        assert!(decode(&message, &AtomicBool::new(true)).is_err());
        let i = message.len() - 4;
        message[i..].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(decode(&message, &cancel).is_err());
        message[i..].fill(0);
        let n = message.windows(5).position(|s| s == b",0,1]").unwrap();
        message[n + 3] = b'2';
        assert!(decode(&message, &cancel).is_err());
    }

    #[test]
    #[ignore = "Requires bubblewrap, Python NumPy and Assimp"]
    fn ifc_building_has_two_distinct_storeys() {
        let building = model("tower.ifc");
        let groups = &building.details.scene.as_ref().unwrap().groups;
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].0, "Lobby");
        assert_eq!(groups[0].1.end, groups[1].1.start);
        assert_eq!(groups[1].1.end, building.triangles.len());
        assert!((building.size.y - 3.4).abs() < 0.001);
        assert!(
            building
                .details
                .properties
                .iter()
                .any(|(k, v)| k == "Project" && v == "Lookout")
        );
    }

    #[test]
    #[ignore = "Requires bubblewrap, Python NumPy, Assimp and VTK"]
    fn legacy_meshes_keep_hierarchy_transforms_and_colors() {
        for ext in ["x3d", "wrl", "3ds", "dae"] {
            let beacon = model(&format!("beacon.{ext}"));
            assert!(beacon.triangles.len() > 20);
            assert!(beacon.size.y > 3.4, "{ext}: {:?}", beacon.size);
            if matches!(ext, "x3d" | "wrl") {
                let tip = beacon
                    .triangles
                    .iter()
                    .flat_map(|t| [t.v1, t.v2, t.v3])
                    .filter(|p| p.y > 3.59)
                    .collect::<Vec<_>>();
                assert!(
                    !tip.is_empty() && tip.iter().all(|p| p.x.hypot(p.z) < 0.001),
                    "inverted roof in {ext}"
                );
            }
            assert!(
                beacon
                    .triangles
                    .iter()
                    .any(|face| face.color.is_some_and(|c| c[0] > 0.6 && c[1] < 0.3)),
                "{ext}"
            );
            assert!(!beacon.details.scene.as_ref().unwrap().groups.is_empty());
        }
    }

    #[test]
    #[ignore = "Requires bubblewrap and the scene worker or Python OpenUSD"]
    fn usd_encodings_apply_stage_units_and_world_transforms() {
        for ext in ["usda", "usdc", "usdz", "usd"] {
            let scene = if ext == "usd" {
                Model3d::load_bytes(
                    include_bytes!("../../../tests/fixtures/models/lantern.usda"),
                    ext,
                    "USD".into(),
                )
                .unwrap()
            } else {
                model(&format!("lantern.{ext}"))
            };
            assert_eq!(scene.format, ModelFormat::from_extension(ext).unwrap());
            assert_eq!(scene.triangles.len(), 30);
            assert!((scene.size.y - 4.7).abs() < 0.001);
            let data = scene.details.scene.unwrap();
            assert_eq!(data.groups.len(), 3);
            assert_eq!(data.atlas.is_some(), ext == "usdz");
        }
    }

    #[test]
    #[ignore = "Requires bubblewrap, Python NumPy and OpenUSD for composition"]
    fn composed_usd_rereads_only_staged_sibling_layers() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("assembly.usda");
        let part = folder.path().join("part.usda");
        std::fs::write(
            &path,
            b"#usda 1.0\n(subLayers = [@part.usda@])\ndef Cube \"Local\" {}\n",
        )
        .unwrap();
        std::fs::write(&part, b"#usda 1.0\ndef Cube \"Part\" {}\n").unwrap();
        let groups = || {
            let model = Model3d::load_file(&path).unwrap();
            let mut labels = model
                .details
                .scene
                .unwrap()
                .groups
                .into_iter()
                .map(|(name, _)| name)
                .collect::<Vec<_>>();
            labels.sort();
            labels
        };
        assert_eq!(groups(), ["/Local", "/Part"]);
        std::fs::write(&part, b"#usda 1.0\ndef Cube \"Next\" {}\n").unwrap();
        assert_eq!(groups(), ["/Local", "/Next"]);
        std::fs::remove_file(&part).unwrap();
        std::os::unix::fs::symlink("/dev/null", &part).unwrap();
        assert_eq!(groups(), ["/Local"]);
    }

    #[test]
    #[ignore = "Requires bubblewrap, Python NumPy, Pillow and Assimp"]
    fn guarded_image_maps_supply_atlas_and_strip_colors() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("textured.x3d");
        let texture = folder.path().join("tile.png");
        std::fs::write(
            &path,
            r#"<X3D profile="Interchange" version="3.3"><Scene><Shape>
            <Appearance><ImageTexture url="tile.png"/></Appearance>
            <IndexedFaceSet coordIndex="0 1 2 3 -1">
            <Coordinate point="-1 -1 0, 1 -1 0, 1 1 0, -1 1 0"/>
            <TextureCoordinate point="0 0, 1 0, 1 1, 0 1"/>
            </IndexedFaceSet></Shape></Scene></X3D>"#,
        )
        .unwrap();
        let missing = Model3d::load_file(&path).unwrap();
        assert!(missing.details.scene.unwrap().atlas.is_none());
        image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]))
            .save(&texture)
            .unwrap();
        let scene = Model3d::load_file(&path).unwrap();
        let atlas = scene.details.scene.unwrap().atlas.unwrap();
        assert_eq!(atlas.uv.len(), 2);
        assert!(atlas.uv[0][0][0] < atlas.uv[0][1][0]);
        assert_eq!(scene.triangles[0].color, Some([1., 0., 0., 1.]));
        std::fs::remove_file(&texture).unwrap();
        std::os::unix::fs::symlink("/dev/null", &texture).unwrap();
        assert!(
            Model3d::load_file(path)
                .unwrap()
                .details
                .scene
                .unwrap()
                .atlas
                .is_none()
        );
    }
}
