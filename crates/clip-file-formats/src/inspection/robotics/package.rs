//! Only segments named by this package may be read. No ROS plugins, journals,
//! attachment databases, environment expansion or adjacent folder searches.
use super::super::counted;
use super::{Collector, DocumentResources, File, Inspection, Report, capture};
use little_clip_core::{file_source::FileSource, sqlite_snapshot};
use serde::Deserialize;
use std::{
    borrow::Cow,
    collections::{HashMap, HashSet},
    io::Read,
};

#[derive(Deserialize)]
struct Metadata {
    rosbag2_bagfile_information: Bag,
}
#[derive(Deserialize)]
struct Bag {
    storage_identifier: String,
    duration: Option<Duration>,
    starting_time: Option<Start>,
    message_count: Option<u64>,
    relative_file_paths: Vec<String>,
    #[serde(default)]
    compression_format: String,
    #[serde(default)]
    compression_mode: String,
    #[serde(default)]
    topics_with_message_count: Vec<DeclaredTopic>,
}

#[derive(Deserialize)]
struct Duration {
    nanoseconds: u64,
}
#[derive(Deserialize)]
struct Start {
    nanoseconds_since_epoch: u64,
}

pub(super) fn inventory(file: &mut File) -> Result<super::Inventory, String> {
    let bag = metadata(file)?;
    let topics = &bag.topics_with_message_count;
    let listed = (!topics.is_empty()).then_some(topics.len());
    Ok(super::Inventory {
        topics: listed,
        messages: bag.message_count.or_else(|| {
            listed.and_then(|_| {
                topics
                    .iter()
                    .map(|t| t.message_count)
                    .try_fold(0u64, u64::checked_add)
            })
        }),
        start_ns: bag.starting_time.map(|v| v.nanoseconds_since_epoch),
        duration_ns: bag.duration.map(|v| v.nanoseconds),
    })
}

#[derive(Deserialize)]
struct DeclaredTopic {
    topic_metadata: TopicInfo,
    message_count: u64,
}
#[derive(Deserialize)]
struct TopicInfo {
    name: String,
    r#type: String,
    serialization_format: String,
}
const MAX_YAML: usize = 1 << 20;
const MAX_DATABASE: usize = 128 << 20;

fn metadata(file: &mut File) -> Result<Bag, String> {
    let data = super::super::bytes(file, MAX_YAML as u64)?;
    let text = std::str::from_utf8(&data).map_err(|e| e.to_string())?;
    let options = serde_saphyr::options! {
        budget:serde_saphyr::budget!{
            max_depth:24,flow_nesting_limit:24,max_events:65536,max_nodes:32768,max_aliases:0,
            max_anchors:0,max_total_scalar_bytes:MAX_YAML,max_documents:1,max_inclusion_depth:0,
        },
        reject_unsupported_tags:true,
    };
    let info: Metadata = serde_saphyr::from_str_with_options(text, options)
        .map_err(|e| format!("Bag metadata · {e}"))?;
    let bag = info.rosbag2_bagfile_information;
    bag.validate()?;
    Ok(bag)
}

impl Bag {
    /// An oversized SQLite snapshot can still expose its declared inventory.
    /// Keep this separate from observed samples and measured frequencies.
    fn inventory(&self) -> Inspection {
        let mut report = Report::new("ROS 2 bag");
        report.summary = format!(
            "Manifest only · {} · recording exceeds preview limit",
            counted(self.topics_with_message_count.len() as u64, "topic")
        );
        report.limited = true;
        for topic in self.topics_with_message_count.iter().take(256) {
            let t = &topic.topic_metadata;
            report.row(
                &t.name,
                counted(topic.message_count, "message"),
                format!("{} · {}", t.r#type, t.serialization_format),
            );
        }
        Inspection {
            report,
            image: None,
        }
    }

    fn validate(&self) -> Result<(), String> {
        let suffix = match self.storage_identifier.as_str() {
            "mcap" => ".mcap",
            "sqlite3" => ".db3",
            _ => return Err("Unsupported ROS 2 storage".into()),
        };
        if !(1..=128).contains(&self.relative_file_paths.len()) {
            return Err("Expected 1 to 128 recording segments".into());
        }
        let file_compression = match (
            self.compression_mode.to_ascii_lowercase().as_str(),
            self.compression_format.as_str(),
        ) {
            ("" | "none", _) | ("message", "zstd") => false,
            ("file", "zstd") => true,
            _ => return Err("Unsupported ROS 2 compression".into()),
        };
        let mut seen = HashSet::new();
        for file in &self.relative_file_paths {
            let name = if file_compression {
                file.strip_suffix(".zstd")
                    .ok_or("Expected a zstd segment")?
            } else {
                file
            };
            if !name.ends_with(suffix)
                || name.starts_with('.')
                || name.contains(['/', '\\', '\0'])
                || !seen.insert(file)
            {
                return Err("Invalid or repeated ROS 2 segment name".into());
            }
        }
        Ok(())
    }
}

pub(super) fn read(
    file: &mut File,
    root: Option<&DocumentResources>,
    c: &mut Collector<'_>,
) -> Result<Option<Inspection>, String> {
    let bag = metadata(file)?;
    let root = root.ok_or("Open the ROS 2 recording folder to include its segments")?;
    let mut checks = Vec::new();
    for name in &bag.relative_file_paths {
        if !c.admit(0)? {
            break;
        }
        let source = read_segment(root, name, &bag, c)?;
        checks.push((name, source));
    }
    for (name, source) in checks {
        source.check_file(
            &root
                .open_reference_no_links(name)
                .map_err(|e| e.to_string())?,
        )?;
    }
    Ok(
        (c.partial && c.empty() && !bag.topics_with_message_count.is_empty())
            .then(|| bag.inventory()),
    )
}

fn read_segment(
    root: &DocumentResources,
    name: &str,
    bag: &Bag,
    c: &mut Collector<'_>,
) -> Result<FileSource, String> {
    let mut segment = root
        .open_reference_no_links(name)
        .map_err(|e| format!("Recording segment {name} · {e}"))?;
    let source = FileSource::capture_file(&segment)?;
    if name.ends_with(".zstd") {
        let mut decoder = zstd::stream::read::Decoder::new(&segment).map_err(|e| e.to_string())?;
        decoder.window_log_max(26).map_err(|e| e.to_string())?;
        contents(decoder, None, bag, c)?;
    } else {
        let length = segment.metadata().map_err(|e| e.to_string())?.len();
        contents(&mut segment, Some(length), bag, c)?;
    }
    source.check_file(&segment)?;
    Ok(source)
}

fn contents(
    mut input: impl Read,
    length: Option<u64>,
    bag: &Bag,
    c: &mut Collector<'_>,
) -> Result<(), String> {
    if bag.storage_identifier == "mcap" {
        return capture::read(input, c);
    }
    let mut data = vec![0; 16];
    input.read_exact(&mut data).map_err(|e| e.to_string())?;
    if data != b"SQLite format 3\0" {
        return Err("Expected a ROS 2 SQLite segment".into());
    }
    let max = MAX_DATABASE.min(c.bytes_left);
    if length.is_none_or(|len| len <= max as u64) {
        input
            .take(max.saturating_sub(16) as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|e| e.to_string())?;
    } else {
        c.partial = true;
    }
    if data.len() > max || !c.admit(data.len())? {
        c.partial = true;
        return Ok(());
    }
    let mut db = sqlite_snapshot::open(&data, 32 << 20).map_err(|e| e.to_string())?;
    drop(data);
    sqlite_snapshot::authorize_reads(&mut db).map_err(|e| e.to_string())?;
    database(&db, c, bag.compression_mode.eq_ignore_ascii_case("message"))
        .map_err(|e| e.to_string())
}

fn database(
    db: &rusqlite::Connection,
    c: &mut Collector<'_>,
    compressed: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let topics = topic_table(db, c)?;
    let mut statement = db.prepare("SELECT topic_id,timestamp,data FROM messages")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let topic = *topics.get(&id).ok_or("Missing ROS 2 topic")?;
        let time: u64 = row.get(1)?;
        let bytes = row.get_ref(2)?.as_blob()?;
        let bytes = unpack(bytes, compressed)?;
        if !c.admit(bytes.len() + 16)? {
            break;
        }
        c.message(topic, time, None, &bytes)?;
    }
    Ok(())
}

fn topic_table(
    db: &rusqlite::Connection,
    c: &mut Collector<'_>,
) -> Result<HashMap<i64, usize>, Box<dyn std::error::Error>> {
    let mut topics = HashMap::new();
    let mut statement =
        db.prepare("SELECT id,name,type,serialization_format FROM topics LIMIT 1025")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let topic = c.topic(
            row.get_ref(1)?.as_str()?,
            row.get_ref(2)?.as_str()?,
            row.get_ref(3)?.as_str()?,
        )?;
        if topics.len() >= 1024 || topics.insert(id, topic).is_some() {
            return Err("Invalid ROS 2 topic table".into());
        }
    }
    Ok(topics)
}

fn unpack(bytes: &[u8], compressed: bool) -> Result<Cow<'_, [u8]>, Box<dyn std::error::Error>> {
    if !compressed {
        return Ok(Cow::Borrowed(bytes));
    }
    let mut output = vec![];
    let mut decoder = zstd::stream::read::Decoder::new(bytes)?;
    decoder.window_log_max(25)?;
    decoder.take((32 << 20) + 1).read_to_end(&mut output)?;
    if output.len() > 32 << 20 {
        return Err("Oversized compressed message".into());
    }
    Ok(Cow::Owned(output))
}
