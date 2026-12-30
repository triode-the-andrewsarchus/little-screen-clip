//! Common Zarr stores. Directory reads use the same checked two-pass snapshot
//! as the isolated reader. Metadata alone selects a bounded set of chunk keys.
mod metadata;

use super::super::directory::{Plan, member};
use super::{
    AtomicBool, Dataset, Kind, MAX_DECODED, Ordering, Packet, Plane, Slice, count, select,
};
use little_clip_core::zip_content;
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    io::{Cursor, Read},
};
use zip::ZipArchive;

#[derive(Clone, Copy, Debug)]
enum Compression {
    Raw,
    Zstd,
    Gzip,
    Zlib,
}

impl Compression {
    fn decode(self, bytes: Vec<u8>, size: usize) -> Option<Vec<u8>> {
        let data = match self {
            Self::Raw => bytes,
            Self::Zstd => zstd::bulk::decompress(&bytes, size).ok()?,
            Self::Zlib => super::inflate(&bytes, size)?,
            Self::Gzip => {
                let mut decoder = flate2::bufread::GzDecoder::new(bytes.as_slice());
                let mut out = Vec::with_capacity(size);
                decoder
                    .by_ref()
                    .take(size as u64 + 1)
                    .read_to_end(&mut out)
                    .ok()?;
                if !decoder.get_ref().is_empty() {
                    return None;
                }
                out
            }
        };
        (data.len() == size).then_some(data)
    }
}

struct Store<'a> {
    zip: ZipArchive<Cursor<&'a [u8]>>,
    metadata_left: usize,
}

struct Catalog {
    version: u64,
    info: String,
    arrays: Vec<(Dataset, Array)>,
}

impl Store<'_> {
    fn json(&mut self, name: &str) -> Option<Value> {
        let bytes =
            zip_content::entry(&mut self.zip, name, self.metadata_left.min(256 << 10)).ok()?;
        self.metadata_left -= bytes.len();
        serde_json::from_slice(&bytes).ok()
    }

    fn nodes(&self) -> Option<BTreeMap<String, String>> {
        let mut nodes = BTreeMap::new();
        for path in self.zip.file_names() {
            let path = path.ok()?;
            let (group, marker) = path.rsplit_once('/').unwrap_or(("", &path));
            if !matches!(marker, ".zarray" | ".zgroup" | "zarr.json") {
                continue;
            }
            if nodes.len() >= 512
                || group.len() > 500
                || group.contains('\\')
                || (!group.is_empty() && group.split('/').any(|c| matches!(c, "." | ".." | "")))
                || nodes.insert(group.to_owned(), marker.to_owned()).is_some()
            {
                return None;
            }
        }
        Some(nodes)
    }

    fn node(&mut self, group: &str, marker: &str) -> Option<(Value, Value, bool)> {
        let meta = self.json(&member(group, marker))?;
        match (marker, meta["zarr_format"].as_u64()?) {
            ("zarr.json", 3) if metadata::supported_keys(&meta) => {
                let is_group = match meta["node_type"].as_str()? {
                    "group" => true,
                    "array" => false,
                    _ => return None,
                };
                let attrs = meta["attributes"].clone();
                Some((meta, attrs, is_group))
            }
            (".zarray" | ".zgroup", 2) => {
                let file = member(group, ".zattrs");
                let attrs = if self.zip.index_for_name(&file).is_some() {
                    self.json(&file)?
                } else {
                    Value::Null
                };
                Some((meta, attrs, marker == ".zgroup"))
            }
            _ => None,
        }
    }

    fn catalog(&mut self, cancel: &AtomicBool) -> Option<Catalog> {
        let mut groups = BTreeSet::new();
        let mut catalog = Catalog {
            version: 0,
            info: String::new(),
            arrays: Vec::new(),
        };
        for (group, marker) in self.nodes()? {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let (meta, attrs, is_group) = self.node(&group, &marker)?;
            let version = meta["zarr_format"].as_u64()?;
            if group.is_empty() {
                catalog.version = version;
                catalog.info = metadata::attributes(&attrs)?;
            } else {
                let parent = group.rsplit_once('/').map_or("", |(p, _)| p);
                if version != catalog.version || !groups.contains(parent) {
                    return None;
                }
            }
            if is_group {
                groups.insert(group);
            } else {
                catalog.arrays.push(metadata::array(group, &meta, &attrs)?);
            }
        }
        (catalog.version > 0).then_some(catalog)
    }
}

struct Array {
    group: String,
    size: usize,
    fill: f64,
    encoding: Encoding,
}

struct Encoding {
    kind: Kind,
    dtype: &'static str,
    little: bool,
    compression: Compression,
    column_major: bool,
    prefix: bool,
    separator: &'static str,
    chunks: Vec<usize>,
}

impl Encoding {
    fn key(&self, coordinates: &[usize]) -> String {
        let mut parts: Vec<_> = coordinates.iter().map(usize::to_string).collect();
        if self.prefix {
            parts.insert(0, "c".into());
        } else if coordinates.is_empty() {
            return "0".into();
        }
        parts.join(self.separator)
    }

    fn locate(&self, index: &[usize], chunk: &mut [usize]) -> usize {
        let mut offset = 0;
        let mut stride = 1;
        for step in 0..index.len() {
            let axis = if self.column_major {
                step
            } else {
                index.len() - step - 1
            };
            let n = self.chunks[axis];
            chunk[axis] = index[axis] / n;
            offset += (index[axis] % n) * stride;
            stride *= n; // Chunk product and byte size checked by metadata::array.
        }
        offset
    }

    fn plan(&self, slice: &Slice, cancel: &AtomicBool) -> Option<BTreeSet<Vec<usize>>> {
        let mut keys = BTreeSet::new();
        let mut coords = vec![0; self.chunks.len()];
        slice.visit(cancel, |index| {
            self.locate(index, &mut coords);
            if !keys.contains(&coords) {
                keys.insert(coords.clone());
            }
            (keys.len() <= 256).then_some(())
        })?;
        Some(keys)
    }
}

impl Array {
    fn sample(
        &self,
        store: &mut Store<'_>,
        slice: &Slice,
        keys: BTreeSet<Vec<usize>>,
        cancel: &AtomicBool,
    ) -> Option<Plane> {
        let mut data = BTreeMap::new();
        let mut left = MAX_DECODED;
        let mut stored = MAX_DECODED;
        for coords in keys {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let name = member(&self.group, &self.encoding.key(&coords));
            if store.zip.index_for_name(&name).is_some() {
                left = left.checked_sub(self.size)?;
                let bytes = zip_content::entry(&mut store.zip, &name, stored).ok()?;
                stored -= bytes.len();
                data.insert(coords, self.encoding.compression.decode(bytes, self.size)?);
            }
        }
        let mut coords = vec![0; self.encoding.chunks.len()];
        slice.plane(cancel, |index| {
            let offset = self.encoding.locate(index, &mut coords);
            match data.get(&coords) {
                Some(chunk) => self
                    .encoding
                    .kind
                    .value(chunk, offset, self.encoding.little),
                None => Some(self.fill),
            }
        })
    }
}

pub(super) fn read(
    bytes: &[u8],
    row: usize,
    fixed: &[usize],
    mode: &str,
    cancel: &AtomicBool,
) -> Option<Packet> {
    let mut store = Store {
        zip: zip_content::archive(bytes).ok()?,
        metadata_left: 1 << 20,
    };
    let catalog = store.catalog(cancel)?;
    let title = format!("Zarr v{}", catalog.version);
    if catalog.arrays.is_empty() && row == 0 {
        return Some(Packet {
            title,
            info: catalog.info,
            ..Default::default()
        });
    }
    let (mut packet, array, slice) = select(catalog.arrays, row, fixed)?;
    packet.info = catalog.info;
    packet.title = title;
    let keys = array.encoding.plan(&slice, cancel)?;
    if mode == "plan" {
        packet.plan = Some(Plan {
            keys: keys.iter().map(|c| array.encoding.key(c)).collect(),
            group: array.group,
        });
    } else {
        packet.plane = Some(array.sample(&mut store, &slice, keys, cancel)?);
    }
    Some(packet)
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::write::{GzEncoder, ZlibEncoder};
    use serde_json::json;
    use std::io::Write;

    fn snapshot(meta: &Value, first: &[u8]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file(".zarray", options).unwrap();
        zip.write_all(meta.to_string().as_bytes()).unwrap();
        zip.start_file("0/0", options).unwrap();
        zip.write_all(first).unwrap();
        zip.finish().unwrap().into_inner()
    }

    fn header() -> Value {
        json!({"zarr_format":2, "filters":null, "compressor":null, "dtype":">i2", "order":"F",
              "shape":[2,3], "chunks":[2,2], "dimension_separator":"/", "fill_value":-9})
    }

    #[test]
    fn column_major_big_endian_edge_chunks_use_only_the_planned_keys() {
        let token = AtomicBool::new(false);
        let data = snapshot(&header(), &[0, 1, 0, 2, 0, 3, 255, 255]);
        let plan = read(&data, 0, &[], "plan", &token).unwrap().plan.unwrap();
        assert_eq!(plan.keys, ["0/0", "0/1"]);
        let plane = read(&data, 0, &[], "read", &token).unwrap().plane.unwrap();
        assert_eq!(
            plane.values,
            [
                Some(1.),
                Some(3.),
                Some(-9.),
                Some(2.),
                Some(-1.),
                Some(-9.)
            ]
        );
    }

    #[test]
    fn damaged_unsupported_or_oversized_chunks_do_not_turn_into_fill_values() {
        let mut meta = header();
        let token = AtomicBool::new(false);
        let decode =
            |meta: &Value, data: &[u8]| read(&snapshot(meta, data), 0, &[], "read", &token);
        assert!(decode(&meta, &[0; 7]).is_none());
        meta["filters"] = json!([{"id":"shuffle"}]);
        assert!(decode(&meta, &[0; 8]).is_none());
        meta["filters"] = Value::Null;
        meta["chunks"] = json!([1, 32_000_000]);
        assert!(decode(&meta, &[]).is_none());
        meta["chunks"] = json!([1, 1]);
        meta["shape"] = json!([17, 17]);
        assert!(decode(&meta, &[0; 2]).is_none());
        meta["shape"] = json!([1, 1]);
        meta["chunks"] = json!([0, 1]);
        assert!(decode(&meta, &[0; 2]).is_none());
    }

    #[test]
    fn unknown_v3_extensions_decline_the_entire_store() {
        let mut meta = json!({"zarr_format":3, "node_type":"group","attributes":{}});
        assert!(metadata::supported_keys(&meta));
        meta["other_storage"] = json!({"must_understand":true});
        assert!(!metadata::supported_keys(&meta));
    }

    #[test]
    fn compressed_chunks_require_the_declared_decoded_size() {
        let raw = [8; 2048];
        let mut gzip = GzEncoder::new(Vec::new(), Default::default());
        let mut zlib = ZlibEncoder::new(Vec::new(), Default::default());
        gzip.write_all(&raw).unwrap();
        zlib.write_all(&raw).unwrap();
        for (codec, encoded) in [
            (Compression::Gzip, gzip.finish().unwrap()),
            (Compression::Zlib, zlib.finish().unwrap()),
            (Compression::Zstd, zstd::bulk::compress(&raw, 1).unwrap()),
        ] {
            assert_eq!(codec.decode(encoded.clone(), raw.len()).unwrap(), raw);
            assert!(codec.decode(encoded.clone(), 16).is_none());
            assert!(codec.decode(encoded.clone(), raw.len() + 1).is_none());
            assert!(
                codec
                    .decode(encoded[..encoded.len() - 1].to_vec(), raw.len())
                    .is_none()
            );
        }
    }
}
