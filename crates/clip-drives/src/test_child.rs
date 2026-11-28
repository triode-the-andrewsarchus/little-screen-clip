//! Owned subprocess lifetime and suspension for disposable integration fixtures.
use std::process::Child;

pub(crate) struct Owned(pub Child);
impl Owned {
    pub fn wait(&mut self, timeout: std::time::Duration) -> std::process::ExitStatus {
        let started = std::time::Instant::now();
        loop {
            if let Some(status) = self.0.try_wait().unwrap() {
                return status;
            }
            assert!(
                started.elapsed() < timeout,
                "Owned fixture process did not exit within {timeout:?}"
            );
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
}
impl Drop for Owned {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub(crate) fn suspended(child: &mut Child, test: impl FnOnce()) {
    struct Resume<'a>(&'a mut Child);
    impl Drop for Resume<'_> {
        fn drop(&mut self) {
            // SAFETY: the borrowed child remains unreaped for this scope.
            unsafe { libc::kill(self.0.id() as i32, libc::SIGCONT) };
        }
    }
    assert!(
        child.try_wait().unwrap().is_none(),
        "Cannot suspend an exited fixture child"
    );
    let resume = Resume(child);
    let pid = resume.0.id() as i32;
    // SAFETY: this is our live, unreaped fixture child. No other owner waits.
    assert_eq!(unsafe { libc::kill(pid, libc::SIGSTOP) }, 0);
    let mut status = 0;
    // SAFETY: status is writable; WUNTRACED observes the owned child's stop.
    assert_eq!(
        unsafe { libc::waitpid(pid, &mut status, libc::WUNTRACED) },
        pid
    );
    assert!(libc::WIFSTOPPED(status));
    assert_eq!(libc::WSTOPSIG(status), libc::SIGSTOP);
    test();
    drop(resume);
}

/// Releases an owned fixture's tool gate before its service/process is dropped.
pub(crate) struct Release(pub std::path::PathBuf);
impl Drop for Release {
    fn drop(&mut self) {
        let _ = std::fs::write(&self.0, b"release");
    }
}

/// Runs an isolated test process with one executable held by its fixture gate.
pub(crate) fn held_tool_probe(
    tool: &str,
    probe: &str,
    fixture_variable: &str,
    timeout: std::time::Duration,
) {
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let real = std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|path| path.join(tool))
        .find(|path| path.is_file())
        .unwrap();
    let wrapper = temp.path().join(tool);
    std::fs::write(&wrapper, b"#!/bin/sh\nif [ -f \"$LITTLE_CLIP_HELD_TOOL_FIXTURE/armed\" ]; then\n printf ready > \"$LITTLE_CLIP_HELD_TOOL_FIXTURE/entered\"\n while [ ! -f \"$LITTLE_CLIP_HELD_TOOL_FIXTURE/release\" ]; do sleep 0.02; done\nfi\nexec \"$LITTLE_CLIP_HELD_TOOL_REAL\" \"$@\"\n").unwrap();
    std::fs::set_permissions(wrapper, std::fs::Permissions::from_mode(0o700)).unwrap();
    let mut paths = vec![temp.path().to_path_buf()];
    paths.extend(std::env::split_paths(&std::env::var_os("PATH").unwrap()));
    let mut command =
        little_clip_core::process::CommandRequest::new(std::env::current_exe().unwrap())
            .args([probe, "--exact", "--ignored", "--nocapture"])
            .die_with_parent()
            .build_command();
    command
        .env(fixture_variable, temp.path())
        .env("LITTLE_CLIP_HELD_TOOL_FIXTURE", temp.path())
        .env("LITTLE_CLIP_HELD_TOOL_REAL", real)
        .env("PATH", std::env::join_paths(paths).unwrap());
    let mut child = Owned(command.spawn().unwrap());
    assert!(child.wait(timeout).success());
}
