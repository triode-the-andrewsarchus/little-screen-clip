//! Open CASCADE and OpenSCAD run in a private, offline bubblewrap namespace.
//! The DRAW script, paths and arguments are fixed. Only the input stream comes
//! from the model. No host project directories or user settings are mounted.
mod properties;
use super::{Details, Model3d, ModelFormat};
use crate::CommandRequest;
pub use properties::{MassProperties, mass_properties};
use rustix::process::Resource;
use std::{
    fs::File,
    os::unix::fs::FileExt,
    path::Path,
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

pub(super) const INPUT: usize = 64 << 20;
/// Maximum length of a decompressed STEP part sent to the short-lived
/// native reader. Larger assemblies go directly to the general converter.
pub const STEP_WORKER_INPUT: usize = 1536 << 10;
const OUTPUT: usize = 48 << 20;
pub(super) const TIMEOUT: Duration = Duration::from_secs(18);

pub(super) fn source(path: &Path, input: &mut File, limit: usize) -> Result<Vec<u8>, String> {
    if nx_name(path) && !nx_input(path, input) {
        return Err("Expected a Siemens NX part".into());
    }
    super::inputs::bounded(input, limit.min(INPUT))
}

pub(super) fn load(
    bytes: Vec<u8>,
    name: String,
    format: ModelFormat,
    token: &AtomicBool,
) -> Result<Model3d, String> {
    if format == ModelFormat::Dwg {
        return dwg(bytes, token)?.mesh(name, format);
    }
    let mut details = Details::default();
    let bytes = match format {
        ModelFormat::StepZip => unpack(&bytes, &["step", "stp", "p21"], INPUT)?,
        ModelFormat::Parasolid => parasolid(bytes, &mut details, token)?,
        _ => bytes,
    };
    if format.is_step()
        && let Some(model) = super::step::display(&bytes, format, token)?
        && !model.is_step_outline()
    {
        let mut mesh = std::sync::Arc::unwrap_or_clone(model);
        mesh.name = name;
        return Ok(mesh);
    }
    let command = draw_command(format, &bytes, &mut details)?;
    let mut mesh = Model3d::convert_standalone(name, bytes, format, token, |bytes| {
        tessellate(bytes, format, command, token)
    })?;
    // The renderer is a property of the cached conversion. The source
    // caption and header still belong to the requesting file.
    details.properties.append(&mut mesh.details.properties);
    mesh.details = details;
    Ok(mesh)
}

fn tessellate(
    bytes: Vec<u8>,
    format: ModelFormat,
    command: &str,
    token: &AtomicBool,
) -> Result<super::import::Geometry, String> {
    let start = Instant::now();
    if format.is_step()
        && let Some(data) = native_part(&bytes, token)
    {
        return Ok(data);
    }
    crate::preview_cache::check_cancelled(token)?;
    let remaining = TIMEOUT
        .checked_sub(start.elapsed())
        .ok_or("CAD import ran out of time")?;
    let data = draw(bytes, command, token, remaining)?;
    let mut geometry = binary_mesh(&data)?;
    geometry
        .details
        .add("Tessellation", "Open CASCADE · 0.1 mm deflection");
    Ok(geometry)
}

// On small parts the native tessellator typically finishes before DRAW
// starts. Freeform models can spend much longer in adaptive refinement.
// Keep that work outside the host, cap the speculative wait and retain the
// original source and the remaining job lifetime for the general reader.
fn native_part(bytes: &[u8], token: &AtomicBool) -> Option<super::import::Geometry> {
    if bytes.len() > STEP_WORKER_INPUT {
        return None;
    }
    let worker = super::model_worker("clip-scene-worker")?;
    let reply = isolated("/")
        .ok()?
        .arg("--ro-bind")
        .arg(worker)
        .args(["/scene", "--", "/scene", "--step-v1"])
        .timeout(Duration::from_millis(200))
        .stdin_bytes(bytes.to_vec())
        .run_cancellable(token)
        .ok()?;
    if !reply.status.success() || reply.stdout_truncated {
        return None;
    }
    let mut data = binary_mesh(&reply.stdout).ok()?;
    data.details
        .add("Tessellation", "stepmesh · 0.05 mm deflection");
    Some(data)
}

fn draw_command(
    format: ModelFormat,
    bytes: &[u8],
    details: &mut Details,
) -> Result<&'static str, String> {
    Ok(match format {
        ModelFormat::Step | ModelFormat::StepZip => {
            step_header(bytes, details)?;
            "ReadStep D /input; XGetOneShape part D"
        }
        ModelFormat::Parasolid => "ReadStep D /input; XGetOneShape part D",
        ModelFormat::Iges => {
            if bytes.get(72) != Some(&b'S') {
                return Err("Expected an IGES start section".into());
            }
            let caption = String::from_utf8_lossy(&bytes[..72]);
            details.add("Start", caption);
            "ReadIges D /input; XGetOneShape part D"
        }
        ModelFormat::Brep => {
            let header = String::from_utf8_lossy(&bytes[..bytes.len().min(256)]);
            let version = header
                .lines()
                .map(str::trim)
                .find(|line| line.starts_with("CASCADE Topology V"))
                .ok_or("Expected a text Open CASCADE BREP shape")?;
            details.add("Topology", version);
            "restore /input part"
        }
        _ => return Err("Unsupported CAD format".into()),
    })
}

pub(super) fn binary_mesh(data: &[u8]) -> Result<super::import::Geometry, String> {
    let count = data
        .get(80..84)
        .and_then(|s| s.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or("Missing binary CAD mesh")?;
    if count == 0 || count > 1_000_000 || data.len() != 84 + 50 * (count as usize) {
        return Err("Invalid CAD mesh or no solid faces".into());
    }
    let mesh = scenix_loader::stl::load_bytes(data)
        .map_err(|err| format!("Invalid CAD mesh ({err:?})"))?;
    Ok(super::import::Geometry {
        triangles: super::geometry_to_triangles(&mesh, None),
        ..Default::default()
    })
}

pub(super) fn step_header(bytes: &[u8], details: &mut Details) -> Result<(), String> {
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(128 << 10)]);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if !text.starts_with("ISO-10303-21;") {
        return Err("Expected a STEP physical file".into());
    }
    // STEP strings escape apostrophes by doubling them. Commas and semicolons
    // inside strings are data, including the standard implementation level '2;1'.
    static TOKENS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"(?s)/\*.*?(?:\*/|\z)|'(?:''|[^'])*'|[A-Z_]+|[,();]").unwrap()
    });
    let mut fields = Vec::new();
    let mut key = "";
    let mut depth = 0usize;
    for m in TOKENS.find_iter(text) {
        let token = m.as_str();
        match token {
            "ENDSEC" => break,
            "FILE_DESCRIPTION" | "FILE_SCHEMA" | "FILE_NAME" if depth == 0 => {
                key = token;
                fields.push(String::new());
            }
            "(" => depth += 1,
            ")" => depth = depth.saturating_sub(1),
            "," if depth == 1 && fields.len() < 16 => fields.push(String::new()),
            ";" => {
                add_fields(details, key, &fields);
                key = "";
                depth = 0;
                fields.clear();
            }
            s if s.starts_with('\'') && !key.is_empty() => {
                if let Some(field) = fields.last_mut()
                    && field.len() < 512
                {
                    if !field.is_empty() {
                        field.push_str(", ");
                    }
                    field.push_str(&s[1..s.len() - 1].replace("''", "'"));
                }
            }
            _ => (),
        }
    }
    Ok(())
}

fn add_fields(details: &mut Details, key: &str, fields: &[String]) {
    let labels: &[&str] = match key {
        "FILE_DESCRIPTION" => &["Description", "Implementation level"],
        "FILE_SCHEMA" => &["Schema"],
        "FILE_NAME" => &[
            "File name",
            "Timestamp",
            "Author",
            "Organization",
            "Preprocessor",
            "Originating system",
            "Authorization",
        ],
        _ => return,
    };
    for (label, value) in labels.iter().zip(fields) {
        details.add(label, value);
    }
}

#[test]
fn step_header_keeps_quoted_punctuation_and_grouped_authors() {
    let mut details = Details::default();
    step_header(b"ISO-10303-21;HEADER;/* FILE_NAME('ignored'); */ FILE_DESCRIPTION(('door; part'),'2;1');FILE_NAME('test','2026',('O''Neil','B'),('Lab, Inc.'),'tool','CAD','');FILE_SCHEMA(('AP242'));ENDSEC;",&mut details).unwrap();
    let pairs = details.properties;
    assert!(pairs.contains(&("Description".into(), "door; part".into())));
    assert!(pairs.contains(&("Author".into(), "O'Neil, B".into())));
    assert!(pairs.contains(&("Organization".into(), "Lab, Inc.".into())));
    assert!(pairs.contains(&("Schema".into(), "AP242".into())));
}

fn resource_root() -> Result<&'static str, String> {
    [
        "/usr/share/opencascade/resources",
        "/usr/share/occt/resources",
        "/usr/share/opencascade",
    ]
    .into_iter()
    .find(|dir| Path::new(dir).join("DrawResources/DrawDefault").is_file())
    .ok_or("Install Open CASCADE DRAW resources for STEP, BREP and IGES previews".into())
}

pub(crate) fn sandbox(work_dir: &str) -> Result<CommandRequest, String> {
    Ok(isolated(work_dir)?
        .args([
            "--ro-bind",
            "/usr/bin/sh",
            "/shell",
            "--ro-bind",
            "/usr/bin/cat",
            "/print",
            "--dev",
            "/dev",
            "--size",
            "67108864",
            "--tmpfs",
            "/tmp",
        ])
        .args(["--ro-bind-try", "/usr/share/tcltk", "/usr/share/tcltk"]))
}

/// A pipe-only worker needs the dynamic loader, without a shell, devices,
/// writable scratch space, project directories or a host procfs.
pub(super) fn isolated(work_dir: &str) -> Result<CommandRequest, String> {
    if rustix::process::geteuid().is_root() {
        return Err("CAD conversion requires an unprivileged session".into());
    }
    let mut request = CommandRequest::helper("/usr/bin/bwrap")
        .preview_worker()
        .current_dir("/")
        .timeout(TIMEOUT)
        .max_output_bytes(OUTPUT)
        .max_stderr_bytes(4096)
        .resource_limit(Resource::Cpu, 12)
        .resource_limit(Resource::As, 1536 << 20)
        .resource_limit(Resource::Fsize, INPUT as u64)
        .resource_limit(Resource::Core, 0)
        .args([
            "--unshare-user",
            "--unshare-all",
            "--disable-userns",
            "--die-with-parent",
            "--cap-drop",
            "ALL",
            "--clearenv",
            "--setenv",
            "HOME",
            "/tmp",
            "--setenv",
            "LC_ALL",
            "C",
            "--chdir",
            work_dir,
        ]);
    for path in ["/usr/lib", "/usr/lib64", "/lib", "/lib64"] {
        request = request.args(["--ro-bind-try", path, path]);
    }
    Ok(request)
}

fn draw_request(remaining: Duration) -> Result<CommandRequest, String> {
    let draw = ["/usr/bin/DRAWEXE", "/usr/bin/occt-draw"]
        .into_iter()
        .find(|path| Path::new(path).is_file())
        .ok_or("Install Open CASCADE DRAW for STEP, BREP and IGES previews")?;
    Ok(sandbox("/tmp")?.timeout(remaining).args([
        "--setenv",
        "CASROOT",
        "/occt",
        "--ro-bind",
        resource_root()?,
        "/occt/src",
        "--ro-bind",
        draw,
        "/draw",
    ]))
}

fn draw(
    bytes: Vec<u8>,
    read: &str,
    token: &AtomicBool,
    remaining: Duration,
) -> Result<Vec<u8>, String> {
    let request = draw_request(remaining)?;
    // Two ordinary scene rows may run together. Small parts finish before
    // the extra threads pay off. Older DRAW versions can lack dparallel.
    let threads = std::thread::available_parallelism().map_or(1, |n| (n.get() / 2).clamp(1, 4));
    let mesh = if bytes.len() >= 256 << 10 && threads > 1 {
        format!(
            "if {{[catch {{dparallel -occt 1 -nbThreads {threads} -nbDefThreads {threads}; incmesh part 0.1 -parallel 1}}]}} {{incmesh part 0.1}}"
        )
    } else {
        "incmesh part 0.1".to_owned()
    };
    let script = format!(
        r#"/draw -b -c "pload MODELING XDE; {read}; {mesh}; writestl part /tmp/mesh.stl" >&2 && exec /print /tmp/mesh.stl"#
    );
    let result = request
        .args([
            "--ro-bind-data",
            "0",
            "/input",
            "--",
            "/shell",
            "-c",
            &script,
        ])
        .stdin_bytes(bytes)
        .run_cancellable(token)
        .map_err(|err| {
            format!("CAD conversion requires bubblewrap and Open CASCADE DRAW ({err})")
        })?;
    if result.stdout_truncated {
        return Err("CAD mesh exceeds the 48 MiB preview limit".into());
    }
    if !result.status.success() {
        return Err(format!(
            "Isolated CAD conversion failed. {}",
            result.stderr_lossy().trim()
        ));
    }
    Ok(result.stdout)
}

/// ZIP members never become host paths. Refuse ambiguous assemblies rather
/// than choosing whichever payload happens to precede the others.
pub(super) fn unpack(bytes: &[u8], extensions: &[&str], limit: usize) -> Result<Vec<u8>, String> {
    let mut zip = crate::zip_content::archive(bytes)?;
    let path = {
        let mut models = zip.file_names().flatten().filter(|name| {
            Path::new(name.as_ref()).extension().is_some_and(|ext| {
                extensions
                    .iter()
                    .any(|wanted| ext.eq_ignore_ascii_case(wanted))
            })
        });
        let path = models
            .next()
            .ok_or("No supported CAD model in package")?
            .into_owned();
        if models.next().is_some() {
            return Err("Multiple CAD models in one package are unsupported".into());
        }
        path
    };
    crate::zip_content::entry(&mut zip, &path, limit)
}

fn dwg(bytes: Vec<u8>, token: &AtomicBool) -> Result<super::import::Geometry, String> {
    let header = bytes
        .get(..6)
        .filter(|h| h.starts_with(b"AC") && h[2..].iter().all(u8::is_ascii_digit))
        .ok_or("Expected a DWG version header")?;
    let version = String::from_utf8_lossy(header).into_owned();
    let data = converted(
        bytes,
        "dwg2dxf",
        "dwg",
        super::dxf::MAX_INPUT,
        "/converter -o /tmp/drawing.dxf /model.dwg >&2; exec /print /tmp/drawing.dxf",
        token,
    )?;
    let mut geometry = super::dxf::parse(&data)?;
    geometry.details.add("DWG version", version);
    geometry
        .details
        .add("Import", "LibreDWG · supported DXF entities only");
    Ok(geometry)
}

fn converted(
    bytes: Vec<u8>,
    tool: &str,
    kind: &str,
    limit: usize,
    script: &str,
    token: &AtomicBool,
) -> Result<Vec<u8>, String> {
    let converter = crate::process::build_resource("cad-tools")
        .map(|dir| dir.join(tool))
        .filter(|p| p.is_file())
        .unwrap_or_else(|| Path::new("/usr/bin").join(tool));
    if !converter.is_file() {
        return Err(format!(
            "Install {tool} or run scripts/prepare_cad.sh {kind}"
        ));
    }
    let source = format!("/model.{kind}");
    let output = sandbox("/tmp")?
        .max_output_bytes(limit)
        .arg("--ro-bind")
        .arg(converter)
        .arg("/converter")
        .args([
            "--ro-bind-data",
            "0",
            &source,
            "--",
            "/shell",
            "-ec",
            script,
        ])
        .stdin_bytes(bytes)
        .run_cancellable(token)
        .map_err(|e| format!("Isolated {kind} import requires bubblewrap ({e})"))?;
    if !output.status.success() || output.stdout_truncated {
        return Err(format!(
            "{tool} conversion failed or exceeded the preview limit. {}",
            output.stderr_lossy().trim()
        ));
    }
    Ok(output.stdout)
}

fn parasolid(bytes: Vec<u8>, details: &mut Details, token: &AtomicBool) -> Result<Vec<u8>, String> {
    let mut data = converted(
        bytes,
        "xtopen-cli",
        "parasolid",
        INPUT,
        "/converter inspect /model.parasolid; /converter convert /model.parasolid /tmp/out.step --units mm >&2; exec /print /tmp/out.step",
        token,
    )?;
    let n = data
        .iter()
        .take(4096)
        .position(|&b| b == b'\n')
        .ok_or("Missing Parasolid topology summary")?;
    let report: serde_json::Value =
        serde_json::from_slice(&data[..n]).map_err(|_| "Invalid Parasolid summary")?;
    details.add(
        "Import",
        "xtopen · STEP conversion of supported B-rep faces",
    );
    for (field, label) in [
        ("format", "Container"),
        ("schema", "Schema"),
        ("bodies", "Bodies"),
        ("faces", "Faces"),
        ("edges", "Edges"),
        ("vertices", "Vertices"),
        ("warnings", "Reader warnings"),
    ] {
        if let Some(value) = report.get(field) {
            details.add(
                label,
                value
                    .as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| value.to_string()),
            );
        }
    }
    data.drain(..=n);
    if !data.starts_with(b"ISO-10303-21;") {
        return Err("Invalid Parasolid STEP export".into());
    }
    Ok(data)
}

pub(super) fn nx_name(path: &Path) -> bool {
    path.extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("prt"))
}

/// Check ambiguous part filenames using a guarded, position-independent read.
pub fn recognize_nx(path: &Path) -> bool {
    nx_name(path) && super::inputs::open(path).is_ok_and(|file| nx_input(path, &file))
}

/// Siemens NX uses a named UG_PART stream in either modern or OLE storage.
pub fn nx_input(path: &Path, file: &File) -> bool {
    if !nx_name(path) {
        return false;
    }
    let mut head = [0; 512];
    if file.read_exact_at(&mut head, 0).is_err() {
        return false;
    }
    if head.starts_with(b"SPLMSSTR") {
        return &head[25..31] == b"HEADER";
    }
    if !head.starts_with(b"\xd0\xcf\x11\xe0\xa1\xb1\x1a\xe1") {
        return false;
    }
    // Probe the first directory sector only. A generic OLE signature alone
    // is not sufficient evidence of an NX model.
    let shift = u16::from_le_bytes([head[30], head[31]]);
    if !matches!(shift, 9 | 12) {
        return false;
    }
    let sector = u32::from_le_bytes(head[48..52].try_into().unwrap());
    let offset = (u64::from(sector) + 1) << shift;
    let mut data = [0; 4096];
    let records = &mut data[..1 << shift];
    file.read_exact_at(records, offset).is_ok()
        && records
            .as_chunks::<128>()
            .0
            .iter()
            .any(|row| row[66] == 2 && row.starts_with(b"U\0G\0_\0P\0A\0R\0T\0\0\0"))
}
