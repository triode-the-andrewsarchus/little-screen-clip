//! Inspect package and disk inventories without mounting images or invoking
//! installers, scripts, binaries from packages or commands in desktop entries.
mod applications;
mod arch;
mod disk;
mod filesystem;
mod msi;
pub mod packing;
pub(super) mod summary;

use super::{ImageThumbnail, Inspection, Report, sandbox};
use little_clip_core::file_inventory::format_size;
use std::{collections::BTreeMap, fs::File, io::Cursor, sync::atomic::AtomicBool};

/// Shared with Files' read-only RAR, Cabinet and 7-Zip stream worker.
pub const LIBARCHIVE_READER: &str = include_str!("libarchive.py");

pub(super) fn geometry(file: &File, ext: &str) -> Result<super::storage::Geometry, String> {
    let capacity = file.metadata().map_err(|e| e.to_string())?.len();
    match ext {
        "dmg" | "img" => disk::geometry(file, ext, capacity),
        _ => filesystem::geometry(file, ext, capacity),
    }
}

#[derive(Default, serde::Deserialize)]
struct Package {
    #[serde(skip)]
    ranges: Vec<(u64, u64, usize, String)>,
    fields: Vec<(String, String)>,
    files: Vec<(String, String, u64)>,
    limited: bool,
}

impl Package {
    fn region(&mut self, label: &str, offset: u64, length: u64, value: Option<&str>) {
        let index = self.fields.len();
        if let Some(value) = value.filter(|s| !s.is_empty()) {
            self.field(label, value);
        } else {
            self.field(label, &format!("{length} bytes at {offset}"));
        }
        if self.fields.len() > index && length > 0 {
            if let Some(end) = offset.checked_add(length) {
                self.ranges.push((offset, end, index, label.into()));
            } else {
                self.limited = true;
            }
        }
    }

    fn field(&mut self, key: &str, value: &str) {
        if value.is_empty() {
            return;
        }
        if self.fields.len() >= 384 {
            self.limited = true;
            return;
        }
        let clipped: String = value.chars().take(2048).collect();
        self.limited |= clipped.len() < value.len();
        self.fields.push((key.chars().take(64).collect(), clipped));
    }
}

#[derive(Default)]
struct Inventory {
    files: BTreeMap<String, (&'static str, u64)>,
    name_bytes: usize,
    limited: bool,
}

impl Inventory {
    fn full(&self) -> bool {
        self.name_bytes >= 1 << 20 || self.files.len() >= 10_000
    }

    fn finish(self, package: &mut Package) {
        package.files = self
            .files
            .into_iter()
            .map(|(name, (kind, size))| (name, kind.into(), size))
            .collect();
        package.limited |= self.limited;
    }

    fn add(&mut self, path: &str, kind: &'static str, size: u64) -> Option<String> {
        if self.full() || path.len() > 512 || size > 1 << 46 || path.chars().any(char::is_control) {
            self.limited = true;
            return None;
        }
        let parts: Vec<_> = path
            .split('/')
            .filter(|s| !matches!(*s, "" | "."))
            .collect();
        if parts.len() > 32 || parts.contains(&"..") {
            self.limited = true;
            return None;
        }
        let name = parts.join("/");
        if name.is_empty() || self.files.contains_key(&name) {
            return None;
        }
        let size = if kind == "Directory" { 0 } else { size };
        self.name_bytes += name.len();
        self.files.insert(name.clone(), (kind, size));
        for (end, _) in name.match_indices('/') {
            let parent = &name[..end];
            let (kind, total) = self.files.entry(parent.into()).or_insert_with(|| {
                self.name_bytes += parent.len();
                ("Directory", 0)
            });
            if *kind == "Directory" {
                *total += size;
            }
        }
        Some(name)
    }
}

pub(super) fn read(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
    let (package, image) = match ext {
        "jar" | "war" | "ear" | "crx" | "xpi" | "apk" | "appx" | "msix" => {
            applications::read(file, ext, cancel, true)?
        }
        "pkg.tar.zst" | "pkg.tar.xz" => arch::read(file, ext, cancel)?,
        "msi" => (msi::read(file, cancel)?, None),
        "img" | "dmg" => (disk::read(file, ext, cancel)?, None),
        "iso" | "squashfs" | "sqfs" | "appimage" => filesystem::read(file, ext, cancel, true)?,
        "deb" | "rpm" | "cab" => isolated(file, ext, cancel)?,
        _ => return Err("Unrecognized package type".into()),
    };
    let packed = file.metadata().map_err(|e| e.to_string())?.len();
    let report = package.report(packed, ext)?;
    Ok(Inspection { image, report })
}

fn block<const N: usize>(file: &File, offset: u64) -> Result<[u8; N], String> {
    use std::os::unix::fs::FileExt;
    let mut data = [0; N];
    file.read_exact_at(&mut data, offset)
        .map_err(|e| e.to_string())?;
    Ok(data)
}

fn isolated(
    file: &File,
    ext: &str,
    cancel: &AtomicBool,
) -> Result<(Package, Option<ImageThumbnail>), String> {
    let adapter = if ext == "cab" {
        include_str!("windows.py")
    } else {
        ""
    };
    let script = format!(
        "{LIBARCHIVE_READER}\n{adapter}\n{}",
        include_str!("software.py")
    );
    let out = sandbox::run(file, &script, &[ext.to_owned()], false, cancel)?;
    let split = out
        .iter()
        .position(|b| *b == b'\n')
        .ok_or("Missing package inventory")?;
    let package: Package = serde_json::from_slice(&out[..split]).map_err(|e| e.to_string())?;
    Ok((package, icon(&out[split + 1..])))
}

fn desktop_fields(package: &mut Package, text: &str, name_label: &str) {
    let mut active = false;
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            active = line == "[Desktop Entry]";
        }
        if active && let Some((key, value)) = line.split_once('=') {
            match key {
                "Name" => package.field(name_label, value),
                "Comment" | "Categories" | "Icon" | "X-AppImage-Version" => {
                    package.field(key, value)
                }
                _ => {}
            }
        }
    }
}

fn icon_rank(name: &str) -> u8 {
    if name == ".DirIcon" {
        4
    } else if !name.to_ascii_lowercase().ends_with(".png") {
        0
    } else if !name.contains('/') || name.contains("/pixmaps/") {
        3
    } else if name.contains("/icons/") && name.contains("/apps/") {
        if name.contains("/128x128/") || name.contains("/256x256/") {
            2
        } else {
            1
        }
    } else {
        0
    }
}

fn icon(data: &[u8]) -> Option<ImageThumbnail> {
    if data.len() > 2 << 20 {
        return None;
    }
    let format = image::guess_format(data).ok()?;
    if !matches!(format, image::ImageFormat::Png | image::ImageFormat::WebP) {
        return None;
    }
    let mut reader = image::ImageReader::with_format(Cursor::new(data), format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    limits.max_alloc = Some(16 << 20);
    reader.limits(limits);
    let small = reader.decode().ok()?.thumbnail(160, 160);
    Some(ImageThumbnail::from_rgba(small.into_rgba8()))
}

impl Package {
    fn report(self, packed: u64, ext: &str) -> Result<Report, String> {
        let mut report = Report::new(match ext {
            "apk" => "Android application",
            "xpi" => "Firefox extension",
            "crx" => "Chrome extension",
            "jar" => "Java archive",
            "war" => "Java web archive",
            "ear" => "Java enterprise archive",
            "iso" => "ISO 9660",
            "squashfs" | "sqfs" => "SquashFS",
            "deb" => "Debian package",
            "rpm" => "RPM package",
            "appimage" => "AppImage",
            "msi" => "Windows Installer",
            "msix" => "MSIX application",
            "appx" => "AppX application",
            "cab" => "Windows Cabinet",
            "dmg" => "Apple disk image",
            "img" => "Raw disk image",
            _ => "Arch Linux package",
        });
        report.limited = self.limited;
        let disk = matches!(ext, "dmg" | "img");
        for (key, value) in self.fields {
            if key == "Name" {
                report.title += &format!(" · {}", value.chars().take(120).collect::<String>());
            }
            let added = match key.as_str() {
                "Install script" => report.row(key, "Text preview", value),
                "Description" => report.row(
                    key,
                    value.lines().next().unwrap_or_default().to_owned(),
                    value,
                ),
                _ if disk => report.row(key, value, "Disk image metadata"),
                _ => report.row(key, value, "Package metadata"),
            };
            if !added {
                break;
            }
        }
        if !self.ranges.is_empty() {
            report.map_size(packed, "bytes");
            for (start, end, row, kind) in self.ranges {
                report.map_range(start, end, row, &kind);
            }
        }
        inventory(report, self.files, packed, disk)
    }
}

fn inventory(
    mut report: Report,
    files: Vec<(String, String, u64)>,
    packed: u64,
    disk: bool,
) -> Result<Report, String> {
    storage_summary(&mut report, &files);
    let mut sizes = Vec::new();
    let mut count = 0;
    let mut total = 0_u64;
    let first = report.rows.len();
    for (path, kind, size) in files {
        let value = if kind == "Directory" {
            format!("{} · contents", format_size(size))
        } else {
            count += 1;
            total = total
                .checked_add(size)
                .ok_or("Package inventory size overflow")?;
            format_size(size)
        };
        if !report.row(path, value, format!("{kind} · {size} bytes")) {
            break;
        }
        sizes.push(if kind == "Directory" { 0 } else { size });
    }
    report.summary = if count == 0 {
        let kind = if disk { "image" } else { "package" };
        format!("{} on disk · {kind} metadata only", format_size(packed))
    } else {
        format!(
            "{} on disk · {count} file{} · {} listed",
            format_size(packed),
            if count == 1 { "" } else { "s" },
            format_size(total)
        )
    };
    report.inventory(first, &sizes);
    Ok(report)
}

fn storage_summary(report: &mut Report, files: &[(String, String, u64)]) {
    let mut groups = std::collections::BTreeMap::<String, u64>::new();
    for (path, kind, size) in files {
        if kind != "Directory" {
            let group = path.split_once('/').map_or("(root)", |(dir, _)| dir);
            *groups.entry(group.to_owned()).or_default() += size;
        }
    }
    let mut groups: Vec<_> = groups.into_iter().collect();
    groups.sort_by_key(|(_, size)| std::cmp::Reverse(*size));
    for (dir, size) in groups.into_iter().take(8) {
        report.row(
            "Storage",
            format!("{} · {dir}", format_size(size)),
            format!("{size} bytes · listed file sizes before compression"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspection::Visual;

    fn sample(ext: &str) -> Vec<u8> {
        let path = concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../scripts/doc_disk_samples.py"
        );
        let source = File::open(path).unwrap();
        let script = format!(
            "{}\nimport sys\nsys.stdout.buffer.write({})",
            std::fs::read_to_string(path).unwrap(),
            match ext {
                "msi" => "atlas_installer()",
                "img" => "atlas_volume()",
                "dmg" => "udif(atlas_volume())",
                _ => unreachable!(),
            }
        );
        sandbox::run(&source, &script, &[], false, &AtomicBool::new(false)).unwrap()
    }

    fn inspect(ext: &str, bytes: &[u8]) -> Result<Report, String> {
        let package = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(package.path(), bytes).unwrap();
        let mut file = File::open(package.path()).unwrap();
        read(&mut file, ext, &AtomicBool::new(false)).map(|i| i.report)
    }

    #[test]
    #[ignore = "uses a Python fixture generator in bubblewrap"]
    fn installer_follows_directory_refs_and_decodes_column_major_sizes() {
        let bytes = sample("msi");
        let report = inspect("msi", &bytes).unwrap();
        assert!(report.title.contains("Atlas Field Notes"));
        assert!(
            report
                .rows
                .iter()
                .any(|r| r.name == "Version" && r.value == "1.3.0")
        );
        assert!(
            report
                .rows
                .iter()
                .any(|r| r.name == "Atlas/Tide readings.csv" && r.detail.contains("9600 bytes"))
        );
        assert!(!report.limited);
        assert!(inspect("msi", &bytes[..512]).is_err());
    }

    #[test]
    #[ignore = "requires bubblewrap and 7-Zip"]
    fn disk_images_list_volume_files_and_reject_bad_offsets() {
        let image = sample("img");
        let mut mbr = vec![0_u8; 512];
        mbr[450] = 1; // FAT12
        mbr[454] = 1; // first LBA
        mbr[458] = 128;
        mbr[510..].copy_from_slice(&[0x55, 0xaa]);
        mbr.extend_from_slice(&image);
        let mut dmg = sample("dmg");
        for (ext, bytes, expected) in [
            ("img", &image, "Filesystem"),
            ("img", &mbr, "Partition"),
            ("dmg", &dmg, "Section"),
        ] {
            let report = inspect(ext, bytes).unwrap();
            assert!(report.title.contains("ATLAS"));
            assert!(report.rows.iter().any(|r| r.name == expected));
            assert!(report.rows.iter().any(|r| r.name == "TIDES.CSV"));
            assert!(!report.storage.tree.is_empty());
            let layout = report.storage.map.unwrap();
            assert_eq!(layout.size, bytes.len() as u64);
            assert!(!layout.ranges.is_empty());
            if expected == "Filesystem" {
                let used = layout.ranges.iter().find(|r| r.kind == "In use").unwrap();
                assert_eq!((used.start, used.end), (2048, 3584));
            }
            assert!(
                layout
                    .ranges
                    .iter()
                    .all(|r| r.end <= layout.size && r.row < report.rows.len())
            );
            assert!(!report.limited);
        }
        let xml = dmg.len() - 512 + 216;
        dmg[xml..xml + 8].fill(0xff);
        assert!(inspect("dmg", &dmg).is_err());
        assert!(inspect("img", &[0_u8; 512]).is_err());
    }

    #[test]
    #[ignore = "requires bubblewrap and libarchive"]
    fn synthetic_debian_package_has_tree_metadata_and_embedded_icon() {
        let mut file = File::open(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/harbor.deb"
        ))
        .unwrap();
        let Inspection { report, image } = read(&mut file, "deb", &AtomicBool::new(false)).unwrap();
        assert!(report.title.contains("harbor"));
        assert!(
            report
                .rows
                .iter()
                .any(|r| r.name == "Depends" && r.value == "libc6 (>= 2.34)")
        );
        let i = report
            .rows
            .iter()
            .position(|r| r.name == "usr/bin/harbor")
            .unwrap();
        let Visual::Graph(g) = report.visual else {
            panic!("Expected inventory tree")
        };
        assert_eq!(report.rows[g.nodes[i].parent.unwrap()].name, "usr/bin");
        assert!(image.is_some());
    }

    #[test]
    fn arch_install_script_is_inspected_as_text() {
        let mut archive = tar::Builder::new(Vec::new());
        for (name, content) in [
            (".PKGINFO", "pkgname = harbor\ndepend = libdemo\n"),
            (".BUILDINFO", "buildtool = sample tool\n"),
            (".INSTALL", "post_install() { echo sample; }"),
            ("usr/share/harbor/notice", "sample"),
        ] {
            let mut header = tar::Header::new_ustar();
            header.set_size(content.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            archive
                .append_data(&mut header, name, content.as_bytes())
                .unwrap();
        }
        let zstd = zstd::stream::encode_all(&archive.into_inner().unwrap()[..], 1).unwrap();
        let package = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(package.path(), zstd).unwrap();
        let mut file = File::open(package.path()).unwrap();
        let inspection = read(&mut file, "pkg.tar.zst", &AtomicBool::new(false)).unwrap();
        let rows = &inspection.report.rows;
        assert!(
            rows.iter()
                .any(|r| r.name == "Install script" && r.detail.contains("post_install"))
        );
        assert!(
            rows.iter()
                .any(|r| r.name == "Build tool" && r.value == "sample tool")
        );
        assert!(
            rows.iter()
                .any(|r| r.name == "Depends" && r.value == "libdemo")
        );
    }
}

#[cfg(test)]
#[path = "windows_tests.rs"]
mod windows_tests;
