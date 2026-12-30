//! Apply child-only setup outside the multithreaded GUI. This process
//! replaces itself with the selected reader. It never starts a grandchild.
#![forbid(unsafe_code)]
use clip_preview_exec::{LIMITS, VERSION};
use rustix::{
    io::{FdFlags, fcntl_dupfd_cloexec, fcntl_setfd},
    process::{Pid, Rlimit, Signal, getppid, set_parent_process_death_signal, setrlimit},
};
use std::{
    ffi::OsString,
    fs::File,
    io::{self, Error, ErrorKind},
    os::{fd::AsRawFd, unix::process::CommandExt},
    str::FromStr,
};

fn invalid() -> Error {
    Error::new(ErrorKind::InvalidInput, "Invalid preview launch request")
}

fn number<T: FromStr>(arg: Option<OsString>) -> io::Result<T> {
    arg.and_then(|s| s.to_str()?.parse().ok())
        .ok_or_else(invalid)
}

fn guard_parent(expected: u32) -> io::Result<()> {
    if expected != 0 {
        set_parent_process_death_signal(Some(Signal::KILL))?;
        if Pid::as_raw(getppid()) as u32 != expected {
            return Err(Error::other("Preview parent exited"));
        }
    }
    Ok(())
}

// The GUI's copy stays CLOEXEC. The child receives the same open file on
// stdin. Restore the exact descriptor used in argv, leaving other fds alone.
fn restore_file(fd: i32) -> io::Result<Option<File>> {
    if fd == 0 {
        return Ok(None);
    }
    if fd < 3 {
        return Err(invalid());
    }
    let file = File::from(fcntl_dupfd_cloexec(io::stdin(), fd)?);
    if file.as_raw_fd() != fd || !file.metadata()?.is_file() {
        return Err(invalid());
    }
    fcntl_setfd(&file, FdFlags::empty())?;
    Ok(Some(file))
}

fn limits(args: &mut impl Iterator<Item = OsString>) -> io::Result<()> {
    loop {
        let key = args.next().ok_or_else(invalid)?;
        if key == "--" {
            return Ok(());
        }
        let &(resource, _) = LIMITS
            .iter()
            .find(|(_, name)| key == *name)
            .ok_or_else(invalid)?;
        let limit = Some(number(args.next())?);
        setrlimit(
            resource,
            Rlimit {
                current: limit,
                maximum: limit,
            },
        )?;
    }
}

#[allow(
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "Exec replaces this already owned and bounded child in place"
)]
fn run() -> io::Result<()> {
    let mut args = std::env::args_os().skip(1);
    if args.next().as_deref() != Some(VERSION.as_ref()) {
        return Err(invalid());
    }
    guard_parent(number(args.next())?)?;
    let input = restore_file(number(args.next())?)?;
    limits(&mut args)?;
    let mut command = std::process::Command::new(args.next().ok_or_else(invalid)?);
    if input.is_some() {
        command.stdin(std::process::Stdio::null());
    }
    Err(command.args(args).exec())
}

fn main() {
    if let Err(error) = run() {
        eprintln!("Could not start preview reader: {error}");
        std::process::exit(126);
    }
}
