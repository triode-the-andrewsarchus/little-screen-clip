//! Database catalogs, columnar headers and tensor directories. These readers
//! never execute user SQL, open external tensors or request a rendered page.
use super::*;
use clip_file_formats::inspection::{models, tables};

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    if input.family == Category::Model {
        let stats = models::inventory(input.file, input.ext, input.cancel)?;
        out.text(Field::Architecture, stats.architecture);
        out.number(Field::Parameters, stats.parameters);
        out.number(Field::Tensors, stats.tensors);
        out.text(
            Field::Quantization,
            stats.types.into_iter().collect::<Vec<_>>().join(", "),
        );
        if input.ext == "onnx" {
            out.number(Field::Nodes, stats.nodes)
        }
        return Ok(());
    }
    let stats = if input.family == Category::Database && !matches!(input.ext, "duckdb" | "ddb") {
        super::super::super::database::inventory(&snapshot(input.file, 16 << 20)?, input.cancel)?
    } else {
        tables::inventory(input.file, input.ext, input.cancel)?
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
