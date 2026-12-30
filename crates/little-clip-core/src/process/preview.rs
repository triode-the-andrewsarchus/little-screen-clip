//! Keep glibc's fork-time allocator locks away from the GUI. A command
//! without pre_exec hooks can use posix_spawn. Only the disposable launcher
//! needs to change limits, arm the parent guard or publish descriptor numbers.
use super::{Command, CommandError, CommandOutput, CommandRequest, Stdio};
use std::{
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
    time::Instant,
};

/// Select a sibling executable owned by the host's owner in their private
/// install directory. Never search PATH or follow a helper symlink.
pub fn bundled_worker(host: &Path, name: &str) -> Option<PathBuf> {
    installed_worker(host, None, name)
}

/// Inspect a single packaged directory with the same owner checks as a sibling.
pub(crate) fn bundled_companion(host: &Path, package: &str, name: &str) -> Option<PathBuf> {
    installed_worker(host, Some(package), name)
}

fn installed_worker(host: &Path, package: Option<&str>, name: &str) -> Option<PathBuf> {
    let owner = host.metadata().ok()?.uid();
    let private_entry = |path: &Path| {
        path.symlink_metadata()
            .ok()
            .filter(|item| item.uid() == owner && item.mode() & 0o022 == 0)
    };
    let mut path = host.parent()?.to_owned();
    for part in package.into_iter().chain([name]) {
        if Path::new(part).file_name()? != part || !private_entry(&path)?.is_dir() {
            return None;
        }
        path.push(part);
    }
    let binary = private_entry(&path)?;
    (binary.is_file() && binary.mode() & 0o111 != 0 && binary.mode() & 0o6000 == 0).then_some(path)
}

impl CommandRequest {
    /// Both programs consume the same pinned inputs and command protocol.
    /// Only retry a normal nonzero exit or spawn failure. A timeout, signal,
    /// cancellation or oversized reply must not start another decoder.
    pub(crate) fn run_preferred_preview(
        self,
        preferred: Option<PathBuf>,
        cancel: &AtomicBool,
    ) -> Result<CommandOutput, CommandError> {
        self.run_preferred_with(preferred, |request| request.run_cancellable(cancel))
    }

    pub(crate) fn run_preferred_with(
        mut self,
        preferred: Option<PathBuf>,
        mut run: impl FnMut(&Self) -> Result<CommandOutput, CommandError>,
    ) -> Result<CommandOutput, CommandError> {
        self.preview = true;
        let Some(preferred) = preferred else {
            return run(&self);
        };
        let mut fast = self.clone();
        fast.program = preferred.into_os_string();
        let start = Instant::now();
        let result = run(&fast);
        match &result {
            Err(CommandError::Spawn { .. }) => {}
            Ok(output)
                if output.status.code().is_some_and(|code| code != 0)
                    && !output.stdout_truncated => {}
            _ => return result,
        }
        self.timeout = self.timeout.saturating_sub(start.elapsed());
        if self.timeout.is_zero() {
            return result;
        }
        drop(result);
        run(&self)
    }

    pub(super) fn supervised_command(&self, cancellable: bool) -> Command {
        if self.preview
            && cancellable
            && let Some(command) = self.preview_command()
        {
            return command;
        }
        let mut command = self.build_command();
        command.stdin(self.standard_input());
        command
    }

    fn standard_input(&self) -> Stdio {
        self.stdin
            .as_ref()
            .map_or_else(Stdio::null, |_| Stdio::piped())
    }

    fn preview_command(&self) -> Option<Command> {
        // Never redirect self-dispatch to another executable during an update.
        if self.program == "/proc/self/exe" {
            return None;
        }
        let host = std::env::current_exe().ok()?;
        let helper = bundled_worker(&host, "clip-preview-exec")?;
        let (fd, stdin) = self.preview_input()?;
        let header = clip_preview_exec::header(self.die_with_parent, fd, &self.resource_limits)?;
        let mut command = Command::new(helper);
        command
            .args(header)
            .arg(&self.program)
            .args(&self.args)
            .stdin(stdin);
        self.configure(&mut command);
        Some(command)
    }

    fn preview_input(&self) -> Option<(Option<i32>, Stdio)> {
        use rustix::fs::{OFlags, fcntl_getfl};
        match self.content_inputs.as_slice() {
            [] if self.die_with_parent || !self.resource_limits.is_empty() => {
                Some((None, self.standard_input()))
            }
            [file] if self.stdin.is_none() && file.metadata().ok()?.is_file() => {
                let flags = fcntl_getfl(file.as_ref()).ok()?;
                if flags.intersects(OFlags::ACCMODE | OFlags::PATH) {
                    return None;
                }
                Some((Some(file.as_raw_fd()), Stdio::from(file.try_clone().ok()?)))
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::sync::atomic::Ordering;
    use std::time::Duration;

    #[test]
    fn companion_requires_a_private_install_tree_and_executable() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o755)).unwrap();
        let host = dir.path().join("host");
        std::fs::write(&host, b"").unwrap();
        let package = dir.path().join("helpers");
        std::fs::create_dir(&package).unwrap();
        let worker = package.join("worker");
        std::fs::write(&worker, b"").unwrap();
        let locate = || bundled_companion(&host, "helpers", "worker");
        assert!(locate().is_none());
        std::fs::set_permissions(&worker, std::fs::Permissions::from_mode(0o755)).unwrap();
        std::fs::set_permissions(&package, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(locate().as_ref(), Some(&worker));
        assert!(bundled_companion(&host, ".", "helpers/worker").is_none());
        symlink(&package, dir.path().join("alias")).unwrap();
        assert!(bundled_companion(&host, "alias", "worker").is_none());
        symlink(&worker, package.join("alias")).unwrap();
        assert!(bundled_companion(&host, "helpers", "alias").is_none());
        std::fs::set_permissions(&package, std::fs::Permissions::from_mode(0o775)).unwrap();
        assert!(locate().is_none());
    }

    #[test]
    fn preferred_decoder_and_fallback_share_the_same_pin() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sample");
        std::fs::write(&path, b"original").unwrap();
        let request = CommandRequest::new("cat").arg_content_file(&path).unwrap();
        std::fs::rename(&path, dir.path().join("old")).unwrap();
        std::fs::write(&path, b"replacement").unwrap();
        let cancel = AtomicBool::new(false);
        for preferred in [dir.path().join("missing"), "false".into(), "cat".into()] {
            let out = request
                .clone()
                .run_preferred_preview(Some(preferred), &cancel)
                .unwrap();
            assert!(out.status.success());
            assert_eq!(out.stdout, b"original");
        }
    }

    #[test]
    fn preferred_preview_stops_on_cancellation_timeout_or_output_limit() {
        let request = CommandRequest::new("true")
            .arg("3")
            .timeout(Duration::from_millis(60));
        let cancel = AtomicBool::new(false);
        let slow = request
            .clone()
            .run_preferred_preview(Some("sleep".into()), &cancel);
        assert!(matches!(slow, Err(CommandError::TimedOut { .. })));
        let limited = request
            .clone()
            .timeout(Duration::from_secs(2))
            .max_output_bytes(1)
            .run_preferred_preview(Some("echo".into()), &cancel)
            .unwrap();
        assert!(limited.stdout_truncated);
        cancel.store(true, Ordering::Relaxed);
        assert!(matches!(
            request.run_preferred_preview(Some("false".into()), &cancel),
            Err(CommandError::Cancelled)
        ));
    }

    #[test]
    fn only_a_single_read_only_input_can_borrow_unused_stdin() {
        let temp = tempfile::NamedTempFile::new().unwrap();
        let request = CommandRequest::new("cat")
            .preview_worker()
            .arg_content_file(temp.path())
            .unwrap();
        assert!(request.preview_input().unwrap().0.is_some());
        assert!(
            request
                .clone()
                .stdin_bytes(b"data")
                .preview_input()
                .is_none()
        );
        assert!(
            request
                .clone()
                .arg_content_file(temp.path())
                .unwrap()
                .preview_input()
                .is_none()
        );
        let writable = CommandRequest::new("cat")
            .arg_owned_content_file(temp.reopen().unwrap())
            .unwrap();
        assert!(writable.preview_input().is_none());
        assert_eq!(request.supervised_command(false).get_program(), "cat");
        assert_eq!(request.build_command().get_program(), "cat");
        assert!(
            CommandRequest::helper("/proc/self/exe")
                .preview_command()
                .is_none()
        );
    }

    #[test]
    fn preview_uses_the_pinned_file_and_honors_cancellation_with_or_without_a_launcher() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("photo");
        std::fs::write(&path, b"first").unwrap();
        let request = CommandRequest::new("cat")
            .preview_worker()
            .arg_content_file(&path)
            .unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, b"second").unwrap();
        let token = AtomicBool::new(false);
        let output = request.run_cancellable(&token).unwrap();
        assert!(output.status.success(), "{}", output.stderr_lossy());
        assert_eq!(output.stdout, b"first");
        let sleep = CommandRequest::helper("sleep").preview_worker().arg("3");
        let mut polls = 0;
        let result = sleep.run_cancellable_with_progress(&token, || {
            polls += 1;
            if polls == 2 {
                token.store(true, Ordering::Relaxed);
            }
        });
        assert!(matches!(result, Err(CommandError::Cancelled)));
        assert_eq!(polls, 2);
        assert!(matches!(
            request.run_cancellable(&token),
            Err(CommandError::Cancelled)
        ));
    }
}
