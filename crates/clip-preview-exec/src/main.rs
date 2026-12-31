//! Apply child-only setup outside the multithreaded GUI. This process
//! replaces itself with the selected reader. It never starts a grandchild.
#![forbid(unsafe_code)]
use clip_preview_exec::{LIMITS, VERSION, restore_inputs};
use rustix::process::{Pid, Rlimit, Signal, getppid, set_parent_process_death_signal, setrlimit};
use std::{
    ffi::OsString,
    io::{self, Error, ErrorKind},
    os::unix::process::CommandExt,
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
    let inputs = restore_inputs(&args.next().ok_or_else(invalid)?)?;
    limits(&mut args)?;
    let mut command = std::process::Command::new(args.next().ok_or_else(invalid)?);
    if !inputs.is_empty() {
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
