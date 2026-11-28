//! Catalog/managed mount ownership uses core's shared lossless namespace inventory.
use crate::Result;
mod lifetime;
pub(crate) use lifetime::Lifetime;
pub(crate) use little_clip_core::mount_inventory::{Mount, inventory};
use std::path::Path;

pub(crate) fn catalog_mount(target: &Path, id: &str) -> Result<Option<Mount>> {
    owned_mount(target, "little-clip-catalog", id)
}
pub(crate) fn owned_mount(target: &Path, prefix: &str, id: &str) -> Result<Option<Mount>> {
    let mounts = inventory()?;
    Ok(at_target(&mounts, target)?
        .filter(|mount| matches_source(mount, prefix, id))
        .cloned())
}

pub(crate) fn at_target<'a>(mounts: &'a [Mount], target: &Path) -> Result<Option<&'a Mount>> {
    let mut matches = mounts.iter().filter(|mount| mount.target == target);
    let observed = matches.next();
    if matches.next().is_some() {
        return Err("Overlapping mounts make filesystem ownership ambiguous".into());
    }
    Ok(observed)
}

pub(crate) fn matches_source(mount: &Mount, prefix: &str, id: &str) -> bool {
    mount.source == Path::new(&format!("{prefix}:{id}")) && mount.filesystem.starts_with("fuse")
}
