//! Retain the mounted filesystem's interpretation across authorized unmount.
use super::*;
use little_clip_core::kernel_interface::MountIdentity;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(in crate::service) struct MountView {
    device: u64,
    filesystem: String,
    #[serde(with = "little_clip_core::path_serde")]
    root: PathBuf,
    subvolume: Option<u64>,
    request_driver: String,
    options: Vec<String>,
}

impl MountView {
    pub(super) fn capture(
        drive: &Drive,
        source: Option<&crate::device::Source>,
        restore: bool,
    ) -> Result<Option<Arc<Self>>> {
        if !restore {
            return Ok(None);
        }
        source
            .and_then(crate::device::Source::block_number)
            .map(|device| Self::observe(drive, device).map(Arc::new))
            .transpose()
    }

    fn observe(drive: &Drive, device: u64) -> Result<Self> {
        let path = drive
            .mount
            .as_ref()
            .ok_or("Partition mount is unavailable")?;
        let root = Root::open(path)?;
        let pin = root.directory(Path::new(""), false)?;
        let identity = MountIdentity::pinned(&pin)?;
        let inventory = crate::mounts::inventory()?;
        let mount = discovery::device_mounts(&inventory, device)
            .find(|mount| mount.id == identity.mount && mount.target == root.path)
            .ok_or("Current mounted view cannot be tied to the selected partition")?;
        let options = pathname_options(drive, mount, &root)?
            .into_iter()
            .map(str::to_owned)
            .collect();
        let subvolume = btrfs_subvolume(mount)?;
        let request_driver = if mount.filesystem.starts_with("fuse") {
            drive.filesystem.clone()
        } else {
            mount.filesystem.clone()
        };
        root.validate()?;
        Ok(Self {
            device,
            filesystem: mount.filesystem.clone(),
            root: mount.root.clone(),
            subvolume,
            request_driver,
            options,
        })
    }

    pub(super) fn request_driver(&self) -> &str {
        &self.request_driver
    }

    pub(super) fn mount_options(&self) -> Vec<String> {
        let mut options = self.options.clone();
        if let Some(id) = self.subvolume {
            options.push(format!("subvolid={id}"));
        }
        options
    }

    pub(super) fn confirm(&self, drive: &Drive, require_driver: bool) -> Result<()> {
        let actual = Self::observe(drive, self.device)?;
        if (require_driver && actual.filesystem != self.filesystem)
            || (&actual.root, actual.subvolume, &actual.options)
                != (&self.root, self.subvolume, &self.options)
        {
            return Err(format!(
                "Mounted view differs from the original. Expected {} at filesystem root {} with {:?}. Found {} at filesystem root {} with {:?}",
                self.filesystem,
                little_clip_core::path_address::display_path(&self.root),
                self.mount_options(),
                actual.filesystem,
                little_clip_core::path_address::display_path(&actual.root),
                actual.mount_options()
            ).into());
        }
        Ok(())
    }
}

fn pathname_options(
    drive: &Drive,
    mount: &crate::mounts::Mount,
    root: &Root,
) -> Result<Vec<&'static str>> {
    match mount.filesystem.as_str() {
        "ntfs" | "ntfs3" | "ntfs3_64" => {
            Ok(["nocase", "windows_names", "streams_interface=windows"]
                .into_iter()
                .filter(|name| {
                    mount
                        .super_options
                        .split(|byte| *byte == b',')
                        .any(|option| option == name.as_bytes())
                })
                .collect())
        }
        filesystem if filesystem.starts_with("fuse") && drive.filesystem == "ntfs" => {
            Ok(if root.ntfs_stream_paths(mount)? {
                vec!["streams_interface=windows"]
            } else {
                Vec::new()
            })
        }
        _ => Ok(Vec::new()),
    }
}

fn btrfs_subvolume(mount: &crate::mounts::Mount) -> Result<Option<u64>> {
    if mount.filesystem != "btrfs" {
        return Ok(None);
    }
    // The kernel reports the ID of this mount's root, including when a
    // different subvolume is the filesystem default. Forward only the ID.
    let id = mount
        .super_options
        .split(|byte| *byte == b',')
        .find_map(|option| option.strip_prefix(b"subvolid="))
        .and_then(|value| std::str::from_utf8(value).ok())
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|id| *id != 0)
        .ok_or("Cannot identify the mounted Btrfs subvolume for restoration")?;
    Ok(Some(id))
}

#[cfg(test)]
mod authorization_tests {
    use super::*;
    use std::os::unix::ffi::OsStringExt;

    #[test]
    fn administrative_mount_view_preserves_raw_subvolume_paths_and_options() {
        let view = MountView {
            device: 12,
            filesystem: "btrfs".into(),
            root: PathBuf::from(std::ffi::OsString::from_vec(b"/subvol-\xff".to_vec())),
            subvolume: Some(289),
            request_driver: "btrfs".into(),
            options: vec!["windows_names".into()],
        };
        let encoded = serde_json::to_vec(&view).unwrap();
        let decoded: MountView = serde_json::from_slice(&encoded).unwrap();
        assert_eq!(decoded.root, view.root);
        assert_eq!(decoded.request_driver(), view.request_driver());
        assert_eq!(decoded.mount_options(), view.mount_options());
        assert_eq!(decoded.device, view.device);
        assert_eq!(decoded.filesystem, view.filesystem);
    }
}
