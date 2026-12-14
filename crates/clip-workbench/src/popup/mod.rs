//! Single-instance locking and existing-window focus for the workbench popup.

mod capture;
pub(crate) mod x11;
pub(crate) use capture::{focused_output_name, refocus_after_overlay, while_hidden};

use std::ffi::OsString;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use little_clip_core::{SessionKind, detect_session_kind};

const IPC_TIMEOUT: Duration = Duration::from_millis(250);
const MAX_IPC_REPLY_BYTES: usize = 16 * 1024;
const SWAY_IPC_MAGIC: &[u8; 6] = b"i3-ipc";
const SWAY_IPC_RUN_COMMAND: u32 = 0;
const WORKBENCH_FOCUS_COMMAND: &str = r#"[app_id="little-clip-workbench"] focus"#;

fn instance_lock_path() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::temp_dir().join(format!(
                "little-clip-{}",
                rustix::process::geteuid().as_raw()
            ))
        })
        .join("clip-workbench.lock")
}

/// Hold the file for the lifetime of the popup. A second invocation raises it.
pub(crate) fn claim_instance() -> Option<File> {
    let path = instance_lock_path();
    if let Some(parent) = path.parent()
        && let Err(err) = std::fs::create_dir_all(parent)
    {
        eprintln!("Cannot create workbench runtime directory: {err}");
        return None;
    }
    let file = match OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path)
    {
        Ok(file) => file,
        Err(err) => {
            eprintln!("Cannot open workbench instance lock: {err}");
            return None;
        }
    };
    match file.try_lock() {
        Ok(()) => Some(file),
        Err(std::fs::TryLockError::WouldBlock) => {
            focus_existing();
            None
        }
        Err(err) => {
            eprintln!("Cannot lock workbench instance: {err}");
            None
        }
    }
}

fn sway_socket_path() -> Option<OsString> {
    ["SCROLLSOCK", "SWAYSOCK", "I3SOCK"]
        .into_iter()
        .find_map(|name| std::env::var_os(name).filter(|value| !value.is_empty()))
}

fn send_sway_command(socket_path: &Path, command: &str) -> Result<Vec<u8>, String> {
    let deadline = Instant::now() + IPC_TIMEOUT;
    let address = rustix::net::SocketAddrUnix::new(socket_path).map_err(|err| err.to_string())?;
    let socket = rustix::net::socket_with(
        rustix::net::AddressFamily::UNIX,
        rustix::net::SocketType::STREAM,
        rustix::net::SocketFlags::CLOEXEC | rustix::net::SocketFlags::NONBLOCK,
        None,
    )
    .map_err(|err| err.to_string())?;
    rustix::net::connect(&socket, &address).map_err(|err| err.to_string())?;
    let stream = UnixStream::from(socket);
    stream
        .set_nonblocking(false)
        .map_err(|err| err.to_string())?;
    sway_ipc_exchange(stream, command, MAX_IPC_REPLY_BYTES, deadline)
}

fn remaining_time(deadline: Instant) -> Result<Duration, String> {
    deadline
        .checked_duration_since(Instant::now())
        .filter(|duration| !duration.is_zero())
        .ok_or_else(|| "i3-ipc timed out".to_owned())
}

fn read_exact_with_deadline(
    stream: &mut UnixStream,
    mut buf: &mut [u8],
    deadline: Instant,
) -> Result<(), String> {
    while !buf.is_empty() {
        stream
            .set_read_timeout(Some(remaining_time(deadline)?))
            .map_err(|err| err.to_string())?;
        match stream.read(buf) {
            Ok(0) => return Err("i3-ipc disconnected before completing its reply".into()),
            Ok(count) => buf = &mut buf[count..],
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(err.to_string()),
        }
    }
    Ok(())
}

fn sway_ipc_exchange(
    mut stream: UnixStream,
    command: &str,
    max_reply_bytes: usize,
    deadline: Instant,
) -> Result<Vec<u8>, String> {
    let payload_len =
        u32::try_from(command.len()).map_err(|_| "i3-ipc command exceeds u32 length".to_owned())?;
    let mut frame = Vec::with_capacity(14 + command.len());
    frame.extend_from_slice(SWAY_IPC_MAGIC);
    frame.extend_from_slice(&payload_len.to_le_bytes());
    frame.extend_from_slice(&SWAY_IPC_RUN_COMMAND.to_le_bytes());
    frame.extend_from_slice(command.as_bytes());

    stream
        .set_write_timeout(Some(remaining_time(deadline)?))
        .map_err(|err| err.to_string())?;
    stream.write_all(&frame).map_err(|err| err.to_string())?;

    let mut header = [0_u8; 14];
    read_exact_with_deadline(&mut stream, &mut header, deadline)?;
    if &header[..6] != SWAY_IPC_MAGIC {
        return Err("Invalid i3-ipc reply header".into());
    }
    let reply_len = u32::from_le_bytes([header[6], header[7], header[8], header[9]]) as usize;
    if reply_len > max_reply_bytes {
        return Err("i3-ipc reply exceeds size limit".into());
    }
    let mut reply = vec![0_u8; reply_len];
    read_exact_with_deadline(&mut stream, &mut reply, deadline)?;
    Ok(reply)
}

fn focus_existing() {
    if detect_session_kind() == SessionKind::X11 {
        x11::focus_existing();
    } else if let Some(socket) = sway_socket_path()
        && let Err(error) = send_sway_command(Path::new(&socket), WORKBENCH_FOCUS_COMMAND)
    {
        tracing::warn!(%error, "Failed to focus existing workbench window");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn write_sway_reply(stream: &mut UnixStream, msg_type: u32, payload: &[u8]) {
        let len = u32::try_from(payload.len()).unwrap();
        stream.write_all(SWAY_IPC_MAGIC).unwrap();
        stream.write_all(&len.to_le_bytes()).unwrap();
        stream.write_all(&msg_type.to_le_bytes()).unwrap();
        stream.write_all(payload).unwrap();
    }

    #[test]
    fn sway_ipc_frames_run_command_and_reads_reply() {
        let (client, mut server) = UnixStream::pair().unwrap();
        let worker = std::thread::spawn(move || {
            let mut header = [0_u8; 14];
            server.read_exact(&mut header).unwrap();
            assert_eq!(&header[..6], SWAY_IPC_MAGIC);
            let len = u32::from_le_bytes(header[6..10].try_into().unwrap()) as usize;
            let msg_type = u32::from_le_bytes(header[10..14].try_into().unwrap());
            assert_eq!(msg_type, SWAY_IPC_RUN_COMMAND);
            let mut payload = vec![0_u8; len];
            server.read_exact(&mut payload).unwrap();
            assert_eq!(payload, WORKBENCH_FOCUS_COMMAND.as_bytes());
            write_sway_reply(&mut server, SWAY_IPC_RUN_COMMAND, br#"[{"success":true}]"#);
        });
        let reply = sway_ipc_exchange(
            client,
            WORKBENCH_FOCUS_COMMAND,
            MAX_IPC_REPLY_BYTES,
            Instant::now() + Duration::from_secs(1),
        )
        .unwrap();
        assert_eq!(reply, br#"[{"success":true}]"#);
        worker.join().unwrap();
    }

    #[test]
    fn sway_ipc_rejects_bad_magic_and_oversized_replies() {
        for (raw_reply, max_bytes, expected) in [
            (
                b"badmag\x00\x00\x00\x00\x00\x00\x00\x00".as_slice(),
                64,
                "Invalid i3-ipc",
            ),
            (
                b"i3-ipc\x20\x00\x00\x00\x00\x00\x00\x00".as_slice(),
                8,
                "size limit",
            ),
            (b"i3-ipc".as_slice(), 64, "disconnected"),
        ] {
            let (client, mut server) = UnixStream::pair().unwrap();
            let worker = std::thread::spawn(move || {
                let mut req = [0_u8; 128];
                let _ = server.read(&mut req);
                server.write_all(raw_reply).unwrap();
            });
            let error = sway_ipc_exchange(
                client,
                WORKBENCH_FOCUS_COMMAND,
                max_bytes,
                Instant::now() + Duration::from_secs(1),
            )
            .unwrap_err();
            assert!(error.contains(expected), "{error}");
            worker.join().unwrap();
        }
    }

    #[test]
    fn sway_ipc_respects_total_deadline() {
        let (client, mut server) = UnixStream::pair().unwrap();
        let worker = std::thread::spawn(move || {
            let mut req = [0_u8; 128];
            let _ = server.read(&mut req);
            for _ in 0..30 {
                if server.write_all(b"i").is_err() {
                    break;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        let started = Instant::now();
        let err = sway_ipc_exchange(
            client,
            WORKBENCH_FOCUS_COMMAND,
            MAX_IPC_REPLY_BYTES,
            started + Duration::from_millis(60),
        )
        .unwrap_err();
        assert!(started.elapsed() < Duration::from_secs(1), "{err}");
        worker.join().unwrap();
    }
}
