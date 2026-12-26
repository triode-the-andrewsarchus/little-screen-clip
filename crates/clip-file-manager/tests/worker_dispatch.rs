#![cfg_attr(
    test,
    allow(
        clippy::disallowed_types,
        clippy::disallowed_methods,
        reason = "Integration fixtures exercise real child binaries"
    )
)]
//! Exercise internal worker dispatch through the actual file-manager executable.
use std::process::Command;

#[test]
fn studio_workers_dispatch_before_browser_startup_from_another_directory() {
    let mut blank_rgba = Vec::from(32_u32.to_le_bytes());
    blank_rgba.extend_from_slice(&32_u32.to_le_bytes());
    blank_rgba.extend_from_slice(&[255; 32 * 32 * 4]);
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbaImage::from_pixel(32, 32, image::Rgba([255; 4]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let png = png.into_inner();
    for (worker, input_bytes, expected) in [
        (
            "--internal-conversion-decode-worker",
            b"invalid image".as_slice(),
            [0].as_slice(),
        ),
        ("--internal-barcode-worker", blank_rgba.as_slice(), b"[]"),
        (
            "--internal-png-optimize-worker",
            png.as_slice(),
            png.as_slice(),
        ),
    ] {
        let directory = tempfile::tempdir().unwrap();
        let input = directory.path().join("input");
        let output = directory.path().join("output");
        std::fs::write(&input, input_bytes).unwrap();
        let status = Command::new(env!("CARGO_BIN_EXE_clip-file-manager"))
            .current_dir(directory.path())
            .arg(worker)
            .arg(input)
            .arg(&output)
            .status()
            .unwrap();
        assert!(status.success(), "{worker}: {status}");
        let actual = std::fs::read(output).unwrap();
        if worker == "--internal-png-optimize-worker" {
            assert!(actual.len() <= expected.len());
            assert_eq!(
                image::load_from_memory(&actual).unwrap().to_rgba8(),
                image::load_from_memory(expected).unwrap().to_rgba8()
            );
        } else {
            assert_eq!(actual, expected, "{worker}");
        }
    }
}

#[test]
fn browser_workers_reject_bad_arguments_before_opening_a_window() {
    for (flag, extra_argument, expected_error) in [
        (
            "--internal-file-search-reader",
            true,
            "Invalid internal worker arguments",
        ),
        (
            "--internal-file-extraction-plan",
            true,
            "Invalid internal worker arguments",
        ),
        (
            "--internal-system-console-snapshot",
            false,
            "Invalid internal worker arguments",
        ),
        (
            "--internal-system-processes",
            false,
            "Invalid internal worker arguments",
        ),
        (
            "--internal-system-inspector",
            false,
            "Invalid internal worker arguments",
        ),
        (
            "--internal-fuse-binwalk-daemon",
            false,
            "Usage: --internal-fuse-binwalk-daemon",
        ),
    ] {
        let mut command = Command::new(env!("CARGO_BIN_EXE_clip-file-manager"));
        command.arg(flag);
        if extra_argument {
            command.arg("unexpected");
        }
        let output = command.output().unwrap();
        assert_eq!(output.status.code(), Some(2), "{flag}");
        assert!(
            String::from_utf8_lossy(&output.stderr).contains(expected_error),
            "{flag}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn search_reader_limits_are_active_before_stdin_is_closed() {
    use little_clip_core::process::CommandRequest;
    use rustix::process::Resource;
    use std::{
        io::Write,
        process::Stdio,
        time::{Duration, Instant},
    };

    let directory = tempfile::tempdir().unwrap();
    let executable = env!("CARGO_BIN_EXE_clip-file-manager");
    let mut reader = CommandRequest::new(executable)
        .resource_limit(Resource::Cpu, 10)
        .arg("--internal-file-search-reader")
        .build_command()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let limits_path = format!("/proc/{}/limits", reader.id());
    let start = Instant::now();
    let limited = loop {
        let limits = std::fs::read_to_string(&limits_path).unwrap_or_default();
        let limit_is = |name: &str, expected| {
            limits.lines().any(|line| {
                line.strip_prefix(name)
                    .is_some_and(|tail| tail.split_whitespace().take(2).eq([expected, expected]))
            })
        };
        if limit_is("Max address space", "2147483648") && limit_is("Max core file size", "0") {
            break true;
        }
        if start.elapsed() > Duration::from_secs(5) {
            break false;
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    let request = serde_json::to_vec(&serde_json::json!({"Probe": directory.path()})).unwrap();
    let sent = reader.stdin.take().unwrap().write_all(&request);
    let result = reader.wait_with_output().unwrap();
    assert!(
        limited,
        "reader began waiting for stdin without setting process limits"
    );
    sent.unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let reply: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert!(reply["Ok"]["Root"].is_object(), "{reply}");
}

#[test]
fn image_hash_reader_refuses_excluded_images_even_with_a_cached_hash() {
    use clip_search::reader::Request;
    use little_clip_core::{CommandRequest, drives::IndexPolicy, file_inventory::read_directory};
    use std::{fs, sync::atomic::AtomicBool, time::Duration};

    let fixture = tempfile::tempdir().unwrap();
    let source = fixture.path().join("photos");
    let state = fixture.path().join("state");
    fs::create_dir(&source).unwrap();
    fs::create_dir(&state).unwrap();
    image::RgbImage::from_pixel(16, 16, image::Rgb([40, 80, 120]))
        .save(source.join("image.png"))
        .unwrap();
    let entry = read_directory(&source, &AtomicBool::new(false))
        .unwrap()
        .entries
        .remove(0);
    let hash = |cached| {
        let reply = CommandRequest::new(env!("CARGO_BIN_EXE_clip-file-manager"))
            .arg("--internal-file-search-reader")
            .env("LITTLE_CLIP_DRIVE_STATE_DIR", &state)
            .stdin_bytes(
                serde_json::to_vec(&Request::ImageHash {
                    entry: entry.clone(),
                    cached,
                })
                .unwrap(),
            )
            .own_process_group()
            .die_with_parent()
            .timeout(Duration::from_secs(10))
            .run()
            .unwrap();
        assert!(reply.status.success(), "{}", reply.stderr_lossy());
        serde_json::from_slice::<serde_json::Value>(&reply.stdout).unwrap()
    };
    assert_eq!(hash(None)["Ok"]["ImageHash"], 0);
    let policy = state.join("index-policy.json");
    fs::write(
        &policy,
        serde_json::to_vec(&IndexPolicy::observed(vec![source], None).unwrap()).unwrap(),
    )
    .unwrap();
    for cached in [None, Some(0)] {
        let result = hash(cached);
        assert_eq!(
            result["Err"],
            "Drive policy excludes this image from indexing"
        );
    }
    fs::remove_file(policy).unwrap();
    assert_eq!(hash(Some(0))["Ok"]["ImageHash"], 0);
}

#[test]
fn extracted_store_restores_through_the_application_reader_with_inherited_handles() {
    use clip_search::store::TestFixture;
    use little_clip_core::{config::FileSearchLimits, process::CommandRequest};
    use std::{fs::File, sync::atomic::AtomicBool, time::Duration};

    fn reader(
        handles: [&File; 3],
        max_bytes: u64,
        max_vectors: u64,
        page_size: u32,
        cancel: &AtomicBool,
    ) -> Result<u64, String> {
        let mut request = CommandRequest::new(env!("CARGO_BIN_EXE_clip-file-manager"));
        let mut fds = [0; 3];
        for (index, file) in handles.into_iter().enumerate() {
            let (next, fd) = request.inherit_handle(file).map_err(|e| e.to_string())?;
            request = next;
            fds[index] = fd;
        }
        let reply = request
            .arg("--internal-file-search-reader")
            .stdin_bytes(
                serde_json::to_vec(&serde_json::json!({"Restore": {
                    "fds": fds, "max_bytes": max_bytes,
                    "max_vectors": max_vectors, "page_size": page_size,
                }}))
                .unwrap(),
            )
            .own_process_group()
            .die_with_parent()
            .timeout(Duration::from_secs(30))
            .run_cancellable(cancel)
            .map_err(|e| e.to_string())?;
        if !reply.status.success() || reply.stdout_truncated {
            return Err(reply.stderr_lossy());
        }
        let json: serde_json::Value =
            serde_json::from_slice(&reply.stdout).map_err(|e| e.to_string())?;
        json["Ok"]["Restored"]
            .as_u64()
            .ok_or_else(|| json.to_string())
    }

    let mut fixture = TestFixture::new();
    let output = tempfile::tempdir().unwrap();
    let backup = output.path().join("backup.sqlite");
    let cancel = AtomicBool::new(false);
    fixture.store.export(&backup, &cancel).unwrap();
    let backup_bytes = std::fs::read(&backup).unwrap();
    fixture
        .store
        .connection
        .execute("UPDATE segments SET text='changed after backup'", [])
        .unwrap();
    let limits = FileSearchLimits {
        max_mib: 16,
        max_vectors: 10,
    };
    let prepared = fixture
        .store
        .prepare_restore(&backup, &limits, &cancel, reader)
        .unwrap();
    fixture
        .store
        .apply_restore(prepared, &[fixture.root.path.clone()], &cancel)
        .unwrap();
    let text: String = fixture
        .store
        .connection
        .query_row("SELECT text FROM segments", [], |row| row.get(0))
        .unwrap();
    assert_eq!(text, "original content");
    let vectors: i64 = fixture
        .store
        .connection
        .query_row(
            "SELECT count(*) FROM segments WHERE length(vector)=1536",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(vectors, 1);
    assert_eq!(std::fs::read(backup).unwrap(), backup_bytes);
}

#[test]
fn extraction_worker_round_trips_data_only_plans_through_the_application_entrypoint() {
    use little_clip_core::process::CommandRequest;
    use serde_json::{Value, json};
    let call = |request: Value| {
        let output = CommandRequest::new(env!("CARGO_BIN_EXE_clip-file-manager"))
            .arg("--internal-file-extraction-plan")
            .stdin_bytes(serde_json::to_vec(&request).unwrap())
            .die_with_parent()
            .own_process_group()
            .max_output_bytes(64 * 1024)
            .run()
            .unwrap();
        assert!(output.status.success(), "{}", output.stderr_lossy());
        assert!(!output.stdout_truncated);
        serde_json::from_slice::<Result<Value, String>>(&output.stdout)
            .unwrap()
            .unwrap()
    };
    let source = "---\ninvoice:\n  total: 42\n---\nAn owned invoice fixture.";
    let observed = call(json!({"operation":"inspect", "source":source}));
    assert_eq!(observed["kind"], "header");
    assert_eq!(observed["header"]["format"], "YAML");
    let plan = json!({"operation":"frontmatter_field", "schema":observed["header"]["schema"], "path":["invoice", "total"]});
    let extracted = call(json!({"operation":"execute", "source":source, "plan":plan}));
    assert_eq!(extracted["kind"], "field");
    assert_eq!(extracted["value"]["value"], "42");
    assert_eq!(extracted["value"]["path"], json!(["invoice", "total"]));
}
