//! Each child owns its own PID, network, IPC and mount namespace. The
//! editor inherits only a private X socket. It cannot connect to the host
//! compositor, X server, session bus, audio services or Wine prefix.
use super::{Deadline, snapshot::Module};
use little_clip_core::{CommandRequest, kernel_interface, process::bundled_worker};
use rustix::process::{Pid, Resource, Signal, kill_process_group};
use std::{
    io::{Error, Result},
    os::unix::fs::FileTypeExt,
    path::Path,
    process::{Child, ExitStatus, Stdio},
};
use tempfile::TempDir;

pub(super) struct Process(pub(super) Option<Child>);
impl Process {
    fn launch(request: CommandRequest, pipes: bool) -> Result<Self> {
        let pipe = || if pipes { Stdio::piped() } else { Stdio::null() };
        let child = request
            .build_command()
            .stdin(pipe())
            .stdout(pipe())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| Error::other(format!("Could not launch plug-in sandbox (bwrap): {e}")))?;
        Ok(Self(Some(child)))
    }

    pub fn child(&mut self) -> &mut Child {
        self.0.as_mut().expect("Child has not been reaped")
    }

    pub fn exited(&mut self) -> Result<Option<ExitStatus>> {
        let status = self.child().try_wait()?;
        if status.is_some() {
            self.0.take();
        }
        Ok(status)
    }

    pub fn terminate(&mut self) {
        if let Some(mut child) = self.0.take() {
            // No PID reuse before wait. The namespace dies with its init,
            // including descendants launched in other process groups.
            let _ = kill_process_group(Pid::from_child(&child), Signal::KILL);
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        self.terminate();
    }
}

fn isolated() -> CommandRequest {
    CommandRequest::helper("/usr/bin/bwrap")
        .current_dir("/")
        .resource_limit(Resource::Core, 0)
        .resource_limit(Resource::As, 4 << 30)
        .resource_limit(Resource::Fsize, 512 << 20)
        .args([
            "--unshare-all",
            "--unshare-user",
            "--disable-userns",
            "--die-with-parent",
            "--new-session",
            "--cap-drop",
            "ALL",
            "--clearenv",
        ])
        .args([
            "--ro-bind",
            "/usr/lib",
            "/usr/lib",
            "--ro-bind-try",
            "/usr/lib64",
            "/usr/lib64",
        ])
        .args([
            "--ro-bind",
            "/lib",
            "/lib",
            "--ro-bind-try",
            "/lib64",
            "/lib64",
        ])
        .args(["--ro-bind", "/usr/share", "/usr/share"])
        .args(["--ro-bind", "/usr/bin/prlimit", "/limit"])
        .args(["--ro-bind-try", "/etc/ld.so.cache", "/etc/ld.so.cache"])
        .args(["--ro-bind-try", "/etc/fonts", "/etc/fonts"])
        .args([
            "--proc", "/proc", "--dev", "/dev", "--size", "67108864", "--tmpfs", "/tmp",
        ])
        .args(["--size", "33554432", "--tmpfs", "/dev/shm"])
        .args(["--setenv", "HOME", "/tmp", "--chdir", "/tmp"])
        .args([
            "--setenv",
            "LIBGL_ALWAYS_SOFTWARE",
            "1",
            "--setenv",
            "LP_NUM_THREADS",
            "2",
        ])
        .args([
            "--setenv",
            "__EGL_VENDOR_LIBRARY_FILENAMES",
            "/usr/share/glvnd/egl_vendor.d/50_mesa.json",
        ])
        .args(["--setenv", "__GLX_VENDOR_LIBRARY_NAME", "mesa"])
}

// RLIMIT_NPROC is charged to the real uid. Applying it before bwrap's
// clone can prevent entry on a busy desktop with unrelated user threads.
// Keep the hard bound local to this namespace, before starting any guest.
fn guest(req: CommandRequest, argv: &[&str]) -> CommandRequest {
    req.args(["--", "/limit", "--nproc=256:256", "--"])
        .args(argv.iter().copied())
}

fn worker_request(name: &str) -> Result<CommandRequest> {
    let host = std::env::current_exe()?;
    let mut path = bundled_worker(&host, name);
    if cfg!(test) && path.is_none() && host.parent().is_some_and(|p| p.ends_with("deps")) {
        path = host
            .parent()
            .and_then(Path::parent)
            .and_then(|profile| bundled_worker(&profile.join(name), name));
    }
    let path = path.ok_or_else(|| {
        Error::other(format!(
            "Missing or untrusted {name} beside the application"
        ))
    })?;
    let worker = kernel_interface::open_content(&path, false)?;
    let (request, fd) = isolated().inherit_handle(&worker)?;
    Ok(request
        .arg("--ro-bind-fd")
        .arg(fd.to_string())
        .arg("/worker"))
}

pub(super) fn audacity() -> Result<Process> {
    let req = worker_request("clip-audacity-worker")?.args(["--remount-ro", "/"]);
    Process::launch(guest(req, &["/worker"]), true)
}

pub(super) fn launch(module: &Module, mode: &str, display: Option<&Display>) -> Result<Process> {
    let mut request = worker_request("clip-plugin-worker")?;
    if let Some(server) = display {
        request = bind_dir(request, &server.sockets, "/tmp/.X11-unix", false)?
            .args(["--setenv", "DISPLAY", ":91"]);
    }
    if module.windows {
        request = super::wine::prepare(request)?;
    }
    request = guest(
        module.mount(request)?.args(["--remount-ro", "/"]),
        &["/worker"],
    );
    if !mode.is_empty() {
        request = request.arg(mode);
    }
    Process::launch(request, true)
}

fn bind_dir(
    request: CommandRequest,
    dir: &TempDir,
    to: &str,
    write: bool,
) -> Result<CommandRequest> {
    let pin = kernel_interface::pin_content_directory(dir.path())?;
    let (request, fd) = request.inherit_handle(&pin)?;
    Ok(request
        .arg(if write { "--bind-fd" } else { "--ro-bind-fd" })
        .arg(fd.to_string())
        .arg(to))
}

fn server(runtime: &TempDir, write: bool) -> Result<CommandRequest> {
    Ok(bind_dir(isolated(), runtime, "/runtime", write)?
        .args([
            "--ro-bind",
            "/usr/bin",
            "/usr/bin",
            "--symlink",
            "usr/bin",
            "/bin",
        ])
        .args([
            "--setenv",
            "PATH",
            "/usr/bin",
            "--setenv",
            "XDG_RUNTIME_DIR",
            "/runtime",
        ]))
}

fn start(
    request: CommandRequest,
    socket: &Path,
    name: &str,
    deadline: &Deadline<'_>,
) -> Result<Process> {
    let mut process = Process::launch(request, false)?;
    loop {
        deadline.check()?;
        if let Some(exit) = process.exited()? {
            return Err(Error::other(format!(
                "Private {name} display failed ({exit})"
            )));
        }
        if socket
            .symlink_metadata()
            .is_ok_and(|m| m.file_type().is_socket())
        {
            return Ok(process);
        }
        deadline.pause()?;
    }
}

// Destruction order matters. Kill and reap both servers before removing
// their private socket directories. No X credentials or host sockets cross.
pub(super) struct Display {
    _x: Process,
    _weston: Process,
    sockets: TempDir,
    _runtime: TempDir,
}
impl Display {
    pub fn open(deadline: &Deadline<'_>) -> Result<Self> {
        deadline.check()?;
        let private = || {
            tempfile::Builder::new()
                .permissions(std::os::unix::fs::PermissionsExt::from_mode(0o700))
                .tempdir_in("/tmp")
        };
        let runtime = private()?;
        let sockets = private()?;
        let weston = guest(
            server(&runtime, true)?,
            &[
                "/usr/bin/weston",
                "--backend=headless",
                "--width=3072",
                "--height=2048",
                "--renderer=pixman",
                "--socket=wayland-local",
                "--no-config",
                "--shell=kiosk-shell.so",
            ],
        );
        let weston = start(
            weston,
            &runtime.path().join("wayland-local"),
            "Weston",
            deadline,
        )?;
        let x = guest(
            bind_dir(server(&runtime, false)?, &sockets, "/tmp/.X11-unix", true)?.args([
                "--setenv",
                "WAYLAND_DISPLAY",
                "wayland-local",
            ]),
            &[
                "/usr/bin/Xwayland",
                ":91",
                "-geometry",
                "3072x2048",
                "-shm",
                "-nolisten",
                "tcp",
                "-noreset",
                "-ac",
            ],
        );
        let x = start(x, &sockets.path().join("X91"), "Xwayland", deadline)?;
        Ok(Self {
            _x: x,
            _weston: weston,
            sockets,
            _runtime: runtime,
        })
    }
}
