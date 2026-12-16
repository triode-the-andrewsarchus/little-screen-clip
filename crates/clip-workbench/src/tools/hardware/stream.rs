//! One reader per active device. Never queue a backlog behind the UI.
use egui::Context;
use little_clip_core::process::CommandRequest;
use std::{
    io::{self, Read},
    process::Stdio,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(super) struct Feed<T> {
    stop: Arc<AtomicBool>,
    latest: Arc<Mutex<Option<Result<T, String>>>>,
}
impl<T> Drop for Feed<T> {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
impl<T: Send + 'static> Feed<T> {
    pub fn take(&self) -> Option<Result<T, String>> {
        self.latest.lock().ok()?.take()
    }

    pub fn start(
        ctx: &Context,
        request: CommandRequest,
        device: Arc<Mutex<()>>,
        size: usize,
        mut decode: impl FnMut(&[u8]) -> Option<T> + Send + 'static,
    ) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let latest = Arc::new(Mutex::new(None));
        let (cancel, slot, ctx) = (stop.clone(), latest.clone(), ctx.clone());
        let worker = thread::Builder::new()
            .name("device-reader".into())
            .spawn(move || {
                let publish = |value| {
                    *slot.lock().unwrap() = Some(value);
                    ctx.request_repaint();
                };
                // Serialize on the worker through child reaping. A retake may arrive
                // before the previous capture utility has released its device.
                let _lease = device.lock().unwrap_or_else(|e| e.into_inner());
                if cancel.load(Ordering::Acquire) {
                    return;
                }
                let result = read(request, size, &cancel, |bytes| {
                    if let Some(frame) = decode(bytes) {
                        publish(Ok(frame));
                    }
                });
                if let Err(e) = result {
                    publish(Err(e.to_string()));
                }
            });
        if let Err(e) = worker {
            *latest.lock().unwrap() = Some(Err(e.to_string()));
        }
        Self { stop, latest }
    }
}

fn read(
    request: CommandRequest,
    size: usize,
    stop: &AtomicBool,
    consume: impl FnMut(&[u8]),
) -> io::Result<()> {
    let mut child = request
        .die_with_parent()
        .build_command()
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()?;
    let result = pump(child.stdout.take().unwrap(), size, stop, consume);
    // Let the capture utility shut down its USB stream before a retune.
    // A disconnected device must never leave a reader waiting indefinitely.
    if child.try_wait().ok().flatten().is_none() {
        use rustix::process::{Pid, Signal, kill_process};
        let _ = kill_process(Pid::from_child(&child), Signal::INT);
        let until = Instant::now() + Duration::from_millis(125);
        while Instant::now() < until && matches!(child.try_wait(), Ok(None)) {
            thread::sleep(Duration::from_millis(5));
        }
        let _ = child.kill();
    }
    let _ = child.wait();
    result
}
fn pump(
    mut pipe: std::process::ChildStdout,
    size: usize,
    stop: &AtomicBool,
    mut consume: impl FnMut(&[u8]),
) -> io::Result<()> {
    use rustix::event::{PollFd, PollFlags, Timespec, poll};
    let timeout = Timespec::try_from(Duration::from_millis(25)).unwrap();
    rustix::fs::fcntl_setfl(&pipe, rustix::fs::OFlags::NONBLOCK)?;
    let mut frame = vec![0; size];
    let mut filled = 0;
    let mut last = Instant::now();
    while !stop.load(Ordering::Acquire) {
        match pipe.read(&mut frame[filled..]) {
            Ok(0) => {
                return Err(io::Error::other(
                    "Device stream ended. Check access, format and whether another app is using it.",
                ));
            }
            Ok(n) => {
                filled += n;
                if filled == size {
                    consume(&frame);
                    filled = 0;
                    last = Instant::now();
                }
            }
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => {
                if last.elapsed() > Duration::from_secs(6) {
                    return Err(io::Error::other("No data from the device for six seconds."));
                }
                let mut fds = [PollFd::new(&pipe, PollFlags::IN)];
                if let Err(error) = poll(&mut fds, Some(&timeout))
                    && error != rustix::io::Errno::INTR
                {
                    return Err(error.into());
                }
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(e),
        }
    }
    Ok(())
}
