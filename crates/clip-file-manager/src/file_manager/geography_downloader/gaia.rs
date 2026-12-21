use super::{AssetDirectory, begin_download, free_space, read_url, require_space};
use crate::file_manager::download_batch::AdaptiveBatch;
use clip_geography::sky::gaia::{self, Source, Tile};
use std::{
    ffi::OsStr,
    path::Path,
    sync::atomic::{AtomicBool, AtomicUsize, Ordering},
    time::Instant,
};

pub(in crate::file_manager) fn read_tap_table(
    query: &str,
    limit: usize,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, String> {
    tap(query, limit, cancel, None)
}

fn tap(
    query: &str,
    limit: usize,
    cancel: &AtomicBool,
    rows: Option<usize>,
) -> Result<Vec<u8>, String> {
    let mut url = url::Url::parse("https://gea.esac.esa.int/tap-server/tap/sync")
        .map_err(|error| error.to_string())?;
    url.query_pairs_mut().extend_pairs([
        ("REQUEST", "doQuery"),
        ("LANG", "ADQL"),
        ("FORMAT", "csv"),
    ]);
    if let Some(rows) = rows {
        url.query_pairs_mut()
            .append_pair("MAXREC", &rows.to_string());
    }
    url.query_pairs_mut().append_pair("QUERY", query);
    read_url(url.as_str(), &["--compressed".into()], limit, cancel)
}

#[derive(Default)]
pub(in crate::file_manager) struct Progress {
    done: AtomicUsize,
    requesting: AtomicUsize,
    milli_tiles_per_second: AtomicUsize,
}

impl Progress {
    pub(in crate::file_manager) fn snapshot(&self) -> (usize, usize, f64) {
        (
            self.done.load(Ordering::Relaxed),
            self.requesting.load(Ordering::Relaxed),
            self.milli_tiles_per_second.load(Ordering::Relaxed) as f64 / 1000.,
        )
    }
}

pub(in crate::file_manager) fn download_tiles(
    path: &Path,
    tiles: &[Tile],
    budget: u64,
    cancel: &AtomicBool,
    progress: &Progress,
) -> Result<usize, String> {
    let (root, _owner) = begin_download(path)?;
    let directory = AssetDirectory::create(&root.path().join(gaia::DIRECTORY))
        .map_err(|error| error.to_string())?;
    let missing = missing_tiles(&root, &directory, tiles, cancel, progress)?;
    let mut remaining = budget;
    transfer_tiles(
        &missing,
        cancel,
        progress,
        |batch| query_tiles(batch, cancel),
        |tile, sources| {
            let packed = gaia::pack(sources)?;
            require_space(remaining.min(free_space(&directory)?), packed.len() as u64)?;
            check_cancel(cancel)?;
            directory
                .write(OsStr::new(&tile.file()), &packed)
                .map_err(|error| error.to_string())?;
            remaining -= packed.len() as u64;
            Ok(())
        },
    )
}

// A single directory listing avoids up to 196,608 missing-file probes on
// a remote mount. A filename alone is never evidence of a completed tile.
fn missing_tiles(
    root: &AssetDirectory,
    directory: &AssetDirectory,
    tiles: &[Tile],
    cancel: &AtomicBool,
    progress: &Progress,
) -> Result<Vec<Tile>, String> {
    progress.done.store(0, Ordering::Relaxed);
    let path = root.path();
    let mut cached = std::collections::HashSet::new();
    let mut validate = |tile: Tile| {
        if gaia::load(&path, tile).is_ok() {
            cached.insert(tile);
            progress.done.fetch_add(1, Ordering::Relaxed);
        }
    };
    if tiles.len() <= 256 {
        for &tile in tiles {
            check_cancel(cancel)?;
            validate(tile);
        }
    } else {
        let mut requested = std::collections::HashMap::with_capacity(tiles.len());
        for &tile in tiles {
            check_cancel(cancel)?;
            requested.insert(tile.file(), tile);
        }
        for entry in std::fs::read_dir(directory.path()).map_err(|e| e.to_string())? {
            check_cancel(cancel)?;
            let name = entry.map_err(|e| e.to_string())?.file_name();
            if let Some(tile) = name.to_str().and_then(|key| requested.remove(key)) {
                validate(tile);
            }
        }
    }
    Ok(tiles
        .iter()
        .copied()
        .filter(|t| !cached.contains(t))
        .collect())
}

// Revisit isolated overloaded queries after the rest of the queue. Keep
// disk failures separate: they never justify another network request.
fn transfer_tiles(
    tiles: &[Tile],
    cancel: &AtomicBool,
    progress: &Progress,
    mut fetch: impl FnMut(&[Tile]) -> Result<Option<Vec<Vec<Source>>>, String>,
    mut save: impl FnMut(Tile, &[Source]) -> Result<(), String>,
) -> Result<usize, String> {
    let mut pending = Vec::new();
    let mut failures = 0;
    let mut batch = AdaptiveBatch::new(8, 64);
    for pass in 0..2 {
        let retry = std::mem::take(&mut pending);
        let mut queue = if pass == 0 { tiles } else { &retry };
        while !queue.is_empty() {
            check_cancel(cancel)?;
            let candidates = &queue[..batch.next().min(queue.len())];
            let group = candidates
                .chunk_by(|a, b| a.followed_by(*b))
                .next()
                .unwrap();
            let count = group.len();
            progress.requesting.store(count, Ordering::Relaxed);
            let start = Instant::now();
            let response = fetch(group);
            let elapsed = start.elapsed();
            check_cancel(cancel)?;
            match response {
                Ok(Some(rows)) => {
                    if rows.len() != count {
                        return Err("Incomplete Gaia batch".into());
                    }
                    failures = 0;
                    batch.completed(count, elapsed);
                    let rate = count as f64 / elapsed.as_secs_f64().max(0.000001);
                    progress
                        .milli_tiles_per_second
                        .store((rate * 1000.) as usize, Ordering::Relaxed);
                    for (&tile, sources) in group.iter().zip(rows) {
                        check_cancel(cancel)?;
                        save(tile, &sources)?;
                        progress.done.fetch_add(1, Ordering::Relaxed);
                    }
                }
                Ok(None) if count > 1 => {
                    batch.back_off(count);
                    continue;
                }
                Ok(None) => {
                    return Err(format!("Gaia {} exceeds its source limit", group[0].file()));
                }
                Err(reason) => {
                    failures += 1;
                    if pass == 1 || failures >= 3 || !transient(&reason) {
                        let done = progress.done.load(Ordering::Relaxed);
                        return Err(format!(
                            "Gaia {} after {done} tiles. {reason}. Resume to reuse completed tiles.",
                            group[0].file()
                        ));
                    }
                    batch.back_off(count);
                    pending.extend_from_slice(group);
                }
            }
            queue = &queue[count..];
        }
    }
    Ok(progress.done.load(Ordering::Relaxed))
}

// curl --fail reports the HTTP status on stderr. Do not retry invalid
// catalogs, permission failures, cancellation or exhausted disk budgets.
fn transient(error: &str) -> bool {
    (error.contains("curl: (22)")
        && matches!(
            error.split_whitespace().last(),
            Some("408" | "429" | "500" | "502" | "503" | "504")
        ))
        || ["(6)", "(7)", "(18)", "(28)", "(52)", "(55)", "(56)"]
            .iter()
            .any(|code| error.contains(&format!("curl: {code}")))
}

fn retry_query<T>(
    cancel: &AtomicBool,
    mut fetch: impl FnMut() -> Result<T, String>,
) -> Result<T, String> {
    for delay in [2, 8, 30] {
        check_cancel(cancel)?;
        match fetch() {
            Err(error) if transient(&error) => {}
            result => return result,
        }
        for _ in 0..delay * 10 {
            check_cancel(cancel)?;
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    }
    check_cancel(cancel)?;
    fetch()
}

fn query_tiles(tiles: &[Tile], cancel: &AtomicBool) -> Result<Option<Vec<Vec<Source>>>, String> {
    let columns =
        "source_id,ra,dec,phot_g_mean_mag,bp_rp,parallax,parallax_error,pmra,pmdec,has_xp_sampled";
    let sql = format!(
        "SELECT TOP {} {columns} FROM gaiadr3.gaia_source AS g WHERE {} AND NOT EXISTS (SELECT 1 FROM gaiadr3.hipparcos2_best_neighbour AS h WHERE h.source_id=g.source_id)",
        gaia::MAX_ROWS + 1,
        tiles[0].filter_through(*tiles.last().unwrap()),
    );
    // Size-related failures benefit from a smaller request immediately.
    // Retain the usual retry delays for rate limits and archive outages.
    let response = retry_query(cancel, || {
        match tap(&sql, 32_000_000, cancel, Some(gaia::MAX_ROWS + 1)) {
            Err(error)
                if tiles.len() > 1
                    && (error.contains("curl: (28)")
                        || error.ends_with(" 504")
                        || error.contains("exceeds its limit")) =>
            {
                Ok(None)
            }
            result => result.map(Some),
        }
    })?;
    match response {
        Some(bytes) => gaia::parse_batch(&bytes, tiles),
        None => Ok(None),
    }
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), String> {
    if cancel.load(Ordering::Relaxed) {
        Err("Gaia download cancelled".into())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overload_can_be_cancelled_and_invalid_data_is_not_retried() {
        assert!(transient(
            "Map metadata: curl: (22) The requested URL returned error: 503"
        ));
        assert!(transient("curl: (28) timeout"));
        assert!(!transient(
            "curl: (22) The requested URL returned error: 403"
        ));
        let cancel = AtomicBool::new(false);
        let result = retry_query::<()>(&cancel, || {
            cancel.store(true, Ordering::Relaxed);
            Err("curl: (22) HTTP 503".into())
        });
        assert_eq!(result.unwrap_err(), "Gaia download cancelled");
    }

    #[test]
    fn isolated_overload_is_deferred_but_sustained_outages_stop() {
        let tiles: Vec<_> = (1844..1852)
            .step_by(2)
            .map(|i| Tile::new(Tile::BRIGHT, i).unwrap())
            .collect();
        let cancel = AtomicBool::new(false);
        let progress = Progress::default();
        let mut order = Vec::new();
        let result = transfer_tiles(
            &tiles,
            &cancel,
            &progress,
            |tile| {
                order.push(tile[0]);
                if order.len() == 1 {
                    Err("curl: (22) HTTP 503".into())
                } else {
                    Ok(Some(vec![vec![]]))
                }
            },
            |_, _| Ok(()),
        );
        assert_eq!(result.unwrap(), tiles.len());
        assert_eq!(&order[..4], tiles.as_slice());
        assert_eq!(order.last(), tiles.first());
        assert_eq!(progress.done.load(Ordering::Relaxed), tiles.len());
        let err = transfer_tiles(
            &tiles,
            &cancel,
            &progress,
            |_| Err("curl: (22) HTTP 503".into()),
            |_, _| Ok(()),
        )
        .unwrap_err();
        assert!(err.contains("5-1848.zst"));
        assert!(!transient("Disk budget exhausted 503"));
    }

    #[test]
    fn oversized_groups_split_without_repeating_tiles_or_crossing_bands() {
        let mut tiles: Vec<_> = (1..=8)
            .map(|i| Tile::new(Tile::BRIGHT, i).unwrap())
            .collect();
        tiles.push(Tile::new(Tile::BRIGHT, 10).unwrap());
        tiles.push(Tile::new(Tile::DEEP, 11).unwrap());
        let mut requested = Vec::new();
        let mut installed = Vec::new();
        let progress = Progress::default();
        let result = transfer_tiles(
            &tiles,
            &AtomicBool::new(false),
            &progress,
            |group| {
                assert!(group.windows(2).all(|pair| pair[0].followed_by(pair[1])));
                requested.push(group.len());
                Ok((group.len() <= 2).then(|| vec![vec![]; group.len()]))
            },
            |tile, _| {
                installed.push(tile);
                Ok(())
            },
        )
        .unwrap();
        assert_eq!(&requested[..3], &[8, 4, 2]);
        assert_eq!(result, tiles.len());
        assert_eq!(installed, tiles);
        assert!(progress.snapshot().2 > 0.);
    }

    #[test]
    fn cancelled_install_counts_only_committed_tiles() {
        let tiles = [12, 13, 14].map(|i| Tile::new(Tile::DEEP, i).unwrap());
        let progress = Progress::default();
        let cancel = AtomicBool::new(false);
        let result = transfer_tiles(
            &tiles,
            &cancel,
            &progress,
            |group| Ok(Some(vec![vec![]; group.len()])),
            |tile, _| {
                assert_eq!(tile, tiles[0]);
                cancel.store(true, Ordering::Relaxed);
                Ok(())
            },
        );
        assert_eq!(result.unwrap_err(), "Gaia download cancelled");
        assert_eq!(progress.snapshot().0, 1);
    }

    #[test]
    fn inventory_validates_existing_tiles_and_skips_only_good_files() {
        let temp = tempfile::tempdir().unwrap();
        let (root, _owner) = begin_download(temp.path()).unwrap();
        let dir = AssetDirectory::create(&root.path().join(gaia::DIRECTORY)).unwrap();
        let tiles: Vec<_> = (0..300)
            .map(|i| Tile::new(Tile::BRIGHT, i).unwrap())
            .collect();
        let corrupt = OsStr::new("5-0.zst");
        dir.write(corrupt, b"partial").unwrap();
        dir.write(OsStr::new("5-1.zst"), &gaia::pack(&[]).unwrap())
            .unwrap();
        let progress = Progress::default();
        let missing =
            missing_tiles(&root, &dir, &tiles, &AtomicBool::new(false), &progress).unwrap();
        assert_eq!(missing.len(), 299);
        assert_eq!(missing[..2], [tiles[0], tiles[2]]);
        assert_eq!(progress.snapshot().0, 1);
    }

    #[test]
    #[ignore = "Live ESA DR3 resume in a dedicated persistent test directory"]
    fn resume_bright_band_at_1844() {
        let root =
            std::path::PathBuf::from(std::env::var_os("LITTLE_CLIP_GAIA_RESUME_FIXTURE").unwrap());
        // Exercise the initial batch and the first larger probe.
        let tiles = (1844..1868)
            .map(|i| Tile::new(Tile::BRIGHT, i).unwrap())
            .collect::<Vec<_>>();
        let progress = Progress::default();
        for budget in [16_000_000, 0] {
            assert_eq!(
                download_tiles(&root, &tiles, budget, &AtomicBool::new(false), &progress).unwrap(),
                tiles.len()
            );
            assert_eq!(progress.done.load(Ordering::Relaxed), tiles.len());
        }
        for tile in tiles {
            assert!(!gaia::load(&root, tile).unwrap().is_empty());
        }
    }

    #[test]
    #[ignore = "Live ESA Gaia TAP queries for two tiles in Orion"]
    fn both_bands_install_and_resume_from_the_local_cache() {
        let root =
            tempfile::tempdir_in(std::env::var_os("LITTLE_CLIP_STAR_FIXTURE").unwrap()).unwrap();
        let tiles = [
            Tile::new(Tile::BRIGHT, 5359).unwrap(),
            Tile::new(Tile::DEEP, 85752).unwrap(),
            Tile::new(Tile::DEEP, 85753).unwrap(),
        ];
        let progress = Progress::default();
        let cancel = AtomicBool::new(false);
        for budget in [16_000_000, 0] {
            assert_eq!(
                download_tiles(root.path(), &tiles, budget, &cancel, &progress).unwrap(),
                tiles.len()
            );
            assert_eq!(progress.done.load(Ordering::Relaxed), tiles.len());
            for tile in tiles {
                assert!(!gaia::load(root.path(), tile).unwrap().is_empty());
            }
        }
    }
}
