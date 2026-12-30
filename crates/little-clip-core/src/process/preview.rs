//! Keep glibc's fork-time allocator locks away from the GUI. A command
//! without pre_exec hooks can use posix_spawn. Only the disposable launcher
//! needs to change limits, arm the parent guard or publish descriptor numbers.
use super::{Command, CommandRequest, Stdio};
use std::{
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
};

/// Select a sibling executable owned by the host's owner in their private
/// install directory. Never search PATH or follow a helper symlink.
pub fn bundled_worker(host: &Path, name: &str) -> Option<PathBuf> {
    if Path::new(name).file_name()? != name {
        return None;
    }
    let directory = host.parent()?;
    let owner = host.metadata().ok()?.uid();
    let sibling = directory.join(name);
    let binary = sibling.symlink_metadata().ok()?;
    if !binary.is_file() || binary.mode() & 0o111 == 0 || binary.mode() & 0o6000 != 0 {
        return None;
    }
    for item in [directory.metadata().ok()?, binary] {
        if item.uid() != owner || item.mode() & 0o022 != 0 {
            return None;
        }
    }
    Some(sibling)
}

impl CommandRequest {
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
    use crate::process::CommandError;
    use std::sync::atomic::{AtomicBool, Ordering};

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
