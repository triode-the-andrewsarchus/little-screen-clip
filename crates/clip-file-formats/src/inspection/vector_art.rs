//! Import a single drawing in the same isolated worker as other artwork.
//! Only the image and bounded inspection rows cross the worker boundary.
use super::{AtomicBool, File, Inspection, artwork, sandbox};

const READER: &str = concat!(
    include_str!("artwork_packet.py"),
    include_str!("vector_art/metafiles.py"),
    include_str!("vector_art/read.py"),
);

pub(super) fn read(
    file: &mut File,
    ext: &str,
    cancel: &AtomicBool,
    strip: bool,
) -> Result<Inspection, String> {
    if file.metadata().map_err(|e| e.to_string())?.len() > 64 << 20 {
        return Err("Drawing exceeds the 64 MiB preview limit".into());
    }
    // Ten square RGBA rows fit in 40 MiB, with room left for their reports.
    // Render at the target size before encoding or transferring pixels.
    let edge = if strip { "1024" } else { "1440" };
    // The isolated converter otherwise scans every installed system font
    // for each drawing. Leave personal fonts and host configuration out.
    let request = sandbox::input(file)?.args([
        "--ro-bind-try",
        "/var/cache/fontconfig",
        "/var/cache/fontconfig",
    ]);
    let result = sandbox::python(request, READER, &[ext.to_owned(), edge.into()], cancel)?;
    artwork::decode(&result, cancel)
}

#[cfg(test)]
mod tests;
