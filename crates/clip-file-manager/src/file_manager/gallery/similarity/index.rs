//! Incremental worker-side indexing: disk hits never initialize the neural model.
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::SyncSender,
    },
};

use super::{
    cache::{FeatureCache, model_revision},
    dhash::compute_dhash_from_path,
    embedding::FeatureVector,
    siglip::{SIGLIP_BATCH_SIZE, SiglipEmbedder},
};
use crate::{
    file_manager::{filesystem::check_revision, search::PreviewContext},
    file_source::FileSource,
};

#[derive(Debug, PartialEq)]
pub(super) struct IndexedFeature {
    pub path: PathBuf,
    pub revision: u64,
    pub feature: Option<FeatureVector>,
    pub model: Option<Arc<[u8]>>,
}

pub(super) type Batch = Vec<IndexedFeature>;

pub(super) fn index_images(
    entries: Vec<(PathBuf, u64)>,
    context: &PreviewContext,
    cancelled: &AtomicBool,
    output: SyncSender<Batch>,
) {
    let cache = FeatureCache::open().map_err(|error| {
        tracing::warn!(%error, "Photo embedding cache unavailable; indexing without persistence");
    }).ok();
    index_with_cache(entries, context, cancelled, output, cache, || {
        SiglipEmbedder::try_new_cancellable(cancelled)
            .map_err(|error| {
                tracing::warn!(%error, "SigLIP initialization failed; using perceptual hashes");
            })
            .ok()
    });
}

fn index_with_cache(
    entries: Vec<(PathBuf, u64)>,
    context: &PreviewContext,
    cancelled: &AtomicBool,
    output: SyncSender<Batch>,
    cache: Option<FeatureCache>,
    mut initialize: impl FnMut() -> Option<SiglipEmbedder>,
) {
    let mut encoder: Option<Arc<[u8]>> = model_revision().map(Arc::from);
    // The outer Option records whether initialization was attempted, including failure.
    let mut embedder: Option<Option<SiglipEmbedder>> = None;
    for chunk in entries.chunks(SIGLIP_BATCH_SIZE) {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let (mut results, missing) = match cache.as_ref() {
            Some(c) => c.with_batch(|| {
                cached_features(chunk, Some(c), encoder.as_ref(), context, cancelled)
            }),
            None => cached_features(chunk, None, encoder.as_ref(), context, cancelled),
        };
        if cancelled.load(Ordering::Relaxed) {
            return;
        }
        // Publish persistent hits before any potentially expensive initialization.
        if !results.is_empty() && output.send(std::mem::take(&mut results)).is_err() {
            return;
        }
        if missing.is_empty() {
            continue;
        }
        yield_to_waiting_model(&mut embedder, cancelled);
        if cancelled.load(Ordering::Relaxed) {
            return;
        }
        let neural = embedder.get_or_insert_with(|| {
            let result = initialize();
            // Model download may have completed during initialization.
            if let Some(model) = &result {
                encoder = Some(Arc::from(model.encoder_revision.as_slice()));
            }
            result
        });
        if cancelled.load(Ordering::Relaxed) {
            return;
        }
        let paths: Vec<PathBuf> = missing.iter().map(|(path, _, _)| (*path).clone()).collect();
        let features = neural.as_mut().map(|model| {
            model.embed_resilient(&paths, &|path| context.index_check(path), cancelled)
        });
        results = complete_batch(
            missing,
            features,
            cache.as_ref(),
            encoder.as_ref(),
            context,
            cancelled,
        );
        if cancelled.load(Ordering::Relaxed) {
            return;
        }
        if !results.is_empty() && output.send(results).is_err() {
            return;
        }
    }
}

fn yield_to_waiting_model(embedder: &mut Option<Option<SiglipEmbedder>>, cancelled: &AtomicBool) {
    // Yield only between batches. The next uncached batch can reload the
    // encoder after the waiting query has acquired its reservation.
    if matches!(*embedder, Some(Some(_))) && little_clip_core::memory::model_waiting() {
        *embedder = None;
        while little_clip_core::memory::model_waiting() {
            if cancelled.load(Ordering::Relaxed) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
    }
}

type PendingFeature = (PathBuf, u64, FileSource);

fn cached_features(
    entries: &[(PathBuf, u64)],
    cache: Option<&FeatureCache>,
    encoder: Option<&Arc<[u8]>>,
    context: &PreviewContext,
    cancelled: &AtomicBool,
) -> (Batch, Vec<PendingFeature>) {
    let mut results = Vec::new();
    let mut missing = Vec::new();
    for (path, revision) in entries {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let Ok(check) = context.index_check(path) else {
            continue;
        };
        let Ok((source, cached)) = check.read(cancelled, || {
            let source = FileSource::capture(path)?;
            check_revision(path, *revision)?;
            let cached = cache.and_then(|cache| {
                cache
                    .load(path, &source, encoder.map(AsRef::as_ref))
                    .unwrap_or_else(|error| {
                        tracing::warn!(%error, "Cannot read photo embedding cache");
                        None
                    })
            });
            if cached.is_some() && FileSource::capture(path)? != source {
                return Err("Photo changed while loading its cached feature".into());
            }
            Ok((source, cached))
        }) else {
            continue;
        };
        if let Some(cached) = cached {
            let model = (cached.neural_fallback
                || matches!(&cached.feature, FeatureVector::Dense(_)))
            .then(|| encoder.cloned())
            .flatten();
            results.push(IndexedFeature {
                path: path.clone(),
                revision: *revision,
                feature: Some(cached.feature),
                model,
            });
        } else {
            missing.push((path.clone(), *revision, source));
        }
    }
    (results, missing)
}

fn complete_batch(
    missing: Vec<PendingFeature>,
    features: Option<Vec<Option<FeatureVector>>>,
    cache: Option<&FeatureCache>,
    encoder: Option<&Arc<[u8]>>,
    context: &PreviewContext,
    cancelled: &AtomicBool,
) -> Batch {
    let mut results = Vec::new();
    let model = if features.is_some() {
        if model_revision().as_deref() != encoder.map(AsRef::as_ref) {
            return results;
        }
        encoder.cloned()
    } else {
        None
    };
    for (index, (path, revision, source)) in missing.into_iter().enumerate() {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        let Ok(check) = context.index_check(&path) else {
            continue;
        };
        let Ok(feature) = check.read(cancelled, || {
            check_revision(&path, revision)?;
            let feature = features
                .as_ref()
                .and_then(|features| features.get(index))
                .cloned()
                .flatten()
                .or_else(|| compute_dhash_from_path(&path, cancelled).map(FeatureVector::DHash));
            if FileSource::capture(&path)? != source {
                return Err("Photo changed while building its feature".into());
            }
            Ok(feature)
        }) else {
            continue;
        };
        if let (Some(cache), Some(feature)) = (cache, &feature)
            && let Err(error) = cache.store(&path, &source, model.as_deref(), feature)
        {
            tracing::warn!(%error, "Cannot persist photo embedding");
        }
        if feature.is_some() || model.is_some() {
            results.push(IndexedFeature {
                path,
                revision,
                feature,
                model: model.clone(),
            });
        }
    }
    results
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn search_context_rejects_unpublished_sources_before_cache_or_model_use() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("image.png");
        std::fs::write(&path, b"fixture").unwrap();
        let cancel = AtomicBool::new(false);
        let entry = crate::file_manager::filesystem::read_directory(folder.path(), &cancel)
            .unwrap()
            .entries
            .remove(0);
        let cache = FeatureCache::open_path(&folder.path().join("photos.sqlite")).unwrap();
        assert!(
            cache
                .store(
                    &path,
                    &FileSource::capture(&path).unwrap(),
                    None,
                    &FeatureVector::DHash(10)
                )
                .is_ok()
        );
        let (tx, rx) = mpsc::sync_channel(8);
        index_with_cache(
            vec![(path, entry.revision)],
            &PreviewContext::empty_results(),
            &cancel,
            tx,
            Some(cache),
            || panic!("Unpublished search photo must not initialize inference"),
        );
        assert!(rx.into_iter().next().is_none());
    }

    #[test]
    fn restart_loads_cached_features_without_initializing_inference() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.png");
        std::fs::write(&path, b"fixture").unwrap();
        let entry = crate::file_manager::filesystem::read_entry(
            std::fs::read_dir(directory.path())
                .unwrap()
                .next()
                .unwrap()
                .unwrap(),
            true,
        );
        let database = directory.path().join("photos.sqlite");
        let source = FileSource::capture(&path).unwrap();
        let encoder = model_revision();
        let feature = if encoder.is_some() {
            let mut values = vec![0.0; 1536];
            values[0] = 1.0;
            FeatureVector::Dense((values).into())
        } else {
            FeatureVector::DHash(123)
        };
        let cache = FeatureCache::open_path(&database).unwrap();
        cache
            .store(&path, &source, encoder.as_deref(), &feature)
            .unwrap();
        drop(cache);
        let (tx, rx) = mpsc::sync_channel(8);
        index_with_cache(
            vec![(path.clone(), entry.revision)],
            &PreviewContext::default(),
            &AtomicBool::new(false),
            tx,
            Some(FeatureCache::open_path(&database).unwrap()),
            || panic!("A fully cached restart must not initialize inference"),
        );
        assert_eq!(
            rx.into_iter().flatten().collect::<Vec<_>>(),
            vec![IndexedFeature {
                path,
                revision: entry.revision,
                feature: Some(feature),
                model: encoder.map(Arc::from),
            }]
        );
    }

    #[test]
    fn cancelled_index_does_not_initialize_inference_or_publish() {
        let (tx, rx) = mpsc::sync_channel(8);
        index_with_cache(
            vec![(PathBuf::from("unused"), 0)],
            &PreviewContext::default(),
            &AtomicBool::new(true),
            tx,
            None,
            || panic!("Cancelled indexing must not initialize inference"),
        );
        assert!(rx.into_iter().next().is_none());
    }
    #[test]
    fn drive_no_index_policy_rejects_cache_hits_and_changes_during_initialization() {
        use crate::file_manager::tests::{with_drive_policy, write_drive_policy};
        with_drive_policy(|root| {
            let path = root.join("image.png");
            image::RgbaImage::from_pixel(4, 4, image::Rgba([12, 34, 56, 255]))
                .save(&path)
                .unwrap();
            let entry = crate::file_manager::filesystem::read_entry(
                std::fs::read_dir(root)
                    .unwrap()
                    .find_map(|entry| {
                        let entry = entry.unwrap();
                        (entry.path() == path).then_some(entry)
                    })
                    .unwrap(),
                true,
            );
            let source = FileSource::capture(&path).unwrap();
            let encoder = model_revision();
            let local_cache = tempfile::tempdir().unwrap();
            let cache =
                FeatureCache::open_path(&local_cache.path().join("features.sqlite")).unwrap();
            let feature = if encoder.is_some() {
                let mut values = vec![0.0; 1536];
                values[0] = 1.0;
                FeatureVector::Dense(values.into())
            } else {
                FeatureVector::DHash(123)
            };
            cache
                .store(&path, &source, encoder.as_deref(), &feature)
                .unwrap();
            let run = |cache, initialize: &mut dyn FnMut() -> Option<SiglipEmbedder>| {
                let (tx, rx) = mpsc::sync_channel(8);
                index_with_cache(
                    vec![(path.clone(), entry.revision)],
                    &PreviewContext::default(),
                    &AtomicBool::new(false),
                    tx,
                    cache,
                    initialize,
                );
                rx.into_iter().flatten().count()
            };
            write_drive_policy(vec![path.clone()]);
            assert_eq!(
                run(Some(cache), &mut || panic!(
                    "Excluded cached files must not initialize inference"
                )),
                0
            );
            write_drive_policy(vec![]);
            assert_eq!(
                run(None, &mut || None),
                1,
                "The admitted fixture must actually decode and produce a feature"
            );
            // A long model initialization must not grandfather its earlier admission.
            assert_eq!(
                run(None, &mut || {
                    write_drive_policy(vec![path.clone()]);
                    None
                }),
                0
            );
            // Already-computed neural features must also be dropped before persistence.
            let cache = FeatureCache::open_path(&local_cache.path().join("late.sqlite")).unwrap();
            assert!(
                complete_batch(
                    vec![(path.clone(), entry.revision, source.clone())],
                    Some(vec![Some(feature)]),
                    Some(&cache),
                    encoder.as_deref().map(Arc::from).as_ref(),
                    &PreviewContext::default(),
                    &AtomicBool::new(false)
                )
                .is_empty()
            );
            assert!(
                cache
                    .load(&path, &source, encoder.as_deref())
                    .unwrap()
                    .is_none()
            );
        });
    }
}
