//! Passive BitTorrent metainfo (BEP 3 and BEP 52). Paths and tracker
//! origins are display labels. No file resolution, DNS or peer connections.
mod bencode;
use self::bencode::{Dict, Value};
use super::{AtomicBool, File, Inspection, Ordering, Report, bytes};
use little_clip_core::file_inventory::format_size;
use std::collections::{BTreeMap, BTreeSet};

type Result<T> = std::result::Result<T, String>;

fn get<'a, 'b>(dict: &'b Dict<'a>, key: &str) -> Result<&'b Value<'a>> {
    dict.get(key.as_bytes())
        .ok_or_else(|| format!("Missing torrent {key}"))
}

fn component(raw: &[u8]) -> Result<String> {
    if raw.len() > 512 {
        return Err("Long torrent filename".into());
    }
    let name = String::from_utf8_lossy(raw);
    if matches!(&*name, "" | "." | "..") || name.contains('/') || name.contains(char::is_control) {
        return Err("Invalid torrent filename".into());
    }
    Ok(name.into_owned())
}

fn file_path(file: &Dict) -> Result<String> {
    let parts = get(file, "path")?.list()?;
    if parts.is_empty() || parts.len() > 40 {
        return Err("Invalid torrent path depth".into());
    }
    let parts = parts
        .iter()
        .map(|p| component(p.bytes()?))
        .collect::<Result<Vec<_>>>()?;
    Ok(parts.join("/"))
}

fn metadata(report: &mut Report, top: &Dict, info: &Dict) -> Result<()> {
    if let Some(time) = top.get("creation date".as_bytes())
        && let Some(stamp) = chrono::DateTime::from_timestamp(time.integer()?, 0)
    {
        report.row(
            "Created",
            stamp.format("%Y-%m-%d %H:%M UTC").to_string(),
            "Torrent creation time",
        );
    }
    for (key, label) in [
        ("created by", "Created by"),
        ("comment", "Comment"),
        ("encoding", "Encoding"),
    ] {
        if let Some(v) = top.get(key.as_bytes()) {
            report.row(label, v.text()?, "Metainfo");
        }
    }
    if let Some(i) = info.get("private".as_bytes()) {
        report.row(
            "Private",
            if i.integer()? == 1 { "Yes" } else { "No" },
            "Declared private flag",
        );
    }
    trackers(report, top)
}

fn tracker_origin(value: &Value) -> Option<String> {
    // A path or query can be an account-specific passkey. Never publish it.
    let uri = url::Url::parse(&value.text().ok()?).ok()?;
    let host = uri.host()?;
    let port = uri.port().map(|p| format!(":{p}")).unwrap_or_default();
    Some(format!("{}://{host}{port}", uri.scheme()))
}

fn trackers(report: &mut Report, top: &Dict) -> Result<()> {
    let mut seen = BTreeSet::new();
    let mut tracker = |v: &Value, tier: usize| {
        let Some(origin) = tracker_origin(v) else {
            return;
        };
        if seen.insert(origin.clone()) {
            let label = if tier == 0 {
                "Primary announce".into()
            } else {
                format!("Announce tier {tier}")
            };
            report.row(
                "Tracker",
                origin,
                format!("{label} · credentials, path and query hidden"),
            );
        }
    };
    if let Ok(announce) = get(top, "announce") {
        tracker(announce, 0);
    }
    if let Ok(tiers) = get(top, "announce-list") {
        for (i, group) in tiers.list()?.iter().take(64).enumerate() {
            for v in group.list()?.iter().take(32) {
                tracker(v, i + 1);
            }
        }
    }
    Ok(())
}

#[derive(Default, PartialEq)]
struct Entry {
    size: u64,
    start: Option<u64>,
}

#[derive(Default)]
struct Inventory {
    files: BTreeMap<String, Entry>,
    piece: u64,
    aligned: bool,
    cursor: u64,
    total: u64,
    count: usize,
    budget: usize,
}

impl Inventory {
    fn add(&mut self, path: String, fields: &Dict) -> Result<()> {
        let size = u64::try_from(get(fields, "length")?.integer()?)
            .map_err(|_| "Negative torrent size")?;
        let padding = fields
            .get(b"attr".as_slice())
            .is_some_and(|v| v.bytes().is_ok_and(|b| b.contains(&b'p')));
        if self.aligned && size > 0 && get(fields, "pieces root")?.bytes()?.len() != 32 {
            return Err("Invalid v2 pieces root".into());
        }
        if path.len() > 512 || self.files.len() > 12_000 {
            return Err("Torrent file tree too large".into());
        }
        if self.aligned {
            self.cursor = self
                .cursor
                .checked_next_multiple_of(self.piece)
                .ok_or("Piece alignment overflow")?;
        }
        let start = self.cursor;
        self.cursor = start.checked_add(size).ok_or("Torrent length overflow")?;
        // Hybrid padding entries commonly repeat a .pad/<length> name.
        if padding {
            return Ok(());
        }
        self.total += size;
        self.count += 1;
        for (index, _) in path.match_indices('/') {
            self.budget += index;
            if self.budget > 4 << 20 {
                return Err("Torrent paths exceed preview budget".into());
            }
            let dir = self.files.entry(path[..index].to_owned()).or_default();
            if dir.start.is_some() {
                return Err("File used as a folder".into());
            }
            dir.size += size;
        }
        if self
            .files
            .insert(
                path,
                Entry {
                    size,
                    start: Some(start),
                },
            )
            .is_some()
        {
            return Err("Duplicate torrent path".into());
        }
        Ok(())
    }
    fn v1(&mut self, info: &Dict, name: &str) -> Result<()> {
        if info.contains_key(b"length".as_slice()) {
            if info.contains_key(b"files".as_slice()) {
                return Err("Ambiguous torrent inventory".into());
            }
            self.add(name.into(), info)?;
        } else {
            for item in get(info, "files")?.list()? {
                let file = item.dict()?;
                self.add(file_path(file)?, file)?;
            }
        }
        let pieces = get(info, "pieces")?.bytes()?;
        if pieces.len() % 20 != 0 || (pieces.len() / 20) as u64 != self.cursor.div_ceil(self.piece)
        {
            return Err("Inconsistent torrent piece count".into());
        }
        Ok(())
    }
    fn v2(&mut self, dir: &str, tree: &Dict) -> Result<()> {
        if let Some(leaf) = tree.get(b"".as_slice()) {
            if dir.is_empty() || tree.len() != 1 {
                return Err("Invalid file tree leaf".into());
            }
            return self.add(dir.into(), leaf.dict()?);
        }
        for (&name, node) in tree {
            let part = component(name)?;
            let path = if dir.is_empty() {
                part
            } else {
                format!("{dir}/{part}")
            };
            if path.len() > 512 {
                return Err("Torrent path too long".into());
            }
            self.v2(&path, node.dict()?)?;
        }
        Ok(())
    }
    fn publish(self, report: &mut Report) {
        let mut sizes = Vec::new();
        let mut spans = Vec::new();
        let first = report.rows.len();
        report.map_size(self.cursor, "bytes");
        if let Some(layout) = &mut report.storage.map {
            layout.piece = Some(self.piece);
        }
        for (path, entry) in self.files {
            let size = entry.size;
            let detail = match entry.start {
                Some(start) if size > 0 => {
                    spans.push((start, start + size, report.rows.len()));
                    format!(
                        "{size} bytes · pieces {}–{} (numbered from 0)",
                        start / self.piece,
                        (start + size - 1) / self.piece
                    )
                }
                Some(_) => "Empty file".into(),
                None => "Directory total".into(),
            };
            if !report.row(path, format_size(size), detail) {
                break;
            }
            sizes.push(if entry.start.is_some() { size } else { 0 });
        }
        spans.sort_unstable();
        for (start, end, row) in spans {
            report.map_range(start, end, row, "File");
        }
        report.inventory(first, &sizes);
    }
}

/// Saved torrent metadata. Payload sizes exclude alignment padding,
/// while piece counts include it. No tracker or content is contacted.
pub struct Metainfo {
    pub name: String,
    pub kind: &'static str,
    pub files: usize,
    pub size: u64,
    pub piece: u64,
    pub pieces: u64,
    pub sha1: Option<String>,
    pub sha256: Option<String>,
    pub tracker: Option<String>,
    pub tiers: usize,
    pub created: Option<chrono::DateTime<chrono::Utc>>,
    pub client: Option<String>,
    pub private: Option<bool>,
}

pub fn metainfo(file: &mut File, cancel: &AtomicBool) -> Result<Metainfo> {
    use sha1::Digest as _;
    use sha2::Digest as _;
    let raw = bytes(file, 4 << 20)?;
    let source = bencode::parse(&raw, cancel)?;
    let top = source.dict()?;
    let Value::Dict(info, data) = get(top, "info")? else {
        return Err("Expected torrent info dictionary".into());
    };
    let name = component(get(info, "name")?.bytes()?)?;
    let (list, kind) = inventory(info, &name)?;
    let tiers = get(top, "announce-list")
        .and_then(Value::list)
        .unwrap_or_default();
    let tracker = get(top, "announce")
        .ok()
        .and_then(tracker_origin)
        .or_else(|| {
            tiers
                .iter()
                .take(64)
                .filter_map(|v| v.list().ok())
                .flat_map(|tier| tier.iter().take(32))
                .find_map(tracker_origin)
        });
    let private = match info.get(b"private".as_slice()) {
        None | Some(Value::Integer(0)) => Some(false),
        Some(Value::Integer(1)) => Some(true),
        _ => None,
    };
    if cancel.load(Ordering::Relaxed) {
        return Err("Torrent preview cancelled".into());
    }
    Ok(Metainfo {
        files: list.count,
        size: list.total,
        piece: list.piece,
        pieces: list.cursor.div_ceil(list.piece),
        sha1: info
            .contains_key(b"pieces".as_slice())
            .then(|| hex::encode(sha1::Sha1::digest(data))),
        sha256: get(info, "meta version")
            .and_then(Value::integer)
            .is_ok_and(|v| v == 2)
            .then(|| hex::encode(sha2::Sha256::digest(data))),
        name,
        kind,
        tracker,
        tiers: tiers.len(),
        created: get(top, "creation date")
            .and_then(Value::integer)
            .ok()
            .and_then(|t| chrono::DateTime::from_timestamp(t, 0)),
        client: get(top, "created by").and_then(Value::text).ok(),
        private,
    })
}

fn decode(raw: &[u8], cancel: &AtomicBool) -> Result<Report> {
    let source = bencode::parse(raw, cancel)?;
    let top = source.dict()?;
    let info = get(top, "info")?.dict()?;
    let name = component(get(info, "name")?.bytes()?)?;
    let (list, kind) = inventory(info, &name)?;
    let piece = list.piece;
    let mut report = Report::new(format!("BitTorrent {kind} · {name}"));
    let pieces = list.cursor.div_ceil(piece);
    let files = if list.count == 1 { "file" } else { "files" };
    report.summary = format!(
        "{} · {} {files} · {pieces} pieces",
        format_size(list.total),
        list.count
    );
    report.row(
        "Name",
        name,
        format!("BitTorrent {kind} · offline metainfo"),
    );
    report.row(
        "Piece length",
        format_size(piece),
        format!("{piece} bytes · {pieces} pieces · zero-based indices"),
    );
    metadata(&mut report, top, info)?;
    list.publish(&mut report);
    Ok(report)
}

fn geometry(info: &Dict) -> Result<(u64, i64)> {
    let piece =
        u64::try_from(get(info, "piece length")?.integer()?).map_err(|_| "Bad piece length")?;
    let version = info
        .get(b"meta version".as_slice())
        .map(Value::integer)
        .transpose()?
        .unwrap_or(1);
    if !matches!(version, 1 | 2)
        || piece == 0
        || (version == 2 && (piece < 16384 || !piece.is_power_of_two()))
    {
        return Err("Invalid torrent version or piece length".into());
    }
    Ok((piece, version))
}

fn inventory(info: &Dict, name: &str) -> Result<(Inventory, &'static str)> {
    let (piece, version) = geometry(info)?;
    let hybrid = version == 2 && info.contains_key(b"pieces".as_slice());
    let mut list = Inventory {
        piece,
        aligned: version == 2 && !hybrid,
        ..Default::default()
    };
    let kind = if list.aligned {
        list.v2("", get(info, "file tree")?.dict()?)?;
        "v2"
    } else {
        list.v1(info, name)?;
        if hybrid {
            let mut v2 = Inventory {
                piece,
                aligned: true,
                ..Default::default()
            };
            v2.v2("", get(info, "file tree")?.dict()?)?;
            if list.files != v2.files {
                return Err("Hybrid torrent inventories disagree".into());
            }
            "hybrid v1/v2"
        } else {
            "v1"
        }
    };
    if list.count == 0 {
        return Err("Empty torrent inventory".into());
    }
    Ok((list, kind))
}

pub(super) fn read(file: &mut File, cancel: &AtomicBool) -> Result<Inspection> {
    let report = decode(&bytes(file, 16 << 20)?, cancel)?;
    Ok(Inspection {
        report,
        image: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inspect(data: &str) -> Result<Report> {
        decode(data.as_bytes(), &AtomicBool::new(false))
    }

    #[test]
    fn v1_keeps_piece_order_when_tree_is_sorted_and_hides_tracker_secrets() {
        let url = "https://user:secret@example.org:123/passkey/announce?token=xyz";
        let data = format!(
            "d8:announce{}:{url}4:infod5:filesld6:lengthi3e4:pathl1:zeed6:lengthi4e4:pathl1:aeee4:name4:maps12:piece lengthi4e6:pieces40:{}ee",
            url.len(),
            "x".repeat(40)
        );
        let report = inspect(&data).unwrap();
        let map = report.storage.map.unwrap();
        assert_eq!(map.size, 7);
        assert_eq!(report.rows[map.ranges[0].row].name, "z");
        assert!(report.rows[map.ranges[1].row].detail.contains("0–1"));
        assert_eq!(report.storage.tree.last().unwrap().total, 7);
        assert_eq!(
            report
                .rows
                .iter()
                .find(|r| r.name == "Tracker")
                .unwrap()
                .value,
            "https://example.org:123"
        );
        assert!(inspect(&data.replace("i4e6:pieces", "i8e6:pieces")).is_err());
    }

    #[test]
    fn v2_alignment_does_not_inflate_listed_sizes_and_hybrid_checks_file_sizes() {
        let leaf = format!("d0:d6:lengthi3e11:pieces root32:{}ee", "a".repeat(32));
        let data = format!(
            "d4:infod9:file treed1:a{leaf}1:b{leaf}e12:meta versioni2e4:name3:set12:piece lengthi16384eee"
        );
        let report = inspect(&data).unwrap();
        let map = report.storage.map.unwrap();
        assert_eq!((map.size, map.ranges[1].start), (16387, 16384));
        assert_eq!(report.storage.tree.last().unwrap().total, 6);
        let hybrid = format!(
            "d4:infod9:file treed1:a{leaf}e6:lengthi3e12:meta versioni2e4:name1:a12:piece lengthi16384e6:pieces20:{}ee",
            "x".repeat(20)
        );
        assert!(inspect(&hybrid).unwrap().title.contains("hybrid"));
        let mut file = tempfile::tempfile().unwrap();
        std::os::unix::fs::FileExt::write_all_at(&file, hybrid.as_bytes(), 0).unwrap();
        let meta = metainfo(&mut file, &false.into()).unwrap();
        assert!(meta.sha1.is_some() && meta.sha256.is_some());
        assert_eq!(meta.files, 1);
        assert!(inspect(&hybrid.replace("e6:lengthi3e", "e6:lengthi4e")).is_err());
    }

    #[test]
    fn malformed_dictionary_lengths_duplicates_and_excessive_depth_are_rejected() {
        for raw in [
            "d4:infoi1e4:infoi2ee",
            "i01e",
            "i-0e",
            "d99:x",
            "1:a0:",
            "d0:",
            &"l".repeat(60),
        ] {
            assert!(bencode::parse(raw.as_bytes(), &AtomicBool::new(false)).is_err());
        }
        assert!(component(b"..").is_err());
        assert!(component(b"a/b").is_err());
    }
}
