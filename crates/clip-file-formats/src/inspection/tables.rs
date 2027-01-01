use super::*;
use paging::{Location, Navigation};

/// Saved table sizes. DuckDB reports estimates from its catalog.
#[derive(Default, Debug, serde::Deserialize)]
#[serde(default)]
pub struct Inventory {
    pub columns: Option<usize>,
    pub rows: Option<u64>,
    pub groups: Option<usize>,
    pub tables: Option<usize>,
    pub indexes: Option<usize>,
    pub views: Option<usize>,
    pub estimated: bool,
}

pub fn inventory(file: &File, ext: &str, token: &AtomicBool) -> Result<Inventory, String> {
    let args = [ext.to_owned(), "catalog".into()];
    let bytes = if !matches!(ext, "duckdb" | "ddb")
        && let Some(output) = sandbox::Worker::Table.read(file, &args, token)?
    {
        output
    } else {
        sandbox::run(file, include_str!("tables.py"), &args, false, token)?
    };
    serde_json::from_slice(&bytes).map_err(|e| e.to_string())
}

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
    let args = [
        ext.to_owned(),
        location.page.to_string(),
        location.column.to_string(),
    ];
    sandbox::Worker::Table.read(file, &args, token)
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
