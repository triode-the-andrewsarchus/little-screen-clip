//! Local runtime evidence for the exact mounted view created by image admission.
use super::*;
use crate::mounts::Lifetime;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ImageMount {
    backup: String,
    #[serde(with = "little_clip_core::path_serde")]
    image: PathBuf,
    #[serde(with = "little_clip_core::path_serde")]
    path: PathBuf,
    object: String,
    #[serde(flatten)]
    lifetime: Lifetime,
}
impl ImageMount {
    pub(super) fn capture(backup: &Backup, root: &Root) -> Result<Self> {
        if backup.kind != BackupKind::Image {
            return Err("Cannot establish image mount context".into());
        }
        let pin = root.directory(Path::new(""), false)?;
        read_only(&pin)?;
        let observation = Self {
            backup: backup.id.clone(),
            image: backup.path.clone(),
            path: root.path.clone(),
            object: backup
                .loop_object
                .clone()
                .ok_or("Missing image loop owner")?,
            lifetime: Lifetime::capture(&pin)?,
        };
        root.validate()?;
        Ok(observation)
    }
    pub(crate) fn load(db: &Store, backup: &Backup) -> Result<Option<Self>> {
        Ok(db
            .get::<Self>("image-mount", &backup.id)?
            .filter(|mount| mount.matches_backup(backup)))
    }
    pub(super) fn matches_backup(&self, backup: &Backup) -> bool {
        self.matches_image(backup) && Some(&self.path) == backup.mount.as_ref()
    }
    fn matches_image(&self, backup: &Backup) -> bool {
        self.backup == backup.id
            && self.image == backup.path
            && Some(&self.object) == backup.loop_object.as_ref()
            && backup.kind == BackupKind::Image
    }
    pub(super) fn matches_retirement(&self, backup: &Backup, origin: &ImageOrigin) -> bool {
        self.matches_image(backup)
            && backup.mount.as_ref().is_none_or(|path| path == &self.path)
            && self.lifetime.boot == origin.boot
            && self.lifetime.namespace == origin.namespace
    }
    pub(crate) fn validate_view(db: &Store, backup: &Backup) -> Result<()> {
        let observed = Self::load(db, backup)?
            .ok_or("Image mapping has no current mount lifetime evidence; retained for recovery")?;
        let root = Root::open(
            backup
                .mount
                .as_deref()
                .ok_or("Image has no mounted view; lifetime recovery is required")?,
        )?;
        observed.validate(&root)
    }
    pub(crate) fn validate(&self, root: &Root) -> Result<()> {
        if self.path != root.path {
            return Err("Backup image mount context is stale".into());
        }
        let pin = root.directory(Path::new(""), false)?;
        self.lifetime.validate(&pin)?;
        read_only(&pin)?;
        root.validate()
    }
}
/// Evidence retained by a single catalog open. A mount ID alone survives
/// LOOP_CHANGE_FD, so validate the backing too, including after each read.
pub(crate) struct ImageProvider {
    attachment: image_loop::Attachment,
    image: File,
    source: little_clip_core::file_source::FileSource,
}
impl ImageProvider {
    pub(crate) fn open(state: &Path, backup: &Backup) -> Result<Self> {
        let attachment = {
            let db = Store::existing(&state.join("drives.sqlite"), true)?;
            image_loop::Attachment::load(&db, backup)?.ok_or("Missing image loop provenance")?
        };
        let path = &backup.path;
        let parent =
            Root::open_catalog_provider(state, path.parent().ok_or("Invalid image path")?)?;
        let image = parent.input(Path::new(path.file_name().ok_or("Missing image name")?))?;
        let source = little_clip_core::file_source::FileSource::capture_file(&image)?;
        verify_image(backup, &image)?;
        parent.validate()?;
        let provider = Self {
            attachment,
            image,
            source,
        };
        provider.validate()?;
        Ok(provider)
    }
    pub(crate) fn validate(&self) -> Result<()> {
        self.attachment.validate_provider(&self.image)?;
        self.source.check_file(&self.image)?;
        Ok(())
    }
}

fn read_only(pin: &File) -> Result<()> {
    if !rustix::fs::fstatvfs(pin)?
        .f_flag
        .contains(rustix::fs::StatVfsMountFlags::RDONLY)
    {
        return Err("Image mount did not remain read-only".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shared_lifetime_preserves_the_legacy_flat_image_mount_representation() {
        #[derive(Serialize, Deserialize)]
        struct Legacy {
            backup: String,
            image: serde_json::Value,
            path: serde_json::Value,
            object: String,
            identity: serde_json::Value,
            unique_mount: u64,
            namespace: serde_json::Value,
            boot: uuid::Uuid,
        }
        let temp = tempfile::tempdir().unwrap();
        let root = Root::open(temp.path()).unwrap();
        let observed = ImageMount {
            backup: "owned".into(),
            image: "owned.img".into(),
            path: root.path.clone(),
            object: "owned-loop".into(),
            lifetime: Lifetime::capture(&root.directory(Path::new(""), false).unwrap()).unwrap(),
        };
        let json = serde_json::to_value(&observed).unwrap();
        assert!(json.get("lifetime").is_none());
        let old: Legacy = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(serde_json::to_value(old).unwrap(), json);
        assert_eq!(
            serde_json::from_value::<ImageMount>(json).unwrap(),
            observed
        );
    }

    #[test]
    fn writable_directories_cannot_be_published_as_read_only_image_views() {
        let temp = tempfile::tempdir().unwrap();
        let root = Root::open(temp.path()).unwrap();
        let error = read_only(&root.directory(Path::new(""), false).unwrap()).unwrap_err();
        assert!(error.to_string().contains("read-only"));
    }
}
