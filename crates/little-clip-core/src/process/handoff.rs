//! Child ownership for long-lived desktop application handoffs.
use std::io;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::Duration;

static REAPER: Mutex<Option<mpsc::Sender<Child>>> = Mutex::new(None);

pub(super) fn launch(mut command: Command) -> io::Result<()> {
    let sender = {
        let mut reaper = REAPER.lock().unwrap_or_else(|error| error.into_inner());
        if let Some(sender) = &*reaper {
            sender.clone()
        } else {
            let (sender, receiver) = mpsc::channel();
            thread::Builder::new()
                .name("desktop-handoff-reaper".into())
                .spawn(move || reap(receiver))?;
            *reaper = Some(sender.clone());
            sender
        }
    };
    let child = command
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    if let Err(mpsc::SendError(mut child)) = sender.send(child) {
        let _ = child.kill();
        let _ = child.wait();
        *REAPER.lock().unwrap_or_else(|error| error.into_inner()) = None;
        return Err(io::Error::other("External application reaper stopped"));
    }
    Ok(())
}

fn reap(receiver: mpsc::Receiver<Child>) {
    let mut children = Vec::new();
    loop {
        if children.is_empty() {
            let Ok(child) = receiver.recv() else { return };
            children.push(child);
        } else {
            match receiver.recv_timeout(Duration::from_millis(250)) {
                Ok(child) => children.push(child),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
        children.retain_mut(|child| match child.try_wait() {
            Ok(status) => status.is_none(),
            Err(error) => error.raw_os_error() != Some(libc::ECHILD),
        });
    }
    for mut child in children {
        let _ = child.wait();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CommandRequest;

    #[test]
    fn handoff_uses_null_streams_and_reaps_the_child() {
        let dir = tempfile::tempdir().unwrap();
        let report = dir.path().join("report");
        CommandRequest::new("sh")
            .args([
                "-c",
                r#"test /proc/$$/fd/0 -ef /dev/null &&
                test /proc/$$/fd/1 -ef /dev/null &&
                test /proc/$$/fd/2 -ef /dev/null &&
                printf '%s\n' "$$" > "$1""#,
                "handoff-test",
            ])
            .arg(&report)
            .launch_handoff()
            .unwrap();
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        loop {
            if let Ok(pid) = std::fs::read_to_string(&report)
                && let Ok(pid) = pid.trim().parse::<u32>()
                && !std::path::Path::new(&format!("/proc/{pid}")).exists()
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "Handoff child did not report and exit"
            );
            thread::sleep(Duration::from_millis(10));
        }
    }
}
