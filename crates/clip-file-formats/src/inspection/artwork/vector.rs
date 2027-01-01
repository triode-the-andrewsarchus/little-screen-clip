//! Validate drawing headers and saved previews in Rust. Only the converters
//! see the isolated filesystem, with one pinned source and no network.
mod corel;
mod metafile;
mod postscript;
mod svg;

use super::{AtomicBool, Drawing, File, Inspection, sandbox};
use crate::inspection::{field_at, le16_at, le32_at};
use little_clip_core::CommandRequest;
use std::{
    io::Write,
    os::{fd::AsRawFd, unix::fs::FileExt},
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

type Result<T> = std::result::Result<T, String>;
const MAX_PNG: usize = 16 << 20;
const FONT_CONFIG: &[u8] = b"<fontconfig><dir>/usr/share/fonts</dir>\
    <cachedir>/var/cache/fontconfig</cachedir><cachedir>/tmp/cache</cachedir></fontconfig>";

struct Render<'a> {
    file: &'a File,
    edge: u32,
    cancel: &'a AtomicBool,
    deadline: Instant,
}

// Bubblewrap copies these bounded bytes to its private tmpfs. Pass an
// independent read-only description at offset zero and leave stdin free for
// the launcher. Only the memfd created here is ever reopened.
fn private_file(
    request: CommandRequest,
    destination: &'static str,
    bytes: &[u8],
) -> std::io::Result<CommandRequest> {
    let mut file = File::from(rustix::fs::memfd_create(
        "clip-drawing",
        rustix::fs::MemfdFlags::CLOEXEC,
    )?);
    file.write_all(bytes)?;
    let reader = File::open(format!("/proc/self/fd/{}", file.as_raw_fd()))?;
    let (request, fd) = request.inherit_handle(&reader)?;
    Ok(request.arg("--file").arg(fd.to_string()).arg(destination))
}

impl Render<'_> {
    fn run(&self, request: CommandRequest, args: &[&str], limit: usize) -> Result<Vec<u8>> {
        let remaining = self.deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() || self.cancel.load(Ordering::Relaxed) {
            return Err("Drawing preview stopped".into());
        }
        // The private cache handles uncached fonts. Never load personal
        // font settings or walk the host's home directory.
        let request = private_file(request, "/tmp/fonts.conf", FONT_CONFIG)
            .map_err(|error| error.to_string())?
            .args([
                "--ro-bind-try",
                "/var/cache/fontconfig",
                "/var/cache/fontconfig",
                "--setenv",
                "PATH",
                "/usr/bin",
                "--setenv",
                "FONTCONFIG_FILE",
                "/tmp/fonts.conf",
            ])
            .args(args.iter().copied())
            .timeout(remaining.min(Duration::from_secs(5)))
            .max_output_bytes(limit);
        sandbox::output(request, self.cancel)
    }

    fn convert(&self, args: &[&str], limit: usize) -> Result<Vec<u8>> {
        self.run(sandbox::input(self.file)?, args, limit)
    }
}

enum Import {
    Pdf,
    PostScript([u32; 2]),
    Vector,
    Saved,
}

pub(super) fn inventory(file: &File, ext: &str, cancel: &AtomicBool) -> Result<super::LayoutInfo> {
    if ext == "cdr" {
        return corel::inventory(file);
    }
    let render = Render {
        file,
        edge: 0,
        cancel,
        deadline: Instant::now() + Duration::from_secs(4),
    };
    if matches!(ext, "eps" | "ai") {
        return postscript::inventory(&render, ext);
    }
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    if len > 4 << 20 {
        return Err("Large metafile".into());
    }
    metafile::inspect(&mut Drawing::new("Metafile"), &render, ext, len)
}

pub(in crate::inspection) fn read(
    file: &File,
    ext: &str,
    cancel: &AtomicBool,
    strip: bool,
) -> Result<Inspection> {
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    if len > 64 << 20 {
        return Err("Drawing exceeds the 64 MiB preview limit".into());
    }
    let title = match ext {
        "cdr" => "CorelDRAW",
        "ai" => "Adobe Illustrator",
        "eps" => "Encapsulated PostScript",
        "emf" => "Enhanced Metafile",
        "wmf" => "Windows Metafile",
        "cgm" => "Computer Graphics Metafile",
        _ => return Err("Unsupported drawing type".into()),
    };
    let render = Render {
        file,
        edge: if strip { 1024 } else { 1440 },
        cancel,
        deadline: Instant::now() + Duration::from_secs(12),
    };
    let mut doc = Drawing::new(title);
    doc.page("Artwork")?;
    let import = match ext {
        "cdr" => corel::inspect(&mut doc, file, len)?,
        "ai" | "eps" => postscript::inspect(&mut doc, &render, ext, len)?,
        _ => {
            metafile::inspect(&mut doc, &render, ext, len)?;
            Import::Vector
        }
    };
    let label = import.render(&mut doc, &render, ext);
    if cancel.load(Ordering::Relaxed) {
        return Err("Drawing preview cancelled".into());
    }
    let label = label.unwrap_or_else(|error| {
        doc.row("Preview unavailable", "Import failed", error, None);
        doc.report.limited = true;
        "Metadata only"
    });
    doc.report.summary = format!("{title} · {label}");
    doc.finish()
}

impl Import {
    fn render(self, doc: &mut Drawing, render: &Render<'_>, ext: &str) -> Result<&'static str> {
        let (label, png) = match self {
            Self::Saved => return Ok("Saved preview"),
            Self::Vector if !doc.art.previews.is_empty() => return Ok("Imported drawing"),
            Self::Vector => ("Imported drawing", svg::convert(doc, render, ext)?),
            Self::Pdf => ("PDF page 1", postscript::pdf(doc, render)?),
            Self::PostScript(size) => ("PostScript drawing", postscript::eps(render, size)?),
        };
        if !png.starts_with(b"\x89PNG\r\n\x1a\n") {
            return Err("Invalid drawing preview".into());
        }
        doc.preview(0, &png);
        if doc.art.previews.is_empty() {
            return Err("Drawing preview exceeded the raster limits".into());
        }
        Ok(label)
    }
}

fn region(file: &File, offset: u64, len: u64) -> Result<Vec<u8>> {
    let mut bytes = vec![0; len as usize];
    file.read_exact_at(&mut bytes, offset)
        .map_err(|e| e.to_string())?;
    Ok(bytes)
}

#[cfg(test)]
mod tests;
