//! Linker reports and FPGA file metadata. No target or programming interface
//! is opened, and file names in these inputs are treated as labels.
mod bitstream;
mod linker;
mod svf;
#[cfg(test)]
mod tests;

use super::{AtomicBool, File, Inspection, Ordering, Report, Visual, bytes};

pub fn recognizes(ext: &str, header: &[u8]) -> bool {
    let prefix = &header[..header.len().min(8192)];
    match ext {
        "bit" | "sof" => bitstream::recognizes(ext, prefix),
        "map" => linker::dialect(&String::from_utf8_lossy(prefix)).is_some(),
        "svf" => svf::recognizes(&String::from_utf8_lossy(prefix)),
        _ => false,
    }
}

pub(super) fn read(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
    check(cancel)?;
    let report = match ext {
        "bit" | "sof" => bitstream::read(file, ext, cancel)?,
        "map" => linker::parse(&String::from_utf8_lossy(&bytes(file, 32 << 20)?), cancel)?,
        "svf" => svf::read(file, cancel)?,
        _ => return Err("Unsupported engineering file".into()),
    };
    Ok(Inspection {
        report,
        image: None,
    })
}

fn check(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Preview cancelled".into())
    } else {
        Ok(())
    }
}
