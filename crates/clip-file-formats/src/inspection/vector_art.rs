//! Import a single drawing in the same isolated worker as other artwork.
//! Only the image and bounded inspection rows cross the worker boundary.
use super::{AtomicBool, File, Inspection, artwork, sandbox};

const READER: &str = concat!(
    include_str!("artwork_packet.py"),
    include_str!("vector_art/metafiles.py"),
    include_str!("vector_art/read.py"),
);

pub(super) fn read(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
    if file.metadata().map_err(|e| e.to_string())?.len() > 64 << 20 {
        return Err("Drawing exceeds the 64 MiB preview limit".into());
    }
    let result = sandbox::run(file, READER, &[ext.to_owned()], true, cancel)?;
    artwork::decode(&result, cancel)
}

#[cfg(test)]
mod tests;
