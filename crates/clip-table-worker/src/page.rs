//! Match the viewer's cell text and per-page statistics. Nested, temporal
//! and extension types are delegated as a whole page, never partially shown.
use crate::{HEIGHT, Result, WIDTH};
use arrow_array::{Array, RecordBatchReader, cast::AsArray, types::*};
use arrow_schema::{DataType, Field};
use serde::Serialize;
use std::cmp::Ordering;

#[derive(Serialize)]
pub(crate) struct Page {
    info: String,
    columns: Vec<[String; 3]>,
    values: Vec<Vec<Option<String>>>,
    count: usize,
    sections: [String; 0],
    more: bool,
}

impl Page {
    pub(crate) fn collect(
        reader: impl RecordBatchReader,
        info: String,
        count: usize,
        mut skip: usize,
        left: usize,
    ) -> Result<Option<Self>> {
        let schema = reader.schema();
        let fields = schema.fields().iter().skip(left).take(WIDTH);
        let Some(mut columns) = fields.map(|f| Column::new(f)).collect::<Option<Vec<_>>>() else {
            return Ok(None);
        };
        let mut values = Vec::with_capacity(HEIGHT);
        let mut more = false;
        for batch in reader {
            let batch = batch?;
            if skip >= batch.num_rows() {
                skip -= batch.num_rows();
                continue;
            }
            let end = batch
                .num_rows()
                .min(skip.saturating_add(HEIGHT - values.len()));
            for row in skip..end {
                let cells = columns
                    .iter_mut()
                    .enumerate()
                    .map(|(j, column)| column.cell(batch.column(left + j).as_ref(), row));
                values.push(cells.collect());
            }
            if end < batch.num_rows() {
                more = true;
                break;
            }
            skip = 0;
        }
        let columns = columns
            .into_iter()
            .map(|c| c.summary(values.len()))
            .collect();
        Ok(Some(Self {
            info,
            columns,
            values,
            count,
            sections: [],
            more,
        }))
    }
}

type ReadCell = fn(&dyn Array, usize) -> Cell;

struct Column {
    name: String,
    kind: &'static str,
    read: ReadCell,
    numeric: bool,
    nulls: usize,
    limits: Option<(Number, Number)>,
}

enum Cell {
    Text(String),
    Number(Number),
}

// All numeric values in a column have the same type. Keep integer extrema
// exact, including unsigned values above f64's exact range.
#[derive(Clone, Copy)]
enum Number {
    Integer(i128),
    Float(f64),
}

fn integer<T: ArrowPrimitiveType>(a: &dyn Array, i: usize) -> Cell
where
    T::Native: Into<i128>,
{
    Cell::Number(Number::Integer(a.as_primitive::<T>().value(i).into()))
}

fn real<T: ArrowPrimitiveType>(a: &dyn Array, i: usize) -> Cell
where
    T::Native: Into<f64>,
{
    Cell::Number(Number::Float(a.as_primitive::<T>().value(i).into()))
}

impl Column {
    fn new(field: &Field) -> Option<Self> {
        if field.metadata().contains_key("ARROW:extension:name") {
            return None;
        }
        use DataType::*;
        let (kind, read): (&str, ReadCell) = match field.data_type() {
            Int8 => ("int8", integer::<Int8Type>),
            Int16 => ("int16", integer::<Int16Type>),
            Int32 => ("int32", integer::<Int32Type>),
            Int64 => ("int64", integer::<Int64Type>),
            UInt8 => ("uint8", integer::<UInt8Type>),
            UInt16 => ("uint16", integer::<UInt16Type>),
            UInt32 => ("uint32", integer::<UInt32Type>),
            UInt64 => ("uint64", integer::<UInt64Type>),
            Float32 => ("float", real::<Float32Type>),
            Float64 => ("double", real::<Float64Type>),
            Boolean => ("bool", |a, i| {
                Cell::Text(
                    if a.as_boolean().value(i) {
                        "True"
                    } else {
                        "False"
                    }
                    .into(),
                )
            }),
            Utf8 => ("string", |a, i| {
                Cell::Text(clipped(a.as_string::<i32>().value(i)))
            }),
            LargeUtf8 => ("large_string", |a, i| {
                Cell::Text(clipped(a.as_string::<i64>().value(i)))
            }),
            Binary => ("binary", |a, i| binary(a.as_binary::<i32>().value(i))),
            LargeBinary => ("large_binary", |a, i| binary(a.as_binary::<i64>().value(i))),
            _ => return None,
        };
        Some(Self {
            name: clipped(field.name()),
            numeric: field.data_type().is_numeric(),
            kind,
            read,
            nulls: 0,
            limits: None,
        })
    }

    fn cell(&mut self, array: &dyn Array, row: usize) -> Option<String> {
        if array.is_null(row) {
            self.nulls += 1;
            return None;
        }
        Some(match (self.read)(array, row) {
            Cell::Text(text) => text,
            Cell::Number(value) => {
                let (min, max) = self.limits.get_or_insert((value, value));
                min.update(value, Ordering::Less);
                max.update(value, Ordering::Greater);
                value.text()
            }
        })
    }

    fn summary(self, rows: usize) -> [String; 3] {
        let mut stats = String::new();
        if rows != 0 {
            stats = format!("{} nulls on page", self.nulls);
            if let Some((low, high)) = self.limits {
                stats.push_str(&format!(" · min {} · max {}", low.text(), high.text()));
            } else if self.numeric {
                stats.push_str(" · min None · max None");
            }
        }
        [self.name, self.kind.into(), stats]
    }
}

impl Number {
    // Arrow ignores NaNs unless all non-null values are NaN. Signed zeros
    // compare in total order, including when they straddle two IPC batches.
    fn update(&mut self, candidate: Self, wanted: Ordering) {
        let order = match (candidate, *self) {
            (Self::Integer(x), Self::Integer(y)) => x.cmp(&y),
            (Self::Float(x), _) if x.is_nan() => return,
            (Self::Float(_), Self::Float(y)) if y.is_nan() => wanted,
            (Self::Float(x), Self::Float(y)) => x.total_cmp(&y),
            _ => return,
        };
        if order == wanted {
            *self = candidate;
        }
    }

    fn text(self) -> String {
        match self {
            Self::Integer(value) => value.to_string(),
            Self::Float(value) if value.is_nan() => "nan".to_owned(),
            Self::Float(value) => {
                let text = format!("{value:?}");
                if let Some((n, exp)) = text.split_once('e')
                    && let Ok(exp) = exp.parse::<i32>()
                {
                    return format!("{n}e{exp:+03}");
                }
                text
            }
        }
    }
}

fn binary(bytes: &[u8]) -> Cell {
    let hex = hex::encode(&bytes[..bytes.len().min(128)]);
    let tail = if bytes.len() > 128 {
        " … [clipped]"
    } else {
        ""
    };
    Cell::Text(format!("{} bytes · {hex}{tail}", bytes.len()))
}

fn clipped(text: &str) -> String {
    let mut prefix = &text[..text.char_indices().nth(768).map_or(text.len(), |(i, _)| i)];
    while serde_json::to_vec(prefix).is_ok_and(|bytes| bytes.len() > 768) {
        let half = prefix.chars().count() / 2;
        let cut = prefix.char_indices().nth(half).map_or(0, |(i, _)| i);
        prefix = &prefix[..cut];
    }
    if prefix.len() == text.len() {
        prefix.to_owned()
    } else {
        format!("{prefix} … [clipped]")
    }
}
