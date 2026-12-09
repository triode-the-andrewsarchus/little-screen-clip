//! Worker-owned persistent photo features, independent of the audio constellation DB.
//!
//! A hit requires byte-exact path, pinned source identity/revision, and encoder revision.
//! The encoder key includes preprocessing version and the cached model's identity, so
//! replacing a model invalidates embeddings even when its filename stays unchanged.
use std::{
    cell::Cell,
    os::unix::ffi::OsStrExt,
    path::Path,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};

use super::embedding::FeatureVector;
use crate::{
    file_source::FileSource,
    onnx_runtime::{SIGLIP2_GIANT_MODEL_DATA_NAME, SIGLIP2_GIANT_MODEL_NAME, models_cache_dir},
};

const VISION_DIMENSIONS: usize = 1536;
const DHASH_REVISION: &[u8] = b"dhash-v1";
const FALLBACK_REVISION_PREFIX: &[u8] = b"dhash-fallback-v1:";
const MAX_FEATURES: usize = 24_000;
const PRUNE_INTERVAL: usize = 128;

pub(super) fn model_revision() -> Option<Vec<u8>> {
    let source = FileSource::capture(&models_cache_dir().join(SIGLIP2_GIANT_MODEL_NAME)).ok()?;
    let mut revision = b"siglip2-giant-fp16-rgb256-normalized-v1".to_vec();
    revision.extend(source.revision_key());
    if let Ok(weights) =
        FileSource::capture(&models_cache_dir().join(SIGLIP2_GIANT_MODEL_DATA_NAME))
    {
        revision.extend(weights.revision_key());
    }
    Some(revision)
}

/// One connection per indexing worker. No cache access belongs on the UI thread.
pub(super) struct FeatureCache {
    connection: Connection,
    limit: usize,
    writes_since_prune: Cell<usize>,
}

#[derive(Debug, PartialEq)]
pub(super) struct CachedFeature {
    pub feature: FeatureVector,
    pub neural_fallback: bool,
}

fn fallback_revision(model: &[u8]) -> Vec<u8> {
    [FALLBACK_REVISION_PREFIX, model].concat()
}

impl FeatureCache {
    pub(super) fn open() -> Result<Self, String> {
        // models/ and photo-similarity.sqlite share the application's XDG cache root.
        Self::open_path(
            &models_cache_dir()
                .parent()
                .ok_or("Missing cache parent")?
                .join("photo-similarity.sqlite"),
        )
    }

    pub(super) fn open_path(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        Self::open_bounded(path, MAX_FEATURES).map_err(|error| error.to_string())
    }

    fn open_bounded(path: &Path, limit: usize) -> rusqlite::Result<Self> {
        let mut connection = Connection::open(path)?;
        connection.busy_timeout(Duration::from_secs(2))?;
        connection.execute_batch("PRAGMA journal_mode=WAL; PRAGMA synchronous=NORMAL;")?;
        let migration = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: u32 = migration.pragma_query_value(None, "user_version", |row| row.get(0))?;
        match version {
            0 => migration.execute_batch(
                "CREATE TABLE IF NOT EXISTS features (
                    path BLOB PRIMARY KEY NOT NULL,
                    source BLOB NOT NULL,
                    encoder BLOB NOT NULL,
                    vector BLOB NOT NULL
                 );
                 ALTER TABLE features ADD COLUMN last_used INTEGER NOT NULL DEFAULT 0;
                 CREATE INDEX feature_recency ON features(last_used);
                 PRAGMA user_version = 1;",
            )?,
            1 => {}
            _ => return Err(rusqlite::Error::InvalidQuery),
        }
        let evicted = prune(&migration, limit)?;
        migration.commit()?;
        // Reclaim the excess space from oversized caches created before eviction existed.
        if version == 0
            && evicted > 0
            && let Err(error) = connection.execute_batch("VACUUM;")
        {
            tracing::warn!(%error, "Cannot compact the migrated photo feature cache");
        }
        Ok(Self {
            connection,
            limit,
            writes_since_prune: Cell::new(0),
        })
    }

    /// Executes `f` inside a single SQLite transaction so batch read-hit `last_used`
    /// updates commit once instead of once per row.
    pub(super) fn with_batch<T>(&self, f: impl FnOnce() -> T) -> T {
        let begun = self.connection.execute_batch("BEGIN IMMEDIATE;").is_ok();
        let result = f();
        if begun {
            let _ = self.connection.execute_batch("COMMIT;");
        }
        result
    }

    pub(super) fn load(
        &self,
        path: &Path,
        source: &FileSource,
        model: Option<&[u8]>,
    ) -> Result<Option<CachedFeature>, String> {
        let encoder = model.unwrap_or(DHASH_REVISION);
        let fallback = model.map(fallback_revision);
        let hit: Option<(Vec<u8>, bool)> = self
            .connection
            .query_row(
                "UPDATE features SET last_used=?4
                 WHERE path=?1 AND source=?2 AND
                    (encoder=?3 OR encoder=?5 OR (?5 IS NULL AND instr(encoder, ?6)=1))
                 RETURNING vector, CASE WHEN encoder=?5 THEN 1 ELSE 0 END",
                params![
                    path.as_os_str().as_bytes(),
                    source.revision_key(),
                    encoder,
                    access_time(),
                    fallback,
                    FALLBACK_REVISION_PREFIX
                ],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        Ok(hit.and_then(|(bytes, neural_fallback)| {
            let feature = decode(&bytes, model.is_some() && !neural_fallback)?;
            Some(CachedFeature {
                feature,
                neural_fallback,
            })
        }))
    }

    pub(super) fn store(
        &self,
        path: &Path,
        source: &FileSource,
        model: Option<&[u8]>,
        feature: &FeatureVector,
    ) -> Result<(), String> {
        // Revalidate the requested name too: a symlink may have changed its target.
        if FileSource::capture(path)? != *source {
            return Err("Image changed during feature extraction".into());
        }
        let fallback = model.map(fallback_revision);
        let (encoder, bytes) = match feature {
            FeatureVector::DHash(hash) => (
                fallback.as_deref().unwrap_or(DHASH_REVISION),
                hash.to_le_bytes().to_vec(),
            ),
            FeatureVector::Dense(values) => {
                let encoder = model.ok_or("Missing neural model revision")?;
                let bytes: Vec<u8> = values
                    .iter()
                    .flat_map(|value| value.to_le_bytes())
                    .collect();
                if decode(&bytes, true).is_none() {
                    return Err("Invalid neural feature vector".into());
                }
                (encoder, bytes)
            }
        };
        self.connection
            .execute(
                "INSERT OR REPLACE INTO features(path,source,encoder,vector,last_used)
                 VALUES(?1,?2,?3,?4,?5)",
                params![
                    path.as_os_str().as_bytes(),
                    source.revision_key(),
                    encoder,
                    bytes,
                    access_time(),
                ],
            )
            .map_err(|e| e.to_string())?;
        let written = self.writes_since_prune.get().saturating_add(1);
        self.writes_since_prune.set(written);
        if written >= PRUNE_INTERVAL.min(self.limit.max(1)) {
            prune(&self.connection, self.limit).map_err(|error| error.to_string())?;
            self.writes_since_prune.set(0);
        }
        Ok(())
    }
}

fn access_time() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |age| age.as_micros().min(i64::MAX as u128) as i64)
}

fn prune(connection: &Connection, limit: usize) -> rusqlite::Result<usize> {
    // Count at most once per write batch. Reclaimed pages are reused by later inserts.
    connection.execute(
        "DELETE FROM features WHERE rowid IN (
            SELECT rowid FROM features ORDER BY last_used, rowid
            LIMIT max(0, (SELECT count(*) FROM features) - ?1)
         )",
        [limit],
    )
}

fn decode(bytes: &[u8], neural: bool) -> Option<FeatureVector> {
    if !neural {
        return Some(FeatureVector::DHash(u64::from_le_bytes(
            bytes.try_into().ok()?,
        )));
    }
    if bytes.len() != VISION_DIMENSIONS * 4 {
        return None;
    }
    let values: Vec<f32> = bytes
        .as_chunks::<4>()
        .0
        .iter()
        .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .collect();
    let norm: f32 = values.iter().map(|v| v * v).sum();
    (values.iter().all(|v| v.is_finite()) && (norm - 1.0).abs() < 0.01)
        .then_some(FeatureVector::Dense((values).into()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{ffi::OsString, os::unix::ffi::OsStringExt};

    fn vector() -> FeatureVector {
        let mut values = vec![0.0; VISION_DIMENSIONS];
        values[0] = 1.0;
        FeatureVector::Dense((values).into())
    }

    #[test]
    fn legacy_cache_is_migrated_and_pruned_and_read_hits_affect_eviction() {
        let folder = tempfile::tempdir().unwrap();
        let path = |name| folder.path().join(name);
        let files = [
            "first.png",
            "second.png",
            "third.png",
            "fourth.png",
            "fifth.png",
        ];
        for name in files {
            std::fs::write(path(name), b"fixture").unwrap();
        }
        let source = |name| FileSource::capture(&path(name)).unwrap();
        let db = path("photos.sqlite");
        let legacy = Connection::open(&db).unwrap();
        legacy
            .execute_batch(
                "CREATE TABLE features (path BLOB PRIMARY KEY NOT NULL, source BLOB NOT NULL,
             encoder BLOB NOT NULL, vector BLOB NOT NULL);",
            )
            .unwrap();
        for name in &files[..3] {
            legacy
                .execute(
                    "INSERT INTO features(path,source,encoder,vector) VALUES(?1,?2,?3,?4)",
                    params![
                        path(name).as_os_str().as_bytes(),
                        source(name).revision_key(),
                        DHASH_REVISION,
                        42u64.to_le_bytes()
                    ],
                )
                .unwrap();
        }
        drop(legacy);
        let cache = FeatureCache::open_bounded(&db, 2).unwrap();
        let load = |name| {
            cache
                .load(&path(name), &source(name), None)
                .unwrap()
                .map(|hit| hit.feature)
        };
        assert_eq!(load(files[0]), None);
        assert_eq!(load(files[1]), Some(FeatureVector::DHash(42)));
        assert!(load(files[2]).is_some());
        for name in &files[3..] {
            cache
                .store(&path(name), &source(name), None, &FeatureVector::DHash(43))
                .unwrap();
            if *name == files[3] {
                assert_eq!(load(files[1]), Some(FeatureVector::DHash(42)));
            }
        }
        assert_eq!(load(files[1]), Some(FeatureVector::DHash(42)));
        assert_eq!(load(files[2]), None);
        assert_eq!(load(files[3]), None);
        assert_eq!(load(files[4]), Some(FeatureVector::DHash(43)));
    }

    #[test]
    fn reopening_preserves_features_and_byte_exact_paths() {
        let directory = tempfile::tempdir().unwrap();
        let db = directory.path().join("photos.sqlite");
        let path = directory
            .path()
            .join(OsString::from_vec(b"image-\xff.png".to_vec()));
        std::fs::write(&path, b"fixture").unwrap();
        let source = FileSource::capture(&path).unwrap();
        let cache = FeatureCache::open_path(&db).unwrap();
        cache
            .store(&path, &source, Some(b"model-v1"), &vector())
            .unwrap();
        drop(cache);
        let cache = FeatureCache::open_path(&db).unwrap();
        assert_eq!(
            cache
                .load(&path, &source, Some(b"model-v1"))
                .unwrap()
                .map(|hit| hit.feature),
            Some(vector())
        );
        assert_eq!(cache.load(&path, &source, Some(b"model-v2")).unwrap(), None);
        assert_eq!(cache.load(&path, &source, None).unwrap(), None);
        let other = directory
            .path()
            .join(OsString::from_vec(b"image-\xfe.png".to_vec()));
        std::fs::write(&other, b"fixture").unwrap();
        assert_eq!(
            cache.load(&other, &source, Some(b"model-v1")).unwrap(),
            None
        );
    }

    #[test]
    fn changed_source_is_neither_reused_nor_published() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("image.png");
        std::fs::write(&path, b"before").unwrap();
        let source = FileSource::capture(&path).unwrap();
        let cache = FeatureCache::open_path(&directory.path().join("photos.sqlite")).unwrap();
        cache
            .store(&path, &source, None, &FeatureVector::DHash(42))
            .unwrap();
        std::fs::write(&path, b"after edit").unwrap();
        let changed = FileSource::capture(&path).unwrap();
        assert_eq!(cache.load(&path, &changed, None).unwrap(), None);
        assert!(
            cache
                .store(&path, &source, None, &FeatureVector::DHash(43))
                .is_err()
        );
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, b"before").unwrap();
        assert_eq!(
            cache
                .load(&path, &FileSource::capture(&path).unwrap(), None)
                .unwrap(),
            None
        );
    }

    #[test]
    fn a_perceptual_fallback_only_suppresses_retries_for_its_attempted_model() {
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("image.png");
        std::fs::write(&path, b"fixture").unwrap();
        let source = FileSource::capture(&path).unwrap();
        let db = folder.path().join("photos.sqlite");
        let cache = FeatureCache::open_path(&db).unwrap();
        let hash = FeatureVector::DHash(42);
        cache.store(&path, &source, None, &hash).unwrap();
        assert!(cache.load(&path, &source, Some(b"old")).unwrap().is_none());
        cache.store(&path, &source, Some(b"old"), &hash).unwrap();
        drop(cache);

        let cache = FeatureCache::open_path(&db).unwrap();
        let cached = cache.load(&path, &source, Some(b"old")).unwrap().unwrap();
        assert_eq!(cached.feature, hash);
        assert!(cached.neural_fallback);
        assert!(cache.load(&path, &source, Some(b"new")).unwrap().is_none());
        let hash_available_without_model = cache.load(&path, &source, None).unwrap().unwrap();
        assert_eq!(hash_available_without_model.feature, hash);
        assert!(!hash_available_without_model.neural_fallback);
    }

    #[test]
    fn malformed_vectors_are_cache_misses() {
        assert!(decode(&[0; 7], false).is_none());
        assert!(decode(&[0; 4], true).is_none());
        assert!(decode(&vec![0; VISION_DIMENSIONS * 4], true).is_none());
        let mut bad = vec![0.0; VISION_DIMENSIONS];
        bad[0] = f32::NAN;
        let bytes: Vec<u8> = bad.iter().flat_map(|v| v.to_le_bytes()).collect();
        assert!(decode(&bytes, true).is_none());
        assert_eq!(
            decode(&42u64.to_le_bytes(), false),
            Some(FeatureVector::DHash(42))
        );
    }
}
