use super::super::Channel;
use super::*;
use gpu::BufferUsages as Use;

type RasterResult = (Vec<f32>, Vec<f32>, f32);
const UNION: u32 = 1;
const REDUCE: u32 = 2;
const ANGULAR: u32 = 4;

impl Device {
    pub(in super::super) fn channel(
        &self,
        target: &Target<'_>,
        pixels: &Channel<'_>,
        single: Option<f64>,
        depth: &[u8],
        cancel: &AtomicBool,
    ) -> Result<RasterResult, String> {
        let mut completed = 0;
        let result = with_errors(&self.device, || {
            let size = [target.width, target.height];
            let count = size[0] * size[1];
            let config = RasterConfig {
                size,
                max_cells: (target.grid_base << target.max_depth).pow(2).min(count),
                depth_layers: target.layers,
                general: target.general,
                slides: target.slides,
            };
            let mut batch = Batch::new(self, config, pixels, depth, cancel)?;
            let n = target.rays.max(1);
            let mut even_count = 0usize;
            for i in 0..n {
                if cancel.load(Ordering::Relaxed) {
                    return Err("Cancelled".into());
                }
                let idx = target.offset + i;
                let even = idx.is_multiple_of(2);
                even_count += usize::from(even);
                let (pupil, sample) = target.sample_at(pixels.band, single, idx);
                batch.aim_source(target, pixels, pupil, cancel)?;
                batch.project_sample(target, sample, pupil, n != 1 && !even, cancel)?;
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

pub(super) struct RasterConfig {
    pub(super) size: [usize; 2],
    pub(super) max_cells: usize,
    pub(super) depth_layers: usize,
    pub(super) general: bool,
    pub(super) slides: bool,
}

struct Buffers {
    cells: gpu::Buffer,
    tiles: gpu::Buffer,
    source: gpu::Buffer,
    plate: gpu::Buffer,
    stats: gpu::Buffer,
    params: gpu::Buffer,
    layers: gpu::Buffer,
    auxiliary: gpu::Buffer,
    directions: gpu::Buffer,
}

impl Buffers {
    fn allocate(gpu: &Device, config: &RasterConfig, views: usize) -> Result<Self, String> {
        let RasterConfig {
            size,
            max_cells,
            depth_layers,
            general,
            slides,
        } = *config;
        let pixels = size[0] * size[1];
        let has_depth = depth_layers > 1;
        let cell_bytes = max_cells * size_of::<Cell>();
        let tile_bytes = (pixels.div_ceil(LANES) + max_cells) * size_of::<[u32; 2]>();
        let plate_bytes = pixels * 2 * size_of::<f32>();
        let stats_bytes = (STATISTICS + if general { pixels } else { 0 }) * size_of::<u32>();
        let source_bytes = pixels * size_of::<[f32; 4]>();
        let resident_bytes = source_bytes * views.max(1);
        let directions_bytes = if views > 0 {
            (size[0] + size[1]) * size_of::<[u32; 4]>()
        } else {
            16
        };
        let layer_bytes = max_cells * depth_layers * size_of::<Layer>();
        let auxiliary_bytes = if has_depth || slides {
            source_bytes
        } else {
            16
        };
        if [
            cell_bytes,
            tile_bytes,
            plate_bytes,
            stats_bytes,
            resident_bytes,
            directions_bytes,
            layer_bytes,
            auxiliary_bytes,
        ]
        .into_iter()
        .any(|n| n == 0 || n as u64 > gpu.storage_limit())
            || (plate_bytes + STATISTICS * 4) as u64 > gpu.device.limits().max_buffer_size
        {
            return Err("Full-field buffers exceed this device's limits".into());
        }
        let input = Use::STORAGE | Use::COPY_DST;
        let output = Use::STORAGE | Use::COPY_SRC;
        Ok(Self {
            cells: gpu.buffer("Optics mesh cells", cell_bytes, input),
            tiles: gpu.buffer("Optics cell tiles", tile_bytes, input),
            source: gpu.buffer("Optics incident light", resident_bytes, input),
            plate: gpu.buffer("Optics plate replicas", plate_bytes, output),
            stats: gpu.buffer("Optics coverage and status", stats_bytes, output),
            params: gpu.buffer(
                "Optics dispatch parameters",
                32,
                Use::UNIFORM | Use::COPY_DST,
            ),
            layers: gpu.buffer("Optics landing layers", layer_bytes, input),
            auxiliary: gpu.buffer("Optics depth and slide inputs", auxiliary_bytes, input),
            directions: gpu.buffer("Optics pupil weights", directions_bytes, input),
        })
    }

    fn upload_auxiliary(
        &self,
        gpu: &Device,
        config: &RasterConfig,
        source: &Channel<'_>,
        depth: &[u8],
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let [w, h] = config.size;
        let has_depth = config.depth_layers > 1;
        let slides = config.slides;
        if !has_depth && !slides {
            return Ok(());
        }
        let pixels = w * h;
        if has_depth && depth.len() != pixels
            || slides
                && source
                    .slides
                    .iter()
                    .flatten()
                    .any(|image| image.len() != pixels)
        {
            return Err("Optics raster inputs have inconsistent dimensions".into());
        }
        let mut auxiliary = Vec::with_capacity(pixels);
        for y in 0..h {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            auxiliary.extend((y * w..(y + 1) * w).map(|i| {
                let z = if has_depth {
                    f32::from(depth[i]) / 255.
                } else {
                    0.
                };
                let [positive, negative] = if slides {
                    source
                        .slides
                        .map(|image| image.map_or(0., |im| im[i][source.band]))
                } else {
                    [0.; 2]
                };
                [z, positive, negative, 0.]
            }));
        }
        gpu.queue
            .write_buffer(&self.auxiliary, 0, cast_slice(&auxiliary));
        Ok(())
    }

    fn bind(&self, gpu: &Device) -> gpu::BindGroup {
        let entries = [
            &self.cells,
            &self.tiles,
            &self.source,
            &self.plate,
            &self.stats,
            &self.params,
            &self.layers,
            &self.auxiliary,
            &self.directions,
        ]
        .map(gpu::Buffer::as_entire_binding);
        let entries = std::array::from_fn::<_, 9, _>(|i| gpu::BindGroupEntry {
            binding: i as u32,
            resource: entries[i].clone(),
        });
        gpu.device.create_bind_group(&gpu::BindGroupDescriptor {
            label: Some("Optics raster buffers"),
            layout: &gpu.pipeline.get_bind_group_layout(0),
            entries: &entries,
        })
    }
}

impl Device {
    fn buffer(&self, label: &str, size: usize, usage: Use) -> gpu::Buffer {
        self.device.create_buffer(&gpu::BufferDescriptor {
            label: Some(label),
            size: size as u64,
            usage,
            mapped_at_creation: false,
        })
    }

    fn storage_limit(&self) -> u64 {
        let limits = self.device.limits();
        limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size)
    }
}

pub(super) struct Batch<'a> {
    gpu: &'a Device,
    size: [usize; 2],
    buffers: Buffers,
    bindings: gpu::BindGroup,
    upload: MeshUpload,
    pending: usize,
    angular_resident: bool,
    angular_weights: Vec<[u32; 4]>,
}

impl<'a> Batch<'a> {
    pub(super) fn new(
        gpu: &'a Device,
        config: RasterConfig,
        source: &Channel<'_>,
        depth: &[u8],
        cancel: &AtomicBool,
    ) -> Result<Self, String> {
        let size = config.size;
        let source_bytes = size[0] * size[1] * size_of::<[f32; 4]>();
        let field = source.angular.filter(|field| {
            field.size().map(|n| n as usize) == size
                && source_bytes.saturating_mul(field.frames().len()) as u64
                    <= gpu.storage_limit().min(angular::MAX_RESIDENT_BYTES)
        });
        let buffers =
            Buffers::allocate(gpu, &config, field.map_or(0, |stack| stack.frames().len()))?;
        buffers.upload_auxiliary(gpu, &config, source, depth, cancel)?;
        let bindings = buffers.bind(gpu);
        let batch = Self {
            gpu,
            size,
            buffers,
            bindings,
            upload: MeshUpload::default(),
            pending: 0,
            angular_resident: field.is_some(),
            angular_weights: Vec::new(),
        };
        if let Some(field) = field {
            angular::upload(gpu, &batch.buffers.source, field, source.band, cancel)?;
        } else if source.angular.is_none() {
            batch.write_source(&source.data)?;
        }
        Ok(batch)
    }

    fn project_sample(
        &mut self,
        target: &Target<'_>,
        sample: (f64, f64),
        pupil: super::super::V,
        odd: bool,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let mut union = false;
        target.projection_meshes(sample, pupil, cancel, |_, mesh, slides, multiple| {
            union = multiple;
            self.dispatch(mesh, slides, odd, union, cancel)
        })?;
        if union {
            self.reduce_coverage(cancel)?;
        }
        Ok(())
    }

    fn aim_source(
        &mut self,
        target: &Target<'_>,
        source: &Channel<'_>,
        pupil: super::super::V,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        if let Some(field) = source.angular {
            if self.angular_resident {
                let aim = target.camera.aim_at(pupil, target.general);
                angular::directions(
                    field,
                    aim,
                    2. * target.camera.source.half,
                    &mut self.angular_weights,
                );
                self.gpu.queue.write_buffer(
                    &self.buffers.directions,
                    0,
                    cast_slice(&self.angular_weights),
                );
            } else {
                let incident = source
                    .incident(target, pupil, cancel)
                    .ok_or("Unable to sample incident light")?;
                self.write_source(&incident.data)?;
            }
        }
        Ok(())
    }

    fn write_source(&self, source: &[[f32; 4]]) -> Result<(), String> {
        if size_of_val(source) as u64 != self.buffers.source.size() {
            return Err("Incident-light dimensions changed during rendering".into());
        }
        self.gpu
            .queue
            .write_buffer(&self.buffers.source, 0, cast_slice(source));
        Ok(())
    }

    pub(super) fn dispatch(
        &mut self,
        mesh: &FieldMesh,
        slides: &[bool],
        odd: bool,
        union: bool,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        self.upload.build(mesh, self.size, slides);
        let count = self.upload.tiles.len() as u32;
        if count == 0 {
            return Ok(());
        }
        let b = &mut self.buffers;
        let layer_bytes = size_of_val(self.upload.layers.as_slice());
        if size_of_val(self.upload.cells.as_slice()) as u64 > b.cells.size()
            || size_of_val(self.upload.tiles.as_slice()) as u64 > b.tiles.size()
            || layer_bytes as u64 > self.gpu.storage_limit()
        {
            return Err("Adaptive raster dispatch exceeds GPU limits".into());
        }
        if layer_bytes as u64 > b.layers.size() {
            b.layers = self.gpu.buffer(
                "Optics landing layers",
                layer_bytes,
                Use::STORAGE | Use::COPY_DST,
            );
            self.bindings = b.bind(self.gpu);
        }
        self.gpu
            .queue
            .write_buffer(&b.cells, 0, cast_slice(&self.upload.cells));
        self.gpu
            .queue
            .write_buffer(&b.tiles, 0, cast_slice(&self.upload.tiles));
        self.gpu
            .queue
            .write_buffer(&b.layers, 0, cast_slice(&self.upload.layers));
        self.run(
            count,
            u32::from(odd),
            (if union { UNION } else { 0 }) | (if self.angular_resident { ANGULAR } else { 0 }),
            cancel,
        )
    }

    pub(super) fn reduce_coverage(&mut self, cancel: &AtomicBool) -> Result<(), String> {
        let pixels = self.size[0] * self.size[1];
        self.run(pixels.div_ceil(LANES) as u32, 0, REDUCE, cancel)
    }

    fn run(
        &mut self,
        count: u32,
        replica: u32,
        mode: u32,
        cancel: &AtomicBool,
    ) -> Result<(), String> {
        let columns = count.min(COLUMNS);
        let rows = count.div_ceil(columns);
        if columns.max(rows)
            > self
                .gpu
                .device
                .limits()
                .max_compute_workgroups_per_dimension
        {
            return Err("Adaptive raster dispatch exceeds GPU limits".into());
        }
        let [w, h] = self.size.map(|n| n as u32);
        self.gpu.queue.write_buffer(
            &self.buffers.params,
            0,
            cast_slice(&[w, h, count, columns, replica, mode, 0, 0]),
        );
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.gpu.pipeline);
            pass.set_bind_group(0, &self.bindings, &[]);
            pass.dispatch_workgroups(columns, rows, 1);
        }
        let submission = self.gpu.queue.submit([encoder.finish()]);
        self.pending += 1;
        if self.pending == 4 {
            self.gpu.wait(submission, cancel)?;
            self.pending = 0;
        }
        Ok(())
    }

    pub(super) fn read(self, cancel: &AtomicBool) -> Result<RasterResult, String> {
        let b = &self.buffers;
        let bytes = b.plate.size();
        let stats_bytes = (STATISTICS * size_of::<u32>()) as u64;
        let staging = self.gpu.buffer(
            "Optics plate readback",
            (bytes + stats_bytes) as usize,
            Use::MAP_READ | Use::COPY_DST,
        );
        let mut encoder = self.gpu.device.create_command_encoder(&Default::default());
        encoder.copy_buffer_to_buffer(&b.plate, 0, &staging, 0, bytes);
        encoder.copy_buffer_to_buffer(&b.stats, 0, &staging, bytes, stats_bytes);
        let submission = self.gpu.queue.submit([encoder.finish()]);
        let (tx, rx) = mpsc::sync_channel(1);
        let slice = staging.slice(..);
        slice.map_async(gpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        self.gpu.wait(submission, cancel)?;
        // Another encoder thread may already have removed the callback
        // from the device's event queue and be about to run it.
        let deadline = Instant::now() + Duration::from_secs(2);
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled".into());
            }
            match rx.recv_timeout(Duration::from_millis(10)) {
                Ok(result) => {
                    result.map_err(|err| err.to_string())?;
                    break;
                }
                Err(mpsc::RecvTimeoutError::Timeout) if Instant::now() < deadline => {
                    self.gpu
                        .device
                        .poll(gpu::PollType::Poll)
                        .map_err(|err| err.to_string())?;
                }
                Err(err) => return Err(format!("GPU plate readback: {err}")),
            }
        }
        let view = slice.get_mapped_range().map_err(|err| err.to_string())?;
        let (planes, stats) = cast_slice::<u8, u32>(&view).split_at(bytes as usize / 4);
        if stats[0] != 0 {
            return Err("A projected pixel exceeded the GPU footprint limit".into());
        }
        let (even, odd) = cast_slice::<u32, f32>(planes).split_at(planes.len() / 2);
        let covered: f32 = stats[1..].iter().copied().map(f32::from_bits).sum();
        Ok((even.to_vec(), odd.to_vec(), covered))
    }
}
