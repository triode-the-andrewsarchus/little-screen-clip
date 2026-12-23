//! Keep angular views resident and transfer only separable pupil lookup weights.
use super::*;
use clip_optics::lightfield::{Aim, Stack};

pub(super) const MAX_RESIDENT_BYTES: u64 = 256 << 20;

pub(super) fn upload(
    gpu: &Device,
    buffer: &gpu::Buffer,
    field: &Stack,
    band: usize,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let [w, h] = field.size().map(|n| n as usize);
    let mut channel = Vec::with_capacity(w * h);
    for (view, frame) in field.frames().iter().enumerate() {
        channel.clear();
        for y in 0..h {
            if cancel.load(Ordering::Relaxed) {
                return Err("Cancelled angular upload".into());
            }
            channel.extend((y * w..(y + 1) * w).map(|i| frame.at(i).map(|rgb| rgb[band])));
        }
        let offset = (view * w * h * size_of::<[f32; 4]>()) as u64;
        gpu.queue.write_buffer(buffer, offset, cast_slice(&channel));
        // Flush staging copies in bounded groups, including the final group.
        if (view + 1) % 4 == 0 || view + 1 == field.frames().len() {
            gpu.wait(gpu.queue.submit([]), cancel)?;
        }
    }
    Ok(())
}

pub(super) fn directions(field: &Stack, aim: Aim, height_mm: f64, output: &mut Vec<[u32; 4]>) {
    let size = field.size().map(|n| n as usize);
    let pitch = height_mm / size[1] as f64;
    let array = field.array();
    output.clear();
    for (axis, count) in size.into_iter().enumerate() {
        for i in 0..count {
            let s = (i as f64 - 0.5 * (count - 1) as f64) * pitch;
            let uv = array.project([s; 2], aim.slopes([s; 2]));
            // Fix the other axis at its first view. The resulting view indices
            // are additive and the bilinear weights factor across the two axes.
            let mut one_axis = [0.; 2];
            one_axis[axis] = uv[axis];
            let mut entry = [0; 4];
            for (slot, (view, weight)) in array.weights(one_axis).enumerate() {
                entry[slot] = view as u32;
                entry[slot + 2] = (weight as f32).to_bits();
            }
            output.push(entry);
        }
    }
}
