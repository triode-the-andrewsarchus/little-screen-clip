//! Exercise the real exec boundary, including opaque OS arguments and stdin.
#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "Integration test invoking the launcher binary built by Cargo"
)]
use clip_preview_exec::header;
use rustix::process::Resource;
use std::{
    ffi::OsString,
    fs::File,
    io::Write,
    os::unix::ffi::OsStringExt,
    process::{Command, Stdio},
};

const HELPER: &str = env!("CARGO_BIN_EXE_clip-preview-exec");

#[test]
fn restores_pinned_input_limits_and_parent_signal_before_exec() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample");
    std::fs::write(&path, b"old").unwrap();
    let file = File::open(&path).unwrap();
    std::fs::remove_file(&path).unwrap();
    std::fs::write(&path, b"new").unwrap();
    let limits = [
        (Resource::Cpu, 20),
        (Resource::Fsize, 4096),
        (Resource::As, 256 << 20),
        (Resource::Core, 0),
    ];
    let child = Command::new(HELPER)
        .args(header(true, Some(53), &limits).unwrap())
        .args([
            "python3",
            "-I",
            "-S",
            "-c",
            r#"
import ctypes, os, resource as r, signal, sys
assert sys.stdin.buffer.read() == b""
assert os.read(53, 32) == b"old"
assert os.getppid() == int(sys.argv[1])
death = ctypes.c_int()
assert ctypes.CDLL(None).prctl(2, ctypes.byref(death), 0, 0, 0) == 0
assert death.value == signal.SIGKILL
for key, n in [(r.RLIMIT_CPU, 20), (r.RLIMIT_FSIZE, 4096),
               (r.RLIMIT_AS, 256 << 20), (r.RLIMIT_CORE, 0)]:
    assert r.getrlimit(key) == (n, n)
print(os.getpid())
"#,
        ])
        .arg(std::process::id().to_string())
        .stdin(file)
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let pid = child.id();
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success());
    assert_eq!(output.stdout, format!("{pid}\n").as_bytes());
}

#[test]
fn preserves_piped_input_and_non_utf8_arguments_without_a_shell() {
    let mut child = Command::new(HELPER)
        .args(header(true, None, &[]).unwrap())
        .arg("cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"diagram\0").unwrap();
    assert_eq!(child.wait_with_output().unwrap().stdout, b"diagram\0");
    let literal = b"--\xff$()";
    let out = Command::new(HELPER)
        .args(header(false, None, &[]).unwrap())
        .args(["printf", "%s"])
        .arg(OsString::from_vec(literal.to_vec()))
        .output()
        .unwrap();
    assert_eq!(out.stdout, literal);
}

#[test]
fn bad_setup_or_an_unknown_protocol_cannot_run_the_reader() {
    let args = header(true, Some(31), &[]).unwrap();
    for (i, value) in [
        (0, "--preview-v9"),
        (1, "4294967295"),
        (2, "2"),
        (3, "bogus"),
    ] {
        let mut bad = args.clone();
        bad[i] = value.into();
        let out = Command::new(HELPER)
            .args(&bad)
            .args(["printf", "started"])
            .stdin(tempfile::tempfile().unwrap())
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(126));
        assert!(out.stdout.is_empty());
    }
    assert!(header(false, None, &[(Resource::Nofile, 10)]).is_none());
}
