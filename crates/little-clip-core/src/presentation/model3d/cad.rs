//! STEP and IGES use Open CASCADE in a private, offline bubblewrap namespace.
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
    let count = data
        .get(80..84)
        .and_then(|s| s.try_into().ok())
        .map(u32::from_le_bytes)
        .ok_or("Missing binary CAD mesh")?;
    if count == 0 || count > 1_000_000 || data.len() != 84 + 50 * (count as usize) {
        return Err("Invalid CAD mesh or no solid faces".into());
    }
    let mut mesh = Model3d::load_bytes(&data, "stl", name)?;
    mesh.format = format;
    details.add("Tessellation", "Open CASCADE · 0.1 mm deflection");
    mesh.details = details;
    Ok(mesh)
}

fn step_header(bytes: &[u8], details: &mut Details) -> Result<(), String> {
    let text = String::from_utf8_lossy(&bytes[..bytes.len().min(128 << 10)]);
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if !text.starts_with("ISO-10303-21;") {
        return Err("Expected a STEP physical file".into());
    }
    let header = text.split("ENDSEC;").next().unwrap_or_default();
    for key in ["FILE_DESCRIPTION", "FILE_NAME", "FILE_SCHEMA"] {
        if let Some((_, raw)) = header.split_once(key) {
            let value = raw
                .split(';')
                .next()
                .unwrap_or_default()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ");
            details.add(key, value);
        }
    }
    Ok(())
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

fn tessellate(bytes: Vec<u8>, read: &str, token: &AtomicBool) -> Result<Vec<u8>, String> {
    if rustix::process::geteuid().is_root() {
        return Err("CAD conversion requires an unprivileged session".into());
    }
    let draw = ["/usr/bin/DRAWEXE", "/usr/bin/occt-draw"]
        .into_iter()
        .find(|path| Path::new(path).is_file())
        .ok_or("Install Open CASCADE DRAW for STEP and IGES previews")?;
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
            "CASROOT",
            "/occt",
            "--setenv",
            "HOME",
            "/tmp",
            "--setenv",
            "LC_ALL",
            "C",
            "--ro-bind",
            resource_root()?,
            "/occt/src",
            "--ro-bind",
            draw,
            "/draw",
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
            "/tmp",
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
