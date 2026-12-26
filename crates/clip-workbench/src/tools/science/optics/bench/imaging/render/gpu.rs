//! GPU rasterization of CPU-traced optical paths.
//! The two progressive replicas remain on the device for a complete batch.
use super::{FieldMesh, Target, owned_pixels};
use bytemuck::{Pod, Zeroable, cast_slice};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};
use wgpu as gpu;

mod angular;
mod batch;

const LANES: usize = 64;
const COLUMNS: u32 = 1024;
// Shared with raster.wgsl. The first word signals an oversized footprint.
const STATISTICS: usize = 257;

pub(super) struct Device {
    device: gpu::Device,
    queue: gpu::Queue,
    pipeline: gpu::ComputePipeline,
    lost: Arc<AtomicBool>,
}

static DEVICE: Mutex<Option<Result<Arc<Device>, String>>> = Mutex::new(None);

impl Device {
    pub(super) fn shared() -> Result<Arc<Self>, String> {
        let mut cached = DEVICE.lock().unwrap_or_else(|err| err.into_inner());
        if cached
            .as_ref()
            .and_then(|r| r.as_ref().ok())
            .is_some_and(|d| d.lost.load(Ordering::Acquire))
        {
            *cached = None;
        }
        cached
            .get_or_insert_with(|| pollster::block_on(Self::open()).map(Arc::new))
            .clone()
    }

    async fn open() -> Result<Self, String> {
        let instance =
            gpu::Instance::new(gpu::InstanceDescriptor::new_without_display_handle_from_env());
        let adapter = instance
            .request_adapter(&gpu::RequestAdapterOptions {
                power_preference: gpu::PowerPreference::HighPerformance,
                ..Default::default()
            })
            .await
            .map_err(|err| err.to_string())?;
        let info = adapter.get_info();
        if info.device_type == gpu::DeviceType::Cpu {
            return Err("Only a software graphics adapter is available".into());
        }
        let (device, queue) = adapter
            .request_device(&gpu::DeviceDescriptor {
                label: Some("Optics Full-field rasterizer"),
                required_limits: adapter.limits(),
                ..Default::default()
            })
            .await
            .map_err(|err| err.to_string())?;
        let pipeline = with_errors(&device, || {
            let module = device.create_shader_module(gpu::ShaderModuleDescriptor {
                label: Some("Conservative optics rasterization"),
                source: gpu::ShaderSource::Wgsl(include_str!("gpu/raster.wgsl").into()),
            });
            Ok(
                device.create_compute_pipeline(&gpu::ComputePipelineDescriptor {
                    label: Some("Optics rasterizer"),
                    layout: None,
                    module: &module,
                    entry_point: Some("raster"),
                    compilation_options: Default::default(),
                    cache: None,
                }),
            )
        })?;
        let lost = Arc::new(AtomicBool::new(false));
        let flag = lost.clone();
        device.set_device_lost_callback(move |_, _| flag.store(true, Ordering::Release));
        tracing::debug!(adapter = %info.name, "Optics GPU rasterizer ready");
        Ok(Self {
            device,
            queue,
            pipeline,
            lost,
        })
    }

    fn wait(&self, submission: gpu::SubmissionIndex, cancel: &AtomicBool) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(8);
        while !cancel.load(Ordering::Relaxed) {
            match self.device.poll(gpu::PollType::Wait {
                submission_index: Some(submission.clone()),
                timeout: Some(Duration::from_millis(30)),
            }) {
                Ok(_) => return Ok(()),
                Err(gpu::PollError::Timeout) if Instant::now() < deadline => {}
                Err(err) => return Err(err.to_string()),
            }
        }
        Err("Cancelled".into())
    }
}

fn with_errors<T>(
    device: &gpu::Device,
    run: impl FnOnce() -> Result<T, String>,
) -> Result<T, String> {
    let scopes = [
        gpu::ErrorFilter::Validation,
        gpu::ErrorFilter::OutOfMemory,
        gpu::ErrorFilter::Internal,
    ]
    .map(|filter| device.push_error_scope(filter));
    let result = run();
    let mut error = None;
    for scope in scopes.into_iter().rev() {
        if let Some(err) = pollster::block_on(scope.pop()) {
            error = Some(err.to_string());
        }
    }
    error.map_or(result, Err)
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Cell {
    bounds: [u32; 4],
    grid: [f32; 4],
    geometry: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Layer {
    positions: [[f32; 4]; 4],
    weights: [[f32; 4]; 4],
}

#[derive(Default)]
struct MeshUpload {
    cells: Vec<Cell>,
    tiles: Vec<[u32; 2]>,
    layers: Vec<Layer>,
}

impl MeshUpload {
    fn build(&mut self, mesh: &FieldMesh, [w, h]: [usize; 2], slides: &[bool]) {
        self.cells.clear();
        self.tiles.clear();
        self.layers.clear();
        for cell in &mesh.cells {
            let x = owned_pixels(cell.qu0, cell.qu0 + cell.span, mesh.denom, w);
            let y = owned_pixels(cell.qv0, cell.qv0 + cell.span, mesh.denom, h);
            if x.is_empty() || y.is_empty() {
                continue;
            }
            let s = (cell.span as f32).recip();
            let id = self.cells.len() as u32;
            let start = self.layers.len() as u32;
            let n = cell.corners.len();
            self.cells.push(Cell {
                bounds: [
                    x.start as u32,
                    y.start as u32,
                    x.len() as u32,
                    y.len() as u32,
                ],
                grid: [
                    cell.qu0 as f32,
                    cell.qv0 as f32,
                    mesh.denom as f32 / w as f32,
                    mesh.denom as f32 / h as f32,
                ],
                geometry: [start, n as u32, slides.len() as u32, s.to_bits()],
            });
            let packed = |corners: &[_; 4], polarity| Layer {
                positions: corners.map(|p: super::Landing| [p.x, p.y, p.valid, polarity]),
                weights: corners.map(|p| p.weight),
            };
            self.layers
                .extend(cell.corners.iter().map(|c| packed(c, 0.)));
            for (&negative, layers) in slides.iter().zip(cell.slides.chunks_exact(n)) {
                let polarity = u8::from(negative) as f32;
                self.layers
                    .extend(layers.iter().map(|c| packed(c, polarity)));
            }
            self.tiles.extend(
                (0..x.len() * y.len())
                    .step_by(LANES)
                    .map(|offset| [id, offset as u32]),
            );
        }
    }
}

#[cfg(test)]
mod tests;
