use super::*;
use prost::Message;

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
// Bound each protobuf message separately and seek directly over weight fields.
fn fields(r: &mut Reader<'_>, graph: bool, report: &mut Report) -> R<()> {
    while r.position < r.end {
        let tag = varint(r)?;
        let id = tag >> 3;
        if id == 0 {
            return Err("Invalid ONNX field".into());
        }
        match tag & 7 {
            0 => {
                let _ = varint(r)?;
            }
            1 => r.skip(8)?,
            5 => r.skip(4)?,
            2 => {
                let size = varint(r)?;
                if graph {
                    graph_item(r, id, size, report)?
                } else {
                    model_field(r, id, size, report)?
                }
            }
            _ => return Err("Unsupported ONNX wire type".into()),
        }
    }
    Ok(())
}
pub(super) fn read(r: &mut Reader<'_>) -> R<Report> {
    let mut report = Report::new("ONNX · computation graph");
    fields(r, false, &mut report)?;
    if report.rows.is_empty() {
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
