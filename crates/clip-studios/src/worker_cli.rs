//! Internal worker entry points required by every host of these studios.

use little_clip_core::process::CommandRequest;
use rustix::process::Resource;
use std::{
    io::{BufWriter, Write},
    path::Path,
    time::Duration,
};

/// Publish only a complete worker reply. The staging file is private and is
/// removed on any serialization, limit, flush or installation error.
pub(crate) fn publish(
    output: &Path,
    encode: impl FnOnce(&mut dyn Write) -> Result<(), String>,
) -> Result<(), String> {
    let parent = output
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let name = output.file_name().ok_or("Missing reply name")?;
    let directory = little_clip_core::kernel_interface::pin_content_directory(parent)
        .map_err(|e| e.to_string())?;
    let mut staged =
        tempfile::NamedTempFile::new_in(directory.anchor()).map_err(|e| e.to_string())?;
    {
        let mut writer = BufWriter::new(&mut staged);
        encode(&mut writer)?;
        writer.flush().map_err(|e| e.to_string())?;
    }
    staged
        .persist_noclobber(directory.anchor().join(name))
        .map(drop)
        .map_err(|e| e.to_string())
}

pub(crate) fn image_worker_request(
    program: &Path,
    flag: &str,
    input: &Path,
    output: &Path,
    timeout: Duration,
    output_limit: u64,
) -> std::io::Result<CommandRequest> {
    const ADDRESS_SPACE_LIMIT: u64 = 2 * 1024 * 1024 * 1024;
    CommandRequest::new(program)
        .arg(flag)
        .arg_content_file(input)?
        .arg_content_output(output)
        .map(|request| {
            request
                .own_process_group()
                .die_with_parent()
                .discard_output()
                .timeout(timeout)
                .resource_limit(Resource::As, ADDRESS_SPACE_LIMIT)
                .resource_limit(Resource::Cpu, timeout.as_secs().max(1))
                .resource_limit(Resource::Fsize, output_limit)
        })
}

/// Handles a studio worker invocation before normal application argument parsing.
/// Worker failures exit with status 2; unrelated arguments return false.
pub fn run() -> bool {
    if little_clip_core::notebook::run_worker_cli() {
        return true;
    }
    if clip_diagrams::diagram::run_worker_cli() {
        return true;
    }
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let Some(flag) = args.first().and_then(|arg| arg.to_str()) else {
        return false;
    };
    let worker = match flag {
        "--internal-barcode-worker" => crate::barcode_worker::run_helper,
        "--internal-conversion-decode-worker" => crate::conversion_decode_worker::run_helper,
        "--internal-png-optimize-worker" => crate::conversion_decode_worker::run_png_optimizer,
        _ => return false,
    };
    let result = if args.len() == 3 {
        little_clip_core::process::restrict_decoder().and_then(|()| {
            worker(
                std::path::Path::new(&args[1]),
                std::path::Path::new(&args[2]),
            )
        })
    } else {
        Err("Invalid internal worker arguments".into())
    };
    if let Err(error) = result {
        if matches!(
            flag,
            "--internal-barcode-worker" | "--internal-png-optimize-worker"
        ) && let Some(output) = args.get(2)
        {
            let _ = publish(&Path::new(output).with_extension("error"), |write| {
                write.write_all(error.as_bytes()).map_err(|e| e.to_string())
            });
        }
        eprintln!("Internal worker: {error}");
        std::process::exit(2);
    }
    true
}
