//! Passive boot artifacts. All offsets are relative to the retained source
//! unless a record explicitly gives a load address or a decoded location.
mod archive;
mod catalog;
mod config;
mod images;
mod kernel;
#[cfg(test)]
mod tests;
use super::{AtomicBool, File, Inspection, Ordering, Report};
pub use catalog::{Group, Index, Item};
use std::{io::Read, path::Path};

const INPUT: usize = 256 << 20;
const OUTPUT: usize = 256 << 20;
type Result<T> = std::result::Result<T, String>;

/// Restricts probes to conventional boot names, including distribution suffixes.
pub fn candidate(path: &Path) -> Option<&'static str> {
    let name = path.file_name()?.to_str()?;
    let base = name.split(['-', '.', '_']).next()?;
    if base == "Image"
        && name.starts_with("Image.")
        && !matches!(name, "Image.gz" | "Image.xz" | "Image.zst" | "Image.bin")
    {
        return None;
    }
    match base {
        "limine" if matches!(name, "limine.conf" | "limine.cfg") => Some("boot-limine"),
        "System" if name == "System.map" || name.starts_with("System.map-") => Some("boot-map"),
        "initrd" | "initramfs" | "initrdimg" => Some("boot-initrd"),
        "bzImage" | "vmlinuz" | "vmlinux" | "Image" | "zImage" | "uImage" | "fitImage" => {
            Some("boot-kernel")
        }
        "MLO" | "SPL" | "spl" | "uboot" => Some("boot-loader"),
        "u" if name == "u-boot" || name.starts_with("u-boot.") || name.starts_with("u-boot-") => {
            Some("boot-loader")
        }
        _ => None,
    }
}

/// Identifies a boot format using a filename hint and a bounded source prefix.
pub fn recognize(hint: &str, head: &[u8]) -> Option<&'static str> {
    match hint {
        "boot-limine" => config::recognizes(head).then_some("boot-limine"),
        "boot-map" => kernel::recognizes_map(head).then_some("boot-map"),
        "boot-initrd" => archive::recognizes(head).then_some("boot-initrd"),
        "boot-loader" | "boot-kernel" => images::identify(head, hint == "boot-loader"),
        _ => None,
    }
}

fn check(token: &AtomicBool) -> Result<()> {
    if token.load(Ordering::Relaxed) {
        Err("Boot inspection cancelled".into())
    } else {
        Ok(())
    }
}

fn input(file: &mut File, limit: usize, token: &AtomicBool) -> Result<Vec<u8>> {
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    if len > limit as u64 {
        return Err(format!("Boot input exceeds {} MiB", limit >> 20));
    }
    let mut data = vec![0; len as usize];
    for chunk in data.chunks_mut(128 << 10) {
        check(token)?;
        file.read_exact(chunk).map_err(|e| e.to_string())?;
    }
    Ok(data)
}

/// Builds the lightweight Files strip without retaining the full symbol index.
///
/// # Errors
/// Returns an error for malformed, oversized, cancelled or changed inputs.
pub fn preview(file: &mut File, tag: &str, token: &AtomicBool) -> Result<Inspection> {
    use std::io::Seek;
    let source = super::FileSource::capture_file(file)?;
    file.rewind().map_err(|e| e.to_string())?;
    let data = read(file, tag, token, false)?;
    source.check_file(file)?;
    Ok(data)
}

pub(super) fn read(
    file: &mut File,
    tag: &str,
    token: &AtomicBool,
    full: bool,
) -> Result<Inspection> {
    let limit = match tag {
        "boot-limine" => 1 << 20,
        "boot-map" => 48 << 20,
        _ => INPUT,
    };
    let data = input(file, limit, token)?;
    let mut index = Index::default();
    let mut report = match tag {
        "boot-limine" => config::parse(&data, token)?,
        "boot-map" => kernel::symbols(&data, full, &mut index, token)?,
        "boot-initrd" => archive::parse(&data, &mut index, token)?,
        _ => images::parse(&data, tag, full, &mut index, token)?,
    };
    check(token)?;
    index.archive = tag == "boot-initrd";
    if full && (!index.items.is_empty() || index.archive) {
        index.finish();
        report.limited |= index.partial;
        report.boot = Some(Box::new(index));
    }
    Ok(Inspection {
        report,
        image: None,
    })
}

#[derive(Debug, Clone, Copy)]
enum Codec {
    Gzip,
    Xz,
    Zstd,
}
impl Codec {
    fn detect(b: &[u8]) -> Option<Self> {
        match b {
            [0x1f, 0x8b, 8, ..] => Some(Self::Gzip),
            [0xfd, b'7', b'z', b'X', b'Z', 0, ..] => Some(Self::Xz),
            [0x28, 0xb5, 0x2f, 0xfd, ..] => Some(Self::Zstd),
            _ => None,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Gzip => "gzip",
            Self::Xz => "XZ",
            Self::Zstd => "Zstandard",
        }
    }

    // BufRead decoders leave the following archive (or kernel size trailer)
    // untouched. Limit both the decoder dictionary and expanded output.
    fn decode(self, data: &[u8], limit: usize, token: &AtomicBool) -> Result<(Vec<u8>, usize)> {
        let mut rest = data;
        let output = match self {
            Self::Gzip => inflate(flate2::bufread::GzDecoder::new(&mut rest), limit, token)?,
            Self::Xz => return xz_frame(data, limit, token),
            Self::Zstd => {
                let mut reader = zstd::stream::read::Decoder::with_buffer(&mut rest)
                    .map_err(|e| e.to_string())?
                    .single_frame();
                reader.window_log_max(27).map_err(|e| e.to_string())?;
                inflate(reader, limit, token)?
            }
        };
        let consumed = data.len() - rest.len();
        if consumed == 0 {
            return Err("Empty compression stream".into());
        }
        Ok((output, consumed))
    }
}
fn inflate(mut decoder: impl Read, limit: usize, token: &AtomicBool) -> Result<Vec<u8>> {
    let mut result = Vec::new();
    let mut chunk = vec![0; 128 << 10];
    loop {
        check(token)?;
        let n = decoder
            .read(&mut chunk)
            .map_err(|e| format!("Invalid compressed boot payload · {e}"))?;
        if n == 0 {
            return Ok(result);
        }
        if result.len() + n > limit {
            return Err("Boot expansion limit reached".into());
        }
        result.extend_from_slice(&chunk[..n]);
    }
}

// XzDecoder::read expects EOF after the stream. A following CPIO layer is
// legitimate, so stop directly on liblzma's end marker and keep its cursor.
fn xz_frame(data: &[u8], limit: usize, token: &AtomicBool) -> Result<(Vec<u8>, usize)> {
    use xz2::stream::{Action, Status, Stream};
    let mut stream = Stream::new_stream_decoder(96 << 20, 0).map_err(|e| e.to_string())?;
    let mut result = Vec::new();
    let mut chunk = vec![0; 128 << 10];
    loop {
        check(token)?;
        let start = stream.total_in() as usize;
        let status = stream
            .process(&data[start..], &mut chunk, Action::Run)
            .map_err(|e| e.to_string())?;
        let used = stream.total_in() as usize;
        let written = stream.total_out() as usize - result.len();
        if result.len() + written > limit {
            return Err("Boot expansion limit reached".into());
        }
        result.extend_from_slice(&chunk[..written]);
        if status == Status::StreamEnd {
            return Ok((result, used));
        }
        if used == start && written == 0 {
            return Err("Truncated XZ frame".into());
        }
    }
}
