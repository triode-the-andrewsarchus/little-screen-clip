use super::*;
use little_clip_core::CommandRequest;
use rustix::process::Resource;
use std::{path::PathBuf, time::Duration};

fn packages() -> Option<PathBuf> {
    if let Some(dir) = std::env::var_os("LITTLE_CLIP_TABLE_PACKAGES") {
        return Some(dir.into());
    }
    let exe = std::env::current_exe().ok()?;
    let mut profile = exe.parent()?;
    if profile.ends_with("deps") {
        profile = profile.parent()?
    }
    if !profile.ends_with("debug") && !profile.ends_with("release") {
        return None;
    }
    let dir = profile.parent()?.join("table-packages");
    dir.is_dir().then_some(dir)
}

pub(super) fn read(file: &File, ext: &str, token: &AtomicBool) -> Result<Report, String> {
    let mut request = CommandRequest::new("bwrap")
        .resource_limit(Resource::Cpu, 8)
        .resource_limit(Resource::As, 3 << 30)
        .resource_limit(Resource::Fsize, 0)
        .args([
            "--die-with-parent",
            "--new-session",
            "--unshare-all",
            "--clearenv",
            "--setenv",
            "OPENBLAS_NUM_THREADS",
            "1",
            "--setenv",
            "OMP_NUM_THREADS",
            "1",
            "--setenv",
            "LC_ALL",
            "C.UTF-8",
            "--setenv",
            "HOME",
            "/tmp",
            "--ro-bind",
            "/usr",
            "/usr",
            "--symlink",
            "usr/lib",
            "/lib",
            "--symlink",
            "usr/lib64",
            "/lib64",
            "--ro-bind-try",
            "/etc/ld.so.cache",
            "/etc/ld.so.cache",
            "--dev",
            "/dev",
            "--proc",
            "/proc",
            "--tmpfs",
            "/tmp",
        ]);
    if let Some(dir) = packages() {
        request = request.arg("--ro-bind").arg(dir).arg("/packages");
    }
    let (request, fd) = request.inherit_handle(file).map_err(|e| e.to_string())?;
    let out = request
        .arg("--ro-bind-fd")
        .arg(fd.to_string())
        .args([
            "/input",
            "--chdir",
            "/tmp",
            "/usr/bin/python3",
            "-I",
            "-B",
            "-c",
            include_str!("tables.py"),
            ext,
        ])
        .timeout(Duration::from_secs(12))
        .max_output_bytes(4 << 20)
        .max_stderr_bytes(1024)
        .run_cancellable(token)
        .map_err(|e| e.to_string())?;
    if !out.status.success() || out.stdout_truncated {
        return Err(format!(
            "Table preview needs bubblewrap and the PyArrow or DuckDB reader. {}",
            out.stderr_lossy().trim()
        ));
    }
    let (info, columns, values, count): (String, Vec<[String; 3]>, Vec<Vec<String>>, usize) =
        serde_json::from_slice(&out.stdout).map_err(|e| e.to_string())?;
    let mut report = Report::new(format!("{} · {count} columns", ext.to_uppercase()));
    report.summary = format!(
        "{info} · first batch sample, {} rows by {} columns",
        values.len(),
        count.min(32)
    );
    for [name, ty, stat] in columns {
        if !report.row(name, ty, stat) {
            break;
        }
    }
    report.limited |= count > 1024;
    report.visual = Visual::Table(values);
    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires bubblewrap, pyarrow and duckdb"]
    fn isolated_table_readers_preview_real_files() {
        for ext in ["parquet", "feather", "arrow", "duckdb"] {
            let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
            let tmp = tempfile::tempdir().unwrap();
            let file = if ext == "duckdb" {
                let path = tmp.path().join("readings.duckdb");
                let mut f = File::create_new(&path).unwrap();
                let mut z = flate2::read::GzDecoder::new(
                    File::open(root.join("channels.duckdb.gz")).unwrap(),
                );
                std::io::copy(&mut z, &mut f).unwrap();
                drop(f);
                File::open(path).unwrap()
            } else {
                File::open(root.join(format!("channels.{ext}"))).unwrap()
            };
            let report =
                read(&file, ext, &AtomicBool::new(false)).unwrap_or_else(|e| panic!("{ext}: {e}"));
            let Visual::Table(rows) = report.visual else {
                panic!()
            };
            assert_eq!(rows[0], ["A", "12"]);
            assert!(report.rows[1].detail.contains("1 nulls"));
        }
    }
}
