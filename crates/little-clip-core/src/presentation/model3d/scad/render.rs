use super::{Geometry, Script};
use crate::model3d::{cad, dxf};
use std::{
    io::{Seek, Write},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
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

fn request(script: &Script) -> Result<crate::CommandRequest, String> {
    let root = installation()?;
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
    // The binary STL writer seeks back to fill the count, so use a private
    // size-limited tmpfs file rather than streaming directly into the pipe.
    const EXPORT: &str = "/openscad --export-format binstl -o /tmp/out.stl .preview.scad >&2 && exec /print /tmp/out.stl";
    let export = request(script)?
        .arg(EXPORT)
        .stdin_bytes(source.clone())
        .run_cancellable(token)
        .map_err(|e| format!("Isolated OpenSCAD render failed ({e})"))?;
    let flat = !export.status.success() && export.stderr_lossy().contains("not a 3D object");
    let output = if flat {
        request(script)?
            .arg("/openscad -o /tmp/out.dxf .preview.scad >&2 && exec /print /tmp/out.dxf")
            .stdin_bytes(source)
            .run_cancellable(token)
            .map_err(|e| e.to_string())?
    } else {
        export
    };
    if output.stdout_truncated {
        return Err("OpenSCAD geometry exceeds the preview budget".into());
    }
    let stderr = output.stderr_lossy();
    if !output.status.success() || stderr.contains("ERROR:") {
        return Err(format!(
            "OpenSCAD could not render this design. {}",
            stderr.trim()
        ));
    }
    let mut data = if flat {
        dxf::parse(&output.stdout)?
    } else {
        cad::binary_mesh(&output.stdout)?
    };
    for warning in stderr.lines().filter(|s| s.contains("WARNING:")).take(6) {
        data.details.add("Warning", warning);
    }
    Ok(data)
}
