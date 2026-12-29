//! Open CASCADE and OpenSCAD run in a private, offline bubblewrap namespace.
//! The DRAW script, paths and arguments are fixed. Only the input stream comes
//! from the model. No host project directories or user settings are mounted.
use super::{Details, Model3d, ModelFormat};
use crate::CommandRequest;
use rustix::process::Resource;
use std::{path::Path, sync::atomic::AtomicBool, time::Duration};

pub(super) const INPUT: usize = 64 << 20;
const OUTPUT: usize = 48 << 20;

pub(super) fn load(
    bytes: Vec<u8>,
    name: String,
    format: ModelFormat,
    token: &AtomicBool,
) -> Result<Model3d, String> {
    let mut details = Details::default();
    let command = match format {
        ModelFormat::Step => {
            step_header(&bytes, &mut details)?;
            "ReadStep D /input"
        }
        ModelFormat::Iges => {
            if bytes.get(72) != Some(&b'S') {
                return Err("Expected an IGES start section".into());
            }
            let caption = String::from_utf8_lossy(&bytes[..72]);
            details.add("Start", caption);
            "ReadIges D /input"
        }
        _ => return Err("Unsupported CAD format".into()),
    };
    let data = tessellate(bytes, command, token)?;
    let mut mesh = binary_mesh(&data)?.mesh(name, format)?;
    details.add("Tessellation", "Open CASCADE · 0.1 mm deflection");
    mesh.details = details;
    Ok(mesh)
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

fn step_header(bytes: &[u8], details: &mut Details) -> Result<(), String> {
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
    .ok_or("Install Open CASCADE DRAW resources for STEP and IGES previews".into())
}

pub(super) fn sandbox(work_dir: &str) -> Result<CommandRequest, String> {
    if rustix::process::geteuid().is_root() {
        return Err("CAD conversion requires an unprivileged session".into());
    }
    let mut request = CommandRequest::helper("/usr/bin/bwrap")
        .current_dir("/")
        .timeout(Duration::from_secs(18))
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
            "--chdir",
            work_dir,
        ]);
    for path in [
        "/usr/lib",
        "/usr/lib64",
        "/lib",
        "/lib64",
        "/usr/share/tcltk",
    ] {
        if Path::new(path).is_dir() {
            request = request.args(["--ro-bind", path, path]);
        }
    }
    Ok(request)
}

fn tessellate(bytes: Vec<u8>, read: &str, token: &AtomicBool) -> Result<Vec<u8>, String> {
    let draw = ["/usr/bin/DRAWEXE", "/usr/bin/occt-draw"]
        .into_iter()
        .find(|path| Path::new(path).is_file())
        .ok_or("Install Open CASCADE DRAW for STEP and IGES previews")?;
    let request = sandbox("/tmp")?.args([
        "--setenv",
        "CASROOT",
        "/occt",
        "--ro-bind",
        resource_root()?,
        "/occt/src",
        "--ro-bind",
        draw,
        "/draw",
    ]);
    let script = format!(
        r#"/draw -b -c "pload MODELING XDE; {read}; XGetOneShape part D; incmesh part 0.1; writestl part /tmp/mesh.stl" >&2 && exec /print /tmp/mesh.stl"#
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
