use super::*;
use paging::{Location, Navigation};

pub(super) fn read(file: &File, ext: &str, token: &AtomicBool) -> Result<Report, String> {
    page(file, ext, Location::default(), token)
}

fn native(
    file: &File,
    ext: &str,
    location: Location,
    token: &AtomicBool,
) -> Result<Option<Vec<u8>>, String> {
    if !matches!(ext, "parquet" | "arrow" | "feather") {
        return Ok(None);
    }
    let Some(worker) = std::env::current_exe()
        .ok()
        .and_then(|host| little_clip_core::process::bundled_worker(&host, "clip-table-worker"))
    else {
        return Ok(None);
    };
    let output = sandbox::bind_input(sandbox::request(false), file)?
        .arg("--ro-bind")
        .arg(worker)
        .args(["/reader", "--", "/reader", ext])
        .arg(location.page.to_string())
        .arg(location.column.to_string())
        .run_cancellable(token)
        .map_err(|error| error.to_string())?;
    // Only an explicit unsupported page can fall back. Do not retry a
    // crash, a rejected table, cancellation or a resource-limit failure.
    if output.status.code() == Some(3) && output.stdout.is_empty() && !output.stdout_truncated {
        return Ok(None);
    }
    sandbox::checked_output(output).map(Some)
}

pub(super) fn page(
    file: &File,
    ext: &str,
    location: Location,
    token: &AtomicBool,
) -> Result<Report, String> {
    let output = match native(file, ext, location, token)? {
        Some(bytes) => bytes,
        None => sandbox::run(
            file,
            include_str!("tables.py"),
            &[
                ext.to_owned(),
                location.page.to_string(),
                location.section.to_string(),
                location.column.to_string(),
            ],
            false,
            token,
        )?,
    };
    #[derive(serde::Deserialize)]
    struct Page {
        info: String,
        columns: Vec<[String; 3]>,
        values: Vec<Vec<Option<String>>>,
        count: usize,
        sections: Vec<String>,
        more: bool,
    }
    let Page {
        info,
        columns,
        values,
        count,
        sections,
        more,
    } = serde_json::from_slice(&output).map_err(|e| e.to_string())?;
    let mut report = Report::new(format!("{} · {count} columns", ext.to_uppercase()));
    report.summary = format!(
        "{info} · rows from {} · {} rows by {} columns",
        location.page * 128 + 1,
        values.len(),
        count.saturating_sub(location.column * 32).min(32)
    );
    for [name, ty, stat] in columns {
        if !report.row(name, ty, stat) {
            break;
        }
    }
    report.navigation = Some(Navigation::new(file, ext, location, sections, more, count)?);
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
            assert_eq!(rows[0], [Some("A".into()), Some("12".into())]);
            assert!(rows.iter().any(|row| row[1].is_none()));
            assert!(report.rows[1].detail.contains("1 nulls"));
        }
    }
}
