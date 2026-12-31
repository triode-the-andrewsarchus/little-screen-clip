//! One isolated OpenSCAD render. NeoSCAD sees only snapshots from stdin
//! and its built-in library. No host filesystem, network or GPU features.
#![forbid(unsafe_code)]

mod engine;
#[cfg(test)]
mod tests;
use geom::{Geometry, export};
use lang::vfs::MemFs;
use std::{
    io::{self, Read, Write},
    path::{Component, Path},
    process::ExitCode,
};

const MAIN: &str = ".preview.scad";
const MAX_RESOURCES: usize = 16 << 20;
// One MiB of source plus room for the 128 edited literals.
const MAX_SOURCE: usize = (1 << 20) + 128 * 2048;
const MAX_OUTPUT: usize = 48 << 20;

fn project(
    mut args: impl Iterator<Item = String>,
    mut bytes: &[u8],
) -> Result<MemFs, &'static str> {
    if args.next().as_deref() != Some("--render-v1") {
        return Err("Expected a versioned OpenSCAD preview request");
    }
    // Each argument describes one consecutive snapshot. Names never become
    // host paths. The remaining bytes are the main script.
    let files = MemFs::new();
    let mut remaining = MAX_RESOURCES;
    for (index, item) in args.enumerate() {
        let (size, name) = item.split_once(':').ok_or("Missing attachment name")?;
        let name = name.trim_start_matches("./");
        let size = size
            .parse::<usize>()
            .map_err(|_| "Invalid attachment size")?;
        if index >= 32
            || size > remaining
            || name.is_empty()
            || name.len() > 512
            || name.ends_with(MAIN)
            || !Path::new(name)
                .components()
                .all(|part| matches!(part, Component::Normal(_)))
        {
            return Err("Invalid OpenSCAD attachment");
        }
        let (data, rest) = bytes.split_at_checked(size).ok_or("Truncated attachment")?;
        files.insert(Path::new("/project").join(name), data);
        bytes = rest;
        remaining -= size;
    }
    if bytes.len() > MAX_SOURCE {
        return Err("OpenSCAD source exceeds the preview budget");
    }
    files.insert(Path::new("/project").join(MAIN), bytes);
    Ok(files)
}

fn encode(root: Geometry) -> Result<(&'static [u8; 4], Vec<u8>), &'static str> {
    if let Geometry::Polygon2d(polygon) = root {
        return Ok((b"DXF\0", export::dxf(&polygon)));
    }
    let mesh = export::as_polyset(&root, &geom::color::CORNFIELD).ok_or("Missing solid mesh")?;
    let mut warnings = Vec::new();
    let bytes = export::stl(&mesh, true, false, &mut warnings);
    for warning in warnings {
        eprintln!("WARNING: {warning}");
    }
    Ok((b"STL\0", bytes))
}

fn run() -> Result<ExitCode, Box<dyn std::error::Error>> {
    let mut input = Vec::new();
    io::stdin()
        .lock()
        .take((MAX_RESOURCES + MAX_SOURCE + 1) as u64)
        .read_to_end(&mut input)?;
    let mut args = std::env::args().skip(1).peekable();
    let system_fonts = args.next_if_eq("--prefer-system-fonts").is_some();
    let files = project(args, &input)?;
    drop(input);
    let root = match engine::render(files, system_fonts) {
        Err(engine::Failure::Unsupported) => return Ok(ExitCode::from(3)),
        Err(engine::Failure::Failed) => return Ok(ExitCode::FAILURE),
        Ok(geometry) => geometry,
    };
    let (kind, bytes) = encode(root.geometry)?;
    let header = 4 + root.libraries.iter().map(|s| s.len() + 5).sum::<usize>();
    if header + bytes.len() > MAX_OUTPUT {
        return Err("OpenSCAD output exceeds the preview budget".into());
    }
    let mut out = io::stdout().lock();
    for name in root.libraries {
        write!(out, "LIB\0{name}\0")?;
    }
    out.write_all(kind)?;
    out.write_all(&bytes)?;
    Ok(ExitCode::SUCCESS)
}

fn main() -> ExitCode {
    run().unwrap_or_else(|error| {
        eprintln!("{error}");
        ExitCode::FAILURE
    })
}
