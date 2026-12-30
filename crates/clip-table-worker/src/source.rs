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

fn parquet(file: File, skip: usize, left: usize) -> Result<Option<Page>> {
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
    let source = ParquetRecordBatchReaderBuilder::try_new(file)?;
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
