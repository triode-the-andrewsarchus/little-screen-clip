mod thumbnail;
use image::RgbaImage;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use wgpu_3dgs_viewer::{
    self as gs, CameraTrait,
    core::glam::{UVec2, Vec2, Vec3},
};

use crate::{ORBIT_FRAME_COUNT, OrbitLoop, SceneError, SplatScene};

struct Gpu {
    device: wgpu::Device,
    queue: wgpu::Queue,
    lost: Arc<AtomicBool>,
}

static GPU: Mutex<Option<Arc<Gpu>>> = Mutex::new(None);

impl Gpu {
    fn shared() -> Result<Arc<Self>, SceneError> {
        let mut cached = GPU.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(gpu) = cached
            .as_ref()
            .filter(|gpu| !gpu.lost.load(Ordering::Acquire))
        {
            return Ok(Arc::clone(gpu));
        }
        // Serialize adapter creation, but never cache initialization errors.
        *cached = None;
        let gpu = Arc::new(pollster::block_on(Self::create()).map_err(SceneError::Gpu)?);
        *cached = Some(Arc::clone(&gpu));
        Ok(gpu)
    }

    async fn create() -> Result<Self, String> {
        let instance =
            wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                ..Default::default()
            })
            .await
            .map_err(|e| e.to_string())?;
        let (device, queue) = adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("Little Clip scene renderer"),
                required_limits: adapter.limits(),
                ..Default::default()
            })
            .await
            .map_err(|e| e.to_string())?;
        let lost = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&lost);
        // A stale callback belongs only to the device that installed it.
        device.set_device_lost_callback(move |_, _| flag.store(true, Ordering::Release));
        Ok(Self {
            device,
            queue,
            lost,
        })
    }
}

/// Orbit camera parameters relative to the scene's initial framing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OrbitCamera {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    /// Horizontal and vertical pan as fractions of the scene radius.
    pub pan: [f32; 2],
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            yaw: 0.6,
            pitch: 0.35,
            zoom: 1.0,
            pan: [0.0; 2],
        }
    }
}

impl OrbitCamera {
    /// Uniformly spaced yaw with no duplicated endpoint.
    pub fn frame(index: usize) -> Self {
        Self {
            yaw: index as f32 * std::f32::consts::TAU / ORBIT_FRAME_COUNT as f32,
            ..Default::default()
        }
    }

    fn camera(self, scene: &SplatScene, aspect: f32) -> Result<gs::Camera, SceneError> {
        if !self.yaw.is_finite()
            || !self.pitch.is_finite()
            || !self.zoom.is_finite()
            || self.pan.iter().any(|x| !x.is_finite())
            || self.zoom <= 0.0
            || !aspect.is_finite()
            || aspect <= 0.0
        {
            return Err(SceneError::Invalid("Invalid camera parameters".into()));
        }
        let fov = 50.0f32.to_radians();
        let limiting_fov = (fov * 0.5).tan().min((fov * 0.5).tan() * aspect).atan();
        let distance = scene.radius / limiting_fov.sin() / self.zoom.clamp(0.05, 50.0);
        let near = scene.radius * 0.001;
        let far = distance + scene.radius * 100.0;
        if !(near > 0.0 && near < far && far.is_finite()) {
            return Err(SceneError::Invalid("Invalid camera depth range".into()));
        }
        let mut camera = gs::Camera::new(near..far, fov);
        camera.pitch = -self.pitch.clamp(-1.5, 1.5);
        camera.yaw = self.yaw + std::f32::consts::PI;
        let pan = Vec2::from_array(self.pan) * scene.radius;
        let target = scene.center + camera.get_right() * pan.x + Vec3::Y * pan.y;
        camera.pos = target - camera.get_forward() * distance;
        if !camera.pos.is_finite()
            || !camera.view().is_finite()
            || !camera.projection(aspect).is_finite()
        {
            return Err(SceneError::Invalid(
                "Camera transform exceeds its numerical range".into(),
            ));
        }
        Ok(camera)
    }
}

struct FrameTarget {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    staging: wgpu::Buffer,
}

impl FrameTarget {
    fn layout(
        limits: &wgpu::Limits,
        width: u32,
        height: u32,
    ) -> Result<(u32, u32, u64), SceneError> {
        if width == 0
            || height == 0
            || width > limits.max_texture_dimension_2d
            || height > limits.max_texture_dimension_2d
        {
            return Err(SceneError::Invalid("Invalid scene viewport size".into()));
        }
        let row_bytes = width * 4;
        let padded_row_bytes = row_bytes.div_ceil(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT)
            * wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let buffer_bytes = u64::from(padded_row_bytes) * u64::from(height);
        if buffer_bytes > limits.max_buffer_size {
            return Err(SceneError::Gpu(
                "Viewport exceeds GPU readback limits".into(),
            ));
        }
        Ok((row_bytes, padded_row_bytes, buffer_bytes))
    }

    fn new(device: &wgpu::Device, width: u32, height: u32, buffer_bytes: u64) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Scene frame"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("Scene readback"),
            size: buffer_bytes,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self {
            texture,
            view,
            staging,
        }
    }
}

/// Offscreen Gaussian renderer backed by one process-wide GPU device.
pub struct SplatRenderer {
    gpu: Arc<Gpu>,
    viewer: gs::Viewer,
    target: Option<FrameTarget>,
    scene: Arc<SplatScene>,
}

impl SplatRenderer {
    /// Uploads a scene once for interactive rendering or a finite orbit bake.
    ///
    /// # Errors
    /// Returns an error when no compatible GPU exists or the scene exceeds its limits.
    pub fn new(scene: Arc<SplatScene>) -> Result<Self, SceneError> {
        let gpu = Gpu::shared()?;
        let bytes = scene
            .len()
            .checked_mul(std::mem::size_of::<gs::DefaultGaussianPod>())
            .ok_or_else(|| SceneError::Invalid("Scene allocation overflow".into()))?
            as u64;
        let limits = gpu.device.limits();
        if bytes > limits.max_buffer_size
            || bytes > limits.max_storage_buffer_binding_size
            || scene.len() > u32::MAX as usize
        {
            return Err(SceneError::Gpu("Scene exceeds GPU buffer limits".into()));
        }
        let mut viewer = gs::Viewer::new(
            &gpu.device,
            wgpu::TextureFormat::Rgba8Unorm,
            &scene.gaussians,
        )
        .map_err(|e| SceneError::Gpu(e.to_string()))?;
        viewer.update_model_transform(
            &gpu.queue,
            Vec3::ZERO,
            gs::core::glam::Quat::IDENTITY,
            Vec3::ONE,
        );
        viewer.update_gaussian_transform_with_pod(
            &gpu.queue,
            &gs::core::GaussianTransformPod::default(),
        );
        Ok(Self {
            gpu,
            viewer,
            scene,
            target: None,
        })
    }

    /// Renders one view and reads RGBA pixels back to CPU memory.
    ///
    /// Call this on a worker, because GPU readback blocks until completion.
    ///
    /// # Errors
    /// Returns an error for invalid dimensions or camera settings, or a GPU failure.
    pub fn render(
        &mut self,
        camera: OrbitCamera,
        width: u32,
        height: u32,
    ) -> Result<RgbaImage, SceneError> {
        if self.gpu.lost.load(Ordering::Acquire) {
            *self = Self::new(Arc::clone(&self.scene))?;
        }
        let (row_bytes, padded_row_bytes, buffer_bytes) =
            FrameTarget::layout(&self.gpu.device.limits(), width, height)?;
        let camera = camera.camera(&self.scene, width as f32 / height as f32)?;
        self.viewer
            .update_camera(&self.gpu.queue, &camera, UVec2::new(width, height));
        // Remove the target while a GPU copy or mapping is in flight. If
        // readback fails, the next frame starts with fresh unmapped resources.
        let target = self
            .target
            .take()
            .filter(|target| target.texture.width() == width && target.texture.height() == height)
            .unwrap_or_else(|| FrameTarget::new(&self.gpu.device, width, height, buffer_bytes));
        let mut encoder = self
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        self.viewer.render(&mut encoder, &target.view);
        encoder.copy_texture_to_buffer(
            target.texture.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &target.staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row_bytes),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        encoder.map_buffer_on_submit(&target.staging, wgpu::MapMode::Read, .., |_| {});
        let submission = self.gpu.queue.submit([encoder.finish()]);
        self.gpu
            .device
            .poll(wgpu::PollType::Wait {
                submission_index: Some(submission),
                timeout: Some(Duration::from_secs(30)),
            })
            .map_err(|e| SceneError::Gpu(e.to_string()))?;
        let mapped = target
            .staging
            .slice(..)
            .get_mapped_range()
            .map_err(|error| SceneError::Gpu(error.to_string()))?;
        let mut pixels = Vec::with_capacity(row_bytes as usize * height as usize);
        for row in mapped.chunks_exact(padded_row_bytes as usize) {
            pixels.extend_from_slice(&row[..row_bytes as usize]);
        }
        drop(mapped);
        target.staging.unmap();
        self.target = Some(target);
        if self.scene.linear_color {
            encode_linear_rgb_to_srgb(&mut pixels);
        }
        RgbaImage::from_raw(width, height, pixels)
            .ok_or_else(|| SceneError::Gpu("Invalid readback size".into()))
    }

    /// Bakes a finite orbit, checking cancellation before each GPU submission.
    ///
    /// Drop the renderer after baking; [`OrbitLoop`] owns temporary CPU frame files.
    ///
    /// # Errors
    /// Returns an error on cancellation or if any view cannot be rendered.
    pub fn bake_orbit(
        &mut self,
        width: u32,
        height: u32,
        cancelled: impl Fn() -> bool,
    ) -> Result<OrbitLoop, SceneError> {
        OrbitLoop::bake_frames(width, height, |index| {
            if cancelled() {
                return Err(SceneError::Cancelled);
            }
            self.render(OrbitCamera::frame(index), width, height)
        })
    }
}

fn encode_linear_rgb_to_srgb(pixels: &mut [u8]) {
    for pixel in pixels.as_chunks_mut::<4>().0 {
        for channel in &mut pixel[..3] {
            let linear = f32::from(*channel) / 255.0;
            let srgb = if linear <= 0.0031308 {
                linear * 12.92
            } else {
                1.055 * linear.powf(1.0 / 2.4) - 0.055
            };
            *channel = (srgb * 255.0).round() as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn readback_layout_checks_padded_size_and_viewport_bounds() {
        let limits = wgpu::Limits {
            max_buffer_size: 512,
            ..Default::default()
        };
        assert_eq!(
            super::FrameTarget::layout(&limits, 1, 2).unwrap(),
            (4, 256, 512)
        );
        assert!(super::FrameTarget::layout(&limits, 1, 3).is_err());
        assert!(super::FrameTarget::layout(&limits, 0, 1).is_err());
        assert!(
            super::FrameTarget::layout(&limits, limits.max_texture_dimension_2d + 1, 1).is_err()
        );
    }

    use super::*;

    #[test]
    fn camera_rejects_nonfinite_depth_and_transforms_before_upload() {
        let scene = crate::splat::tests::scene();
        let camera = OrbitCamera {
            zoom: 0.05,
            ..Default::default()
        };
        assert!(camera.camera(&scene, 1.0).is_ok());
        assert!(camera.camera(&scene, 0.0).is_err());

        let mut gaussians = scene.gaussians;
        gaussians[0].pos = -Vec3::X * 9.0e18;
        gaussians[1].pos = Vec3::X * 9.0e18;
        let mut scene = SplatScene::from_gaussians(gaussians).unwrap();
        assert!(camera.camera(&scene, 1.0 / 4096.0).is_err());
        assert!(
            OrbitCamera {
                pan: [f32::MAX, 0.0],
                ..Default::default()
            }
            .camera(&scene, 1.0)
            .is_err()
        );

        scene.radius = f32::MAX;
        assert!(camera.camera(&scene, 1.0).is_err());
    }

    #[test]
    #[ignore = "requires a native compute-capable GPU adapter"]
    fn gpu_renders_navigation_and_bakes_a_finite_orbit() {
        let mut renderer = SplatRenderer::new(Arc::new(crate::splat::tests::scene())).unwrap();
        let initial = renderer.render(OrbitCamera::default(), 97, 64).unwrap();
        assert!(initial.pixels().any(|p| p[0] > 20 || p[1] > 20));
        let target = renderer.target.as_ref().unwrap();
        let original_texture = target.texture.clone();
        let original_staging = target.staging.clone();
        for camera in [
            OrbitCamera {
                yaw: 2.0,
                ..Default::default()
            },
            OrbitCamera {
                zoom: 2.0,
                ..Default::default()
            },
            OrbitCamera {
                pan: [0.4, 0.2],
                ..Default::default()
            },
        ] {
            assert_ne!(initial, renderer.render(camera, 97, 64).unwrap());
        }
        let reused = renderer.target.as_ref().unwrap();
        assert_eq!(reused.texture, original_texture);
        assert_eq!(reused.staging, original_staging);
        let resized = renderer.render(OrbitCamera::default(), 129, 48).unwrap();
        assert_eq!(resized.dimensions(), (129, 48));
        let replacement = renderer.target.as_ref().unwrap();
        assert_ne!(replacement.texture, original_texture);
        assert_ne!(replacement.staging, original_staging);
        let previous = Arc::clone(&renderer.gpu);
        previous.lost.store(true, Ordering::Release);
        renderer.render(OrbitCamera::default(), 97, 64).unwrap();
        assert!(!Arc::ptr_eq(&previous, &renderer.gpu));
        drop(previous);
        let orbit = renderer.bake_orbit(97, 64, || false).unwrap();
        drop(renderer);
        assert_eq!(orbit.frames().len(), ORBIT_FRAME_COUNT);
        assert_ne!(
            orbit.read_frame(0).unwrap(),
            orbit.read_frame(ORBIT_FRAME_COUNT / 2).unwrap()
        );
        assert_eq!(
            orbit.frame_at(Duration::from_secs(12)).unwrap(),
            orbit.read_frame(0).unwrap()
        );
        let mut renderer = SplatRenderer::new(Arc::new(crate::splat::tests::scene())).unwrap();
        assert!(matches!(
            renderer.bake_orbit(97, 64, || true),
            Err(SceneError::Cancelled)
        ));
    }
}
