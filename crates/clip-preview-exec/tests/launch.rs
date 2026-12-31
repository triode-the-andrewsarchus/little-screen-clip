//! Exercise the real exec boundary, including opaque OS arguments and stdin.
#![allow(
    clippy::disallowed_types,
    clippy::disallowed_methods,
    reason = "Integration test invoking the launcher binary built by Cargo"
)]
use clip_preview_exec::{forward_inputs, header};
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
        .args(header(true, &[53], &limits).unwrap())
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
fn preserves_two_open_files_and_the_workspace_lock_when_descriptors_overlap() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("document");
    std::fs::write(&path, b"original").unwrap();
    let lease = tempfile::NamedTempFile::new_in(dir.path()).unwrap();
    let files = [
        File::open(&path).unwrap(),
        File::open(lease.path()).unwrap(),
    ];
    files[1].try_lock_shared().unwrap();
    let (_, stdin) = forward_inputs(&files).unwrap();
    drop(files);
    std::fs::remove_file(&path).unwrap();
    std::fs::write(&path, b"changed").unwrap();
    let output = Command::new(HELPER)
        .args(header(true, &[4, 3], &[]).unwrap())
        .args([
            "python3",
            "-I",
            "-S",
            "-c",
            r#"
import fcntl, os, sys
assert os.read(0, 1) == b""
assert os.read(4, 32) == b"original"
assert os.path.samefile(3, sys.argv[1])
with open(sys.argv[1], "rb") as f:
    try:
        fcntl.flock(f, fcntl.LOCK_EX | fcntl.LOCK_NB)
    except BlockingIOError:
        pass
    else:
        raise AssertionError("lost workspace lock")
"#,
        ])
        .arg(lease.path())
        .stdin(stdin)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    lease.as_file().try_lock().unwrap();
}

#[test]
fn mismatched_count_bad_slots_and_writable_inputs_never_reach_the_reader() {
    let file = tempfile::NamedTempFile::new().unwrap();
    let read = || File::open(file.path()).unwrap();
    assert!(forward_inputs(&[read(), file.reopen().unwrap()]).is_err());
    assert!(forward_inputs(&std::array::from_fn::<_, 9, _>(|_| read())).is_err());
    for targets in [&[3, 4, 5][..], &[5, 5], &[2, 3], &[4, i32::MAX], &[4]] {
        let (_, stdin) = forward_inputs(&[read(), read()]).unwrap();
        let out = Command::new(HELPER)
            .args(header(false, targets, &[]).unwrap())
            .args(["printf", "started"])
            .stdin(stdin)
            .output()
            .unwrap();
        assert_eq!(out.status.code(), Some(126));
        assert!(out.stdout.is_empty());
    }
}

#[test]
fn preserves_piped_input_and_non_utf8_arguments_without_a_shell() {
    let mut child = Command::new(HELPER)
        .args(header(true, &[], &[]).unwrap())
        .arg("cat")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(b"diagram\0").unwrap();
    assert_eq!(child.wait_with_output().unwrap().stdout, b"diagram\0");
    let literal = b"--\xff$()";
    let out = Command::new(HELPER)
        .args(header(false, &[], &[]).unwrap())
        .args(["printf", "%s"])
        .arg(OsString::from_vec(literal.to_vec()))
        .output()
        .unwrap();
    assert_eq!(out.stdout, literal);
}

#[test]
fn bad_setup_or_an_unknown_protocol_cannot_run_the_reader() {
    let args = header(true, &[31], &[]).unwrap();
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
    assert!(header(false, &[], &[(Resource::Nofile, 10)]).is_none());
}
