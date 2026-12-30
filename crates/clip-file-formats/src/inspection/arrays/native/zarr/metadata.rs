//! Regular Zarr v2/v3 arrays with straightforward numeric storage.
use super::{Array, Compression, Dataset, Encoding, Kind, MAX_DECODED, count};
use serde_json::Value;

const TYPES: [(Kind, &str, &str); 10] = [
    (Kind::I8, "i1", "int8"),
    (Kind::U8, "u1", "uint8"),
    (Kind::I16, "i2", "int16"),
    (Kind::U16, "u2", "uint16"),
    (Kind::I32, "i4", "int32"),
    (Kind::U32, "u4", "uint32"),
    (Kind::I64, "i8", "int64"),
    (Kind::U64, "u8", "uint64"),
    (Kind::F32, "f4", "float32"),
    (Kind::F64, "f8", "float64"),
];

fn dimensions(values: &Value) -> Option<Vec<usize>> {
    let axes = values.as_array()?;
    if axes.len() > 32 {
        return None;
    }
    axes.iter()
        .map(|v| usize::try_from(v.as_u64().filter(|n| *n <= (1 << 53))?).ok())
        .collect()
}

fn fill(value: &Value, kind: Kind) -> Option<f64> {
    let n = match value.as_str() {
        Some("NaN") => f64::NAN,
        Some("Infinity") => f64::INFINITY,
        Some("-Infinity") => f64::NEG_INFINITY,
        _ => value.as_f64()?,
    };
    match kind {
        Kind::F32 => Some(n as f32 as f64),
        Kind::F64 => Some(n),
        _ => {
            let bits = (kind.size() * 8) as i32;
            let signed = matches!(kind, Kind::I8 | Kind::I16 | Kind::I32 | Kind::I64);
            let upper = 2f64.powi(bits - i32::from(signed));
            let lower = if signed { -upper } else { 0. };
            (n.fract() == 0. && (lower..upper).contains(&n)).then_some(n)
        }
    }
}

pub(super) fn attributes(attrs: &Value) -> Option<String> {
    if attrs.is_null() {
        return Some(String::new());
    }
    let mut lines = Vec::new();
    for (key, v) in attrs.as_object()?.iter().take(24) {
        let value = v
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| v.to_string());
        let text: String = value.trim().chars().take(256).collect();
        lines.push(format!(
            "{} = {text}",
            key.chars().take(128).collect::<String>()
        ));
    }
    Some(lines.join("\n"))
}

fn axis_names(meta: &Value, attrs: &Value, rank: usize) -> Option<Vec<String>> {
    let dims = meta
        .get("dimension_names")
        .filter(|n| !n.is_null())
        .unwrap_or(&attrs["_ARRAY_DIMENSIONS"]);
    if dims.is_null() {
        return Some(Vec::new());
    }
    let mut axes = Vec::new();
    for (i, name) in dims.as_array()?.iter().take(rank).enumerate() {
        let name = match name {
            Value::Null => format!("dim {i}"),
            Value::String(s) if s.is_empty() => format!("dim {i}"),
            Value::String(s) => s.trim().chars().take(48).collect(),
            _ => return None,
        };
        axes.push(name);
    }
    Some(axes)
}

// An unrecognized extension may be essential for reading the data. Let the
// specialist reader decide which ones are safe to ignore.
pub(super) fn supported_keys(meta: &Value) -> bool {
    const KEYS: &[&str] = &[
        "zarr_format",
        "node_type",
        "attributes",
        "shape",
        "data_type",
        "chunk_grid",
        "chunk_key_encoding",
        "fill_value",
        "codecs",
        "dimension_names",
        "storage_transformers",
        "consolidated_metadata",
    ];
    meta.as_object()
        .is_some_and(|obj| obj.keys().all(|k| KEYS.contains(&k.as_str())))
}

fn separator(value: &Value, default: &'static str) -> Option<&'static str> {
    match value.as_str() {
        Some(".") => Some("."),
        Some("/") => Some("/"),
        None if value.is_null() => Some(default),
        _ => None,
    }
}

fn version2(meta: &Value) -> Option<Encoding> {
    if !meta["filters"].is_null() {
        return None;
    }
    let (order, code) = meta["dtype"].as_str()?.split_at_checked(1)?;
    let (kind, _, dtype) = TYPES.into_iter().find(|(_, ty, _)| *ty == code)?;
    let little = match order {
        "<" => true,
        ">" => false,
        "|" if kind.size() == 1 => true,
        _ => return None,
    };
    let column_major = match meta["order"].as_str()? {
        "C" => false,
        "F" => true,
        _ => return None,
    };
    let compression = match meta["compressor"]["id"].as_str() {
        None if meta["compressor"].is_null() => Compression::Raw,
        Some("zstd") => Compression::Zstd,
        Some("gzip") => Compression::Gzip,
        Some("zlib") => Compression::Zlib,
        _ => return None,
    };
    Some(Encoding {
        kind,
        dtype,
        little,
        compression,
        column_major,
        prefix: false,
        separator: separator(&meta["dimension_separator"], ".")?,
        chunks: dimensions(&meta["chunks"])?,
    })
}

fn codecs(meta: &Value, kind: Kind) -> Option<(bool, Compression)> {
    let (first, tail) = meta["codecs"].as_array()?.split_first()?;
    if first["name"] != "bytes" {
        return None;
    }
    let little = match first["configuration"]["endian"].as_str() {
        Some("little") => true,
        Some("big") => false,
        None if kind.size() == 1 => true,
        _ => return None,
    };
    let compression = match tail {
        [] => Compression::Raw,
        [codec] if codec["name"] == "zstd" => Compression::Zstd,
        [codec] if codec["name"] == "gzip" => Compression::Gzip,
        _ => return None,
    };
    Some((little, compression))
}

fn version3(meta: &Value) -> Option<Encoding> {
    let grid = &meta["chunk_grid"];
    if grid["name"] != "regular"
        || meta
            .get("storage_transformers")
            .is_some_and(|v| v.as_array().is_none_or(|s| !s.is_empty()))
    {
        return None;
    }
    let datatype = meta["data_type"].as_str()?;
    let (kind, _, dtype) = TYPES.into_iter().find(|(_, _, name)| *name == datatype)?;
    let (little, compression) = codecs(meta, kind)?;
    let encoding = &meta["chunk_key_encoding"];
    let (prefix, default) = match encoding["name"].as_str()? {
        "default" => (true, "/"),
        "v2" => (false, "."),
        _ => return None,
    };
    Some(Encoding {
        kind,
        dtype,
        little,
        compression,
        column_major: false,
        prefix,
        separator: separator(&encoding["configuration"]["separator"], default)?,
        chunks: dimensions(&grid["configuration"]["chunk_shape"])?,
    })
}

fn encoding(meta: &Value, rank: usize) -> Option<(Encoding, usize)> {
    let encoding = match meta["zarr_format"].as_u64()? {
        2 => version2(meta)?,
        3 => version3(meta)?,
        _ => return None,
    };
    if rank != encoding.chunks.len() || encoding.chunks.contains(&0) {
        return None;
    }
    let size = count(&encoding.chunks)?.checked_mul(encoding.kind.size())?;
    (size <= MAX_DECODED).then_some((encoding, size))
}

pub(super) fn array(group: String, meta: &Value, attrs: &Value) -> Option<(Dataset, Array)> {
    let shape = dimensions(&meta["shape"])?;
    let (encoding, size) = encoding(meta, shape.len())?;
    let chunks = &encoding.chunks;
    let fill = fill(&meta["fill_value"], encoding.kind)?;
    let raw = if encoding.little { "little" } else { "big" };
    let detail = format!(
        "Chunks · {chunks:?}\nCodecs · {raw} endian · {:?}\n{}",
        encoding.compression,
        attributes(attrs)?
    );
    let field = Dataset {
        name: if group.is_empty() {
            "/".into()
        } else {
            group.clone()
        },
        numeric: !shape.contains(&0),
        axes: axis_names(meta, attrs, shape.len())?,
        shape,
        dtype: encoding.dtype.to_owned(),
        units: attrs["units"]
            .as_str()
            .unwrap_or_default()
            .trim()
            .chars()
            .take(128)
            .collect(),
        detail: detail.trim().chars().take(4096).collect(),
        ..Default::default()
    };
    let array = Array {
        group,
        size,
        fill,
        encoding,
    };
    Some((field, array))
}
