//! SigLIP 2 Giant ONNX image & text feature embedder with batched inference.
use std::{
    path::{Path, PathBuf},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use ndarray::{Array2, Array4, ArrayViewMut3, Axis};
use ort::{session::SessionOutputs, value::Tensor};

use super::embedding::FeatureVector;
use crate::{
    file_source::FileSource,
    onnx_runtime::{
        ModelSession, SIGLIP2_GIANT_MODEL_NAME, SIGLIP2_GIANT_TEXT_MODEL_NAME,
        SIGLIP2_GIANT_TOKENIZER_NAME, ensure_model_cancellable, load_session_cancellable,
        models_cache_dir,
    },
};
use little_clip_core::{file_source::ReadCheck, gallery_image::thumbnail};

/// Outer chunk size for SigLIP 2 batch accounting & caching.
pub const SIGLIP_BATCH_SIZE: usize = 32;
/// Inner micro-batch size passed to ONNX `session.run` to bound activation VRAM/RAM.
const INFERENCE_MICRO_BATCH: usize = 2;
/// Pixel dimension (width and height) for input images fed to the SigLIP 2 vision encoder.
pub const SIGLIP_INPUT_SIZE: u32 = 256;
/// Maximum sequence length for tokenized text inputs.
pub const SIGLIP_MAX_SEQ_LEN: usize = 64;
const PIXEL_SCALE: f32 = 127.5;
const MIN_NORM_EPSILON: f32 = 1e-7;

/// Vision feature extractor backed by a SigLIP 2 Giant ONNX model.
pub struct SiglipEmbedder {
    session: ModelSession,
    /// Revision captured around session creation, rather than after inference.
    pub encoder_revision: Vec<u8>,
}

impl SiglipEmbedder {
    /// Attempts to load the SigLIP 2 Giant ONNX vision model from local cache.
    ///
    /// # Errors
    ///
    /// Returns an error if the model file cannot be located, downloaded, or initialized into an
    /// ONNX Runtime session.
    #[cfg(test)]
    pub fn try_new() -> Result<Self, String> {
        Self::try_new_cancellable(&AtomicBool::new(false))
    }

    /// Attempts to load the SigLIP 2 Giant ONNX vision model, checking `cancelled`
    /// before and after asset acquisition and before ONNX session initialization.
    pub fn try_new_cancellable(cancelled: &AtomicBool) -> Result<Self, String> {
        if cancelled.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }
        let model_path =
            ensure_model_cancellable(SIGLIP2_GIANT_MODEL_NAME, None, cancelled, |_, _| {})
                .map_err(|e| format!("Failed to ensure SigLIP 2 model: {e}"))?;
        if cancelled.load(Ordering::Relaxed) {
            return Err("Cancelled".into());
        }

        let encoder_revision =
            super::cache::model_revision().ok_or("Cannot identify SigLIP vision model")?;
        let session = load_session_cancellable(&model_path, cancelled)
            .map_err(|e| format!("ORT SigLIP 2 model load failed: {e}"))?;
        if super::cache::model_revision().as_ref() != Some(&encoder_revision) {
            return Err("SigLIP vision model changed while loading".into());
        }
        Ok(Self {
            session,
            encoder_revision,
        })
    }

    /// Retries images individually after a batch failure, preserving healthy neural features.
    pub fn embed_resilient(
        &mut self,
        paths: &[PathBuf],
        check: &impl Fn(&Path) -> Result<ReadCheck, String>,
        cancelled: &AtomicBool,
    ) -> Vec<Option<FeatureVector>> {
        embed_with_isolation(paths, cancelled, |paths| {
            self.embed_batch(paths, check, cancelled)
        })
    }

    /// Embeds a batch of images into L2-normalized feature vectors.
    ///
    /// # Errors
    ///
    /// Returns an error if ONNX tensor execution fails.
    fn embed_batch(
        &mut self,
        paths: &[PathBuf],
        check: &impl Fn(&Path) -> Result<ReadCheck, String>,
        cancelled: &AtomicBool,
    ) -> Result<Vec<FeatureVector>, EmbedError> {
        if paths.is_empty() {
            return Ok(Vec::new());
        }

        let mut all_embeddings = Vec::with_capacity(paths.len());
        for chunk in paths.chunks(INFERENCE_MICRO_BATCH) {
            if cancelled.load(Ordering::Relaxed) {
                return Err(EmbedError::Cancelled);
            }
            let b = chunk.len();
            let mut batch_arr = Array4::<f32>::zeros((
                b,
                3,
                SIGLIP_INPUT_SIZE as usize,
                SIGLIP_INPUT_SIZE as usize,
            ));

            for (idx, path) in chunk.iter().enumerate() {
                if cancelled.load(Ordering::Relaxed) {
                    return Err(EmbedError::Cancelled);
                }

                let thumb = check(path)
                    .map_err(EmbedError::Input)?
                    .read(cancelled, || {
                        thumbnail::load(path, SIGLIP_INPUT_SIZE, 1, cancelled).ok_or_else(|| {
                            format!("Failed to load thumbnail for {}", path.display())
                        })
                    })
                    .map_err(EmbedError::Input)?;

                write_image_input(batch_arr.index_axis_mut(Axis(0), idx), &thumb)
                    .map_err(|error| EmbedError::Input(format!("{}: {error}", path.display())))?;
            }

            if cancelled.load(Ordering::Relaxed) {
                return Err(EmbedError::Cancelled);
            }

            let input_tensor = Tensor::from_array(batch_arr)
                .map_err(|e| format!("ORT tensor conversion failed: {e}"))?;

            let outputs = self
                .session
                .run(ort::inputs![input_tensor])
                .map_err(|e| format!("SigLIP 2 inference failed: {e}"))?;

            let embeddings = extract_normalized_embeddings(&output_tensor(&outputs)?, b)?;
            all_embeddings.extend(
                embeddings
                    .into_iter()
                    .map(|embedding| FeatureVector::Dense(embedding.into())),
            );
        }

        Ok(all_embeddings)
    }
}

// A bad source can be isolated. Retrying a failed execution provider can
// repeat its allocation spike, regardless of how the backend phrases the error.
#[derive(Debug, thiserror::Error)]
enum EmbedError {
    #[error("{0}")]
    Input(String),
    #[error("Cancelled")]
    Cancelled,
    #[error("{0}")]
    Inference(String),
}

impl From<String> for EmbedError {
    fn from(message: String) -> Self {
        Self::Inference(message)
    }
}

fn embed_with_isolation(
    paths: &[PathBuf],
    cancelled: &AtomicBool,
    mut embed: impl FnMut(&[PathBuf]) -> Result<Vec<FeatureVector>, EmbedError>,
) -> Vec<Option<FeatureVector>> {
    match embed(paths) {
        Ok(features) => features.into_iter().map(Some).collect(),
        Err(error) => {
            if !matches!(error, EmbedError::Input(_)) {
                tracing::warn!(%error, "SigLIP batch stopped without retry");
                return vec![None; paths.len()];
            }
            tracing::warn!(%error, "SigLIP batch failed; isolating individual images");
            let mut results = Vec::with_capacity(paths.len());
            for path in paths {
                if cancelled.load(Ordering::Relaxed) {
                    results.resize(paths.len(), None);
                    break;
                }
                match embed(std::slice::from_ref(path)) {
                    Ok(mut single) => results.push(single.pop()),
                    Err(single_error) => {
                        results.push(None);
                        if !matches!(single_error, EmbedError::Input(_)) {
                            tracing::warn!(
                                %single_error,
                                "SigLIP retry stopped; skipping remaining batch items"
                            );
                            results.resize(paths.len(), None);
                            break;
                        }
                    }
                }
            }
            results
        }
    }
}

fn write_image_input(
    mut input: ArrayViewMut3<'_, f32>,
    thumbnail: &little_clip_core::ImageThumbnail,
) -> Result<(), &'static str> {
    let (width, height) = (thumbnail.width as usize, thumbnail.height as usize);
    let (pixels, remainder) = thumbnail.premultiplied_rgba.as_chunks::<4>();
    if width == 0
        || height == 0
        || !remainder.is_empty()
        || width.checked_mul(height) != Some(pixels.len())
    {
        return Err("Invalid SigLIP thumbnail dimensions or pixel data");
    }

    let target = SIGLIP_INPUT_SIZE as usize;
    for y in 0..target {
        let row = (y * height / target) * width;
        for x in 0..target {
            let [red, green, blue, alpha] = pixels[row + x * width / target];
            for (channel, pixel) in [red, green, blue].into_iter().enumerate() {
                let straight = (u32::from(pixel) * 255)
                    .checked_div(u32::from(alpha))
                    .unwrap_or(0)
                    .min(255);
                input[[channel, y, x]] = straight as f32 / PIXEL_SCALE - 1.0;
            }
        }
    }
    Ok(())
}

fn output_tensor<'a>(
    outputs: &'a SessionOutputs<'_>,
) -> Result<ndarray::ArrayViewD<'a, f32>, String> {
    outputs
        .get("pooler_output")
        .or_else(|| outputs.keys().next().and_then(|name| outputs.get(name)))
        .ok_or("SigLIP returned no output tensor")?
        .try_extract_array::<f32>()
        .map_err(|error| format!("Failed to extract output tensor: {error}"))
}

/// Extracts embeddings from a 2D `[B, D]` or 3D `[B, Tokens, D]` output tensor and normalizes them.
fn extract_normalized_embeddings(
    out_tensor: &ndarray::ArrayViewD<'_, f32>,
    batch_size: usize,
) -> Result<Vec<Vec<f32>>, String> {
    let shape = out_tensor.shape();
    let valid = match shape {
        [rows, dim] => *rows >= batch_size && *dim > 0,
        [rows, tokens, dim] => *rows >= batch_size && *tokens > 0 && *dim > 0,
        _ => false,
    };
    if !valid {
        return Err(format!(
            "Unexpected SigLIP output shape {shape:?} for batch size {batch_size}"
        ));
    }

    out_tensor
        .axis_iter(Axis(0))
        .take(batch_size)
        .map(|row| {
            let mut vector = match row.ndim() {
                1 => row.iter().copied().collect::<Vec<_>>(),
                _ => row
                    .mean_axis(Axis(0))
                    .ok_or("SigLIP returned no tokens")?
                    .iter()
                    .copied()
                    .collect(),
            };
            if vector.iter().any(|value| !value.is_finite()) {
                return Err("SigLIP returned non-finite embeddings".into());
            }
            normalize_l2(&mut vector);
            Ok(vector)
        })
        .collect()
}

/// Normalizes a floating-point slice to unit L2 length in-place.
///
/// If the vector norm is below an epsilon threshold, the slice is left unchanged.
pub fn normalize_l2(vec: &mut [f32]) {
    let norm_sq: f32 = vec.iter().map(|&x| x * x).sum();
    let norm = norm_sq.sqrt();
    if norm > MIN_NORM_EPSILON {
        let inv_norm = 1.0 / norm;
        for x in vec.iter_mut() {
            *x *= inv_norm;
        }
    }
}

/// Text feature extractor backed by a SigLIP 2 Giant ONNX model and tokenizer.
pub struct SiglipTextEmbedder {
    session: ModelSession,
    tokenizer: tokenizers::Tokenizer,
    revision: TextRevision,
}

type TextRevision = (Vec<u8>, Vec<u8>);

fn text_revision(model: &Path, tokenizer: &Path) -> Option<TextRevision> {
    Some((
        FileSource::capture(model).ok()?.revision_key(),
        FileSource::capture(tokenizer).ok()?.revision_key(),
    ))
}

fn cached_text_revision() -> Option<TextRevision> {
    let cache = models_cache_dir();
    text_revision(
        &cache.join(SIGLIP2_GIANT_TEXT_MODEL_NAME),
        &cache.join(SIGLIP2_GIANT_TOKENIZER_NAME),
    )
}

fn reuse_text_encoder<T>(
    cached: &mut Option<(TextRevision, T)>,
    revision: Option<TextRevision>,
    load: impl FnOnce() -> Result<(TextRevision, T), String>,
) -> Result<&mut (TextRevision, T), String> {
    if !cached
        .as_ref()
        .is_some_and(|(key, _)| revision.as_ref() == Some(key))
    {
        *cached = None;
        *cached = Some(load()?);
    }
    cached
        .as_mut()
        .ok_or_else(|| "Text encoder unavailable".into())
}

static TEXT_ENCODER_CACHE: Mutex<Option<(TextRevision, SiglipTextEmbedder)>> = Mutex::new(None);

/// Releases any cached SigLIP text encoder ONNX session when similarity mode retires.
pub fn clear_text_encoder_cache() {
    if let Ok(mut cached) = TEXT_ENCODER_CACHE.try_lock() {
        *cached = None;
    }
}

/// Reuses the serialized text worker's loaded session across concept searches.
pub fn embed_query(prompt: &str, cancelled: &AtomicBool) -> Result<Vec<f32>, String> {
    static REGISTER: std::sync::Once = std::sync::Once::new();
    REGISTER.call_once(|| little_clip_core::memory::register_cache(clear_text_encoder_cache));
    let mut cached = TEXT_ENCODER_CACHE
        .lock()
        .map_err(|_| "Text encoder cache unavailable")?;
    if cancelled.load(Ordering::Relaxed) {
        *cached = None;
        return Err("Search cancelled".into());
    }
    let (revision, encoder) = reuse_text_encoder(&mut cached, cached_text_revision(), || {
        let encoder = SiglipTextEmbedder::try_new(cancelled)?;
        Ok((encoder.revision.clone(), encoder))
    })?;
    if cancelled.load(Ordering::Relaxed) {
        *cached = None;
        return Err("Search cancelled".into());
    }
    let result = encoder.embed_text(prompt);
    if cached_text_revision().as_ref() != Some(revision) {
        *cached = None;
        return Err("SigLIP text encoder changed during search".into());
    }
    if cancelled.load(Ordering::Relaxed) || little_clip_core::memory::model_waiting() {
        *cached = None;
    }
    result
}

impl SiglipTextEmbedder {
    /// Attempts to load the SigLIP 2 Giant text encoder and tokenizer from local cache or downloads.
    ///
    /// # Errors
    ///
    /// Returns an error if the model or tokenizer cannot be loaded.
    pub fn try_new(cancelled: &AtomicBool) -> Result<Self, String> {
        let model_path =
            ensure_model_cancellable(SIGLIP2_GIANT_TEXT_MODEL_NAME, None, cancelled, |_, _| {})
                .map_err(|e| format!("Failed to ensure SigLIP 2 text model: {e}"))?;
        let tokenizer_path =
            ensure_model_cancellable(SIGLIP2_GIANT_TOKENIZER_NAME, None, cancelled, |_, _| {})
                .map_err(|e| format!("Failed to ensure SigLIP 2 tokenizer: {e}"))?;
        let revision = text_revision(&model_path, &tokenizer_path)
            .ok_or("Cannot identify SigLIP text model and tokenizer")?;

        let tokenizer = tokenizers::Tokenizer::from_file(&tokenizer_path)
            .map_err(|e| format!("Failed to load SigLIP 2 tokenizer: {e}"))?;

        let session = load_session_cancellable(&model_path, cancelled)
            .map_err(|e| format!("ORT SigLIP 2 text model load failed: {e}"))?;

        if text_revision(&model_path, &tokenizer_path).as_ref() != Some(&revision) {
            return Err("SigLIP text encoder changed while loading".into());
        }
        Ok(Self {
            session,
            tokenizer,
            revision,
        })
    }

    /// Encodes a text query (e.g. "cat", "nature") into a normalized 1536-d feature vector.
    ///
    /// # Errors
    ///
    /// Returns an error if the query text is empty, tokenization fails, or tensor execution fails.
    pub fn embed_text(&mut self, text: &str) -> Result<Vec<f32>, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("Empty search query".into());
        }

        let encoding = self
            .tokenizer
            .encode(text, true)
            .map_err(|e| format!("Tokenization failed: {e}"))?;

        let raw_ids: Vec<i64> = encoding.get_ids().iter().map(|&id| id as i64).collect();
        let seq_len = raw_ids.len().clamp(1, SIGLIP_MAX_SEQ_LEN);
        let mut input_arr = Array2::<i64>::zeros((1, seq_len));
        for (i, &id) in raw_ids.iter().take(seq_len).enumerate() {
            input_arr[[0, i]] = id;
        }

        let input_tensor = Tensor::from_array(input_arr)
            .map_err(|e| format!("ORT tensor conversion failed: {e}"))?;

        let has_mask = self
            .session
            .inputs()
            .iter()
            .any(|inp| inp.name() == "attention_mask");

        let outputs = if has_mask {
            let mask_arr = Array2::<i64>::ones((1, seq_len));
            let mask_tensor = Tensor::from_array(mask_arr)
                .map_err(|e| format!("ORT mask tensor conversion failed: {e}"))?;
            self.session
                .run(ort::inputs![input_tensor, mask_tensor])
                .map_err(|e| format!("SigLIP 2 text inference failed: {e}"))?
        } else {
            self.session
                .run(ort::inputs![input_tensor])
                .map_err(|e| format!("SigLIP 2 text inference failed: {e}"))?
        };

        let mut embeddings = extract_normalized_embeddings(&output_tensor(&outputs)?, 1)?;
        embeddings
            .pop()
            .ok_or_else(|| "Failed to extract text embedding".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeated_queries_reuse_the_same_text_session_until_either_asset_changes() {
        let key = (vec![1], vec![2]);
        let mut cache = None;
        let (_, encoder) = reuse_text_encoder(&mut cache, None, || Ok((key.clone(), 1))).unwrap();
        assert_eq!(*encoder, 1);
        let (_, encoder) = reuse_text_encoder(&mut cache, Some(key), || {
            panic!("Repeated queries must reuse the loaded session")
        })
        .unwrap();
        assert_eq!(*encoder, 1);

        let changed = (vec![1], vec![3]);
        let (_, encoder) =
            reuse_text_encoder(&mut cache, Some(changed.clone()), || Ok((changed, 2))).unwrap();
        assert_eq!(*encoder, 2);
    }

    #[test]
    fn rejects_invalid_thumbnails_and_preserves_premultiplied_color_conversion() {
        let mut batch = zero_pixel_batch(1);
        for (width, height, pixel_count) in [(0, 1, 0), (1, 0, 0), (2, 1, 7), (1, 1, 8)] {
            let thumbnail = little_clip_core::ImageThumbnail {
                width,
                height,
                premultiplied_rgba: vec![0; pixel_count],
            };
            assert!(write_image_input(batch.index_axis_mut(Axis(0), 0), &thumbnail).is_err());
        }
        let thumbnail = little_clip_core::ImageThumbnail {
            width: 1,
            height: 1,
            premultiplied_rgba: vec![128, 0, 0, 128],
        };
        write_image_input(batch.index_axis_mut(Axis(0), 0), &thumbnail).unwrap();
        assert_eq!(batch[[0, 0, 255, 255]], 1.0);
        assert_eq!(batch[[0, 1, 255, 255]], -1.0);
    }

    #[test]
    fn malformed_embedding_shapes_report_errors_without_indexing() {
        for shape in [
            &[1, 4][..],
            &[1, 3, 4],
            &[2, 0, 4],
            &[2, 0],
            &[2, 3, 0],
            &[2],
        ] {
            let tensor = ndarray::ArrayD::zeros(ndarray::IxDyn(shape));
            assert!(extract_normalized_embeddings(&tensor.view(), 2).is_err());
        }
        let tokens = ndarray::arr3(&[[[2.0, 0.0], [0.0, 2.0]], [[0.0, 4.0], [0.0, 2.0]]]);
        let normalized = extract_normalized_embeddings(&tokens.view().into_dyn(), 2).unwrap();
        assert_eq!(normalized[0], vec![std::f32::consts::FRAC_1_SQRT_2; 2]);
        assert_eq!(normalized[1], vec![0.0, 1.0]);
    }

    fn zero_pixel_batch(batch_size: usize) -> Array4<f32> {
        Array4::zeros((
            batch_size,
            3,
            SIGLIP_INPUT_SIZE as usize,
            SIGLIP_INPUT_SIZE as usize,
        ))
    }

    fn run_zero_batch(session: &mut ort::session::Session, batch_size: usize) {
        let input = Tensor::from_array(zero_pixel_batch(batch_size)).unwrap();
        let outputs = session.run(ort::inputs![input]).unwrap();
        assert_eq!(
            outputs[0].try_extract_array::<f32>().unwrap().shape()[0],
            batch_size
        );
    }

    #[test]
    fn failed_image_does_not_downgrade_other_batch_members() {
        let paths = [
            PathBuf::from("good"),
            PathBuf::from("bad"),
            PathBuf::from("good2"),
        ];
        let features = embed_with_isolation(&paths, &AtomicBool::new(false), |paths| {
            if paths.len() != 1 || paths[0] == *"bad" {
                return Err(EmbedError::Input("decode failure".into()));
            }
            Ok(vec![FeatureVector::Dense((vec![1.0]).into())])
        });
        assert!(features[0].is_some());
        assert!(features[1].is_none());
        assert!(features[2].is_some());
    }

    #[test]
    fn runtime_failure_aborts_isolation_without_matching_error_text() {
        let paths = [PathBuf::from("a"), PathBuf::from("b"), PathBuf::from("c")];
        let mut calls = 0usize;
        let features = embed_with_isolation(&paths, &AtomicBool::new(false), |_| {
            calls += 1;
            Err(EmbedError::Inference("provider stopped".into()))
        });
        assert_eq!(
            calls, 1,
            "Runtime failure must abort batch without retrying each item"
        );
        assert_eq!(features, vec![None, None, None]);
    }

    /// Requires the cached vision model and a working CUDA runtime. Unlike provider
    /// availability checks, the ORT trace proves that model kernels execute on CUDA.
    #[test]
    #[ignore = "requires cached SigLIP model and CUDA GPU"]
    fn vision_kernels_execute_on_cuda() {
        crate::onnx_runtime::ensure_model(SIGLIP2_GIANT_MODEL_NAME, None)
            .expect("ensure FP16 vision graph and weights");
        assert!(crate::onnx_runtime::is_model_cached(
            SIGLIP2_GIANT_MODEL_NAME
        ));
        crate::onnx_runtime::assert_cuda_execution(SIGLIP2_GIANT_MODEL_NAME, |session| {
            run_zero_batch(session, 1);
        });
    }

    /// Reports repeated CUDA inference timing for one externally selected safe batch size.
    /// Run as separate processes so each size and model starts from the same allocation baseline.
    #[test]
    #[ignore = "opt-in RTX benchmark; set SIGLIP_BENCH_MODEL=fp16|int8 and batch size 1..=32"]
    fn benchmark_siglip_cuda_batch_size() {
        const INT8_MODEL_NAME: &str = "siglip2-giant-vision.onnx";
        let (model_label, model_name, model_path) = match std::env::var("SIGLIP_BENCH_MODEL")
            .as_deref()
            .unwrap_or("fp16")
        {
            "fp16" => (
                "fp16",
                SIGLIP2_GIANT_MODEL_NAME,
                crate::onnx_runtime::ensure_model(SIGLIP2_GIANT_MODEL_NAME, None)
                    .expect("ensure FP16 vision graph and weights"),
            ),
            "int8" => {
                let path = crate::onnx_runtime::models_cache_dir().join(INT8_MODEL_NAME);
                assert!(path.is_file(), "cache the INT8 model at {}", path.display());
                ("int8", INT8_MODEL_NAME, path)
            }
            other => panic!("unsupported SIGLIP_BENCH_MODEL {other:?}; use fp16 or int8"),
        };
        let batch_size = std::env::var("SIGLIP_BENCH_BATCH_SIZE")
            .expect("set SIGLIP_BENCH_BATCH_SIZE to a value from 1 through 32")
            .parse::<usize>()
            .expect("batch size must be an integer");
        assert!(
            (1..=32).contains(&batch_size),
            "batch size exceeds benchmark ceiling"
        );
        // Verify CUDA on a profiled session, then measure a normal session so ORT
        // profiling overhead does not distort the throughput result.
        crate::onnx_runtime::assert_cuda_execution(model_name, |session| {
            run_zero_batch(session, 1);
        });
        let mut session = crate::onnx_runtime::load_session(&model_path).unwrap();
        let mut run = || run_zero_batch(&mut session, batch_size);
        for _ in 0..2 {
            run();
        }
        let mut timings = (0..5)
            .map(|_| {
                let start = std::time::Instant::now();
                run();
                start.elapsed().as_secs_f64()
            })
            .collect::<Vec<_>>();
        timings.sort_by(f64::total_cmp);
        let median = timings[timings.len() / 2];
        eprintln!(
            "SIGLIP_BENCH model={model_label} batch={batch_size} median_ms={:.2} images_per_second={:.2}",
            median * 1000.0,
            batch_size as f64 / median,
        );
    }

    #[test]
    #[ignore = "requires cached SigLIP encoders and cat/burger fixtures in SIMILARITY_SAMPLES_DIR"]
    fn test_siglip_multimodal_alignment() {
        let samples_dir = std::env::var_os("SIMILARITY_SAMPLES_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_default()
                    .join("Pictures/similarity-samples")
            });
        let cat_path = samples_dir.join("n02123394_Persian_cat.JPEG");
        let burger_path = samples_dir.join("n07697313_cheeseburger.JPEG");
        assert!(
            cat_path.is_file() && burger_path.is_file(),
            "Set SIMILARITY_SAMPLES_DIR to the cat/burger fixture directory"
        );
        let mut vision = SiglipEmbedder::try_new().expect("Initialize vision encoder");
        let vectors = vision
            .embed_batch(
                &[cat_path, burger_path],
                &|_| Ok(ReadCheck::default()),
                &AtomicBool::new(false),
            )
            .unwrap();
        let cat = vectors[0].to_vec();
        let burger = vectors[1].to_vec();
        drop(vision);
        let mut text =
            SiglipTextEmbedder::try_new(&AtomicBool::new(false)).expect("Initialize text encoder");
        let cat_text = text.embed_text("cat").unwrap();
        let food_text = text.embed_text("food").unwrap();
        let score = |a: &[f32], b: &[f32]| {
            assert_eq!(a.len(), b.len(), "Encoders must share a feature space");
            a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>()
        };
        assert!(
            score(&cat, &cat_text) > score(&cat, &food_text) + 0.05,
            "Cat must match 'cat' better than 'food'"
        );
        assert!(
            score(&burger, &food_text) > score(&burger, &cat_text) + 0.05,
            "Burger must match 'food' better than 'cat'"
        );
    }
}
