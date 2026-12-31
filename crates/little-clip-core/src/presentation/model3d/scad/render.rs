use super::{Geometry, Script};
use crate::model3d::{cad, dxf};
use crate::{CommandOutput, CommandRequest, process::bundled_worker};
use std::{
    io::{Seek, Write},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::Instant,
};

fn installation() -> Result<PathBuf, String> {
    let root = std::env::var_os("LITTLE_CLIP_OPENSCAD_ROOT")
        .map(PathBuf::from)
        .or_else(|| {
            Path::new("/usr/bin/openscad")
                .is_file()
                .then(|| PathBuf::from("/usr"))
        })
        .or_else(|| crate::process::build_resource("openscad/usr"))
        .ok_or("Install OpenSCAD and bubblewrap to render geometry.")?;
    let app = root.join("bin/openscad");
    if !app.is_file() || !app.is_absolute() {
        return Err("Install OpenSCAD and bubblewrap to render geometry.".into());
    }
    Ok(root)
}

fn request(script: &Script, root: &Path) -> Result<CommandRequest, String> {
    let mut request = cad::sandbox("/project")?
        .arg("--ro-bind")
        .arg(root.join("bin/openscad"))
        .arg("/openscad")
        // Recent OpenSCAD versions ask Boost for their own executable
        // location at startup. Give it a fixed answer without mounting procfs.
        .args([
            "--symlink",
            "/openscad",
            "/proc/self/exe",
            "--setenv",
            "QT_QPA_PLATFORM",
            "offscreen",
            "--setenv",
            "OPENSCADPATH",
            "/project",
            "--dir",
            "/project",
        ]);
    if root != Path::new("/usr") && root.join("lib").is_dir() {
        request = request.arg("--ro-bind").arg(root.join("lib")).args([
            "/runtime",
            "--setenv",
            "LD_LIBRARY_PATH",
            "/runtime",
        ]);
    }
    for path in [
        "/etc/fonts",
        "/usr/share/fonts",
        "/usr/share/fontconfig",
        "/var/cache/fontconfig",
    ] {
        request = request.args(["--ro-bind-try", path, path]);
    }
    for (name, bytes) in &script.resources {
        let mut snapshot = tempfile::tempfile().map_err(|e| e.to_string())?;
        snapshot
            .write_all(bytes)
            .and_then(|_| snapshot.rewind())
            .map_err(|e| e.to_string())?;
        let (next, fd) = request
            .inherit_handle(&snapshot)
            .map_err(|e| e.to_string())?;
        request = next
            .arg("--ro-bind-data")
            .arg(fd.to_string())
            .arg(format!("/project/{name}"));
    }
    Ok(request.args([
        "--ro-bind-data",
        "0",
        "/project/.preview.scad",
        "--",
        "/shell",
        "-c",
    ]))
}

pub(super) fn geometry(
    script: &Script,
    source: Vec<u8>,
    token: &AtomicBool,
) -> Result<Geometry, String> {
    let start = Instant::now();
    let installed = installation();
    // An explicit installation selects the user's exact OpenSCAD version.
    if std::env::var_os("LITTLE_CLIP_OPENSCAD_ROOT").is_none()
        && let Some(worker) = native_worker()
    {
        let output = native_request(&worker, script, &source, installed.is_ok())?
            .run_cancellable(token)
            .map_err(|err| format!("Isolated NeoSCAD render failed ({err})"))?;
        if installed.is_err() || !unsupported(&output) {
            return decode(output, Format::Tagged);
        }
    }
    official(script, &installed?, source, token, start)
}

fn official(
    script: &Script,
    root: &Path,
    source: Vec<u8>,
    token: &AtomicBool,
    start: Instant,
) -> Result<Geometry, String> {
    let run = |command: &str, input: Vec<u8>| {
        let remaining = cad::TIMEOUT
            .checked_sub(start.elapsed())
            .ok_or("OpenSCAD ran out of time")?;
        request(script, root)?
            .arg(command)
            .stdin_bytes(input)
            .timeout(remaining)
            .run_cancellable(token)
            .map_err(|e| format!("Isolated OpenSCAD render failed ({e})"))
    };
    // The binary STL writer seeks back to fill the count, so use a private
    // size-limited tmpfs file rather than streaming directly into the pipe.
    const EXPORT: &str = "/openscad --export-format binstl -o /tmp/out.stl .preview.scad >&2 && exec /print /tmp/out.stl";
    let export = run(EXPORT, source.clone())?;
    if export.status.code() == Some(1)
        && !export.stdout_truncated
        && export
            .stderr_lossy()
            .lines()
            .any(|line| line.starts_with("Current top level object is not a 3D object"))
    {
        let output = run(
            "/openscad -o /tmp/out.dxf .preview.scad >&2 && exec /print /tmp/out.dxf",
            source,
        )?;
        return decode(output, Format::Dxf);
    }
    decode(export, Format::Stl)
}

fn native_worker() -> Option<PathBuf> {
    let mut host = std::env::current_exe().ok()?;
    if cfg!(test) && host.parent()?.ends_with("deps") {
        host.pop();
    }
    bundled_worker(&host, "clip-scad-worker")
}

fn native_request(
    worker: &Path,
    script: &Script,
    source: &[u8],
    system_fonts: bool,
) -> Result<CommandRequest, String> {
    let mut request = cad::isolated("/")?.arg("--ro-bind").arg(worker).args([
        "/scad",
        "--setenv",
        "RAYON_NUM_THREADS",
        "2",
        "--setenv",
        "MALLOC_ARENA_MAX",
        "2",
        "--",
        "/scad",
    ]);
    if system_fonts {
        request = request.arg("--prefer-system-fonts");
    }
    request = request.arg("--render-v1");
    // Concatenate the bounded, revision-checked snapshots. The worker
    // resolves references within this in-memory project and its built-ins.
    let total: usize = script.resources.iter().map(|(_, bytes)| bytes.len()).sum();
    let mut input = Vec::with_capacity(total + source.len());
    for (name, bytes) in &script.resources {
        request = request.arg(format!("{}:{name}", bytes.len()));
        input.extend_from_slice(bytes);
    }
    input.extend_from_slice(source);
    Ok(request.stdin_bytes(input))
}

// Only an explicit unsupported reply permits trying a second evaluator.
fn unsupported(output: &CommandOutput) -> bool {
    output.status.code() == Some(3)
        && output.stdout.is_empty()
        && !output.stdout_truncated
        && !output.stderr_truncated
}

enum Format {
    Stl,
    Dxf,
    Tagged,
}

fn tagged(mut bytes: &[u8]) -> Result<Geometry, String> {
    let mut libraries = Vec::new();
    while let Some(rest) = bytes.strip_prefix(b"LIB\0") {
        let len = rest
            .iter()
            .take(513)
            .position(|&b| b == 0)
            .ok_or("Invalid library record")?;
        let name = std::str::from_utf8(&rest[..len]).map_err(|_| "Invalid library name")?;
        if libraries.len() >= 64
            || !name.starts_with("MCAD/")
            || !name.ends_with(".scad")
            || !Path::new(name)
                .components()
                .all(|p| matches!(p, std::path::Component::Normal(_)))
        {
            return Err("Invalid NeoSCAD library".into());
        }
        libraries.push(name.to_owned());
        bytes = &rest[len + 1..];
    }
    let mut data = match bytes.split_at_checked(4) {
        Some((b"STL\0", body)) => cad::binary_mesh(body)?,
        Some((b"DXF\0", body)) => dxf::parse(body)?,
        _ => return Err("Invalid NeoSCAD geometry reply".into()),
    };
    data.details.scad_libraries = libraries.into_boxed_slice();
    Ok(data)
}

#[test]
fn malformed_library_headers_are_rejected_before_geometry() {
    for bad in [
        b"LIB\0MCAD/partial.scad".as_slice(),
        b"LIB\0MCAD/../hidden.scad\0",
        b"LIB\0/etc/secret.scad\0",
        b"LIB\0MCAD/invalid\xff.scad\0",
        b"LIB\0MCAD/other.png\0",
        &b"LIB\0MCAD/units.scad\0".repeat(65),
    ] {
        let Err(error) = tagged(bad) else {
            panic!("unexpected geometry")
        };
        assert!(error.contains("library"), "{error}");
    }
}

fn decode(output: CommandOutput, format: Format) -> Result<Geometry, String> {
    if output.stdout_truncated {
        return Err("OpenSCAD geometry exceeds the preview budget".into());
    }
    let stderr = output.stderr_lossy();
    if !output.status.success() || stderr.lines().any(|line| line.starts_with("ERROR:")) {
        return Err(format!(
            "OpenSCAD could not render this design. {}",
            stderr.trim()
        ));
    }
    let mut data = match format {
        Format::Dxf => dxf::parse(&output.stdout)?,
        Format::Stl => cad::binary_mesh(&output.stdout)?,
        Format::Tagged => tagged(&output.stdout)?,
    };
    data.details.add(
        "Renderer",
        if matches!(format, Format::Tagged) {
            "NeoSCAD"
        } else {
            "OpenSCAD"
        },
    );
    for warning in stderr.lines().filter(|s| s.contains("WARNING:")).take(6) {
        data.details.add("Warning", warning);
    }
    Ok(data)
}
