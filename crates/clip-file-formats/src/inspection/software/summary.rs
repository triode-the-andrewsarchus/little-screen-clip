//! Package columns use saved manifests, not filenames or installed software.
mod rpm;

use super::{AtomicBool, File, Package, applications, arch, filesystem, msi};
use std::{
    io::{Read, Seek, SeekFrom},
    sync::atomic::Ordering,
};

#[derive(Default, Debug)]
pub struct PackageInfo {
    pub name: String,
    pub version: String,
    pub build: String,
    pub architecture: String,
    pub size: Option<u64>,
    pub license: String,
    pub vendor: String,
    pub description: String,
    pub dependencies: Option<usize>,
    pub minimum: String,
}

/// Only inspect the retained package. No script, package hook or reference
/// to another file on the host is followed.
pub fn package_info(
    file: &mut File,
    ext: &str,
    cancel: &AtomicBool,
) -> Result<PackageInfo, String> {
    if cancel.load(Ordering::Relaxed) {
        return Err("Package inspection cancelled".into());
    }
    file.rewind().map_err(|e| e.to_string())?;
    let info = match ext {
        "deb" => debian(file, cancel)?,
        "rpm" => rpm::read(file)?,
        "pkg.tar.zst" | "pkg.tar.xz" => {
            let text = arch::manifest(file, ext, 4 << 20, b".PKGINFO", cancel)?;
            let mut package = Package::default();
            arch::fields(&mut package, ".PKGINFO", &text);
            package.summary()
        }
        "msi" => msi::read(file, cancel)?.application_info(ext),
        "appimage" => filesystem::read(file, ext, cancel, false)?
            .0
            .application_info(ext),
        "apk" | "appx" | "msix" | "jar" | "war" | "ear" | "xpi" | "crx" => {
            applications::read(file, ext, cancel, false)?
                .0
                .application_info(ext)
        }
        _ => return Err("Unsupported application package".into()),
    };
    if info.name.is_empty() && matches!(ext, "deb" | "rpm" | "pkg.tar.zst" | "pkg.tar.xz") {
        return Err("Package name missing".into());
    }
    Ok(info)
}

impl Package {
    fn value(&self, keys: &[&str]) -> String {
        keys.iter()
            .find_map(|key| {
                self.fields
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(key))
                    .map(|(_, v)| v.clone())
            })
            .unwrap_or_default()
    }

    fn count(&self, keys: &[&str]) -> Option<usize> {
        (!self.limited).then(|| {
            self.fields
                .iter()
                .filter(|(k, _)| keys.contains(&k.as_str()))
                .count()
        })
    }

    fn summary(&self) -> PackageInfo {
        let version = self.value(&["Version"]);
        PackageInfo {
            name: self.value(&["Name"]),
            build: revision(&version),
            version,
            architecture: self.value(&["Architecture"]),
            size: self.value(&["Installed bytes"]).parse().ok(),
            license: self
                .fields
                .iter()
                .filter(|(k, _)| k == "License")
                .map(|(_, v)| v.as_str())
                .collect::<Vec<_>>()
                .join(", "),
            vendor: self.value(&["Packager"]),
            description: self.value(&["Description"]),
            dependencies: self.count(&["Depends"]),
            ..Default::default()
        }
    }

    fn application_info(&self, ext: &str) -> PackageInfo {
        let mut info = PackageInfo {
            name: self.value(&["Name", "Bundle-Name", "Specification-Title", "Main-Class"]),
            version: self.value(&[
                "Version",
                "Implementation-Version",
                "Bundle-Version",
                "X-AppImage-Version",
            ]),
            architecture: self.value(&["Architecture"]),
            license: self.value(&["License", "Bundle-License"]),
            description: self.value(&["Description", "Bundle-Description", "Comment"]),
            vendor: self.value(&[
                "Publisher label",
                "Publisher",
                "Manufacturer",
                "Implementation-Vendor",
                "Bundle-Vendor",
                "Author",
            ]),
            ..Default::default()
        };
        // Directory rows contain roll-ups. An incomplete list cannot supply
        // an unpacked total, even when the manifest itself is complete.
        if !self.limited && !self.files.is_empty() {
            info.size = self
                .files
                .iter()
                .filter(|(_, kind, _)| kind == "File")
                .try_fold(0u64, |total, (_, _, bytes)| total.checked_add(*bytes));
        }
        match ext {
            "apk" => {
                info.version = self.value(&["versionName"]);
                info.build = self.value(&["versionCode"]);
                info.minimum = self.value(&["minSdkVersion"]);
                info.architecture = self.android_abis();
                info.dependencies = self.count(&["uses-library", "uses-native-library"]);
            }
            "appx" | "msix" => {
                info.minimum = self.value(&["Minimum OS"]);
                info.dependencies = self.count(&["Depends"]);
                info.build = info
                    .version
                    .split('.')
                    .nth(2)
                    .unwrap_or_default()
                    .to_owned();
            }
            "xpi" => info.minimum = self.value(&["Minimum Firefox"]),
            "crx" => info.minimum = self.value(&["Minimum Chrome"]),
            "jar" | "war" | "ear" => {
                info.build = self.value(&["Build-Number"]);
                if !self.limited {
                    let paths = self.value(&["Class-Path"]);
                    info.dependencies = if paths.is_empty() {
                        self.count(&["Bundled dependency"])
                    } else {
                        Some(paths.split_whitespace().count())
                    };
                }
            }
            _ => {}
        }
        info
    }

    fn android_abis(&self) -> String {
        let abis = self
            .files
            .iter()
            .filter_map(|(path, kind, _)| {
                let (abi, name) = path.strip_prefix("lib/")?.split_once('/')?;
                (kind == "File" && name.ends_with(".so") && !name.contains('/')).then_some(abi)
            })
            .collect::<std::collections::BTreeSet<_>>();
        abis.into_iter().collect::<Vec<_>>().join(", ")
    }
}

// Arch pkgrel and Debian revision both follow the last dash. Keep the
// complete version in the Version column, including epochs.
fn revision(version: &str) -> String {
    version
        .rsplit_once('-')
        .map(|(_, release)| release.to_owned())
        .unwrap_or_default()
}

fn debian(file: &mut File, cancel: &AtomicBool) -> Result<PackageInfo, String> {
    let mut lead = [0; 72];
    file.read_exact(&mut lead).map_err(|e| e.to_string())?;
    if !lead.starts_with(b"!<arch>\n")
        || member(lead[8..68].first_chunk().unwrap())? != ("debian-binary", 4)
        || &lead[68..] != b"2.0\n"
    {
        return Err("Expected a Debian package".into());
    }
    let length = file.metadata().map_err(|e| e.to_string())?.len();
    let mut position = 72u64;
    for _ in 1..32 {
        let mut header = [0; 60];
        file.read_exact(&mut header).map_err(|e| e.to_string())?;
        let (name, size) = member(&header)?;
        let end = position
            .checked_add(60)
            .and_then(|n| n.checked_add(size))
            .filter(|&n| n <= length)
            .ok_or("Invalid Debian member size")?;
        if name.starts_with("control.tar") {
            let manifest = arch::manifest(file, name, size, b"control", cancel)?;
            return Ok(control(&manifest));
        }
        position = end + (size & 1);
        file.seek(SeekFrom::Start(position))
            .map_err(|e| e.to_string())?;
    }
    Err("Missing Debian control archive".into())
}

fn member(header: &[u8; 60]) -> Result<(&str, u64), String> {
    if &header[58..] != b"\x60\n" {
        return Err("Invalid ar member".into());
    }
    let name = std::str::from_utf8(&header[..16])
        .map_err(|e| e.to_string())?
        .trim_end_matches([' ', '/']);
    let size = std::str::from_utf8(&header[48..58])
        .ok()
        .and_then(|s| s.trim().parse().ok())
        .ok_or("Invalid ar length")?;
    Ok((name, size))
}

fn control(text: &str) -> PackageInfo {
    let mut info = PackageInfo::default();
    let mut dependency = false;
    let mut relations = String::new();
    for line in text.lines().take_while(|line| !line.is_empty()) {
        if line.starts_with([' ', '\t']) {
            if dependency {
                relations.push_str(line);
            }
            continue;
        }
        dependency = false;
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.to_ascii_lowercase().as_str() {
            "package" => info.name = value.into(),
            "version" => info.version = value.into(),
            "architecture" => info.architecture = value.into(),
            "installed-size" => {
                info.size = value.parse::<u64>().ok().and_then(|k| k.checked_mul(1024))
            }
            "license" => info.license = value.into(),
            "maintainer" => info.vendor = value.into(),
            "description" => info.description = value.into(),
            "pre-depends" | "depends" => {
                dependency = true;
                relations.push(',');
                relations.push_str(value);
            }
            _ => {}
        }
    }
    // Each comma-separated relation is required, even when it offers
    // several alternatives separated by a vertical bar.
    info.dependencies = Some(
        relations
            .split(',')
            .filter(|v| !v.trim().is_empty())
            .count(),
    );
    info.build = revision(&info.version);
    info
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installed_size_and_required_alternative_groups_are_not_conflated() {
        let info = control(
            "Package: foo\nVersion: 2:1.2-3ubuntu1\nInstalled-Size: 120\nDepends: foo | bar (>= 1),\n baz\nPre-Depends: libexample\nRecommends: other\nDescription: Short\n A long detail\n",
        );
        assert_eq!(info.size, Some(120 * 1024));
        assert_eq!(info.dependencies, Some(3));
        assert_eq!(info.build, "3ubuntu1");
        assert_eq!(info.description, "Short");
        assert_eq!(control("Installed-Size: 18446744073709551615").size, None);
    }

    #[test]
    fn rpm_skips_signature_and_prefers_long_size_without_reading_payload() {
        use std::io::Write;
        let mut file = tempfile::tempfile().unwrap();
        let mut data = vec![0; 112];
        data[..4].copy_from_slice(b"\xed\xab\xee\xdb");
        data[96..100].copy_from_slice(b"\x8e\xad\xe8\x01");
        data.extend(b"\x8e\xad\xe8\x01\0\0\0\0");
        let mut store = b"demo\0x86_64\0libA\0rpmlib(Foo)\0libB\0".to_vec();
        let pos = store.len() as u32;
        store.extend((1u64 << 36).to_be_bytes());
        data.extend(4u32.to_be_bytes());
        data.extend((store.len() as u32).to_be_bytes());
        for fields in [
            [1000, 6, 0, 1],
            [1022, 6, 5, 1],
            [1049, 8, 12, 3],
            [5009, 5, pos, 1],
        ] {
            for word in fields {
                data.extend(word.to_be_bytes());
            }
        }
        data.extend(store);
        file.write_all(&data).unwrap();
        let info = package_info(&mut file, "rpm", &false.into()).unwrap();
        assert_eq!(info.name, "demo");
        assert_eq!(info.architecture, "x86_64");
        assert_eq!(info.size, Some(1 << 36));
        assert_eq!(info.dependencies, Some(2));
        file.set_len(data.len() as u64 - 1).unwrap();
        assert!(package_info(&mut file, "rpm", &false.into()).is_err());
        assert!(package_info(&mut file, "rpm", &true.into()).is_err());
    }
}
