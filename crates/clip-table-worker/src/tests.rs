use super::*;
use arrow_array::{
    ArrayRef, Float64Array, Int64Array, RecordBatch, RecordBatchIterator, RecordBatchReader,
    StringArray, TimestampMillisecondArray, UInt64Array,
};
use serde_json::{Value, json};
use std::{path::Path, sync::Arc};

fn fixture(name: &str, skip: usize, left: usize) -> Value {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../clip-file-formats/tests/fixtures")
        .join(name);
    let file = File::open(&path).unwrap();
    let format = path.extension().unwrap().to_str().unwrap();
    serde_json::to_value(source::read(file, format, skip, left).unwrap().unwrap()).unwrap()
}

#[test]
fn parquet_ipc_file_and_stream_share_the_grid_protocol() {
    for name in ["channels.parquet", "channels.feather", "channels.arrow"] {
        let report = fixture(name, 0, 0);
        assert_eq!(report["count"], 2);
        assert_eq!(report["values"][0], json!(["A", "12"]));
        assert!(
            report["columns"][1][2]
                .as_str()
                .unwrap()
                .contains("1 nulls")
        );
        assert_eq!(report["more"], false);
        assert_eq!(report["sections"], json!([]));
    }
}

#[test]
fn inventory_counts_headers_across_batches_and_groups() {
    for (name, rows, columns) in [
        ("channels.parquet", 3, 2),
        ("channels.feather", 3, 2),
        ("channels.arrow", 3, 2),
        ("wide.parquet", 270, 35),
    ] {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../clip-file-formats/tests/fixtures")
            .join(name);
        let value = source::inventory(
            File::open(&path).unwrap(),
            path.extension().unwrap().to_str().unwrap(),
        )
        .unwrap()
        .unwrap();
        assert_eq!(value["columns"], columns, "{name}");
        assert_eq!(value["rows"], rows, "{name}");
        assert!(value["groups"].as_u64().unwrap() > 0);
    }
}

#[test]
fn projection_and_lookahead_respect_the_whole_table_shape() {
    let report = fixture("wide.parquet", HEIGHT, WIDTH);
    assert_eq!(report["count"], 35);
    assert_eq!(report["columns"].as_array().unwrap().len(), 3);
    assert_eq!(report["values"].as_array().unwrap().len(), HEIGHT);
    assert_eq!(report["values"][0], json!(["32128", "33128", "34128"]));
    assert_eq!(report["more"], true);
    let last = fixture("wide.parquet", 2 * HEIGHT, WIDTH);
    assert_eq!(last["values"].as_array().unwrap().len(), 14);
    assert_eq!(last["more"], false);
}

fn batches(batch: RecordBatch, split: usize) -> impl RecordBatchReader {
    let parts = [
        Ok(batch.slice(0, split)),
        Ok(batch.slice(split, batch.num_rows() - split)),
    ];
    RecordBatchIterator::new(parts.into_iter(), batch.schema())
}

#[test]
fn signed_zeros_and_large_unsigned_extrema_are_exact_across_batches() {
    let values: ArrayRef = Arc::new(Float64Array::from(vec![f64::NAN, 0., -0.]));
    let wide: ArrayRef = Arc::new(UInt64Array::from(vec![Some(u64::MAX), None, Some(7)]));
    let nulls: ArrayRef = Arc::new(Int64Array::from(vec![None; 3]));
    let batch = RecordBatch::try_from_iter([("a", values), ("b", wide), ("c", nulls)]).unwrap();
    let page = page::Page::collect(batches(batch, 2), String::new(), 3, 0, 0)
        .unwrap()
        .unwrap();
    let result = serde_json::to_value(page).unwrap();
    assert_eq!(
        result["columns"][0][2],
        "0 nulls on page · min -0.0 · max 0.0"
    );
    assert_eq!(
        result["columns"][1][2],
        format!("1 nulls on page · min 7 · max {}", u64::MAX)
    );
    assert_eq!(
        result["columns"][2][2],
        "3 nulls on page · min None · max None"
    );
    assert_eq!(
        result["values"][0],
        json!(["nan", u64::MAX.to_string(), null])
    );
}

#[test]
fn a_specialized_column_requests_fallback_before_publishing_any_rows() {
    let text: ArrayRef = Arc::new(StringArray::from(vec!["one", "two"]));
    let date: ArrayRef = Arc::new(TimestampMillisecondArray::from(vec![123, 456]));
    let batch = RecordBatch::try_from_iter([("label", text), ("t", date)]).unwrap();
    assert!(
        page::Page::collect(batches(batch, 1), String::new(), 2, 0, 0)
            .unwrap()
            .is_none()
    );
}

#[test]
fn escaped_unicode_cells_are_bounded_and_lookahead_is_not_a_visible_row() {
    let text = "🐇\u{0002}".repeat(800);
    let strings: ArrayRef = Arc::new(StringArray::from(vec![text.as_str(); HEIGHT + 2]));
    let batch = RecordBatch::try_from_iter([("text", strings)]).unwrap();
    let page = page::Page::collect(batches(batch, 50), String::new(), 1, 1, 0)
        .unwrap()
        .unwrap();
    let output = serde_json::to_value(page).unwrap();
    assert_eq!(output["more"], true);
    assert_eq!(output["values"].as_array().unwrap().len(), HEIGHT);
    let first = output["values"][0][0].as_str().unwrap();
    assert!(first.ends_with(" … [clipped]"));
    assert!(serde_json::to_vec(first).unwrap().len() <= 800);
}
