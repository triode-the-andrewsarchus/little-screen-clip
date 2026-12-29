//! Finite CPU playback with an owned temporary frame directory.

pub mod worker;

/// Scene loading or rendering failure.
#[derive(Debug, thiserror::Error)]
pub enum SceneError {
    #[error("Scene I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("Invalid scene: {0}")]
    Invalid(String),
    #[error("3D rendering unavailable: {0}")]
    Gpu(String),
    /// A supported scene container has ordinary mesh or point data.
    #[error("Scene contains ordinary mesh or point-cloud data")]
    MeshGlb,
    #[error("Scene rendering cancelled")]
    Cancelled,
}

use image::RgbaImage;
use little_clip_core::ipc::{RuntimeDirectory, socket_path};
use std::os::unix::fs::PermissionsExt;
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

/// Number of distinct views: 20 frames per second over a 12-second orbit.
pub const ORBIT_FRAME_COUNT: usize = 240;
const ORBIT_BYTE_BUDGET: usize = 256 * 1024 * 1024;

fn validate_raster_budget([width, height]: [u32; 2]) -> Result<(), SceneError> {
    let bytes = u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|pixels| pixels.checked_mul(4));
    if bytes
        .is_some_and(|bytes| bytes > 0 && bytes <= (ORBIT_BYTE_BUDGET / ORBIT_FRAME_COUNT) as u64)
    {
        Ok(())
    } else {
        Err(SceneError::Invalid(
            "Orbit exceeds the 256 MiB raster budget".into(),
        ))
    }
}

/// Temporary PNG frames whose playback requires no GPU scene allocation.
pub struct OrbitLoop {
    directory: tempfile::TempDir,
    // Must outlive TempDir and its descriptor-relative cleanup path.
    _runtime: RuntimeDirectory,
    frames: Vec<PathBuf>,
    disk_bytes: usize,
    decoded: Mutex<Option<(usize, Arc<RgbaImage>)>>,
}

impl OrbitLoop {
    fn storage(runtime: &RuntimeDirectory) -> Result<tempfile::TempDir, SceneError> {
        Ok(tempfile::Builder::new()
            .prefix("little-clip-orbit-")
            .permissions(std::fs::Permissions::from_mode(0o700))
            .tempdir_in(runtime.anchor())?)
    }

    /// Returns the published path. Descriptor-relative frame paths are process-local.
    pub fn shared_directory(&self) -> PathBuf {
        socket_path().with_file_name(
            self.directory
                .path()
                .file_name()
                .expect("temporary directory name"),
        )
    }

    fn open_source(
        runtime: &RuntimeDirectory,
        source: &std::path::Path,
    ) -> Result<RuntimeDirectory, SceneError> {
        if !source
            .file_name()
            .is_some_and(|name| name.to_string_lossy().starts_with("little-clip-orbit-"))
        {
            return Err(SceneError::Invalid("Invalid shared orbit directory".into()));
        }
        Ok(runtime.open_child(source)?)
    }

    /// Acquires an independently owned loop by linking completed daemon PNGs.
    ///
    /// Links share the existing bytes without decoding or baking the scene again.
    /// Removing either renderer's directory leaves the other renderer's links valid.
    ///
    /// # Errors
    /// Returns an error for incomplete or invalid frames, or temporary-file errors.
    /// Partial acquisitions are removed on failure.
    pub fn from_shared_directory(
        source: &std::path::Path,
        size: [u32; 2],
    ) -> Result<Self, SceneError> {
        validate_raster_budget(size)?;
        let runtime = RuntimeDirectory::create()?;
        let directory = Self::storage(&runtime)?;
        let source = Self::open_source(&runtime, source)?;
        let mut frames = Vec::with_capacity(ORBIT_FRAME_COUNT);
        let mut disk_bytes = 0;
        for index in 0..ORBIT_FRAME_COUNT {
            let name = format!("{index:03}.png");
            let path = directory.path().join(&name);
            let bytes = source.link_file(std::path::Path::new(&name), &path)?;
            disk_bytes = u64::saturating_add(disk_bytes, bytes);
            if disk_bytes > ORBIT_BYTE_BUDGET as u64 {
                return Err(SceneError::Invalid("Invalid shared orbit frames".into()));
            }
            if image::image_dimensions(&path)
                .map_err(|error| SceneError::Invalid(error.to_string()))?
                != (size[0], size[1])
            {
                return Err(SceneError::Invalid(format!(
                    "Shared orbit frame {index} has unexpected dimensions"
                )));
            }
            frames.push(path);
        }
        Ok(Self {
            directory,
            _runtime: runtime,
            frames,
            disk_bytes: disk_bytes as usize,
            decoded: Mutex::new(None),
        })
    }

    /// Bakes one frame at a time into an owned directory in the user's private runtime directory.
    ///
    /// # Errors
    /// Returns an error for excessive dimensions, inconsistent frames, rendering
    /// failures or temporary-file errors. Failure removes partially baked frames.
    pub fn bake_frames(
        width: u32,
        height: u32,
        render: impl FnMut(usize) -> Result<RgbaImage, SceneError>,
    ) -> Result<Self, SceneError> {
        validate_raster_budget([width, height])?;
        let runtime = RuntimeDirectory::create()?;
        let directory = Self::storage(&runtime)?;
        Self::bake_in(runtime, directory, width, height, render)
    }

    fn bake_in(
        runtime: RuntimeDirectory,
        directory: tempfile::TempDir,
        width: u32,
        height: u32,
        render: impl FnMut(usize) -> Result<RgbaImage, SceneError>,
    ) -> Result<Self, SceneError> {
        let (frames, disk_bytes) = Self::write_frames(directory.path(), [width, height], render)?;
        Ok(Self {
            directory,
            _runtime: runtime,
            frames,
            disk_bytes,
            decoded: Mutex::new(None),
        })
    }

    fn write_frames(
        directory: &std::path::Path,
        size: [u32; 2],
        mut render: impl FnMut(usize) -> Result<RgbaImage, SceneError>,
    ) -> Result<(Vec<PathBuf>, usize), SceneError> {
        use std::io::{BufWriter, Write};
        let mut frames = Vec::with_capacity(ORBIT_FRAME_COUNT);
        let mut bytes = 0;
        for index in 0..ORBIT_FRAME_COUNT {
            let image = render(index)?;
            if image.dimensions() != (size[0], size[1]) {
                return Err(SceneError::Invalid("Orbit frame dimensions changed".into()));
            }
            let path = directory.join(format!("{index:03}.png"));
            let mut file = BufWriter::new(std::fs::File::create_new(&path)?);
            image
                .write_to(&mut file, image::ImageFormat::Png)
                .map_err(|error| SceneError::Invalid(error.to_string()))?;
            file.flush()?;
            bytes += file.get_ref().metadata()?.len() as usize;
            if bytes > ORBIT_BYTE_BUDGET {
                return Err(SceneError::Invalid(
                    "Orbit files exceed the storage budget".into(),
                ));
            }
            frames.push(path);
        }
        Ok((frames, bytes))
    }

    /// Retains a finite orbit produced by another renderer in temporary storage.
    ///
    /// # Errors
    /// Returns an error unless all frames have identical nonzero dimensions and
    /// the required frame count, or writing their temporary files fails.
    pub fn from_frames(frames: Vec<RgbaImage>) -> Result<Self, SceneError> {
        let size = frames
            .first()
            .ok_or_else(|| SceneError::Invalid("Orbit has no frames".into()))?
            .dimensions();
        if frames.len() != ORBIT_FRAME_COUNT {
            return Err(SceneError::Invalid(format!(
                "Orbit requires {ORBIT_FRAME_COUNT} frames"
            )));
        }
        let mut frames = frames.into_iter();
        Self::bake_frames(size.0, size.1, |_| {
            Ok(frames.next().expect("validated frame count"))
        })
    }

    /// Returns the ordered temporary frame paths, without a duplicated endpoint.
    pub fn frames(&self) -> &[PathBuf] {
        &self.frames
    }

    /// Returns the compressed bytes retained in temporary storage.
    pub fn disk_bytes(&self) -> usize {
        self.disk_bytes
    }

    /// Selects a frame index over a 12-second repeating orbit.
    pub fn frame_index(elapsed: Duration) -> usize {
        ((elapsed.as_millis() % 12_000) * ORBIT_FRAME_COUNT as u128 / 12_000) as usize
    }

    /// Reads a CPU frame, keeping only the most recently decoded raster in RAM.
    ///
    /// Call on a rendering worker because a changed frame requires PNG decoding.
    ///
    /// # Errors
    /// Returns an error for an invalid index or an unreadable temporary frame.
    pub fn read_frame(&self, index: usize) -> Result<Arc<RgbaImage>, SceneError> {
        let mut decoded = self
            .decoded
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        if let Some((previous, image)) = &*decoded
            && *previous == index
        {
            return Ok(Arc::clone(image));
        }
        let path = self
            .frames
            .get(index)
            .ok_or_else(|| SceneError::Invalid("Invalid orbit frame index".into()))?;
        let image = Arc::new(
            image::open(path)
                .map_err(|error| SceneError::Invalid(error.to_string()))?
                .into_rgba8(),
        );
        *decoded = Some((index, Arc::clone(&image)));
        Ok(image)
    }

    /// Reads the cached CPU view for a point in the repeating orbit.
    ///
    /// # Errors
    /// Returns an error if its temporary frame cannot be read.
    pub fn frame_at(&self, elapsed: Duration) -> Result<Arc<RgbaImage>, SceneError> {
        self.read_frame(Self::frame_index(elapsed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orbit_uses_private_storage_wraps_at_twenty_fps_and_removes_files_on_drop() {
        let orbit = OrbitLoop::bake_frames(1, 1, |i| {
            Ok(RgbaImage::from_pixel(
                1,
                1,
                image::Rgba([i as u8, 0, 0, 255]),
            ))
        })
        .unwrap();
        let directory = orbit.directory.path().to_owned();
        assert_eq!(orbit.shared_directory().parent(), socket_path().parent());
        assert_eq!(
            directory.metadata().unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(orbit.frames().len(), ORBIT_FRAME_COUNT);
        assert_eq!(OrbitLoop::frame_index(Duration::from_millis(49)), 0);
        assert_eq!(OrbitLoop::frame_index(Duration::from_millis(50)), 1);
        assert_eq!(
            orbit.frame_at(Duration::from_millis(11_999)).unwrap()[(0, 0)][0],
            239
        );
        assert_eq!(
            orbit.frame_at(Duration::from_secs(12)).unwrap()[(0, 0)][0],
            0
        );
        let first = orbit.read_frame(0).unwrap();
        assert!(Arc::ptr_eq(&first, &orbit.read_frame(0).unwrap()));
        drop(orbit);
        assert!(!directory.exists());
        assert_eq!(first[(0, 0)][0], 0);
    }

    #[test]
    fn shared_links_survive_owner_retirement_and_cleanup_independently() {
        use std::os::unix::fs::MetadataExt;
        let owner = OrbitLoop::bake_frames(1, 1, |i| {
            Ok(RgbaImage::from_pixel(
                1,
                1,
                image::Rgba([i as u8, 0, 0, 255]),
            ))
        })
        .unwrap();
        let source = owner.shared_directory();
        let reader = OrbitLoop::from_shared_directory(&source, [1, 1]).unwrap();
        let acquired = reader.directory.path().to_owned();
        assert_ne!(source, acquired);
        assert_eq!(
            owner.frames()[0].metadata().unwrap().ino(),
            reader.frames()[0].metadata().unwrap().ino()
        );
        assert!(OrbitLoop::from_shared_directory(&source, [2, 2]).is_err());
        std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(OrbitLoop::from_shared_directory(&source, [1, 1]).is_err());
        std::fs::set_permissions(&source, std::fs::Permissions::from_mode(0o700)).unwrap();
        let last = owner.frames().last().unwrap();
        std::fs::remove_file(last).unwrap();
        std::os::unix::fs::symlink(&owner.frames()[0], last).unwrap();
        assert!(OrbitLoop::from_shared_directory(&source, [1, 1]).is_err());
        std::fs::remove_file(last).unwrap();
        RgbaImage::new(2, 1).save(last).unwrap();
        assert!(OrbitLoop::from_shared_directory(&source, [1, 1]).is_err());
        drop(owner);
        assert!(!source.exists());
        assert_eq!(reader.read_frame(239).unwrap()[(0, 0)][0], 239);
        drop(reader);
        assert!(!acquired.exists());
    }

    #[test]
    fn cancelled_or_invalid_bake_removes_partially_written_frames() {
        for failure in [
            SceneError::Cancelled,
            SceneError::Invalid("render failed".into()),
        ] {
            let runtime = RuntimeDirectory::create().unwrap();
            let directory = OrbitLoop::storage(&runtime).unwrap();
            let path = directory.path().to_owned();
            let mut failure = Some(failure);
            let result = OrbitLoop::bake_in(runtime, directory, 1, 1, |index| {
                if index == 3 {
                    return Err(failure.take().unwrap());
                }
                Ok(RgbaImage::from_pixel(1, 1, image::Rgba([0, 0, 0, 255])))
            });
            assert!(result.is_err());
            assert!(!path.exists());
        }
        assert!(OrbitLoop::bake_frames(u32::MAX, u32::MAX, |_| unreachable!()).is_err());
    }
}
