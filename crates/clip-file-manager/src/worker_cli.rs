//! Browser-owned worker entry points, alongside shared studio workers.
/// Runs an internal worker invocation and returns whether it was handled.
///
/// Worker failures exit with status 2. Normal application arguments return false.
pub fn run() -> bool {
    if clip_studios::worker_cli::run() {
        return true;
    }
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    let Some(flag) = args.first().and_then(|arg| arg.to_str()) else {
        return false;
    };
    let expected = match flag {
        "--download-nasadem" | "--internal-fuse-binwalk-daemon" => args.len(),
        "--internal-sprite"
        | "--internal-file-search-reader"
        | "--internal-file-extraction-plan" => 1,
        "--internal-system-console-snapshot" | "--internal-system-processes" => 2,
        "--internal-system-inspector" => 3,
        _ => return false,
    };
    let result = if args.len() == expected {
        dispatch(flag, &args[1..])
    } else {
        Err("Invalid internal worker arguments".into())
    };
    if let Err(error) = result {
        let context = if flag == "--download-nasadem" {
            "NASADEM"
        } else {
            "Internal worker"
        };
        eprintln!("{context}: {error}");
        std::process::exit(2);
    }
    true
}

fn dispatch(flag: &str, args: &[std::ffi::OsString]) -> Result<(), String> {
    use std::path::Path;
    match flag {
        "--internal-fuse-binwalk-daemon" => {
            let (source, directory, writable) = fuse_binwalk_arguments(args)?;
            crate::file_manager::fuse_binwalk::run_fuse_binwalk_daemon(source, directory, writable)
        }
        "--download-nasadem" => clip_studios::geography::download_nasadem(args),
        "--internal-sprite" => clip_file_formats::reference::sprite::worker(),
        "--internal-file-search-reader" => crate::file_manager::search::run_reader(),
        "--internal-file-extraction-plan" => crate::file_manager::search::run_extraction(),
        "--internal-system-console-snapshot" => args[0]
            .to_str()
            .ok_or_else(|| "Invalid console request encoding".to_string())
            .and_then(crate::file_manager::system::run_console_worker),
        "--internal-system-processes" => {
            crate::file_manager::system::run_process_worker(Path::new(&args[0]))
        }
        "--internal-system-inspector" => {
            crate::file_manager::system::run_worker(Path::new(&args[0]), Path::new(&args[1]))
        }
        _ => Err("Unknown internal worker".into()),
    }
}

fn fuse_binwalk_arguments(
    args: &[std::ffi::OsString],
) -> Result<(std::os::fd::RawFd, std::os::fd::RawFd, bool), String> {
    let (source, directory, writable) = match args {
        [separator, source, directory] if separator == "--" => (source, directory, false),
        [option, separator, source, directory]
            if (option == "-w" || option == "--writable") && separator == "--" =>
        {
            (source, directory, true)
        }
        _ => {
            return Err(
                "Usage: --internal-fuse-binwalk-daemon [-w] -- <source-fd> <mount-fd>".into(),
            );
        }
    };
    let descriptor = |argument: &std::ffi::OsStr| {
        argument
            .to_str()
            .and_then(|value| value.parse::<std::os::fd::RawFd>().ok())
            .filter(|&fd| fd >= 3)
            .ok_or_else(|| "Invalid FUSE binwalk descriptor".to_string())
    };
    Ok((descriptor(source)?, descriptor(directory)?, writable))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuse_binwalk_requires_separated_descriptor_arguments() {
        let parse = |args: &[&str]| {
            fuse_binwalk_arguments(
                &args
                    .iter()
                    .map(std::ffi::OsString::from)
                    .collect::<Vec<_>>(),
            )
        };
        assert_eq!(parse(&["--", "3", "7"]), Ok((3, 7, false)));
        assert_eq!(parse(&["-w", "--", "3", "7"]), Ok((3, 7, true)));
        for args in [
            &["3", "7"][..],
            &["--", "3", "-w"],
            &["--", "2", "7"],
            &["--", "/proc/self/fd/3", "7"],
        ] {
            assert!(parse(args).is_err());
        }
    }
}
