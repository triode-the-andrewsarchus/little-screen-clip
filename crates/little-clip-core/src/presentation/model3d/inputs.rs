//! Descriptor-backed views for path-based asset parsers and their resources.
use crate::kernel_interface::DocumentResources;
use std::{
    borrow::Cow,
    collections::HashMap,
    fs::File,
    io::{Seek, SeekFrom, Write},
    os::fd::AsRawFd,
    path::{Path, PathBuf},
};

pub(super) const MAX_SOURCE: usize = 512 * 1024 * 1024;
pub(super) const MAX_RESOURCES: usize = 4096;

pub(super) struct Prepared {
    source: File,
    directory: DocumentResources,
    resources: HashMap<PathBuf, File>,
}
fn descriptor(file: &File) -> PathBuf {
    format!("/proc/self/fd/{}", file.as_raw_fd()).into()
}
fn error(error: impl ToString) -> String {
    error.to_string()
}
pub(super) fn open(path: &Path) -> Result<File, String> {
    crate::kernel_interface::open_content(path, true).map_err(error)
}
pub(super) fn bounded(input: &mut File, limit: usize) -> Result<Vec<u8>, String> {
    input.rewind().map_err(error)?;
    crate::kernel_interface::read_bounded(input, limit).map_err(error)
}

pub(super) fn obj_source(
    input: &mut File,
    limit: usize,
    token: &std::sync::atomic::AtomicBool,
) -> Result<Vec<u8>, String> {
    let limit = limit.min(MAX_SOURCE);
    let stamp = super::pinned_revision(input).ok_or("Invalid OBJ file")?;
    if stamp.len > limit as u64 {
        return Err("OBJ source exceeds its read limit".into());
    }
    crate::preview_cache::check_cancelled(token)?;
    #[cfg(target_os = "linux")]
    let cached = cached_obj(input, stamp.len as usize, token);
    #[cfg(not(target_os = "linux"))]
    let cached = None;
    crate::preview_cache::check_cancelled(token)?;
    let bytes = match cached {
        Some(data) => data,
        None => bounded(input, limit)?,
    };
    if super::pinned_revision(input).as_ref() != Some(&stamp) {
        return Err("OBJ source changed while reading".into());
    }
    Ok(bytes)
}

// A cached multi-megabyte OBJ can spend as long copying pages into a
// single fresh allocation as parsing them. Only try independent NOWAIT
// reads on local files. An unsupported flag, cache miss or short read
// discards the whole attempt and leaves the pinned sequential reader intact.
#[cfg(target_os = "linux")]
fn cached_obj(input: &File, len: usize, token: &std::sync::atomic::AtomicBool) -> Option<Vec<u8>> {
    use rayon::prelude::*;
    use rustix::io::{ReadWriteFlags, preadv2};
    use std::{io::IoSliceMut, os::unix::fs::FileExt, sync::atomic::Ordering};

    if !(12 << 20..=64 << 20).contains(&len) {
        return None;
    }
    // ext, Btrfs, XFS and tmpfs. Keep FUSE, network and unknown mounts
    // entirely on the ordinary reader, even when they accept the flag.
    let fs = rustix::fs::fstatfs(input).ok()?.f_type as u32;
    if !matches!(fs, 0xef53 | 0x9123683e | 0x58465342 | 0x01021994) {
        return None;
    }
    let copy = |at: usize, dest: &mut [u8]| {
        !token.load(Ordering::Relaxed)
            && preadv2(
                input,
                &mut [IoSliceMut::new(dest)],
                at as u64,
                ReadWriteFlags::NOWAIT,
            ) == Ok(dest.len())
    };
    // Avoid allocating or dispatching work on a cold or partially read file.
    if ![0, len / 2, len - 1]
        .into_iter()
        .all(|at| copy(at, &mut [0]))
    {
        return None;
    }
    let chunk = len.div_ceil(8).next_multiple_of(4096);
    let mut bytes = vec![0u8; len];
    let complete = bytes
        .par_chunks_mut(chunk)
        .enumerate()
        .all(|(i, dst)| copy(i * chunk, dst));
    // Use ordinary EOF semantics for the growth probe on the calling thread.
    (complete && input.read_at(&mut [0], len as u64).ok()? == 0).then_some(bytes)
}

impl Prepared {
    fn new(path: &Path) -> Result<Self, String> {
        Ok(Self {
            source: tempfile::tempfile().map_err(error)?,
            directory: DocumentResources::new(path).map_err(error)?,
            resources: HashMap::new(),
        })
    }
    pub fn path(&self) -> PathBuf {
        descriptor(&self.source)
    }
    fn resource(&mut self, path: &Path) -> Result<PathBuf, String> {
        if !self.resources.contains_key(path) {
            if self.resources.len() >= MAX_RESOURCES {
                return Err("Model exceeds the 4096-resource import limit".into());
            }
            let file = self.directory.open(path).map_err(error)?;
            if file.metadata().map_err(error)?.len() > MAX_SOURCE as u64 {
                return Err("Model resource exceeds the 512 MiB import limit".into());
            }
            self.resources.insert(path.into(), file);
        }
        Ok(descriptor(&self.resources[path]))
    }
    pub fn gltf(path: &Path, input: &mut File, limit: usize) -> Result<Self, String> {
        let mut prepared = Self::new(path)?;
        let bytes = bounded(input, limit.min(MAX_SOURCE))?;
        let binary = bytes.starts_with(b"glTF");
        if binary {
            let mut glb = gltf::binary::Glb::from_slice(&bytes).map_err(error)?;
            glb.json = Cow::Owned(prepared.rewrite_json(&glb.json)?);
            glb.to_writer(&mut prepared.source).map_err(error)?;
        } else {
            let json = prepared.rewrite_json(&bytes)?;
            prepared.source.write_all(&json).map_err(error)?;
        }
        prepared.source.seek(SeekFrom::Start(0)).map_err(error)?;
        Ok(prepared)
    }
    fn rewrite_json(&mut self, bytes: &[u8]) -> Result<Vec<u8>, String> {
        let mut document: serde_json::Value = serde_json::from_slice(bytes).map_err(error)?;
        for group in ["buffers", "images"] {
            if let Some(entries) = document
                .get_mut(group)
                .and_then(serde_json::Value::as_array_mut)
            {
                for entry in entries {
                    let Some(uri) = entry
                        .get("uri")
                        .and_then(serde_json::Value::as_str)
                        .map(str::to_owned)
                    else {
                        continue;
                    };
                    if uri.starts_with("data:") {
                        continue;
                    }
                    let resource = resource_path(&uri)?;
                    let pinned = self.resource(&resource)?;
                    if group == "images"
                        && entry.get("mimeType").is_none_or(serde_json::Value::is_null)
                    {
                        let mime = match resource
                            .extension()
                            .and_then(|value| value.to_str())
                            .map(str::to_ascii_lowercase)
                            .as_deref()
                        {
                            Some("png") => Some("image/png"),
                            Some("jpg" | "jpeg") => Some("image/jpeg"),
                            _ => None,
                        };
                        if let Some(mime) = mime {
                            entry["mimeType"] = mime.into();
                        }
                    }
                    entry["uri"] = format!("file:{}", pinned.display()).into();
                }
            }
        }
        serde_json::to_vec(&document).map_err(error)
    }
}
pub(super) fn resource_path(uri: &str) -> Result<PathBuf, String> {
    let decoded = percent_encoding::percent_decode_str(uri)
        .decode_utf8()
        .map_err(error)?;
    DocumentResources::relative(&decoded)
        .map(Path::to_owned)
        .map_err(error)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gltf_resource_references_use_guarded_inodes_and_preserve_uri_resolution() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("mesh.gltf");
        let buffer = temp.path().join("buffer space.bin");
        std::fs::write(&buffer, b"original bytes").unwrap();
        std::fs::write(&path,r#"{"asset":{"version":"2.0"},"buffers":[{"uri":"buffer%20space.bin","byteLength":14}]}"#).unwrap();
        let input = Prepared::gltf(&path, &mut open(&path).unwrap(), MAX_SOURCE).unwrap();
        std::fs::rename(&buffer, temp.path().join("original.bin")).unwrap();
        std::os::unix::fs::symlink("/proc/uptime", &buffer).unwrap();
        let document: serde_json::Value =
            serde_json::from_slice(&std::fs::read(input.path()).unwrap()).unwrap();
        let uri = document["buffers"][0]["uri"].as_str().unwrap();
        assert_eq!(
            std::fs::read(uri.strip_prefix("file:").unwrap()).unwrap(),
            b"original bytes"
        );
        assert!(Prepared::gltf(&path, &mut open(&path).unwrap(), MAX_SOURCE).is_err());
        assert_eq!(resource_path("a?b#c.bin").unwrap(), Path::new("a?b#c.bin"));
        assert!(resource_path("https://example.com/x").is_err());
        assert!(resource_path("%FF.bin").is_err());
    }
    #[test]
    fn gltf_and_glb_vendor_imports_keep_external_buffers_and_images_pinned() {
        let temp = tempfile::tempdir().unwrap();
        let buffer = temp.path().join("geometry.bin");
        let texture = temp.path().join("texture.png");
        let bytes: Vec<u8> = [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0]
            .into_iter()
            .flat_map(f32::to_le_bytes)
            .collect();
        std::fs::write(&buffer, &bytes).unwrap();
        image::RgbaImage::from_pixel(2, 2, image::Rgba([255, 0, 0, 255]))
            .save(&texture)
            .unwrap();
        let mut json = serde_json::json!({"asset":{"version":"2.0"},"buffers":[{"uri":"geometry.bin","byteLength":36}],"bufferViews":[{"buffer":0,"byteLength":36}],"accessors":[{"bufferView":0,"componentType":5126,"count":3,"type":"VEC3","min":[0,0,0],"max":[1,1,0]}],"meshes":[{"primitives":[{"attributes":{"POSITION":0}}]}],"nodes":[{"mesh":0}],"scenes":[{"nodes":[0]}],"scene":0,"images":[{"uri":"texture.png"}]});
        let path = temp.path().join("mesh.gltf");
        std::fs::write(&path, serde_json::to_vec(&json).unwrap()).unwrap();
        let input = Prepared::gltf(&path, &mut open(&path).unwrap(), MAX_SOURCE).unwrap();
        json["buffers"][0].as_object_mut().unwrap().remove("uri");
        let binary = gltf::binary::Glb {
            header: gltf::binary::Header {
                magic: *b"glTF",
                version: 2,
                length: 0,
            },
            json: Cow::Owned(serde_json::to_vec(&json).unwrap()),
            bin: Some(Cow::Borrowed(&bytes)),
        };
        let glb = temp.path().join("mesh.glb");
        binary.to_writer(File::create(&glb).unwrap()).unwrap();
        let glb_input = Prepared::gltf(&glb, &mut open(&glb).unwrap(), MAX_SOURCE).unwrap();
        for (path, original) in [(&buffer, "old.bin"), (&texture, "old.png")] {
            std::fs::rename(path, temp.path().join(original)).unwrap();
            std::os::unix::fs::symlink("/dev/null", path).unwrap();
        }
        for prepared in [&input, &glb_input] {
            let asset = scenix_loader::GltfLoader::new()
                .load(prepared.path())
                .unwrap();
            assert_eq!(asset.meshes.len(), 1);
        }
        assert!(Prepared::gltf(&path, &mut open(&path).unwrap(), MAX_SOURCE).is_err());
        assert!(Prepared::gltf(&glb, &mut open(&glb).unwrap(), MAX_SOURCE).is_err());
    }

    #[test]
    fn large_obj_reads_preserve_pins_limits_and_partial_last_pages() {
        let token = false.into();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("mesh.obj");
        let len = (12 << 20) + 73;
        let mut source = vec![b' '; len];
        for (i, line) in source.chunks_mut(4093).enumerate() {
            line[0] = (i % 251) as u8;
        }
        source[len - 1] = 17;
        std::fs::write(&path, &source).unwrap();
        let mut input = open(&path).unwrap();
        std::fs::rename(&path, dir.path().join("original.obj")).unwrap();
        std::fs::write(&path, b"replacement").unwrap();
        input.seek(SeekFrom::End(-4)).unwrap();
        assert!(obj_source(&mut input, len - 1, &token).is_err());
        assert!(obj_source(&mut input, len, &true.into()).is_err());
        assert!(obj_source(&mut input, len, &token).unwrap() == source);
        #[cfg(target_os = "linux")]
        {
            assert!(cached_obj(&input, len - 1, &token).is_none());
            assert!(cached_obj(&input, len + 1, &token).is_none());
            if let Some(bytes) = cached_obj(&input, len, &token) {
                assert!(bytes == source);
            }
        }
    }

    #[test]
    fn bounded_assets_rewind_and_enforce_the_read_limit() {
        let mut file = tempfile::tempfile().unwrap();
        let bytes = vec![42; 1 << 20];
        file.write_all(&bytes).unwrap();
        assert_eq!(bounded(&mut file, bytes.len()).unwrap(), bytes);
        assert!(bounded(&mut file, bytes.len() - 1).is_err());
        assert_eq!(bounded(&mut file, usize::MAX).unwrap(), bytes);
        file.set_len(0).unwrap();
        assert!(bounded(&mut file, 0).unwrap().is_empty());
    }
}
