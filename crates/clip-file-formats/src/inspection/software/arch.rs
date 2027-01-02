//! Passive, streaming Arch package inspection. TAR entry names are labels only.
//! Scripts, desktop commands, symlinks and hard links are never followed.
use super::{File, ImageThumbnail, Inventory, Package, desktop_fields, icon, icon_rank};
use std::{
    io::{self, Read, Seek},
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

const MAX_DECODED: u64 = 128 << 20;
const MAX_MEMBER: u64 = 2 << 20;

// Check both sides of the decoder, including discarded TAR payloads, extended
// headers and compressed streams that consume input without producing bytes.
struct Guarded<'a, R> {
    inner: R,
    cancel: &'a AtomicBool,
    deadline: Instant,
}

impl<R: Read> Read for Guarded<'_, R> {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if self.cancel.load(Ordering::Relaxed) {
            return Err(io::Error::other("Package inspection cancelled"));
        }
        if Instant::now() > self.deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Package inspection timed out",
            ));
        }
        let len = output.len().min(64 << 10);
        self.inner.read(&mut output[..len])
    }
}

pub(super) fn read(
    file: &mut File,
    ext: &str,
    cancel: &AtomicBool,
) -> Result<(Package, Option<ImageThumbnail>), String> {
    file.rewind().map_err(|e| e.to_string())?;
    let mut stream = compressed(file, ext, 512 << 20, cancel, 8)?.take(MAX_DECODED + 1);
    let mut state = Scan::default();
    let result = state.scan(&mut stream);
    if stream.limit() == 0 {
        state.package.limited = true;
    } else {
        result.map_err(|e| e.to_string())?;
    }
    if !state.package.fields.iter().any(|(key, _)| key == "Name") {
        return Err("Missing Arch package name in .PKGINFO".into());
    }
    state.inventory.finish(&mut state.package);
    Ok((state.package, state.image))
}

// Both the full Arch reader and the small package manifests bound native
// decoder memory, source bytes, wall time and decoded bytes independently.
fn compressed<'a>(
    file: &'a mut File,
    ext: &str,
    limit: u64,
    cancel: &'a AtomicBool,
    seconds: u64,
) -> Result<impl Read + 'a, String> {
    let deadline = Instant::now() + Duration::from_secs(seconds);
    let input = Guarded {
        inner: file.take(limit),
        cancel,
        deadline,
    };
    let decoder: Box<dyn Read + 'a> = match ext {
        "pkg.tar.xz" | "control.tar.xz" => {
            let stream =
                xz2::stream::Stream::new_stream_decoder(96 << 20, xz2::stream::CONCATENATED)
                    .map_err(|e| e.to_string())?;
            Box::new(xz2::read::XzDecoder::new_stream(input, stream))
        }
        "pkg.tar.zst" | "control.tar.zst" => {
            let mut stream = zstd::stream::Decoder::new(input).map_err(|e| e.to_string())?;
            stream.window_log_max(27).map_err(|e| e.to_string())?;
            Box::new(stream)
        }
        "control.tar.gz" => Box::new(flate2::read::GzDecoder::new(input)),
        "control.tar.bz2" => Box::new(bzip2::read::BzDecoder::new(input)),
        "control.tar" => Box::new(input),
        _ => return Err("Unsupported package metadata compression".into()),
    };
    Ok(Guarded {
        inner: decoder,
        cancel,
        deadline,
    })
}

/// Read one small control file without decompressing the rest of the
/// installation archive. The caller positions the pinned input at its TAR.
pub(super) fn manifest(
    file: &mut File,
    ext: &str,
    limit: u64,
    name: &[u8],
    cancel: &AtomicBool,
) -> Result<String, String> {
    let input = compressed(file, ext, limit.min(4 << 20), cancel, 2)?.take(8 << 20);
    let mut archive = tar::Archive::new(input);
    for item in archive.entries().map_err(|e| e.to_string())?.take(256) {
        let mut item = item.map_err(|e| e.to_string())?;
        let path = item.path_bytes();
        if path.strip_prefix(b"./").unwrap_or(&path) != name {
            continue;
        }
        if !item.header().entry_type().is_file() || item.size() > 512 << 10 {
            return Err("Invalid or oversized package manifest".into());
        }
        let mut text = String::new();
        item.read_to_string(&mut text).map_err(|e| e.to_string())?;
        if text.len() as u64 != item.size() {
            return Err("Truncated package manifest".into());
        }
        return Ok(text);
    }
    Err("Missing package metadata in archive prefix".into())
}

#[derive(Default)]
struct Scan {
    package: Package,
    inventory: Inventory,
    image: Option<ImageThumbnail>,
    rank: u8,
    attempts: usize,
    desktop: bool,
}

impl Scan {
    fn scan(&mut self, stream: &mut impl Read) -> io::Result<()> {
        let mut tar = tar::Archive::new(stream);
        tar.set_ignore_zeros(true);
        for (i, entry) in tar.entries()?.enumerate() {
            if i >= 16_000 || self.inventory.full() {
                self.package.limited = true;
                return Ok(());
            }
            let mut entry = entry?;
            let path = entry.path_bytes();
            let path = String::from_utf8_lossy(&path);
            let kind = match entry.header().entry_type() {
                tar::EntryType::Regular | tar::EntryType::Continuous => "File",
                tar::EntryType::Directory => "Directory",
                tar::EntryType::Link => "Hard link",
                tar::EntryType::Symlink => "Symbolic link",
                _ => "Special",
            };
            let Some(name) = self.inventory.add(&path, kind, entry.size()) else {
                continue;
            };
            if kind == "File" && (1..=MAX_MEMBER).contains(&entry.size()) {
                self.inspect(&name, &mut entry)?;
            }
        }
        Ok(())
    }

    fn inspect(&mut self, name: &str, entry: &mut tar::Entry<'_, impl Read>) -> io::Result<()> {
        let metadata = matches!(name, ".PKGINFO" | ".BUILDINFO" | ".INSTALL");
        let desktop = name.ends_with(".desktop") && !self.desktop;
        let rank = icon_rank(name);
        if !metadata && !desktop && (rank <= self.rank || self.attempts >= 8) {
            return Ok(());
        }
        let mut bytes = vec![0; entry.size() as usize];
        entry.read_exact(&mut bytes)?;
        if metadata {
            fields(&mut self.package, name, &String::from_utf8_lossy(&bytes));
        } else if desktop {
            self.desktop = true;
            desktop_fields(
                &mut self.package,
                &String::from_utf8_lossy(&bytes),
                "Application",
            );
        } else {
            self.attempts += 1;
            if let Some(image) = icon(&bytes) {
                self.image = Some(image);
                self.rank = rank;
            }
        }
        Ok(())
    }
}

pub(super) fn fields(package: &mut Package, name: &str, text: &str) {
    if name == ".INSTALL" {
        package.field("Install script", text);
        return;
    }
    for (key, value) in text.lines().filter_map(|line| line.split_once(" = ")) {
        let label = match (name, key) {
            (".BUILDINFO", "buildtool") => "Build tool",
            (".BUILDINFO", "buildtoolver") => "Tool version",
            (".BUILDINFO", "pkgbuild_sha256sum") => "PKGBUILD digest",
            (".BUILDINFO", "builddir") => "Build directory",
            (".BUILDINFO", _) => continue,
            (_, "pkgname") => "Name",
            (_, "pkgver") => "Version",
            (_, "pkgdesc") => "Description",
            (_, "arch") => "Architecture",
            (_, "license") => "License",
            (_, "size") => "Installed bytes",
            (_, "url") => "Homepage",
            (_, "depend") => "Depends",
            (_, "optdepend") => "Optional",
            (_, "provides") => "Provides",
            (_, "conflict") => "Conflicts",
            (_, "packager") => "Packager",
            _ => continue,
        };
        package.field(label, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn xz_keeps_repeated_dependencies_and_lists_links_without_reading_them() {
        let mut tar = tar::Builder::new(Vec::new());
        for (name, data) in [
            (
                ".PKGINFO",
                "pkgname = harbor\ndepend = widget\ndepend = libdemo>=1\n",
            ),
            (
                "usr/share/applications/app.desktop",
                "[Desktop Entry]\nName=Harbor\nExec=ignored\n[Desktop Action Hidden]\nName=Other\n",
            ),
        ] {
            let mut header = tar::Header::new_gnu();
            header.set_size(data.len() as u64);
            header.set_mode(0o644);
            tar.append_data(&mut header, name, data.as_bytes()).unwrap();
        }
        let mut link = tar::Header::new_gnu();
        link.set_size(0);
        link.set_entry_type(tar::EntryType::Symlink);
        tar.append_link(&mut link, ".INSTALL", ".PKGINFO").unwrap();

        let mut output = xz2::write::XzEncoder::new(tempfile::tempfile().unwrap(), 1);
        output.write_all(&tar.into_inner().unwrap()).unwrap();
        let mut file = output.finish().unwrap();
        let token = AtomicBool::new(false);
        let summary = super::super::summary::package_info(&mut file, "pkg.tar.xz", &token).unwrap();
        assert_eq!(summary.name, "harbor");
        assert_eq!(summary.dependencies, Some(2));
        let (pkg, _) = read(&mut file, "pkg.tar.xz", &token).unwrap();
        assert_eq!(
            pkg.fields,
            [
                ("Name".into(), "harbor".into()),
                ("Depends".into(), "widget".into()),
                ("Depends".into(), "libdemo>=1".into()),
                ("Application".into(), "Harbor".into()),
            ]
        );
        assert!(
            pkg.files
                .iter()
                .any(|(name, kind, _)| name == ".INSTALL" && kind == "Symbolic link")
        );
        assert!(!pkg.limited);
        assert!(read(&mut file, "pkg.tar.zst", &token).is_err());
        assert!(read(&mut file, "pkg.tar.xz", &AtomicBool::new(true)).is_err());
        file.set_len(file.metadata().unwrap().len() - 4).unwrap();
        assert!(read(&mut file, "pkg.tar.xz", &token).is_err());
    }
}
