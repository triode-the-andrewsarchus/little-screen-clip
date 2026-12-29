//! Inspect package metadata and inventory without invoking installers, scripts,
//! binaries from packages or commands found in desktop entries.
use super::{ImageThumbnail, Inspection, Report, graph, sandbox};
use little_clip_core::file_inventory::format_size;
use std::{fs::File, io::Cursor, sync::atomic::AtomicBool};

/// Shared with Files' read-only RAR and 7-Zip stream worker.
pub const LIBARCHIVE_READER: &str = include_str!("libarchive.py");

#[derive(serde::Deserialize)]
struct Package {
    fields: Vec<(String, String)>,
    files: Vec<(String, String, u64)>,
    limited: bool,
}

pub(super) fn read(file: &mut File, ext: &str, cancel: &AtomicBool) -> Result<Inspection, String> {
    let script = format!(
        "{LIBARCHIVE_READER}\n{}\n{}",
        include_str!("applications.py"),
        include_str!("software.py")
    );
    let out = sandbox::run(file, &script, &[ext.to_owned()], false, cancel)?;
    let split = out
        .iter()
        .position(|b| *b == b'\n')
        .ok_or("Missing package inventory")?;
    let package: Package = serde_json::from_slice(&out[..split]).map_err(|e| e.to_string())?;
    let image = icon(&out[split + 1..]);
    let packed = file.metadata().map_err(|e| e.to_string())?.len();
    let report = package.report(packed, ext)?;
    Ok(Inspection { image, report })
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
            _ => "Arch Linux package",
        });
        report.limited = self.limited;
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
                _ => report.row(key, value, "Package metadata"),
            };
            if !added {
                break;
            }
        }
        let mut groups = std::collections::BTreeMap::<String, u64>::new();
        for (path, kind, size) in &self.files {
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
        let mut count = 0;
        let mut total = 0_u64;
        let first = report.rows.len();
        for (path, kind, size) in self.files {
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
        }
        report.summary = format!(
            "{} on disk · {count} files · {} listed",
            format_size(packed),
            format_size(total)
        );
        graph::file_tree(&mut report, first);
        Ok(report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspection::Visual;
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
    #[ignore = "requires bubblewrap and libarchive"]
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
        // --ro-bind-fd needs a live path as well as a retained descriptor.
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
