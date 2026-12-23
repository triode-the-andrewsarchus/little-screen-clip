use super::super::Channel;
use super::*;
use gpu::BufferUsages as Use;

type RasterResult = (Vec<f32>, Vec<f32>, f32);

impl Device {
    pub(in super::super) fn channel(
        &self,
        target: &Target<'_>,
        pixels: &Channel<'_>,
        single: Option<f64>,
        cancel: &AtomicBool,
    ) -> Result<RasterResult, String> {
        let mut completed = 0;
        let result = with_errors(&self.device, || {
            let size = [target.width, target.height];
            let count = size[0] * size[1];
            let max_cells = (target.grid_base << target.max_depth).pow(2).min(count);
            let mut batch = Batch::new(self, size, &pixels.data, max_cells)?;
            let n = target.rays.max(1);
            let mut even_count = 0usize;
            for i in 0..n {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                let idx = target.offset + i;
                let even = idx.is_multiple_of(2);
                even_count += usize::from(even);
                let (pupil, (nm, power)) = target.sample_at(pixels.band, single, idx);
                let mesh = target.sequential_mesh(nm, pupil, power);
                if let Some(submission) = batch.dispatch(&mesh, n != 1 && !even)?
                    && (i + 1).is_multiple_of(4)
                {
                    self.wait(submission, cancel)?;
                }
                completed += 1;
                target.progress.advance();
            }
            let (mut even, mut odd, covered) = batch.read(cancel)?;
            target.normalize_replicas(&mut even, &mut odd, [even_count, n - even_count]);
            Ok((even, odd, (f64::from(covered) / (n * count) as f64) as f32))
        });
        if result.is_err() {
            target.progress.retry_samples(completed);
        }
        result
    }
}

pub(super) struct Batch<'a> {
    gpu: &'a Device,
    size: [usize; 2],
    cells: gpu::Buffer,
    tiles: gpu::Buffer,
    plate: gpu::Buffer,
    stats: gpu::Buffer,
    params: gpu::Buffer,
    bindings: gpu::BindGroup,
    upload: MeshUpload,
}

impl<'a> Batch<'a> {
    pub(super) fn new(
        gpu: &'a Device,
        size: [usize; 2],
        source: &[[f32; 4]],
        max_cells: usize,
    ) -> Result<Self, String> {
        let [w, h] = size;
        let pixels = w * h;
        let limits = gpu.device.limits();
        let storage_limit =
            u64::from(limits.max_storage_buffer_binding_size).min(limits.max_buffer_size);
        let cell_bytes = (max_cells * size_of::<Cell>()) as u64;
        let tile_bytes = ((pixels.div_ceil(LANES) + max_cells) * size_of::<[u32; 2]>()) as u64;
        let plate_bytes = (pixels * 2 * size_of::<f32>()) as u64;
        let stats_bytes = (STATISTICS * size_of::<u32>()) as u64;
        if [
            cell_bytes,
            tile_bytes,
            plate_bytes,
            size_of_val(source) as u64,
        ]
        .into_iter()
        .any(|n| n == 0 || n > storage_limit)
            || plate_bytes + stats_bytes > limits.max_buffer_size
            || source.len() != pixels
        {
            return Err("Full-field buffers exceed this device's limits".into());
        }
        let buffer = |label, size, usage| {
            gpu.device.create_buffer(&gpu::BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let cells = buffer(
            "Optics mesh cells",
            cell_bytes,
            Use::STORAGE | Use::COPY_DST,
        );
        let tiles = buffer(
            "Optics cell tiles",
            tile_bytes,
            Use::STORAGE | Use::COPY_DST,
        );
        let src = buffer(
            "Optics incident light",
            size_of_val(source) as u64,
            Use::STORAGE | Use::COPY_DST,
        );
        let plate = buffer(
            "Optics plate replicas",
            plate_bytes,
            Use::STORAGE | Use::COPY_SRC,
        );
        let stats = buffer(
            "Optics coverage and status",
            stats_bytes,
            Use::STORAGE | Use::COPY_SRC,
        );
        let params = buffer(
            "Optics dispatch parameters",
            32,
            Use::UNIFORM | Use::COPY_DST,
        );
        gpu.queue.write_buffer(&src, 0, cast_slice(source));
        let entries =
            [&cells, &tiles, &src, &plate, &stats, &params].map(gpu::Buffer::as_entire_binding);
        let entries = std::array::from_fn::<_, 6, _>(|i| gpu::BindGroupEntry {
            binding: i as u32,
            resource: entries[i].clone(),
        });
        let bindings = gpu.device.create_bind_group(&gpu::BindGroupDescriptor {
            label: Some("Optics raster buffers"),
            layout: &gpu.pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        Ok(Self {
            gpu,
            size,
            cells,
            tiles,
            plate,
            stats,
            params,
            bindings,
            upload: MeshUpload::default(),
        })
    }

    pub(super) fn dispatch(
        &mut self,
        mesh: &FieldMesh,
        odd: bool,
    ) -> Result<Option<gpu::SubmissionIndex>, String> {
        self.upload.build(mesh, self.size);
        let count = self.upload.tiles.len() as u32;
        if count == 0 {
            return Ok(None);
        }
        let columns = count.min(COLUMNS);
        let rows = count.div_ceil(columns);
        if columns.max(rows)
            > self
                .gpu
                .device
                .limits()
                .max_compute_workgroups_per_dimension
            || size_of_val(self.upload.cells.as_slice()) as u64 > self.cells.size()
            || size_of_val(self.upload.tiles.as_slice()) as u64 > self.tiles.size()
        {
            return Err("Adaptive raster dispatch exceeds GPU limits".into());
        }
        let [w, h] = self.size.map(|n| n as u32);
        self.gpu
            .queue
            .write_buffer(&self.cells, 0, cast_slice(&self.upload.cells));
        self.gpu
            .queue
            .write_buffer(&self.tiles, 0, cast_slice(&self.upload.tiles));
        self.gpu.queue.write_buffer(
            &self.params,
            0,
            cast_slice(&[w, h, count, columns, u32::from(odd), 0, 0, 0]),
        );
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.gpu.pipeline);
            pass.set_bind_group(0, &self.bindings, &[]);
            pass.dispatch_workgroups(columns, rows, 1);
        }
        Ok(Some(self.gpu.queue.submit([encoder.finish()])))
    }

    pub(super) fn read(self, cancel: &AtomicBool) -> Result<RasterResult, String> {
        let size = self.plate.size() + self.stats.size();
        let staging = self.gpu.device.create_buffer(&gpu::BufferDescriptor {
            label: Some("Optics plate readback"),
            size,
            usage: Use::MAP_READ | Use::COPY_DST,
            mapped_at_creation: false,
        });
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&self.plate, 0, &staging, 0, self.plate.size());
        encoder.copy_buffer_to_buffer(
            &self.stats,
            0,
            &staging,
            self.plate.size(),
            self.stats.size(),
        );
        let submission = self.gpu.queue.submit([encoder.finish()]);
        let (tx, rx) = mpsc::sync_channel(1);
        let slice = staging.slice(..);
        slice.map_async(gpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        self.gpu.wait(submission, cancel)?;
        rx.try_recv()
            .map_err(|err| err.to_string())?
            .map_err(|err| err.to_string())?;
        let view = slice.get_mapped_range().map_err(|err| err.to_string())?;
        let (planes, stats) = cast_slice::<u8, u32>(&view).split_at(self.plate.size() as usize / 4);
        if stats[0] != 0 {
            return Err("A projected pixel exceeded the GPU footprint limit".into());
        }
        let (even, odd) = cast_slice::<u32, f32>(planes).split_at(planes.len() / 2);
        let covered: f32 = stats[1..].iter().copied().map(f32::from_bits).sum();
        Ok((even.to_vec(), odd.to_vec(), covered))
    }
}
