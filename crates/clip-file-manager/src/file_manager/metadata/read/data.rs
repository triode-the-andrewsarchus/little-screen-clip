//! Database catalogs, columnar headers and tensor directories. These readers
//! never execute user SQL, open external tensors or request a rendered page.
use super::*;
use clip_file_formats::inspection::{models, tables};

pub(super) fn read(input: Input<'_>, out: &mut Summary) -> Result<(), String> {
    if input.family == Category::Model {
        return model(input.file, input.ext, input.cancel, out);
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

fn model(file: &mut File, ext: &str, token: &AtomicBool, out: &mut Summary) -> Result<(), String> {
    let stats = models::inventory(file, ext, token)?;
    out.text(Field::Architecture, stats.architecture);
    out.number(Field::Parameters, stats.parameters);
    out.number(Field::Tensors, stats.tensors);
    out.text(
        Field::Quantization,
        stats.types.into_iter().collect::<Vec<_>>().join(", "),
    );
    for (field, value) in [
        (Field::ContextTokens, stats.config.context),
        (Field::AttentionHeads, stats.config.heads),
        (Field::Layers, stats.config.layers),
        (Field::EmbeddingSize, stats.config.embedding),
        (Field::Vocabulary, stats.config.vocabulary),
    ] {
        if let Some(n) = value {
            out.number(field, n);
        }
    }
    if ext == "onnx" {
        out.number(Field::Nodes, stats.nodes)
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_transformer_dimensions_are_numeric_and_missing_ones_stay_empty() {
        let data=br#"{"__metadata__":{"model_type":"tiny","num_attention_heads":"16","max_position_embeddings":"4096","config":"{\"hidden_size\":1024,\"num_hidden_layers\":12}"},"a":{"dtype":"F32","shape":[2],"data_offsets":[0,8]}}"#;
        let mut bytes = (data.len() as u64).to_le_bytes().to_vec();
        bytes.extend(data);
        bytes.extend([0u8; 8]);
        let mut file = tempfile::tempfile().unwrap();
        use std::io::{Seek, Write};
        file.write_all(&bytes).unwrap();
        file.rewind().unwrap();
        let mut out = Summary::default();
        model(&mut file, "safetensors", &false.into(), &mut out).unwrap();
        assert_eq!(out.cell(Field::Architecture), "tiny");
        assert_eq!(out.count(Field::ContextTokens), Some(4096));
        assert_eq!(out.count(Field::AttentionHeads), Some(16));
        assert_eq!(out.count(Field::EmbeddingSize), Some(1024));
        assert_eq!(out.count(Field::Layers), Some(12));
        assert!(out.value(Field::Vocabulary).is_none());
    }
}
