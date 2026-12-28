//! Compute-only hardware selection, error capture and bounded worker waits.
use std::{
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
use wgpu as gpu;

pub async fn hardware(label: &str) -> Result<(gpu::Device, gpu::Queue, String), String> {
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
            label: Some(label),
            required_limits: adapter.limits(),
            ..Default::default()
        })
        .await
        .map_err(|err| err.to_string())?;

    Ok((device, queue, info.name))
}
pub fn wait(
    device: &gpu::Device,
    submission: gpu::SubmissionIndex,
    cancel: &AtomicBool,
) -> Result<(), String> {
    let deadline = Instant::now() + Duration::from_secs(8);
    while !cancel.load(Ordering::Relaxed) {
        match device.poll(gpu::PollType::Wait {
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
pub fn with_errors<T>(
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
