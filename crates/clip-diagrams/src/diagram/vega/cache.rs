//! Optional Vega gallery tables. Resolve only literal names from the pinned
//! catalog before executing any JavaScript. The interpreter sees verified
//! bytes and has no API to look up files, even inside the cache.
use little_clip_core::kernel_interface::DocumentResources;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{collections::BTreeMap, path::Path};

const OPTIONAL: &str = include_str!("../../../../../vendor/vega-datasets/optional.sha256");
const LIMIT: usize = 2 * 1024 * 1024;
const MAX_FILES: usize = 8;

fn literal_urls<'a>(node: &'a Value, urls: &mut BTreeMap<&'a str, (&'static str, &'static str)>) {
    if urls.len() >= MAX_FILES {
        return;
    }
    match node {
        Value::Array(items) => {
            for item in items {
                literal_urls(item, urls);
            }
        }
        Value::Object(map) => {
            if let Some(key) = map.get("url").and_then(Value::as_str)
                && let Some(name) = super::datasets::filename(key)
                && let Some(entry) = OPTIONAL
                    .lines()
                    .filter_map(|line| line.split_once("  "))
                    .find(|(_, file)| *file == name)
            {
                urls.insert(key, entry);
            }
            for item in map.values() {
                literal_urls(item, urls);
            }
        }
        _ => (),
    }
}

fn read(
    dir: &Path,
    requests: BTreeMap<&str, (&'static str, &'static str)>,
) -> BTreeMap<String, Option<String>> {
    let files = DocumentResources::in_directory(dir).ok();
    let mut budget = LIMIT;
    let mut result = BTreeMap::new();
    for (key, (hash, filename)) in requests {
        let raw = files
            .as_ref()
            .and_then(|root| root.read_reference_bounded(filename, budget).ok());
        let verified = raw.and_then(|bytes| {
            budget -= bytes.len();
            if format!("{:x}", Sha256::digest(&bytes)) != hash {
                return None;
            }
            String::from_utf8(bytes).ok()
        });
        result.insert(key.to_owned(), verified);
    }
    result
}

pub(super) fn samples(spec: &Value) -> BTreeMap<String, Option<String>> {
    let mut requests = BTreeMap::new();
    literal_urls(spec, &mut requests);
    if requests.is_empty() {
        return BTreeMap::new();
    }
    let Some(base) = little_clip_core::config::user_cache_dir() else {
        return BTreeMap::new();
    };
    read(&base.join("little-screen-clip/vega-datasets"), requests)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn private_examples_require_a_pinned_name_and_matching_content() {
        let dir = tempfile::tempdir().unwrap();
        let mut urls = BTreeMap::new();
        let spec = serde_json::json!({"data":[{"url":"data/stocks.csv"},{"url":"../data/stocks.csv"},{"url":"data/mine.csv"},{"url":{"signal":"resource"}}]});
        literal_urls(&spec, &mut urls);
        assert_eq!(urls.len(), 1);
        assert!(read(dir.path(), urls.clone())["data/stocks.csv"].is_none());
        std::fs::write(dir.path().join("stocks.csv"), b"changed").unwrap();
        assert!(read(dir.path(), urls)["data/stocks.csv"].is_none());
        let good = BTreeMap::from([(
            "data/stocks.csv",
            (
                "d67e2e944994496c8d8ec76eed0cf9f09679448d584b532bebf941852a37f5ed",
                "stocks.csv",
            ),
        )]);
        assert_eq!(
            read(dir.path(), good)["data/stocks.csv"].as_deref(),
            Some("changed")
        );
    }
}
