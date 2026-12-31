//! Wire arguments shared by the bounded process runner and its optional
//! single-threaded exec helper. The actual program and opaque OS arguments
//! follow this header unchanged. Unsupported requests keep the direct path.
#![forbid(unsafe_code)]

mod inputs;
pub use inputs::{forward_inputs, restore_inputs};
use rustix::process::Resource;
use std::{ffi::OsString, os::fd::RawFd};

pub const VERSION: &str = "--preview-v1";
pub const LIMITS: [(Resource, &str); 4] = [
    (Resource::As, "as"),
    (Resource::Cpu, "cpu"),
    (Resource::Fsize, "fsize"),
    (Resource::Core, "core"),
];

/// Describes the child setup before exec. Zero leaves stdin or parent
/// ownership unchanged. All nonzero descriptors must be above stderr.
pub fn header(
    die_with_parent: bool,
    inputs: &[RawFd],
    limits: &[(Resource, u64)],
) -> Option<Vec<OsString>> {
    let parent = if die_with_parent {
        std::process::id()
    } else {
        0
    };
    let descriptors = match inputs {
        [] => "0".to_owned(),
        [fd] => fd.to_string(),
        _ => inputs
            .iter()
            .map(RawFd::to_string)
            .collect::<Vec<_>>()
            .join(","),
    };
    let mut args = vec![
        VERSION.into(),
        parent.to_string().into(),
        descriptors.into(),
    ];
    for &(resource, value) in limits {
        let (_, name) = LIMITS.iter().find(|(kind, _)| *kind == resource)?;
        args.push((*name).into());
        args.push(value.to_string().into());
    }
    args.push("--".into());
    Some(args)
}
