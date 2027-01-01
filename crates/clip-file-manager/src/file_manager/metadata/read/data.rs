//! Database catalogs, columnar headers and tensor directories. These readers
//! never execute user SQL, open external tensors or request a rendered page.
use super::*;
use clip_file_formats::inspection::{models, tables};

pub(super) fn read(
    family: Category,
    entry: &Entry,
    file: &mut File,
    cancel: &AtomicBool,
    out: &mut Summary,
) -> Result<(), String> {
    let ext = lowercase_extension(&entry.path).unwrap_or_default();
    if family == Category::Model {
        let stats = models::inventory(file, &ext, cancel)?;
        out.text(Field::Architecture, stats.architecture);
        out.number(Field::Parameters, stats.parameters);
        out.number(Field::Tensors, stats.tensors);
        out.text(
            Field::Quantization,
            stats.types.into_iter().collect::<Vec<_>>().join(", "),
        );
        if ext == "onnx" {
            out.number(Field::Nodes, stats.nodes)
        }
        return Ok(());
    }
    let stats = if family == Category::Database && !matches!(ext.as_ref(), "duckdb" | "ddb") {
        super::super::super::database::inventory(&snapshot(file, 16 << 20)?, cancel)?
    } else {
        tables::inventory(file, &ext, cancel)?
    };
    for (field, n) in [
        (Field::Columns, stats.columns),
        (Field::Tables, stats.tables),
        (Field::Views, stats.views),
        (Field::Indexes, stats.indexes),
        (Field::Batches, stats.groups),
    ] {
        if let Some(count) = n {
            out.number(field, count)
        }
    }
    if let Some(n) = stats.rows {
        if stats.estimated {
            out.amount(Field::Rows, n, format!("≈{n}"))
        } else {
            out.number(Field::Rows, n)
        }
    }
    Ok(())
}
