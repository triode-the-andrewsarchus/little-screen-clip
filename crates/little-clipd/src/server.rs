//! Bounded daemon connections and lifetime of the private runtime socket.
use super::{DaemonContext, RuntimeDirectory, get_socket_path, handle_client};
use std::{sync::Arc, time::Duration};
use tokio::{
    net::{UnixListener, UnixStream},
    signal::unix::Signal,
    task::JoinSet,
};
use tracing::{error, info, warn};

pub(super) struct SocketOwner<'a> {
    runtime: &'a RuntimeDirectory,
    identity: (u64, u64),
    _lock: std::fs::File,
}

impl Drop for SocketOwner<'_> {
    fn drop(&mut self) {
        use std::os::unix::fs::MetadataExt;
        let path = self.runtime.socket_path();
        if let Ok(metadata) = path.symlink_metadata()
            && (metadata.dev(), metadata.ino()) == self.identity
            && let Err(error) = std::fs::remove_file(path)
        {
            warn!(%error, "Failed to retire daemon socket");
        }
    }
}

pub(super) async fn bind_ipc_listener(
    runtime: &RuntimeDirectory,
) -> std::io::Result<(UnixListener, SocketOwner<'_>)> {
    use std::io::{Error, ErrorKind};
    use std::os::unix::fs::{FileTypeExt, MetadataExt, OpenOptionsExt, PermissionsExt};

    // Keep the lock for the listener's lifetime. Only its owner may retire a
    // stale socket. An earlier daemon without the lock is detected by connect.
    let lock = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
        .open(runtime.anchor().join("little-screen-clip.lock"))?;
    if !lock.metadata()?.is_file() {
        return Err(Error::new(
            ErrorKind::InvalidData,
            "IPC lock must be a regular file",
        ));
    }
    lock.try_lock()?;
    let path = runtime.socket_path();
    match std::fs::symlink_metadata(&path) {
        Ok(metadata) => {
            if !metadata.file_type().is_socket()
                || metadata.uid() != rustix::process::geteuid().as_raw()
            {
                return Err(Error::new(
                    ErrorKind::PermissionDenied,
                    "Refusing to replace a foreign IPC entry",
                ));
            }
            match UnixStream::connect(&path).await {
                Ok(_) => {
                    return Err(Error::new(
                        ErrorKind::AddrInUse,
                        "Daemon IPC socket is active",
                    ));
                }
                Err(error) if error.kind() == ErrorKind::ConnectionRefused => {
                    std::fs::remove_file(&path)?
                }
                Err(error) => return Err(error),
            }
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let listener = UnixListener::bind(&path)?;
    let metadata = path.symlink_metadata()?;
    let owner = SocketOwner {
        runtime,
        identity: (metadata.dev(), metadata.ino()),
        _lock: lock,
    };
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
    Ok((listener, owner))
}

pub(super) async fn serve(
    listener: UnixListener,
    ctx: Arc<DaemonContext>,
    mut terminate: Signal,
    mut interrupt: Signal,
) {
    const MAX_CLIENTS: usize = 64;
    let mut clients = JoinSet::new();
    info!("IPC server listening on {}", get_socket_path().display());
    loop {
        tokio::select! {
            _ = terminate.recv() => break,
            _ = interrupt.recv() => break,
            Some(result) = clients.join_next(), if !clients.is_empty() => {
                if let Err(error) = result {warn!(%error,"IPC client failed");}
            }
            result = listener.accept(), if clients.len() < MAX_CLIENTS => match result {
                Ok((stream,_)) if rustix::net::sockopt::socket_peercred(&stream)
                    .is_ok_and(|peer| peer.uid == rustix::process::geteuid()) => {
                    clients.spawn(handle_client(stream,Arc::clone(&ctx)));
                }
                Ok(_) => warn!("Rejected IPC connection with foreign or unavailable credentials"),
                Err(error) => {
                    error!(%error, "Socket accept error");
                    tokio::time::sleep(Duration::from_millis(100)).await;
                }
            }
        }
    }
    drop(listener);
    info!("Stopping daemon and draining IPC clients");
    if tokio::time::timeout(Duration::from_secs(2), async {
        while clients.join_next().await.is_some() {}
    })
    .await
    .is_err()
    {
        clients.shutdown().await;
    }
}
