use super::*;
use prost::Message;

// ModelProto.metadata_props is a sequence of short StringStringEntryProto
// records. Don't visit graph, tensor or node annotations for model settings.
#[derive(Message)]
struct Property {
    #[prost(string, tag = "1")]
    key: String,
    #[prost(string, tag = "2")]
    value: String,
}

// Decode only the names and edges of a node. Large attributes remain opaque.
#[derive(Message)]
struct Node {
    #[prost(string, repeated, tag = "1")]
    inputs: Vec<String>,
    #[prost(string, repeated, tag = "2")]
    outputs: Vec<String>,
    #[prost(string, tag = "3")]
    name: String,
    #[prost(string, tag = "4")]
    op: String,
}
#[derive(Message)]
struct Value {
    #[prost(string, tag = "1")]
    name: String,
    #[prost(message, optional, tag = "2")]
    ty: Option<Type>,
}
#[derive(Message)]
struct Type {
    #[prost(message, optional, tag = "1")]
    tensor: Option<Tensor>,
}
#[derive(Message)]
struct Tensor {
    #[prost(int32, tag = "1")]
    element: i32,
    #[prost(message, optional, tag = "2")]
    shape: Option<Shape>,
}
#[derive(Message)]
struct Shape {
    #[prost(message, repeated, tag = "1")]
    dims: Vec<Dim>,
}
#[derive(Message)]
struct Dim {
    #[prost(int64, optional, tag = "1")]
    n: Option<i64>,
    #[prost(string, tag = "2")]
    symbol: String,
}
#[derive(Message)]
struct Opset {
    #[prost(string, tag = "1")]
    domain: String,
    #[prost(int64, tag = "2")]
    version: i64,
}

fn varint(r: &mut Reader<'_>) -> R<u64> {
    let mut buf = [0; 10];
    for b in &mut buf {
        *b = r.raw::<1>()?[0];
        if *b < 128 {
            break;
        }
    }
    prost::encoding::decode_varint(&mut &buf[..]).map_err(|e| e.to_string())
}
fn message<M: Message + Default>(r: &mut Reader<'_>, len: u64) -> R<M> {
    M::decode(&r.bytes(len, 1 << 20)?[..]).map_err(|e| e.to_string())
}
fn graph_item(r: &mut Reader<'_>, id: u64, n: u64, report: &mut Report) -> R<()> {
    if let Some(stats) = r.stats.as_deref_mut() {
        return match id {
            1 => {
                stats.nodes += 1;
                r.skip(n)
            }
            5 | 15 => initializer(r, n, id == 15),
            _ => r.skip(n),
        };
    }
    if !matches!(id, 1 | 11 | 12) {
        return r.skip(n);
    }
    if n > 1 << 20 {
        report.limited = true;
        return r.skip(n);
    }
    match id {
        1 => {
            let node: Node = message(r, n)?;
            report.row(
                node.op,
                node.name,
                format!(
                    "Inputs   {}\nOutputs   {}",
                    node.inputs.join(", "),
                    node.outputs.join(", ")
                ),
            );
        }
        11 | 12 => {
            let v: Value = message(r, n)?;
            let tensor = v.ty.and_then(|t| t.tensor);
            let detail = tensor
                .map(|t| {
                    let dims = t
                        .shape
                        .map(|s| {
                            s.dims
                                .into_iter()
                                .map(|d| d.n.map_or(d.symbol, |n| n.to_string()))
                                .collect::<Vec<_>>()
                                .join(" × ")
                        })
                        .unwrap_or_default();
                    format!("ONNX element type {} · {dims}", t.element)
                })
                .unwrap_or_default();
            report.row(if id == 11 { "Input" } else { "Output" }, v.name, detail);
        }
        _ => r.skip(n)?,
    }
    Ok(())
}
enum Wire {
    Unsigned(u64),
    Bytes(u64),
    Fixed,
}
fn field(r: &mut Reader<'_>) -> R<(u64, Wire)> {
    let tag = varint(r)?;
    let id = tag >> 3;
    if id == 0 {
        return Err("Invalid ONNX field".into());
    }
    let value = match tag & 7 {
        0 => Wire::Unsigned(varint(r)?),
        1 => {
            r.skip(8)?;
            Wire::Fixed
        }
        2 => Wire::Bytes(varint(r)?),
        5 => {
            r.skip(4)?;
            Wire::Fixed
        }
        _ => return Err("Unsupported ONNX wire type".into()),
    };
    Ok((id, value))
}

// Bound each protobuf message separately and seek directly over weight fields.
fn fields(r: &mut Reader<'_>, graph: bool, report: &mut Report) -> R<()> {
    let mut property_budget = 512 * 1024;
    while r.position < r.end {
        let (id, wire) = field(r)?;
        if let Wire::Bytes(size) = wire {
            if graph {
                graph_item(r, id, size, report)?
            } else if id == 14 && r.stats.is_some() && size <= 65536 && size <= property_budget {
                property_budget -= size;
                let p: Property = message(r, size)?;
                if let Some(stats) = r.stats.as_deref_mut() {
                    stats.property(&p.key, &p.value);
                }
            } else {
                model_field(r, id, size, report)?
            }
        }
    }
    Ok(())
}

// TensorProto and SparseTensorProto have different dimension tags. Use
// the declared logical shape even for sparse or externally stored weights.
// https://github.com/onnx/onnx/blob/main/onnx/onnx.proto
fn initializer(r: &mut Reader<'_>, length: u64, sparse: bool) -> R<()> {
    let end = r.room(length)?;
    let outer = std::mem::replace(&mut r.end, end);
    let dims = if sparse { 3 } else { 1 };
    let mut shape = Vec::new();
    let mut dtype = String::new();
    while r.position < r.end {
        match field(r)? {
            (id, Wire::Unsigned(n)) if id == dims => shape.push(n),
            (id, Wire::Bytes(len)) if id == dims => packed_dimensions(r, len, &mut shape)?,
            (2, Wire::Unsigned(code)) if !sparse => dtype = element_type(code),
            (_, Wire::Bytes(n)) => r.skip(n)?,
            _ => {}
        }
        if shape.len() > 64 {
            return Err("Excessive tensor rank".into());
        }
    }
    r.end = outer;
    if let Some(stats) = r.stats.as_deref_mut() {
        stats.tensor(&dtype, parameters(&shape)?)
    }
    Ok(())
}

fn packed_dimensions(r: &mut Reader<'_>, len: u64, shape: &mut Vec<u64>) -> R<()> {
    let bytes = r.bytes(len, 64 * 10)?;
    let mut bytes = &bytes[..];
    while !bytes.is_empty() {
        if shape.len() >= 64 {
            return Err("Excessive tensor rank".into());
        }
        shape.push(prost::encoding::decode_varint(&mut bytes).map_err(|e| e.to_string())?);
    }
    Ok(())
}

fn element_type(code: u64) -> String {
    const NAMES: &[&str] = &[
        "",
        "F32",
        "U8",
        "I8",
        "U16",
        "I16",
        "I32",
        "I64",
        "String",
        "Bool",
        "F16",
        "F64",
        "U32",
        "U64",
        "C64",
        "C128",
        "BF16",
        "F8E4M3FN",
        "F8E4M3FNUZ",
        "F8E5M2",
        "F8E5M2FNUZ",
        "U4",
        "I4",
        "F4E2M1",
        "U2",
        "I2",
        "F8E8M0",
    ];
    NAMES
        .get(code as usize)
        .map_or_else(|| format!("ONNX #{code}"), |s| s.to_string())
}
pub(super) fn read(r: &mut Reader<'_>) -> R<Report> {
    let mut report = Report::new("ONNX · computation graph");
    fields(r, false, &mut report)?;
    if report.rows.is_empty()
        && r.stats
            .as_deref()
            .is_none_or(|v| v.nodes == 0 && v.tensors == 0)
    {
        return Err("No readable ONNX graph".into());
    }
    Ok(report)
}

fn model_field(r: &mut Reader<'_>, id: u64, size: u64, report: &mut Report) -> R<()> {
    if id == 7 {
        let end = r.room(size)?;
        let old = std::mem::replace(&mut r.end, end);
        fields(r, true, report)?;
        r.end = old;
    } else if id == 8 {
        let op: Opset = message(r, size)?;
        report.summary += &format!(
            "{} opset {}   ",
            if op.domain.is_empty() {
                "ONNX"
            } else {
                &op.domain
            },
            op.version
        );
        if report.summary.len() > 4096 {
            return Err("Excessive ONNX operator sets".into());
        }
    } else {
        r.skip(size)?
    }
    Ok(())
}
