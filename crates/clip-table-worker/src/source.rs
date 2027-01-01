//! Keep selection in the file reader where possible. The display code sees
//! at most 128 rows plus a lookahead, even across batch/row-group boundaries.
use crate::{HEIGHT, Result, WIDTH, page::Page};
use arrow_ipc::reader::{FileReader, StreamReader};
use parquet::arrow::{ProjectionMask, arrow_reader::ParquetRecordBatchReaderBuilder};
use std::{fs::File, os::unix::fs::FileExt};

pub(crate) fn read(file: File, format: &str, skip: usize, left: usize) -> Result<Option<Page>> {
    match format {
        "parquet" => parquet(file, skip, left),
        "arrow" | "feather" => ipc(file, skip, left),
        _ => Err("Unknown table format".into()),
    }
}

fn ipc(file: File, skip: usize, left: usize) -> Result<Option<Page>> {
    let mut magic = [0; 6];
    file.read_exact_at(&mut magic, 0)?;
    if &magic == b"ARROW1" {
        let reader = FileReader::try_new_buffered(file, None)?;
        let info = format!("{} IPC batches", reader.num_batches());
        let count = reader.schema().fields().len();
        Page::collect(reader, info, count, skip, left)
    } else {
        let reader = StreamReader::try_new_buffered(file, None)?;
        let count = reader.schema().fields().len();
        Page::collect(reader, "Arrow IPC stream".into(), count, skip, left)
    }
}

fn parquet_source(file: File) -> Result<Option<ParquetRecordBatchReaderBuilder<File>>> {
    let size = file.metadata()?.len();
    let mut footer = [0; 8];
    file.read_exact_at(
        &mut footer,
        size.checked_sub(8).ok_or("Missing Parquet footer")?,
    )?;
    let length = u32::from_le_bytes(footer[..4].try_into()?);
    // Leave oversized schemas to PyArrow with the existing Thrift limits.
    if length > 8 << 20 || &footer[4..] != b"PAR1" {
        return Ok(None);
    }
    Ok(Some(ParquetRecordBatchReaderBuilder::try_new(file)?))
}

fn parquet(file: File, skip: usize, left: usize) -> Result<Option<Page>> {
    let Some(source) = parquet_source(file)? else {
        return Ok(None);
    };
    let count = source.schema().fields().len();
    let rows = u64::try_from(source.metadata().file_metadata().num_rows())?;
    let groups = source.metadata().num_row_groups();
    let info = format!("{} rows · {groups} row groups", grouped(rows));
    let projection =
        ProjectionMask::roots(source.parquet_schema(), left..(left + WIDTH).min(count));
    let reader = source
        .with_projection(projection)
        .with_batch_size(HEIGHT + 1)
        .with_offset(skip)
        .with_limit(HEIGHT + 1)
        .build()?;
    Page::collect(reader, info, count, 0, 0)
}

fn grouped(count: u64) -> String {
    if count < 1000 {
        count.to_string()
    } else {
        format!("{},{:03}", grouped(count / 1000), count % 1000)
    }
}

/// Read schemas and row counts without decoding a column or batch body.
pub(crate) fn inventory(file: File, format: &str) -> Result<Option<serde_json::Value>> {
    match format {
        "parquet" => {
            let Some(source) = parquet_source(file)? else {
                return Ok(None);
            };
            Ok(Some(serde_json::json!({
                "columns":source.schema().fields().len(),
                "rows":u64::try_from(source.metadata().file_metadata().num_rows())?,
                "groups":source.metadata().num_row_groups()
            })))
        }
        "feather" | "arrow" => ipc_inventory(file).map(Some),
        _ => Err("Unknown table format".into()),
    }
}

fn ipc_inventory(file: File) -> Result<serde_json::Value> {
    let end = file.metadata()?.len();
    let mut magic = [0; 6];
    file.read_exact_at(&mut magic, 0)?;
    let mut at = if &magic == b"ARROW1" { 8 } else { 0 };
    let (mut columns, mut rows, mut groups) = (None, 0u64, 0usize);
    let mut budget = 8usize << 20;
    let mut buf = Vec::new();
    for _ in 0..8192 {
        let Some(msg) = ipc_message(&file, &mut at, end, &mut budget, &mut buf)? else {
            return ipc_counts(columns, rows, groups);
        };
        if let Some(schema) = msg.header_as_schema() {
            columns = schema.fields().map(|f| f.len());
        }
        if let Some(batch) = msg.header_as_record_batch() {
            rows = rows
                .checked_add(batch.length().try_into()?)
                .ok_or("Invalid row count")?;
            groups += 1;
        }
    }
    Err("Too many Arrow messages".into())
}

fn ipc_message<'a>(
    file: &File,
    at: &mut u64,
    end: u64,
    budget: &mut usize,
    buf: &'a mut Vec<u8>,
) -> Result<Option<arrow_ipc::Message<'a>>> {
    if *at == end {
        return Ok(None);
    }
    let len = message_length(file, at)?;
    if len == 0 {
        return Ok(None);
    }
    *budget = budget.checked_sub(len).ok_or("Oversized Arrow index")?;
    buf.resize(len, 0);
    file.read_exact_at(buf, *at)?;
    let msg = arrow_ipc::root_as_message(buf).map_err(|_| "Invalid Arrow IPC header")?;
    *at = at
        .checked_add(len as u64)
        .and_then(|v| v.checked_add(msg.bodyLength().try_into().ok()?))
        .filter(|v| *v <= end)
        .ok_or("Invalid Arrow batch size")?;
    Ok(Some(msg))
}

// Old streams omit the four-byte continuation prefix.
fn message_length(file: &File, offset: &mut u64) -> Result<usize> {
    let mut prefix = [0u8; 4];
    file.read_exact_at(&mut prefix, *offset)?;
    *offset += 4;
    if prefix == [255; 4] {
        file.read_exact_at(&mut prefix, *offset)?;
        *offset += 4;
    }
    Ok(u32::from_le_bytes(prefix) as usize)
}

fn ipc_counts(columns: Option<usize>, rows: u64, groups: usize) -> Result<serde_json::Value> {
    Ok(
        serde_json::json!({"columns":columns.ok_or("Missing Arrow schema")?,"rows":rows,"groups":groups}),
    )
}
