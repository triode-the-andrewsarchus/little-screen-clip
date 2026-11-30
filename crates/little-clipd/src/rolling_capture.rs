//! Background audio ring buffer capture worker.
//!
//! Spawns `pw-record` (or `parec` fallback) to stream raw PCM audio from the system default sink
//! into a shared [`RollingAudioBuffer`].

use little_clip_core::rolling_audio::RollingAudioBuffer;
use little_clip_core::{CommandRequest, config::AudioConfig};
use std::io::{self, Read};
use std::process::{Child, ChildStdout, Stdio};
use std::sync::{
    Arc, RwLock,
    atomic::{AtomicBool, Ordering},
};
use std::time::Duration;
use tracing::{info, warn};

const CAPTURE_POLL: Duration = Duration::from_millis(250);

/// Owns the capture thread's stop request. Child cleanup runs on that thread.
pub struct CaptureWorker {
    stop: Arc<AtomicBool>,
    thread: std::thread::Thread,
}

impl Drop for CaptureWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        self.thread.unpark();
    }
}

/// Spawns a background worker thread continuously capturing system audio into `buffer`.
pub fn start_rolling_capture_thread(
    buffer: Arc<RwLock<RollingAudioBuffer>>,
    config: Arc<RwLock<AudioConfig>>,
) -> io::Result<CaptureWorker> {
    let stop = Arc::new(AtomicBool::new(false));
    let worker_stop = Arc::clone(&stop);
    let worker = std::thread::Builder::new()
        .name("rolling-audio-capture".into())
        .spawn(move || run_capture_loop(buffer, config, &worker_stop))?;
    Ok(CaptureWorker {
        stop,
        thread: worker.thread().clone(),
    })
}

struct CaptureChild(Child);

impl CaptureChild {
    fn spawn(request: CommandRequest) -> io::Result<Self> {
        request
            .own_process_group()
            .die_with_parent()
            .build_command()
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map(Self)
    }
}

impl Drop for CaptureChild {
    fn drop(&mut self) {
        // The unreaped child still owns the process group established at spawn.
        let _ = rustix::process::kill_process_group(
            rustix::process::Pid::from_child(&self.0),
            rustix::process::Signal::KILL,
        );
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn spawn_capture_child(target_device: Option<&str>) -> Option<CaptureChild> {
    let target = target_device.unwrap_or("@DEFAULT_SINK@");
    // Try pw-record first (PipeWire native)
    let pw_res = CaptureChild::spawn(CommandRequest::new("pw-record").args([
        "--raw",
        "--target",
        target,
        "-P",
        "stream.capture.sink=true",
        "--rate",
        "48000",
        "--channels",
        "2",
        "--format",
        "s16",
        "-",
    ]));

    match pw_res {
        Ok(child) => {
            info!(
                "Spawned pw-record for system audio capture on target '{}'",
                target
            );
            return Some(child);
        }
        Err(e) => {
            warn!("Failed to spawn pw-record: {}. Trying parec fallback...", e);
        }
    }

    // Fallback: parec (PulseAudio compatibility)
    let pa_dev = if let Some(d) = target_device {
        if d.ends_with(".monitor") {
            d.to_string()
        } else {
            format!("{}.monitor", d)
        }
    } else {
        "@DEFAULT_SINK@.monitor".to_string()
    };
    let pa_res = CaptureChild::spawn(CommandRequest::new("parec").args([
        "-d",
        &pa_dev,
        "--rate",
        "48000",
        "--channels",
        "2",
        "--format",
        "s16le",
    ]));

    match pa_res {
        Ok(child) => {
            info!("Spawned parec for system audio capture on '{}'", pa_dev);
            Some(child)
        }
        Err(e) => {
            warn!("Failed to spawn parec: {}", e);
            None
        }
    }
}

const CAPTURE_FRAME_BYTES: usize = 4; // 2 channels * 2 bytes (s16le)

fn read_capture_chunk<R: Read>(
    stdout: &mut R,
    buf: &mut [u8; 4096],
    carry: &mut usize,
    buffer: &Arc<RwLock<RollingAudioBuffer>>,
) -> std::io::Result<usize> {
    let n = stdout.read(&mut buf[*carry..])?;
    if n == 0 {
        return Ok(0);
    }
    let total = *carry + n;
    let aligned = total - (total % CAPTURE_FRAME_BYTES);
    if aligned > 0
        && let Ok(mut lock) = buffer.write()
    {
        lock.push_pcm_s16le(&buf[..aligned]);
    }
    *carry = total - aligned;
    if *carry > 0 {
        buf.copy_within(aligned..total, 0);
    }
    Ok(n)
}

fn capture_stream(
    stdout: &mut ChildStdout,
    buffer: &Arc<RwLock<RollingAudioBuffer>>,
    active: &AudioConfig,
    config: &Arc<RwLock<AudioConfig>>,
    stop: &AtomicBool,
) -> io::Result<()> {
    use rustix::event::{PollFd, PollFlags, Timespec};

    let flags = rustix::fs::fcntl_getfl(&stdout)?;
    rustix::fs::fcntl_setfl(&stdout, flags | rustix::fs::OFlags::NONBLOCK)?;
    let timeout = Timespec {
        tv_sec: 0,
        tv_nsec: CAPTURE_POLL.subsec_nanos().into(),
    };
    let mut buf = [0u8; 4096];
    let mut carry = 0;
    while !stop.load(Ordering::Acquire) && !capture_settings_changed(active, config) {
        let mut fds = [PollFd::new(stdout, PollFlags::IN)];
        match rustix::event::poll(&mut fds, Some(&timeout)) {
            Ok(0) | Err(rustix::io::Errno::INTR) => continue,
            Err(error) => return Err(error.into()),
            Ok(_) => {}
        }
        if stop.load(Ordering::Acquire) || capture_settings_changed(active, config) {
            break;
        }
        match read_capture_chunk(stdout, &mut buf, &mut carry, buffer) {
            Ok(0) => {
                return Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "Audio capture reached EOF",
                ));
            }
            Ok(_) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::Interrupted
                ) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn run_capture_loop(
    buffer: Arc<RwLock<RollingAudioBuffer>>,
    config: Arc<RwLock<AudioConfig>>,
    stop: &AtomicBool,
) {
    while !stop.load(Ordering::Acquire) {
        let active_config = match config.read() {
            Ok(config) => config.clone(),
            Err(_) => {
                warn!("Rolling audio configuration lock was poisoned; retrying");
                std::thread::park_timeout(Duration::from_secs(1));
                continue;
            }
        };
        if !active_config.rolling_capture_enabled {
            std::thread::park_timeout(CAPTURE_POLL);
            continue;
        }

        let Some(mut child) = spawn_capture_child(active_config.rolling_capture_device.as_deref())
        else {
            warn!("Unable to start audio capture process. Retrying in 5 seconds");
            std::thread::park_timeout(Duration::from_secs(5));
            continue;
        };
        let result = child
            .0
            .stdout
            .take()
            .ok_or_else(|| io::Error::other("Audio capture pipe was unavailable"))
            .and_then(|mut stdout| {
                capture_stream(&mut stdout, &buffer, &active_config, &config, stop)
            });
        drop(child);

        if let Err(error) = result {
            warn!(%error, "Audio capture stopped unexpectedly. Retrying in 2 seconds");
            std::thread::park_timeout(Duration::from_secs(2));
        }
    }
}

fn capture_settings_changed(active: &AudioConfig, current: &Arc<RwLock<AudioConfig>>) -> bool {
    match current.read() {
        Ok(current) => {
            active.rolling_capture_enabled != current.rolling_capture_enabled
                || active.rolling_capture_device != current.rolling_capture_device
        }
        Err(_) => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn capture_restarts_when_device_or_enabled_state_changes() {
        let active = AudioConfig::default();
        let current = Arc::new(RwLock::new(active.clone()));
        assert!(!capture_settings_changed(&active, &current));

        current.write().unwrap().rolling_capture_enabled = false;
        assert!(capture_settings_changed(&active, &current));
    }

    #[test]
    fn silent_capture_stops_and_reaps_child_when_disabled() {
        use rustix::process::{Pid, WaitOptions, waitpid};

        let active = AudioConfig::default();
        let config = Arc::new(RwLock::new(active.clone()));
        let buffer = Arc::new(RwLock::new(RollingAudioBuffer::new(1, 48_000, 2)));
        let mut child = CaptureChild::spawn(
            CommandRequest::new("/bin/sh")
                .args(["-c", r"printf '\001\000\001\000'; exec /bin/sleep 6"]),
        )
        .unwrap();
        let pid = Pid::from_child(&child.0);
        let mut stdout = child.0.stdout.take().unwrap();
        let (done, completion) = std::sync::mpsc::channel();
        let capture_config = Arc::clone(&config);
        let capture_buffer = Arc::clone(&buffer);
        let worker = std::thread::spawn(move || {
            let result = capture_stream(
                &mut stdout,
                &capture_buffer,
                &active,
                &capture_config,
                &AtomicBool::new(false),
            );
            drop(child);
            let _ = done.send(result);
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(3);
        while buffer.read().unwrap().snapshot_samples().is_empty() {
            assert!(
                std::time::Instant::now() < deadline,
                "Capture never read the initial PCM frame"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        config.write().unwrap().rolling_capture_enabled = false;
        completion
            .recv_timeout(Duration::from_secs(2))
            .unwrap()
            .unwrap();
        worker.join().unwrap();
        assert_eq!(
            waitpid(Some(pid), WaitOptions::NOHANG).unwrap_err(),
            rustix::io::Errno::CHILD
        );
    }

    #[test]
    fn partial_pipe_reads_preserve_stereo_s16le_frame_alignment() {
        struct ChunkedReader<'a> {
            data: &'a [u8],
            sizes: &'a [usize],
            step: usize,
        }
        impl Read for ChunkedReader<'_> {
            fn read(&mut self, out: &mut [u8]) -> std::io::Result<usize> {
                if self.data.is_empty() {
                    return Ok(0);
                }
                let want = self
                    .sizes
                    .get(self.step)
                    .copied()
                    .unwrap_or(self.data.len());
                self.step += 1;
                let n = want.min(self.data.len()).min(out.len());
                out[..n].copy_from_slice(&self.data[..n]);
                self.data = &self.data[n..];
                Ok(n)
            }
        }

        let samples: [i16; 8] = [1000, -1000, 2000, -2000, 3000, -3000, 4000, -4000];
        let raw_bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();

        let buffer = Arc::new(RwLock::new(RollingAudioBuffer::new(1, 48000, 2)));
        let mut reader = ChunkedReader {
            data: &raw_bytes,
            sizes: &[1, 2, 3, 1, 5, 2, 2],
            step: 0,
        };
        let mut buf = [0u8; 4096];
        let mut carry = 0usize;
        while read_capture_chunk(&mut reader, &mut buf, &mut carry, &buffer).unwrap() > 0 {}
        assert_eq!(carry, 0);
        assert_eq!(buffer.read().unwrap().snapshot_samples(), samples);
    }
}
