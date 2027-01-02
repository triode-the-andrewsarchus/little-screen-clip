use clip_timeline::{
    Session,
    audacity::{Element, load_legacy},
};
use little_clip_core::{
    file_source::FileSource,
    kernel_interface::{DocumentResources, PinnedContentDir},
};
use rustix::fs::OFlags;
use std::{ffi::OsString, fs::File, path::Path, sync::atomic::AtomicBool};

use super::{Result, Revision, check, path_handle, read_bytes};

pub(super) fn load(
    root: &Element,
    title: &str,
    source: &FileSource,
    file: &File,
    cancel: &AtomicBool,
) -> Result<Session> {
    let mut resources = None;
    load_legacy(root, title, cancel, |filename| {
        check(cancel)?;
        let reference = block_path(filename)?;
        if resources.is_none() {
            resources = Some(data_directory(source, file)?);
        }
        let directory = resources
            .as_ref()
            .expect("legacy data directory initialized");
        let block = directory
            .open_reference_no_links(&reference)
            .map_err(|e| format!("Cannot open Audacity block {filename}: {e}"))?;
        let revision = Revision::capture(&block)?;
        let bytes = read_bytes(&block, revision.length, 17 << 20, cancel)?;
        revision.verify(&block)?;
        Ok(bytes)
    })
}

fn data_directory(source: &FileSource, file: &File) -> Result<DocumentResources> {
    let path = source.path();
    let parent = super::project_directory(source, file)?;
    let mut directory_name =
        OsString::from(path.file_stem().ok_or("Missing Audacity project name")?);
    directory_name.push("_data");
    let directory = path_handle(&parent, Path::new(&directory_name), OFlags::DIRECTORY)?;
    let directory = PinnedContentDir::try_from(directory).map_err(|e| e.to_string())?;
    Ok(DocumentResources::from(directory))
}

fn block_path(name: &str) -> Result<String> {
    let bytes = name.as_bytes();
    if bytes.len() != 11
        || bytes[0] != b'e'
        || &bytes[8..] != b".au"
        || !bytes[1..8]
            .iter()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
    {
        return Err("Invalid Audacity AU block name".into());
    }
    Ok(format!("{}/d{}/{name}", &name[..3], &name[3..5]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn block_names_only_address_their_own_audacity_shard() {
        assert_eq!(block_path("e3da22f1.au").unwrap(), "e3d/da2/e3da22f1.au");
        for name in [
            "../../x.au",
            "e0000au.au",
            "e00/00a8.au",
            "é123456.au",
            "e00000A8.au",
            "e0000a85.auf",
        ] {
            assert!(block_path(name).is_err(), "{name}");
        }
    }
}
