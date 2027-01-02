//! Passive filesystem inventories. 7-Zip sees the pinned image only, never
//! the host directory, a mount point or an executable from the image.
mod appimage;
mod headers;

use super::{AtomicBool, File, ImageThumbnail, Inventory, Package, sandbox};
use little_clip_core::CommandRequest;
use std::{
    collections::BTreeMap,
    path::Path,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

pub(super) type Fields = BTreeMap<String, String>;

pub(super) struct Listing {
    pub header: Fields,
    pub entries: Vec<Fields>,
    pub limited: bool,
}

pub(super) fn geometry(
    file: &File,
    ext: &str,
    capacity: u64,
) -> Result<super::super::storage::Geometry, String> {
    let mut header = Package::default();
    let kind = headers::inspect(file, ext, &mut header)?;
    let field = |key: &str| {
        header
            .fields
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, v)| v.as_str())
    };
    let unit = field("Block bytes").and_then(|v| v.parse::<u64>().ok());
    let declared = field("Logical blocks").and_then(|n| n.parse::<u64>().ok()?.checked_mul(unit?));
    let mut image = super::super::storage::Geometry {
        capacity: declared.unwrap_or(capacity),
        format: kind.into(),
        filesystem: if kind == "Iso" { "ISO 9660" } else { kind }.into(),
        unit,
        volume: field("Name").unwrap_or_default().into(),
        partitions: Some(0),
        ..Default::default()
    };
    if kind == "Iso" {
        headers::boot(file, capacity, &mut image);
    }
    Ok(image)
}

fn command(file: &File, deadline: Instant) -> Result<CommandRequest, String> {
    // The distribution's /usr/bin/7z may be a shell wrapper. /bin/sh is
    // intentionally not present inside the worker.
    let tool = ["/usr/lib/7zip/7z", "/usr/lib/p7zip/7z", "/usr/bin/7zz"]
        .into_iter()
        .find(|p| Path::new(p).is_file())
        .unwrap_or("/usr/bin/7z");
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .ok_or("Filesystem inspection timed out")?;
    Ok(sandbox::bind_input(sandbox::request(false), file)?
        .arg(tool)
        .timeout(remaining))
}

fn fields(text: &str) -> Fields {
    text.lines()
        .filter_map(|s| s.split_once(" = "))
        .filter(|(k, _)| {
            matches!(
                *k,
                "Path"
                    | "Mode"
                    | "Folder"
                    | "Offset"
                    | "Size"
                    | "Packed Size"
                    | "Comment"
                    | "Type"
                    | "File System"
                    | "Label"
                    | "ID"
                    | "Sector Size"
                    | "Method"
                    | "Solid"
                    | "CRC"
                    | "Encrypted"
                    | "Blocks"
                    | "Physical Size"
                    | "Free Space"
                    | "Cluster Size"
                    | "Created"
                    | "Modified"
            )
        })
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

fn parse(text: &str, truncated: bool, token: &AtomicBool) -> Result<Listing, String> {
    let (prefix, mut body) = text
        .split_once("\n----------\n")
        .ok_or("Missing filesystem inventory")?;
    // For nested filesystems only the innermost header describes the volume.
    let header = fields(prefix.rsplit("\n--\n").next().unwrap_or_default());
    if truncated {
        body = body
            .rsplit_once("\n\n")
            .map_or("", |(complete, _)| complete);
    }
    let mut entries = Vec::new();
    let mut limited = truncated;
    for record in body.split("\n\n") {
        if token.load(Ordering::Relaxed) {
            return Err("Filesystem inspection cancelled".into());
        }
        if entries.len() == 16_000 {
            limited = true;
            break;
        }
        let item = fields(record);
        if item.contains_key("Path") {
            entries.push(item);
        }
    }
    Ok(Listing {
        header,
        entries,
        limited,
    })
}

pub(super) fn list(
    file: &File,
    fmt: &str,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<Listing, String> {
    // A truncated listing is still useful. Only complete records survive.
    let out = command(file, deadline)?
        .args(["l", &format!("-t{fmt}"), "-slt", "/input"])
        .max_output_bytes(8 << 20)
        .run_cancellable(cancel)
        .map_err(|e| e.to_string())?;
    if !out.status.success() && !out.stdout_truncated {
        return Err(format!(
            "Could not list filesystem. {}",
            out.stderr_lossy().trim()
        ));
    }
    parse(
        &String::from_utf8_lossy(&out.stdout),
        out.stdout_truncated,
        cancel,
    )
}

fn volume_fields(package: &mut Package, header: &Fields) {
    let get = |key| header.get(key).map_or("", String::as_str);
    let kind = get("File System");
    package.field(
        "Filesystem",
        if kind.is_empty() { get("Type") } else { kind },
    );
    package.field("Name", get("Label"));
    for key in [
        "ID",
        "Method",
        "Physical Size",
        "Free Space",
        "Sector Size",
        "Cluster Size",
        "Created",
        "Modified",
    ] {
        package.field(key, get(key));
    }
}

fn kind(entry: &Fields) -> &'static str {
    match entry.get("Mode").and_then(|s| s.as_bytes().first()) {
        Some(b'-') => "File",
        Some(b'd') => "Directory",
        Some(b'l') => "Symbolic link",
        Some(_) => "Special",
        None => match entry.get("Folder").map(String::as_str) {
            Some("+") => "Directory",
            Some("-") => "File",
            _ => "Special",
        },
    }
}

impl Listing {
    fn populate(
        self,
        package: &mut Package,
        mut app: Option<&mut appimage::Selection>,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let mut inventory = Inventory::default();
        package.limited |= self.limited;
        for item in self.entries {
            if cancel.load(Ordering::Relaxed) {
                return Err("Filesystem inspection cancelled".into());
            }
            if inventory.full() {
                package.limited = true;
                break;
            }
            let path = &item["Path"];
            if path.is_empty() || path.starts_with(['-', '@', '/']) {
                continue;
            }
            let mode = kind(&item);
            let size = item
                .get("Size")
                .filter(|s| !s.is_empty())
                .map_or(Ok(0), |s| s.parse::<u64>())
                .map_err(|_| "Invalid filesystem member size")?;
            if let Some(name) = inventory.add(path, mode, size)
                && let Some(selected) = &mut app
                && mode == "File"
                && (1..=2 << 20).contains(&size)
            {
                selected.consider(path, &name, size);
            }
        }
        inventory.finish(package);
        Ok(())
    }
}

pub(super) fn inventory(
    file: &File,
    fmt: &str,
    package: &mut Package,
    cancel: &AtomicBool,
    deadline: Instant,
) -> Result<(), String> {
    // Whole images use their own byte offsets. Nested volumes (e.g. FAT.MBR)
    // have no direct mapping from member offsets to the outer file.
    match fmt {
        "Iso" => headers::iso(file, package)?,
        "SquashFS" => headers::squash(file, package)?,
        _ => {}
    }
    let listing = list(file, fmt, cancel, deadline)?;
    volume_fields(package, &listing.header);
    listing.populate(package, None, cancel)
}

pub(super) fn read(
    file: &File,
    ext: &str,
    cancel: &AtomicBool,
    with_icon: bool,
) -> Result<(Package, Option<ImageThumbnail>), String> {
    let deadline = Instant::now() + Duration::from_secs(if with_icon { 12 } else { 3 });
    let mut package = Package::default();
    let fmt = headers::inspect(file, ext, &mut package)?;
    let mut selected = (ext == "appimage").then(appimage::Selection::default);
    let listing = match list(file, fmt, cancel, deadline) {
        Ok(listing) => listing,
        // A verified ELF header still provides the CPU when the optional
        // archive helper cannot read the embedded filesystem.
        Err(_) if selected.is_some() && !with_icon && !cancel.load(Ordering::Relaxed) => {
            package.limited = true;
            return Ok((package, None));
        }
        Err(e) => return Err(e),
    };
    listing.populate(&mut package, selected.as_mut(), cancel)?;
    let image = match selected {
        Some(app) => app.extract(file, &mut package, cancel, deadline, with_icon)?,
        None => None,
    };
    Ok((package, image))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspection::fixture;
    use std::os::unix::fs::FileExt;

    #[test]
    fn nested_volume_keeps_only_complete_records_and_preserves_special_types() {
        let listing = concat!(
            "--\nType = MBR\nID = outer\n--\nType = FAT\nLabel = ATLAS\n----------\n",
            "Path = notes/tide.txt\nFolder = -\nSize = 7\n\n",
            "Path = link\nMode = lrwxrwxrwx\nFolder = -\nSize = 4\n\n",
            "Path = dev\nMode = crw-r--r--\nFolder = -\n\n",
            "Path = incomplete\nSize = 12"
        );
        let cancel = AtomicBool::new(false);
        let parsed = parse(listing, true, &cancel).unwrap();
        let mut package = Package::default();
        volume_fields(&mut package, &parsed.header);
        parsed.populate(&mut package, None, &cancel).unwrap();
        assert!(package.limited);
        assert_eq!(
            package.fields,
            [
                ("Filesystem".into(), "FAT".into()),
                ("Name".into(), "ATLAS".into())
            ]
        );
        assert_eq!(
            package.files,
            [
                ("dev".into(), "Special".into(), 0),
                ("link".into(), "Symbolic link".into(), 4),
                ("notes".into(), "Directory".into(), 7),
                ("notes/tide.txt".into(), "File".into(), 7),
            ]
        );
        assert!(parse(listing, false, &AtomicBool::new(true)).is_err());
    }

    #[test]
    fn option_like_names_and_unsafe_paths_are_never_member_requests() {
        let mut doc = String::from("Type = SquashFS\n----------\n");
        for path in [
            "-o.desktop",
            "@input.desktop",
            "/absolute.desktop",
            "../escape.desktop",
        ] {
            doc.push_str(&format!("Path = {path}\nFolder = -\nSize = 1\n\n"));
        }
        let cancel = AtomicBool::new(false);
        let mut pkg = Package::default();
        let mut app = appimage::Selection::default();
        parse(&doc, false, &cancel)
            .unwrap()
            .populate(&mut pkg, Some(&mut app), &cancel)
            .unwrap();
        assert!(pkg.files.is_empty());
        assert!(pkg.limited);
    }

    #[test]
    fn read_header_maps_and_reject_truncated_files_before_launch() {
        let mut package = Package::default();
        assert_eq!(
            headers::inspect(&fixture("harbor.iso"), "iso", &mut package).unwrap(),
            "Iso"
        );
        assert_eq!(package.fields[0], ("Name".into(), "HARBOR".into()));
        assert_eq!(package.ranges[1].0, 32768);
        let mut package = Package::default();
        headers::inspect(&fixture("harbor.squashfs"), "sqfs", &mut package).unwrap();
        assert_eq!(package.fields[1].1, "zstd");
        assert!(package.ranges.windows(2).all(|pair| pair[0].1 == pair[1].0));
        let empty = tempfile::tempfile().unwrap();
        for ext in ["iso", "sqfs", "appimage"] {
            assert!(read(&empty, ext, &AtomicBool::new(false), true).is_err());
        }
    }

    #[test]
    #[ignore = "requires bubblewrap and 7-Zip"]
    fn isolated_iso_squashfs_and_type_two_appimage() {
        let cancel = AtomicBool::new(false);
        let temp = tempfile::NamedTempFile::new().unwrap();
        let file = temp.as_file();
        file.write_all_at(b"\x7fELF\x02\x01\x01\0AI\x02\0\0\0\0\0\0\0\x3e\0", 0)
            .unwrap();
        let mut data = [0; 4096];
        fixture("harbor.squashfs")
            .read_exact_at(&mut data, 0)
            .unwrap();
        file.write_all_at(&data, 4096).unwrap();
        for (input, ext) in [
            (fixture("harbor.iso"), "iso"),
            (fixture("harbor.squashfs"), "squashfs"),
            (temp.reopen().unwrap(), "appimage"),
        ] {
            let (pkg, _) = read(&input, ext, &cancel, true).unwrap();
            assert!(!pkg.limited);
            assert!(
                pkg.files
                    .iter()
                    .any(|(p, _, size)| p.eq_ignore_ascii_case("notes/tides.txt") && *size == 17)
            );
        }
    }
}
