//! Reuse one device and pipeline for bounded batches of radial paths. No window context is
//! touched. Errors, including adapter loss and timeouts, select the CPU path.
use super::Parameters;
use clip_kernels::compute;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};
use wgpu::{
    BufferUsages as Usage,
    util::{BufferInitDescriptor, DeviceExt},
};

pub(super) struct Solver {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipeline: wgpu::ComputePipeline,
    pub name: String,
}

impl Solver {
    pub fn open() -> Result<Self, String> {
        let (device, queue, name) = pollster::block_on(compute::hardware("Radio coverage"))?;
        let pipeline = compute::with_errors(&device, || {
            let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Terrain diffraction"),
                source: wgpu::ShaderSource::Wgsl(include_str!("coverage.wgsl").into()),
            });
            Ok(
                device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                    label: Some("Radio coverage"),
                    layout: None,
                    module: &module,
                    entry_point: Some("coverage"),
                    compilation_options: Default::default(),
                    cache: None,
                }),
            )
        })?;
        Ok(Self {
            device,
            queue,
            pipeline,
            name,
        })
    }

    pub fn compute(
        &self,
        heights: &[f32],
        steps: usize,
        p: Parameters,
        cancel: &AtomicBool,
    ) -> Result<Vec<f32>, String> {
        let Self {
            device,
            queue,
            pipeline,
            ..
        } = self;
        let size = std::mem::size_of_val(heights) as u64;
        let (readback, submission) = compute::with_errors(device, || {
            let storage = |contents| {
                device.create_buffer_init(&BufferInitDescriptor {
                    label: None,
                    contents,
                    usage: Usage::STORAGE,
                })
            };
            let terrain = storage(bytemuck::cast_slice(heights));
            let params = storage(bytemuck::cast_slice(&[
                p.tx.to_bits(),
                p.rx.to_bits(),
                p.step.to_bits(),
                p.wavelength.to_bits(),
                steps as u32,
            ]));
            let buffer = |usage| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: None,
                    size,
                    usage,
                    mapped_at_creation: false,
                })
            };
            let output = buffer(Usage::STORAGE | Usage::COPY_SRC);
            let staging = buffer(Usage::COPY_DST | Usage::MAP_READ);
            let buffers = [terrain, output, params];
            let entries = std::array::from_fn::<_, 3, _>(|i| wgpu::BindGroupEntry {
                binding: i as u32,
                resource: buffers[i].as_entire_binding(),
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                layout: &pipeline.get_bind_group_layout(0),
                entries: &entries,
                label: None,
            });
            let mut encoder = device.create_command_encoder(&Default::default());
            {
                let mut pass = encoder.begin_compute_pass(&Default::default());
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(
                    steps.div_ceil(64) as u32,
                    (heights.len() / steps) as u32,
                    1,
                );
            }
            encoder.copy_buffer_to_buffer(&buffers[1], 0, &staging, 0, size);
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            Ok((staging, queue.submit([encoder.finish()])))
        })?;
        let (tx, rx) = mpsc::sync_channel(1);
        let slice = readback.slice(..);
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        compute::wait(device, submission, cancel)?;
        rx.recv_timeout(std::time::Duration::from_secs(1))
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        let bytes = slice.get_mapped_range().map_err(|e| e.to_string())?;
        let values = bytemuck::cast_slice::<_, f32>(&bytes);
        if !values.iter().all(|v| v.is_finite()) {
            return Err("Invalid GPU results".into());
        }
        Ok(values.to_vec())
    }
}
