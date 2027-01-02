//! Size and topology inspection. Tensor payloads, external data and inference
//! runtimes are deliberately outside this reader.
mod gguf;
mod onnx;
use super::*;
use std::io::BufReader;

/// Header-only counts. A mixed model reports its set of weight types.
#[derive(Default, Debug)]
pub struct Inventory {
    pub architecture: String,
    pub tensors: usize,
    pub parameters: u128,
    pub types: std::collections::BTreeSet<String>,
    pub nodes: usize,
    pub config: Transformer,
}
/// Explicit architecture configuration only. Never estimate these values
/// from similarly named weights or a runtime's default context limit.
#[derive(Default, Debug)]
pub struct Transformer {
    pub context: Option<u64>,
    pub heads: Option<u64>,
    pub layers: Option<u64>,
    pub embedding: Option<u64>,
    pub vocabulary: Option<u64>,
}
impl Transformer {
    fn set(&mut self, key: &str, value: &str) {
        let target = match key {
            "max_position_embeddings" | "context_length" | "n_ctx" => &mut self.context,
            "num_attention_heads" | "attention.head_count" | "n_head" => &mut self.heads,
            "num_hidden_layers" | "block_count" | "n_layer" => &mut self.layers,
            "hidden_size" | "embedding_length" | "n_embd" => &mut self.embedding,
            "vocab_size" => &mut self.vocabulary,
            _ => return,
        };
        if let Ok(n) = value.trim().parse::<u64>()
            && n != 0
        {
            *target = Some(n);
        }
    }
}

impl Inventory {
    fn property(&mut self, key: &str, value: &str) {
        match key {
            "architecture" | "model_type" if self.architecture.is_empty() => {
                self.architecture = value.chars().take(128).collect()
            }
            "config" | "config.json" | "transformers_config" if value.len() <= 64 << 10 => {
                if let Ok(obj) =
                    serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(value)
                {
                    for (name, v) in obj {
                        if let Some(n) = v.as_u64() {
                            self.config.set(&name, &n.to_string());
                        } else if let Some(s) = v.as_str() {
                            self.config.set(&name, s);
                        }
                    }
                }
            }
            _ => self.config.set(key, value),
        }
    }

    fn tensor(&mut self, dtype: &str, count: u64) {
        self.tensors += 1;
        self.parameters += u128::from(count);
        if !dtype.is_empty() && self.types.len() < 16 {
            self.types.insert(dtype.chars().take(32).collect());
        }
    }
}

pub fn inventory(file: &mut File, ext: &str, token: &AtomicBool) -> R<Inventory> {
    let mut stats = Inventory::default();
    inspect(file, ext, token, Some(&mut stats))?;
    Ok(stats)
}

pub(super) fn read(file: &mut File, ext: &str, token: &AtomicBool) -> R<Report> {
    inspect(file, ext, token, None)
}

fn inspect(
    file: &mut File,
    ext: &str,
    token: &AtomicBool,
    stats: Option<&mut Inventory>,
) -> R<Report> {
    let mut r = Reader {
        end: file.metadata().map_err(|e| e.to_string())?.len(),
        stream: BufReader::new(file),
        token,
        steps: 0,
        position: 0,
        stats,
    };
    match ext {
        "safetensors" => safe(&mut r),
        "onnx" => onnx::read(&mut r),
        "gguf" => gguf::read(&mut r),
        _ => Err("Unknown model".into()),
    }
}

struct Reader<'a> {
    stats: Option<&'a mut Inventory>,
    stream: BufReader<&'a mut File>,
    end: u64,
    token: &'a AtomicBool,
    steps: u32,
    position: u64,
}
type R<T> = Result<T, String>;
impl Reader<'_> {
    fn room(&mut self, n: u64) -> R<u64> {
        self.steps += 1;
        if self.steps > 4_000_000 || self.token.load(Ordering::Relaxed) {
            return Err("Model header limit or cancellation".into());
        }
        self.position
            .checked_add(n)
            .filter(|v| *v <= self.end)
            .ok_or_else(|| "Truncated model field".into())
    }
    fn raw<const N: usize>(&mut self) -> R<[u8; N]> {
        self.position = self.room(N as u64)?;
        let mut v = [0; N];
        self.stream.read_exact(&mut v).map_err(|e| e.to_string())?;
        Ok(v)
    }
    fn bytes(&mut self, n: u64, cap: u64) -> R<Vec<u8>> {
        self.position = self.room(n)?;
        if n > cap {
            return Err("Oversized model header field".into());
        }
        let mut data = vec![0; n as usize];
        self.stream
            .read_exact(&mut data)
            .map_err(|e| e.to_string())?;
        Ok(data)
    }
    fn skip(&mut self, n: u64) -> R<()> {
        self.position = self.room(n)?;
        self.stream
            .seek_relative(i64::try_from(n).map_err(|_| "Oversized model field")?)
            .map_err(|e| e.to_string())?;
        Ok(())
    }
    fn u32(&mut self) -> R<u32> {
        Ok(u32::from_le_bytes(self.raw()?))
    }
    fn u64(&mut self) -> R<u64> {
        Ok(u64::from_le_bytes(self.raw()?))
    }
}
fn parameters(shape: &[u64]) -> R<u64> {
    if shape.len() > 64 {
        return Err("Excessive tensor rank".into());
    }
    shape.iter().try_fold(1u64, |n, d| {
        n.checked_mul(*d)
            .ok_or_else(|| "Oversized tensor shape".to_owned())
    })
}
fn payload_axis(bytes: u64, padded: bool) -> (f64, &'static str) {
    let (scale, unit, padding) = match bytes {
        0..1024 => (1., "B", "B incl. padding"),
        1024..1048576 => (1024., "KiB", "KiB incl. padding"),
        1048576..1073741824 => (1048576., "MiB", "MiB incl. padding"),
        _ => (1073741824., "GiB", "GiB incl. padding"),
    };
    (scale, if padded { padding } else { unit })
}

fn safe(r: &mut Reader<'_>) -> R<Report> {
    let size = r.u64()?;
    let header = r.bytes(size, 8 << 20)?;
    let data_size = r.end - r.position;
    let mut obj: serde_json::Map<String, serde_json::Value> =
        serde_json::from_slice(&header).map_err(|e| e.to_string())?;
    let mut report = Report::new(format!(
        "SafeTensors · {} tensors",
        obj.len() - usize::from(obj.contains_key("__metadata__"))
    ));
    if let Some(meta) = obj.remove("__metadata__") {
        let fields = meta.as_object().ok_or("Invalid tensor metadata")?;
        if let Some(stats) = r.stats.as_deref_mut() {
            if let Some(arch) = [
                "modelspec.architecture",
                "architecture",
                "ss_base_model_version",
            ]
            .iter()
            .find_map(|k| meta.get(k)?.as_str())
            {
                stats.architecture = arch.chars().take(128).collect();
            }
            for (name, value) in fields {
                if let Some(s) = value.as_str() {
                    stats.property(name, s);
                }
            }
        } else {
            report.row("Metadata", "Embedded fields", meta.to_string());
        }
    }
    safe_ranges(&mut report, obj, data_size, r.stats.as_deref_mut())?;
    Ok(report)
}
fn safe_ranges(
    report: &mut Report,
    obj: serde_json::Map<String, serde_json::Value>,
    data_size: u64,
    mut stats: Option<&mut Inventory>,
) -> R<()> {
    let (scale, unit) = payload_axis(data_size, false);
    report.visual = Visual::Timeline { unit };
    let mut total = 0u128;
    let mut tensors = Vec::new();
    #[derive(serde::Deserialize)]
    struct Tensor {
        shape: Vec<u64>,
        dtype: String,
        data_offsets: [u64; 2],
    }
    for (k, v) in obj {
        let t: Tensor = serde_json::from_value(v).map_err(|e| e.to_string())?;
        let [start, end] = t.data_offsets;
        if start > end || end > data_size {
            return Err("Invalid tensor offsets".into());
        }
        let n = parameters(&t.shape)?;
        total += u128::from(n);
        if let Some(props) = stats.as_deref_mut() {
            props.tensor(&t.dtype, n)
        }
        tensors.push((start, end, k, t));
    }
    tensors.sort_by_key(|t| (t.0, t.1));
    let mut pos = 0;
    for (i, (start, end, k, t)) in tensors.into_iter().enumerate() {
        if pos != start {
            return Err("Tensor ranges overlap or have gaps".into());
        }
        pos = end;
        if stats.is_none()
            && report.row(
                k,
                format!("{}  {:?}  ·  {} B", t.dtype, t.shape, end - start),
                format!(
                    "{} parameters · payload bytes {start}..{end}",
                    parameters(&t.shape)?
                ),
            )
        {
            report.span(i % 8, start as f64 / scale, end as f64 / scale);
        }
    }
    if pos != data_size {
        return Err("Unindexed tensor data".into());
    }
    report.summary =
        format!("{total} parameters · {data_size} bytes · tensor offsets in memory order");
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    fn run(ext: &str, bytes: &[u8], extra: u64) -> R<Report> {
        let mut f = tempfile::tempfile().unwrap();
        f.write_all(bytes).unwrap();
        f.set_len(bytes.len() as u64 + extra).unwrap();
        f.rewind().unwrap();
        read(&mut f, ext, &AtomicBool::new(false))
    }
    #[test]
    fn small_tensor_uses_the_full_byte_axis() {
        let header = br#"{"a":{"dtype":"F32","shape":[8],"data_offsets":[0,32]}}"#;
        let mut buf = (header.len() as u64).to_le_bytes().to_vec();
        buf.extend(header);
        let doc = run("safetensors", &buf, 32).unwrap();
        assert!(matches!(doc.visual, Visual::Timeline { unit: "B" }));
        assert_eq!(doc.rows[0].span.unwrap().end, 32.);
    }

    #[test]
    fn large_sparse_weights_only_need_the_header() {
        let header = br#"{"a":{"dtype":"F32","shape":[1073741824],"data_offsets":[0,4294967296]}}"#;
        let mut buf = (header.len() as u64).to_le_bytes().to_vec();
        buf.extend(header);
        assert!(run("safetensors", &buf, 0).is_err());
        assert!(
            run("safetensors", &buf, 1 << 32)
                .unwrap()
                .summary
                .contains("1073741824")
        );
    }
    #[test]
    fn gguf_arrays_leave_tensor_directory_aligned() {
        let mut buf = b"GGUF\x03\0\0\0".to_vec();
        buf.extend(1u64.to_le_bytes());
        buf.extend(1u64.to_le_bytes());
        buf.extend(4u64.to_le_bytes());
        buf.extend(b"list");
        buf.extend(9u32.to_le_bytes());
        buf.extend(4u32.to_le_bytes());
        buf.extend(2u64.to_le_bytes());
        buf.extend([0; 8]);
        buf.extend(1u64.to_le_bytes());
        buf.push(b'w');
        buf.extend(1u32.to_le_bytes());
        buf.extend(1u64.to_le_bytes());
        buf.extend([0; 12]);
        let doc = run("gguf", &buf, 44).unwrap();
        assert_eq!(doc.rows.last().unwrap().name, "w");
    }
    #[test]
    fn configuration_follows_the_declared_architecture_even_when_it_comes_last() {
        let mut data = b"GGUF\x03\0\0\0".to_vec();
        data.extend(0u64.to_le_bytes());
        data.extend(7u64.to_le_bytes());
        fn string(data: &mut Vec<u8>, s: &str) {
            data.extend((s.len() as u64).to_le_bytes());
            data.extend(s.as_bytes());
        }
        for (key, n) in [
            ("llama.context_length", 8192u32),
            ("llama.attention.head_count", 32),
            ("llama.block_count", 36),
            ("llama.embedding_length", 2048),
            ("other.context_length", 512),
        ] {
            string(&mut data, key);
            data.extend(4u32.to_le_bytes());
            data.extend(n.to_le_bytes());
        }
        string(&mut data, "tokenizer.ggml.tokens");
        data.extend(9u32.to_le_bytes());
        data.extend(8u32.to_le_bytes());
        data.extend(2u64.to_le_bytes());
        string(&mut data, "<s>");
        string(&mut data, "</s>");
        string(&mut data, "general.architecture");
        data.extend(8u32.to_le_bytes());
        string(&mut data, "llama");
        let mut file = tempfile::tempfile().unwrap();
        assert!(
            run("gguf", &data, 0)
                .unwrap()
                .summary
                .ends_with("context 8192")
        );
        file.write_all(&data).unwrap();
        file.rewind().unwrap();
        let cfg = inventory(&mut file, "gguf", &false.into()).unwrap().config;
        assert_eq!(
            (
                cfg.context,
                cfg.heads,
                cfg.layers,
                cfg.embedding,
                cfg.vocabulary
            ),
            (Some(8192), Some(32), Some(36), Some(2048), Some(2))
        );
    }

    #[test]
    fn onnx_model_properties_do_not_require_external_configuration() {
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(b"\x3a\x07\x0a\x05\x22\x03Foo\x72\x10\x0a\x0bvocab_sizeX\x12\x01x\x72\x10\x0a\x0avocab_size\x12\x0232").unwrap();
        file.rewind().unwrap();
        let cfg = inventory(&mut file, "onnx", &false.into()).unwrap().config;
        assert_eq!(cfg.vocabulary, Some(32));
        assert!(cfg.heads.is_none());
    }

    #[test]
    fn inventory_reads_shape_and_type_without_following_external_references() {
        // Graph with two initializers, packed and unpacked dimensions.
        let bytes =
            b"\x3a\x13\x2a\x06\x08\x03\x08\x02\x10\x01\x2a\x09\x0a\x02\x04\x02\x10\x03\x4a\x01x";
        let mut file = tempfile::tempfile().unwrap();
        file.write_all(bytes).unwrap();
        file.rewind().unwrap();
        let meta = inventory(&mut file, "onnx", &false.into()).unwrap();
        assert_eq!((meta.tensors, meta.parameters), (2, 14));
        assert_eq!(meta.types.into_iter().collect::<Vec<_>>(), ["F32", "I8"]);
        file.rewind().unwrap();
        file.set_len(7).unwrap();
        assert!(inventory(&mut file, "onnx", &false.into()).is_err());
    }
    #[test]
    fn onnx_graph_names_and_ops() {
        let sample = b"\x08\x08\x3a\x0e\x0a\x07\x22\x05ReluX\x5a\x03\x0a\x01x";
        let doc = run("onnx", sample, 0).unwrap();
        assert_eq!(doc.rows.len(), 2);
        assert!(run("onnx", &sample[..9], 0).is_err());
    }
}
