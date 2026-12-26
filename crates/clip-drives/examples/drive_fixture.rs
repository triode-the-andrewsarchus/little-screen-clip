//! Explicit test-support IPC host for directory fixtures and owned guest partitions.
use clip_drives::{DriveReply, DriveRequest, Service};
use little_clip_core::ipc::{IpcRequest, IpcResponse};
use std::{
    error::Error,
    io::{BufRead, BufReader, Read, Write},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

type ReleaseBackup = Box<dyn FnOnce() -> clip_drives::Result<()> + Send>;

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    let mut interrupt = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;
    let (service, release_backup) = start_fixture()?;
    let release_backup = Arc::new(Mutex::new(release_backup));
    let socket = little_clip_core::ipc::socket_path();
    let listener = tokio::net::UnixListener::bind(&socket)?;
    let jobs = little_clip_core::BackgroundJobs::new(4, 16);
    loop {
        let stream = tokio::select! {
            result = listener.accept() => Some(result?),
            _ = terminate.recv() => None,
            _ = interrupt.recv() => None,
        };
        let Some((stream, _)) = stream else {
            break;
        };
        let stream = stream.into_std()?;
        stream.set_nonblocking(false)?;
        let service = service.clone();
        let release_backup = release_backup.clone();
        jobs.submit(Duration::MAX, move || {
            let result = (|| -> Result<(), Box<dyn std::error::Error>> {
                stream.set_read_timeout(Some(Duration::from_secs(3)))?;
                stream.set_write_timeout(Some(Duration::from_secs(3)))?;
                let mut writer = stream.try_clone()?;
                let mut reader = BufReader::new(stream).take(1024 * 1024 + 1);
                let mut bytes = Vec::new();
                reader.read_until(b'\n', &mut bytes)?;
                if bytes.len() > 1024 * 1024 {
                    return Err("Request too large".into());
                }
                let result = serde_json::from_slice(&bytes)
                    .map_err(clip_drives::Error::from)
                    .and_then(|request| handle_request(&service, request, &release_backup));
                let reply = match result {
                    Ok(reply) => IpcResponse::Drives(reply),
                    Err(error) => IpcResponse::Error {
                        error: error.to_string(),
                    },
                };
                serde_json::to_writer(&mut writer, &reply)?;
                writer.write_all(b"\n")?;
                Ok(())
            })();
            if let Err(error) = result {
                eprintln!("Fixture IPC: {error}");
            }
        });
    }
    drop(listener);
    drop(
        release_backup
            .lock()
            .map_err(|_| "Backup fixture gate unavailable")?
            .take(),
    );
    tokio::task::spawn_blocking(move || service.shutdown()).await??;
    Ok(())
}

fn handle_request(
    service: &Service,
    request: IpcRequest,
    release_backup: &Mutex<Option<ReleaseBackup>>,
) -> clip_drives::Result<DriveReply> {
    match request {
        IpcRequest::Drives(request @ DriveRequest::Cancel { .. }) => {
            let reply = service.request(request)?;
            let release = release_backup
                .lock()
                .map_err(|_| "Backup fixture gate unavailable")?
                .take();
            if let Some(release) = release {
                release()?;
                eprintln!("Backup fixture released its held write after cancellation");
            }
            Ok(reply)
        }
        IpcRequest::Drives(request) => service.request(request),
        IpcRequest::SubmitDrive {
            request_id,
            request,
        } => service.submit(request_id, request),
        _ => Err("Owned drive fixture serves only drive requests".into()),
    }
}

fn start_fixture() -> Result<(Service, Option<ReleaseBackup>), Box<dyn Error>> {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if let [state, flag, destination] = args.as_slice()
        && (flag == "--hold-image" || flag == "--native-image")
    {
        let destination = std::path::Path::new(destination);
        let (backup_directory, release): (_, Option<ReleaseBackup>) = if flag == "--hold-image" {
            let backup_directory = destination.parent().ok_or("Expected a backup directory")?;
            let release = clip_drives::hold_fixture_image(destination)?;
            (backup_directory, Some(Box::new(release)))
        } else {
            (destination, None)
        };
        let service = Service::start_native_image_fixture(
            clip_drives::DriveConfig {
                backup_directory: Some(backup_directory.to_path_buf()),
                ..Default::default()
            },
            PathBuf::from(state),
        )?;
        return Ok((service, release));
    }
    let (filesystem_identity, release_backup): (bool, Option<ReleaseBackup>) = match args.as_slice() {
        [_, _] => (false, None),
        [_, _, flag] if flag == "--filesystem-identity" => (true, None),
        [_, _, flag, bucket, target] if flag == "--hold-backup" => (
            false,
            Some(Box::new(clip_drives::hold_fixture_backup(
                bucket.as_ref(),
                target.as_ref(),
            )?)),
        ),
        _ => return Err("Usage: drive_fixture STATE_DIRECTORY SOURCE_DIRECTORY [--filesystem-identity | --hold-backup BUCKET FILE] or drive_fixture STATE_DIRECTORY [--hold-image BUCKET | --native-image BACKUPS]".into()),
    };
    let state = PathBuf::from(&args[0]);
    let source = PathBuf::from(&args[1]);
    let service = Service::start_fixture_with_part_uuid(
        clip_drives::DriveConfig {
            sync_interval_seconds: 1,
            ram_min_available: 0,
            ..Default::default()
        },
        state,
        source,
        (!filesystem_identity).then(|| "portable-test".into()),
    )?;
    Ok((service, release_backup))
}
